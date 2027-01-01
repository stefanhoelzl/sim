//! The transfers of [`BenchDma`] as the framework has them (specs/architecture/bench-board.md, "`BenchDma` in sim"): each
//! block and each operation is described at its start, and one between plain bytes, whose units come at a clock, runs
//! lazily: a block by software whose addresses advance, and an operation of the 2D unit whose lines go forwards. The
//! framework moves its units where something looks, and the wake-ups are those of its flags alone.
//!
//! - The registers of a lazy channel stand at its block's start ([`Phase::Lazy`]), and a read adds what moved since; at the
//!   block's end, at a stop, and where another transfer makes it eager, [`BenchDma::take_over`] brings them up to date.
//! - A list's block is described with its status word and the next descriptor: what a wake-up at an instant reaches is
//!   described before that instant, since the framework has moved every lazy unit of the instant by then. The descriptor
//!   that a write of `CTRL` loads needs no plan: the write comes after every unit of its instant, and so does the load.

use core::num::NonZeroU64;
use core::ops::Range;

use sim::memory::{Bytes, Transfer, TransferPlan, View};
use sim::time::Instant;

use super::{BEAT, BenchDma, Block, CHANNELS, Channel, DINC, Phase, SINC, channels};
use crate::board::{BenchCycle, DmaEvents};

/// The bytes of a descriptor, and of its status word.
const DESCRIPTOR: u64 = 20;
const WORD: u64 = 4;
/// Of [`BenchDma::left`](super::BenchDma): a transfer runs lazily.
pub(super) const LAZY: u16 = 1 << 15;
/// [`BEAT`] as a clock's divisor.
const EVERY_BEAT: NonZeroU64 = NonZeroU64::new(BEAT).expect("a beat takes a cycle");

/// The `len` bytes from `addr` on.
pub(in crate::board) fn span(addr: u32, len: u64) -> Range<u64> {
    let start = u64::from(addr);
    start..start + len
}

impl Channel {
    /// Whether the instants of its block's beats are known at the start, and the framework can make them: by software,
    /// both addresses advancing from a multiple of a beat's size, and no status word to write at the end.
    fn is_plain(&self) -> bool {
        let advances = self.ctrl & (SINC | DINC) == SINC | DINC;
        let aligned = (self.block.src | self.block.dst).is_multiple_of(self.width().bytes());
        self.req() == 0 && advances && aligned && self.block.status.is_none()
    }

    /// The bytes that the beats of the block reach from `addr` on, which `advances`, or stands still.
    fn reached(&self, addr: u32, advances: bool) -> Range<u64> {
        let beats = if advances { self.block.count } else { 1 };
        span(addr, u64::from(self.width().bytes()) * u64::from(beats))
    }

    /// With `left` beats left, those up to the next one that sets a flag, itself included: the half, the mark, or the
    /// last.
    fn beats_to_flag(&self, left: u32) -> u32 {
        let half = left.checked_sub(self.block.count / 2);
        let mark = self.mark.checked_sub(self.block.count - left);
        // #[gamma::skip(collection.reverse_array, reason = "the earlier of the two in either order")]
        let next = [half, mark]
            .into_iter()
            .flatten()
            .filter(|&beats| beats > 0);
        next.fold(left, u32::min)
    }
}

impl BenchDma {
    /// The events since reset, the beats and the pixels that the framework moved among them; the idle events are the
    /// `BenchFifo`s'.
    pub(crate) fn events(&self) -> DmaEvents {
        (0..=CHANNELS).fold(self.events, |events, i| {
            self.counted(i, self.transfers.moved(i), events)
        })
    }

    /// `events` and `units` more of channel `i`, or of the 2D unit.
    fn counted(&self, i: usize, units: u32, mut events: DmaEvents) -> DmaEvents {
        let units = u64::from(units);
        if let Some(channel) = self.channels.get(i) {
            events.beats[i] += units;
            events.beat_bytes += units * u64::from(channel.width().bytes());
        } else {
            events.pixels += units;
            events.pixel_bytes += units * u64::from(self.unit.pixel_bytes());
        }
        events
    }

    /// The catch-up of the framework, with the 2D unit's transform ([`sim::memory::Interceptor::catch_up`]).
    pub(crate) fn catch_up(&mut self, bytes: &mut Bytes<'_>, through: Instant) {
        let unit = &self.unit;
        self.transfers
            .catch_up(bytes, through, |_, pixels, bytes| unit.make(pixels, bytes));
    }

    /// The transfer of channel `i`, or of the 2D unit, is the model's again, from the units on that the framework moved;
    /// nothing where it isn't lazy.
    pub(super) fn take_over(&mut self, view: &mut View<'_>, i: usize) {
        let units = self.transfers.end(view, i);
        self.events = self.counted(i, units, self.events);
        let Some(channel) = self.channels.get_mut(i) else {
            return self.unit.go_on_from(units);
        };
        if let Phase::Lazy { at } = channel.phase {
            let bytes = units * channel.width().bytes();
            channel.src = channel.src.wrapping_add(bytes);
            channel.dst = channel.dst.wrapping_add(bytes);
            channel.count -= units;
            channel.phase = Phase::Beat {
                at: at.after(BEAT * u64::from(units)),
                // #[gamma::skip(literal.int_decrement, literal.int_increment, reason = "a software block's beats come 4 cycles apart within a request and after its last beat, and its end goes by the count")]
                left: channel.count.saturating_sub(1),
                // #[gamma::skip(literal.bool_flip, reason = "only a falling request line looks at it, and a lazy block is by software")]
                first: false,
            };
        }
    }

    /// The end of the wake-up at `t` where a transfer began or ended, or one runs lazily: the flags and the ends of those
    /// that run lazily, whose order among the eager channels' beats of the instant nothing shows, then [`BenchDma::tell`].
    #[cold]
    #[inline(never)]
    pub(super) fn finish(&mut self, view: &mut View<'_>, t: BenchCycle) -> BenchCycle {
        for i in channels(self.on) {
            if self.is_lazy(i) {
                self.lazy_block(view, i, t);
            }
        }
        if self.unit.last() == Some(t) {
            self.take_over(view, CHANNELS);
            self.unit.finish();
            self.unit_acted();
        }
        self.tell(view, t)
    }

    /// Whether the block of channel `i` runs lazily, as the model has it.
    const fn is_lazy(&self, i: usize) -> bool {
        matches!(self.channels[i].phase, Phase::Lazy { .. })
    }

    /// The wake-up at `t` of the lazy block of channel `i`: the flags of the beat that moved last, once, and the block's
    /// end.
    fn lazy_block(&mut self, view: &mut View<'_>, i: usize, t: BenchCycle) {
        let moved = self.transfers.moved(i);
        let channel = &mut self.channels[i];
        let left = channel.count - moved;
        if core::mem::replace(&mut channel.shown, moved) == moved {
            return;
        }
        channel.flag(left, &mut self.events);
        if left == 0 {
            self.take_over(view, i);
            self.block_done(i, t);
        } else {
            self.show(i);
        }
    }

    /// The cycle of the next beat that sets a flag of the lazy block of channel `i`, whose first beat was at `at`.
    fn next_flag(&self, i: usize, at: BenchCycle) -> BenchCycle {
        let (channel, moved) = (&self.channels[i], self.transfers.moved(i));
        let beats = moved + channel.beats_to_flag(channel.count - moved);
        at.after(BEAT * u64::from(beats - 1))
    }

    /// Tells the framework of the transfers that began or ended in this wake-up or callback at `t`; the next cycle at which
    /// a wake-up has something to do: a load at `t`, which a write of `CTRL` before in the same cycle may have left, an
    /// eager beat or pixel, or a lazy one that sets a flag.
    #[cold]
    #[inline(never)]
    pub(super) fn tell(&mut self, view: &mut View<'_>, t: BenchCycle) -> BenchCycle {
        let [changed, unit] = core::mem::take(&mut self.left).to_le_bytes();
        // #[gamma::skip(bitwise.and_to_or, reason = "a shortcut: where nothing runs lazily, there is nothing to take back")]
        let mut lazy = unit & LAZY.to_le_bytes()[1]
            // #[gamma::skip(literal.int_increment, reason = "a shortcut, as above: the masked byte is 0 or 0x80")]
            != 0;
        for i in channels(changed) {
            lazy |= self.tell_block(view, i, true);
        }
        if unit & 1 != 0 {
            lazy |= self.tell_operation(view, true);
        }
        // #[gamma::skip(cond.always_true, reason = "a shortcut: where nothing runs lazily, there is nothing to take back")]
        if lazy {
            self.take_back(view);
        }
        let unit = self.unit.last().unwrap_or(self.unit.at());
        channels(self.on).fold(unit, |next, i| {
            next.min(match self.channels[i].phase {
                Phase::Beat { at, .. } => at,
                Phase::Lazy { at } => self.next_flag(i, at),
                Phase::Load => t,
                _ => BenchCycle::NEVER,
            })
        })
    }

    /// Where a transfer runs lazily, or did before a start: those that a start made eager go on from where they are.
    fn take_back(&mut self, view: &mut View<'_>) {
        for i in channels(self.on) {
            // #[gamma::skip(logical.and_remove_left, reason = "only costs: an eager block goes on from where it is, and is told again with its ranges")]
            if self.is_lazy(i) && !self.transfers.is_lazy(i) {
                self.take_over(view, i);
                // #[gamma::skip(literal.bool_flip, reason = "the transfer whose start made it eager still stands and conflicts with it, so it is eager again")]
                self.tell_block(view, i, false);
            }
        }
        // #[gamma::skip(logical.and_remove_left, reason = "only costs: an eager operation goes on from where it is, and is told again with its ranges")]
        if self.unit.last().is_some() && !self.transfers.is_lazy(CHANNELS) {
            self.take_over(view, CHANNELS);
            // #[gamma::skip(literal.bool_flip, reason = "the transfer whose start made it eager still stands and conflicts with it, so it is eager again")]
            self.tell_operation(view, false);
        }
        // #[gamma::skip(cond.always_true, reason = "only costs: the next wake-up's end looks at every channel and finds none that is lazy")]
        if (0..=CHANNELS).any(|i| self.transfers.is_lazy(i)) {
            self.left = LAZY;
        }
    }

    /// Tells the framework of channel `i`: its block, which may be lazy where `new`, or that it is in none. Whether the
    /// block runs lazily.
    fn tell_block(&mut self, view: &mut View<'_>, i: usize, new: bool) -> bool {
        let channel = &self.channels[i];
        let Block {
            src, dst, status, ..
        } = channel.block;
        let next = span(channel.next, DESCRIPTOR);
        let from = channel.reached(src, channel.ctrl & SINC != 0);
        let to = channel.reached(dst, channel.ctrl & DINC != 0);
        // A block of a list also reaches its status word and the next descriptor, which for the last block is the span at a
        // `NEXT` of 0, in no memory.
        let (word, lists) = (
            // #[gamma::skip(literal.int_increment, reason = "the word of a block without a status word is in no plan")]
            status.map_or(0, Transfer::addr),
            usize::from(status.is_some()),
        );
        let (inputs, outputs) = ([from, next], [to, span(word, WORD)]);
        let mut plan = TransferPlan {
            inputs: &inputs[..=lists],
            outputs: &outputs[..=lists],
            units: channel.block.count,
            pace: None,
            copies: true,
        };
        let mut lazy = None;
        match channel.phase {
            Phase::Off | Phase::Load | Phase::Waiting => {
                // Its registers have what the framework moved.
                let _ = self.transfers.end(view, i);
                // #[gamma::skip(literal.bool_flip, reason = "only costs: a look for what a start made eager, and nothing started")]
                return false;
            }
            // #[gamma::skip(logical.and_remove_left, reason = "told again, a block that a start made eager conflicts with that start's transfer and is eager again")]
            Phase::Beat { at, .. } if new && channel.is_plain() => {
                (plan.pace, lazy) = (Some(at.every(EVERY_BEAT)), Some(at));
            }
            _ => {}
        }
        let runs = self.transfers.start(view, i, &plan);
        if let Some(at) = lazy.filter(|_| runs) {
            self.channels[i].shown = 0;
            self.channels[i].phase = Phase::Lazy { at };
        }
        runs
    }

    /// Tells the framework of the 2D unit's operation, which may be lazy where `new`, or that none runs;
    /// whether it runs lazily.
    fn tell_operation(&mut self, view: &mut View<'_>, new: bool) -> bool {
        if !self.unit.is_on() {
            let _ = self.transfers.end(view, CHANNELS);
            // #[gamma::skip(literal.bool_flip, reason = "only costs: a look for what a start made eager, and nothing started")]
            return false;
        }
        let (surfaces, inputs) = self.unit.reached();
        let pace = self.unit.clock().filter(|_| new);
        let plan = TransferPlan {
            inputs: &surfaces[..inputs],
            outputs: &surfaces[2..],
            units: self.unit.pixels(),
            pace,
            copies: false,
        };
        let runs = self.transfers.start(view, CHANNELS, &plan);
        if runs {
            self.unit.run_lazily();
        }
        runs
    }
}

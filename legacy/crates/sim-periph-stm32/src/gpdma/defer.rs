//! Deferred beats (GPDMA-064-instant-timing, ESC-2; machine-description.md "Deferred writers"): the bytes the
//! enabled channels read and write, which accesses into them may be deferred, and the first slot whose access may
//! not (where the slot action runs).
//!
//! An access may be deferred when its bytes lie in a range the machine granted (plain memory nobody else defers
//! into, without translated code) and it changes nothing an entry of the model would have to collect: a read, or a
//! write that neither acknowledges a hardware request (`ack`, GPDMA-075-ack-pulse) nor sets HTF with HTIE
//! (GPDMA-058-half-transfer, GPDMA-091-interrupt-line-level) nor completes the block (GPDMA-057-block-completion;
//! `// eager:` the completion stays an event even without TCIE, so the model uncovers the channel's ranges at its
//! instant instead of keeping the CPU's pages on the slow path until a later entry of the model).
//!
//! The slot action's slot: the channels compete for the slots (one access per slot, GPDMA-050-bus-slots), but each
//! one's own accesses follow from its state alone until an entry of the model runs (the model takes a request change
//! only at an entry, and the change wakes one by the next slot after it): write first, then read and write in turn
//! (GPDMA-051-slot-offers, `Run`). So the number of its own accesses before its first one that may not be deferred
//! is a lower bound for the slots to that access, and the least bound over the channels is where the slot action
//! runs; it makes every slot up to there and plans again.

use std::ops::Range;

use super::cfg::HTIE;
use super::masks::members;
use super::transfer::{Beat, half_fifo};
use super::{Channel, Model};
use sim_periph::time::Timeline;
use sim_periph::{Covered, Instant, PortIndex as _, Ticks};

/// The accesses a channel makes on its own from now until an entry of the model runs, and which it offers
/// (GPDMA-051-slot-offers, GPDMA-073-source-request, GPDMA-074-destination-request).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Run {
    offers: Offers,
}

/// Which accesses a channel offers while no entry of the model runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Offers {
    /// Its queued items first, then a read and a write in turn (software requests, or the request present).
    Both(Alternating),
    /// Only this many queued items' writes (a source request that is missing).
    Writes(u64),
    /// Only this many reads (a destination request that is missing: reads ahead of it until the FIFO is full).
    Reads(u64),
}

/// The accesses of a channel that offers both: `queued` items in its FIFO, `reads` source reads left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Alternating {
    queued: u64,
    reads: u64,
}

impl Alternating {
    /// The source reads and the writes among the channel's first `accesses` own accesses
    /// (dma-batch.md "State after k slots"): the queued items' writes first, then a read and a write in turn while
    /// reads are left.
    pub(super) fn counts(self, accesses: u64) -> (u64, u64) {
        let queued = accesses.min(self.queued);
        let alternating = accesses - queued;
        let reads = alternating.div_ceil(2).min(self.reads);
        (reads, queued + (alternating / 2).min(reads))
    }
}

impl Run {
    /// The position among the channel's own accesses (0: the first) of its `k`-th write from now (1-based);
    /// `None` if it makes no such write.
    fn write_at(self, k: u64) -> Option<u64> {
        let (queued, writes) = match self.offers {
            Offers::Both(a) => (a.queued, a.queued + a.reads),
            Offers::Writes(queued) => (queued, queued),
            Offers::Reads(_) => (0, 0),
        };
        (1..=writes)
            .contains(&k)
            .then(|| k - 1 + k.saturating_sub(queued))
    }

    /// The position among the channel's own accesses of its next read.
    const fn first_read_at(self) -> Option<u64> {
        match self.offers {
            Offers::Both(a) if a.reads > 0 => Some(a.queued),
            Offers::Reads(n) if n > 0 => Some(0),
            _ => None,
        }
    }
}

impl Model {
    /// Asks to cover the bytes the enabled channels' remaining accesses read and write (their granted ranges are
    /// where accesses may be deferred, [`Model::deferrable`]).
    pub(super) fn cover_channels(&mut self) {
        let mut ranges: [Option<[Covered; 2]>; Channel::COUNT] = std::array::from_fn(|_| None);
        for (covered, x) in ranges.iter_mut().zip(members(u16::MAX)) {
            *covered = self.enabled(x).then(|| {
                let (src, dst) = self.ranges(x);
                [Covered::source(src), Covered::destination(dst)]
            });
        }
        self.deferral.cover(ranges.into_iter().flatten().flatten());
    }

    /// The bytes channel `x`'s remaining reads and writes reach: from `SAR` the bytes left (`BNDT`, one item with
    /// `SINC` = 0), from `DAR` one destination item per item queued or still to read (one with `DINC` = 0)
    /// (GPDMA-053-address-increment..GPDMA-055-width-conversion).
    pub(super) fn ranges(&self, x: Channel) -> (Range<u32>, Range<u32>) {
        let cfg = self.cfg(x);
        let bndt = self.bndt(x);
        let items = self.channels[x].fifo.len() + bndt / cfg.sw();
        let src = if cfg.sinc() { bndt } else { cfg.sw() };
        let dst = if cfg.dinc() {
            items.saturating_mul(cfg.dw())
        } else {
            cfg.dw()
        };
        (span(self.sar(x), src), span(self.dar(x), dst))
    }

    /// Whether access `beat` of channel `x` may be deferred: its bytes lie in a granted range (a write's in a
    /// granted destination) and a write neither acknowledges a hardware request (GPDMA-075-ack-pulse) nor is one of the
    /// channel's writes with an effect beyond memory and the model ([`Model::effect_writes`]).
    pub(super) fn deferrable(&self, x: Channel, beat: Beat) -> bool {
        let cfg = self.cfg(x);
        match beat {
            Beat::Read => self.deferral.granted(self.sar(x), cfg.sw(), false),
            Beat::Write(_) => {
                let (completes, half) = self.effect_writes(x);
                !cfg.hardware()
                    && self.deferral.granted(self.dar(x), cfg.dw(), true)
                    && completes != 1
                    && half != Some(1)
            }
        }
    }

    /// Which of channel `x`'s writes from now (1-based) have an effect beyond memory and the model: the one that
    /// completes the block (TCF, GPDMA-057-block-completion; the number of writes left) and, with HTIE and before
    /// it is made, the one that sets HTF (GPDMA-058-half-transfer: the write after which
    /// `ceil(ceil(BNDT0 / 2) / sw)` items are written).
    fn effect_writes(&self, x: Channel) -> (u64, Option<u64>) {
        let (sw, channel) = (self.cfg(x).sw(), &self.channels[x]);
        let written = u64::from((channel.bndt0 - self.bndt(x)) / sw - channel.fifo.len());
        let items = u64::from(channel.bndt0 / sw);
        let half = u64::from(channel.bndt0.div_ceil(2).div_ceil(sw));
        let enabled = self.cr(x) & HTIE != 0 && half > written;
        (items - written, enabled.then(|| half - written))
    }

    /// The slot action's slot when slot `next` is the next one due at `now`: `next` itself without granted ranges
    /// (every slot is an event) or when it is due already; otherwise `next` plus the least bound over the channels
    /// ([`Model::effect_bound`]), `None` if no channel makes an access that may not be deferred before an entry
    /// of the model runs.
    pub(super) fn horizon(&self, next: Ticks, now: Instant) -> Option<Ticks> {
        if !self.deferral.any_granted() || next.get() <= self.clock.value_at(now) {
            return Some(next);
        }
        let bound = members(self.masks.offering | self.masks.suspending)
            .filter_map(|x| self.effect_bound(x))
            .min()?;
        Some(Ticks::new(next.get().saturating_add(bound)))
    }

    /// The accesses channel `x` (one that offers an access or whose suspension is to take effect: a channel that
    /// waits makes none) makes before its first one that may not be deferred, or before its suspension takes
    /// effect (0); `None` if it makes none before an entry of the model runs.
    pub(super) fn effect_bound(&self, x: Channel) -> Option<u64> {
        if self.suspension_pending(x) {
            return Some(0);
        }
        let run = self.run(x);
        let cfg = self.cfg(x);
        let (src, dst) = self.ranges(x);
        let reads = !self.deferral.granted(src.start, src.end - src.start, false);
        let writes = cfg.hardware() || !self.deferral.granted(dst.start, dst.end - dst.start, true);
        let read = run.first_read_at().filter(|_| reads);
        let (completes, half) = self.effect_writes(x);
        let k = if writes {
            1
        } else {
            half.map_or(completes, |half| half.min(completes))
        };
        let write = run.write_at(k);
        read.into_iter().chain(write).min()
    }

    /// The FIFO items and source reads left of channel `x` (enabled, not suspended).
    pub(super) fn alternating(&self, x: Channel) -> Alternating {
        Alternating {
            queued: u64::from(self.channels[x].fifo.len()),
            reads: u64::from(self.bndt(x) / self.cfg(x).sw()),
        }
    }

    /// The accesses channel `x` (enabled, not suspended) makes on its own until an entry of the model runs.
    pub(super) fn run(&self, x: Channel) -> Run {
        let cfg = self.cfg(x);
        let channel = &self.channels[x];
        let bndt = self.bndt(x);
        let alternating = self.alternating(x);
        let Alternating { queued, reads } = alternating;
        let present = !cfg.hardware() || self.present(cfg.reqsel(), None);
        let offers = match (present, cfg.dreq()) {
            (true, _) => Offers::Both(alternating),
            (false, false) => Offers::Writes(queued),
            (false, true) if bndt < channel.bndt0 => {
                let room = u64::from(half_fifo(x) / cfg.sw()).saturating_sub(queued);
                Offers::Reads(reads.min(room))
            }
            (false, true) => Offers::Reads(0),
        };
        Run { offers }
    }
}

/// `len` bytes from `start` (up to the end of the address space).
fn span(start: u32, len: u32) -> Range<u32> {
    start..start.saturating_add(len)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The positions of a channel's own accesses, stepped one by one: the reads (`true`) and writes in order.
    fn stepped(run: Run) -> Vec<bool> {
        let (mut queued, mut reads) = match run.offers {
            Offers::Both(a) => (a.queued, a.reads),
            Offers::Writes(queued) => {
                return vec![false; usize::try_from(queued).unwrap_or(usize::MAX)];
            }
            Offers::Reads(n) => return vec![true; usize::try_from(n).unwrap_or(usize::MAX)],
        };
        let mut steps = Vec::new();
        while queued > 0 || reads > 0 {
            let read = queued == 0;
            if read {
                reads -= 1;
                queued += 1;
            } else {
                queued -= 1;
            }
            steps.push(read);
        }
        steps
    }

    /// Checks the closed-form positions of `run` against the run stepped access by access.
    fn check(run: Run) {
        let steps = stepped(run);
        let writes: Vec<u64> = (0_u64..)
            .zip(&steps)
            .filter(|(_, r)| !**r)
            .map(|(i, _)| i)
            .collect();
        for k in 0_u64..=6 {
            let want = k
                .checked_sub(1)
                .and_then(|i| writes.get(usize::try_from(i).unwrap_or(usize::MAX)))
                .copied();
            assert_eq!(run.write_at(k), want, "{run:?}: write {k}");
        }
        let first_read = steps.iter().position(|&r| r).map(|i| i as u64);
        assert_eq!(run.first_read_at(), first_read, "{run:?}: first read");
    }

    /// The closed-form positions of the k-th write and the first read match a channel stepped access by access.
    #[test]
    fn positions_follow_the_order_of_a_channels_accesses() {
        let ahead = |queued: u64, reads: u64| {
            [
                Offers::Both(Alternating { queued, reads }),
                Offers::Writes(queued),
                Offers::Reads(0),
                Offers::Reads(reads.min(3)),
            ]
        };
        for (queued, reads) in [(0, 0), (0, 5), (1, 4), (3, 2), (2, 0)] {
            for offers in ahead(queued, reads) {
                check(Run { offers });
            }
        }
    }

    /// dma-batch.md "State after k slots": the closed-form counts match the accesses stepped one by one, also past the
    /// last one.
    #[test]
    fn the_counts_follow_the_accesses_stepped_one_by_one() {
        for (queued, reads) in (0..4).flat_map(|q| [0, 1, 2, 5, 9].map(|r| (q, r))) {
            let alternating = Alternating { queued, reads };
            let run = Run {
                offers: Offers::Both(alternating),
            };
            let steps = stepped(run);
            for accesses in 0..=queued + 2 * reads + 3 {
                let taken = usize::try_from(accesses).unwrap_or(usize::MAX);
                let done = &steps[..steps.len().min(taken)];
                let read = done.iter().filter(|&&r| r).count() as u64;
                let write = done.len() as u64 - read;
                assert_eq!(
                    alternating.counts(accesses),
                    (read, write),
                    "{run:?}, {accesses}"
                );
            }
        }
    }

    #[test]
    fn a_span_ends_at_the_end_of_the_address_space() {
        assert_eq!(span(0x2000_0000, 16), 0x2000_0000..0x2000_0010);
        assert_eq!(span(0xFFFF_FFF0, 0x100), 0xFFFF_FFF0..u32::MAX);
    }
}

#[cfg(test)]
#[path = "defer_run_tests.rs"]
mod run_tests;

//! Batched deferred slots (specs/architecture/dma-batch.md; GPDMA-064-instant-timing: an implementation that makes
//! several beats at once is observably identical): a catch-up whose next deferred slots all go to one channel makes
//! them in one step, with the same result as slot by slot.
//!
//! When (dma-batch.md "When a catch-up batches"): one channel alone offers an access (no suspension pending, the
//! slots after the last change of a request line, so the cached offers are the arbiter's input), with a software
//! request, its source and destination ranges apart; the batch ends before the first slot not due and before the
//! channel's first access that may not be deferred (`effect_bound`), so it holds no completion, no HTF with HTIE,
//! no `ack` and no suspension. Then every slot is granted to that channel, which makes its queued items' writes
//! first and then a read and a write in turn (GPDMA-051-slot-offers).
//!
//! How (dma-batch.md "State after k slots", "Memory side"): the items go through the bus one by one, each at its
//! slot's instant (the bus records it), except the pairs of a plain byte copy on one port, which the bus may make as one
//! `Bus::copy` (a refusal means one by one); the slot machinery (offers, grants, the deferrable test, `sync`) runs
//! once: `BNDT`, `SAR`, `DAR` and HTF from the counts of reads and writes, the arbiter from at most
//! `2 · period − 1` grants (`Arbiter::grant_alone`), `next` after the batch. A bus error ends the batch at its slot:
//! the slots before it stand, that one takes the error path of a single slot.

use super::cfg::{Cfg, HTF};
use super::masks::members;
use super::transfer::{master, slot_instant};
use super::{Channel, Model};
use sim_periph::{Bus, Instant, Ticks};
use sim_types::Addr;

impl Model {
    /// The batch that may make the slots from `n` (at instant `first`) on, due up to `due`, in one step: the
    /// channel that offers alone and the number of slots, at least 2 (dma-batch.md "When a catch-up batches": `k =
    /// min(due − n + 1, effect_bound(x))`); `None` when the slots are to be made one by one. The cheap tests come
    /// first: a catch-up that cannot batch pays a few mask tests.
    pub(super) fn batch(&self, (n, first): (Ticks, Instant), due: Ticks) -> Option<(Channel, u32)> {
        let due = due.get().saturating_sub(n.get()).saturating_add(1);
        if due < 2 || self.masks.suspending != 0 || first <= self.latest_change() {
            return None;
        }
        let mut offering = members(self.masks.offering);
        let (Some(x), None) = (offering.next(), offering.next()) else {
            return None;
        };
        if self.cfg(x).hardware() || self.overlapping(x) {
            return None;
        }
        // A software-request channel that offers always has a bound (its completing write); without one the
        // number of its accesses is not known here, so nothing is batched.
        let bound = self.effect_bound(x).unwrap_or(0);
        let k = u32::try_from(due.min(bound)).unwrap_or(u32::MAX);
        (k >= 2).then_some((x, k))
    }

    /// Whether channel `x`'s remaining source and destination ranges overlap (a batch is then made slot by slot,
    /// dma-batch.md "When a catch-up batches", "Decisions").
    fn overlapping(&self, x: Channel) -> bool {
        let (src, dst) = self.ranges(x);
        src.start < dst.end && dst.start < src.end
    }

    /// Makes the `k` slots from `n` on as channel `x`'s accesses alone (the batch [`Model::batch`] chose), each item
    /// through `bus` at its slot's instant, the channel's state and the arbiter's after them in closed form; a bus
    /// error ends the batch at its slot, which takes the error path (GPDMA-095-source-bus-error,
    /// GPDMA-096-destination-bus-error). The slots made.
    pub(super) fn run_ahead(&mut self, (x, k): (Channel, u32), n: Ticks, bus: &mut dyn Bus) -> u32 {
        let cfg = self.cfg(x);
        let (sw, bndt, sar, dar) = (cfg.sw(), self.bndt(x), self.sar(x), self.dar(x));
        let queued = self.channels[x].fifo.len();
        let alternating = self.alternating(x);
        let (made, failed) = self.items((x, k), n, bus);
        let (reads, writes) = alternating.counts(u64::from(made));
        let (reads, writes) = (to_u32(reads), to_u32(writes));
        let (src_step, dst_step) = steps(cfg);
        let before = self.channels[x].bndt0 - bndt - queued * sw;
        self.set_bndt(x, bndt - reads * sw);
        self.set_sar(x, sar.wrapping_add(reads * src_step));
        self.set_dar(x, dar.wrapping_add(writes * dst_step));
        if self.crosses_half(x, before, before + writes * sw) {
            self.set_flags(x, HTF);
        }
        let slots = made + u32::from(failed);
        self.arbiter
            .grant_alone(x, self.masks.priorities, u64::from(slots));
        if failed {
            self.transfer_error(x);
        }
        self.sync(x);
        slots
    }

    /// The items of the `k` slots from `n` on of channel `x` alone, through `bus` at their slots' instants: the
    /// write of the oldest item while one is queued, otherwise the read of the next one (GPDMA-051-slot-offers);
    /// the items made and whether the next one failed (a bus error).
    fn items(&mut self, (x, k): (Channel, u32), n: Ticks, bus: &mut dyn Bus) -> (u32, bool) {
        let cfg = self.cfg(x);
        let (source, destination, attrs) =
            (cfg.source_port(), cfg.destination_port(), self.attrs(x));
        let (src_step, dst_step) = steps(cfg);
        let (mut src, mut dst) = (self.sar(x), self.dar(x));
        let clock = &*self.clock;
        let fifo = &mut self.channels[x].fifo;
        // A plain byte copy (equal widths, both addresses incremented, both sides on one port) may be made by the bus
        // in one step on that port, once the FIFO is empty: the pairs of a read and a write that remain
        // (dma-batch.md "Memory side").
        let mut bulk = cfg.sw() == cfg.dw() && cfg.sinc() && cfg.dinc() && source == destination;
        let mut made = 0;
        while made < k {
            let slot = Ticks::new(n.get().saturating_add(u64::from(made)));
            let at = slot_instant(clock, slot);
            let pairs = (k - made) / 2;
            let len = pairs * cfg.sw();
            let asks = bulk && fifo.is_empty() && pairs > 0;
            let copied = asks && bus.on(source).copy(Addr::new(src), Addr::new(dst), len, at);
            // A refusal is final for the batch (the bus asks nothing again).
            bulk &= copied || !asks;
            if copied {
                (src, dst) = (src.wrapping_add(len), dst.wrapping_add(len));
                made += 2 * pairs;
                continue;
            }
            let result = if let Some(item) = fifo.front() {
                (bus.on(destination))
                    .write(master(dst, cfg.dw(), at, attrs), cfg.convert(item))
                    .map(|()| None)
            } else {
                bus.on(source)
                    .read(master(src, cfg.sw(), at, attrs))
                    .map(Some)
            };
            match result {
                Ok(Some(read)) => {
                    fifo.push(read);
                    src = src.wrapping_add(src_step);
                }
                Ok(None) => {
                    fifo.pop();
                    dst = dst.wrapping_add(dst_step);
                }
                Err(_) => return (made, true),
            }
            made += 1;
        }
        (k, false)
    }
}

/// How far channel `cfg`'s source and destination addresses move per item: its widths, or 0 for a fixed address
/// (GPDMA-053-address-increment).
fn steps(cfg: Cfg) -> (u32, u32) {
    let step = |on: bool, width: u32| if on { width } else { 0 };
    (step(cfg.sinc(), cfg.sw()), step(cfg.dinc(), cfg.dw()))
}

/// A count of accesses of one batch (at most its `u32` slots).
fn to_u32(count: u64) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

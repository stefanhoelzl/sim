//! The slot: suspensions, the channels' offers, the arbiter's grant and the one bus access, with its effects on
//! the channel (running values, FIFO, flags, the acknowledge, completion, errors).

use super::arbiter::Arbiter;
use super::cfg::{DTEF, EN, HTF, IDLEF, SUSP, SUSPF, TCF, size};
use super::masks::members;
use super::{Channel, FIRST_2D, Line, Model};
use sim_periph::access::NeutralAttrs;
use sim_periph::model::Ack;
use sim_periph::time::Timeline;
use sim_periph::{Anchored, Bus, Clock, Instant, MasterAccess, PortIndex as _, Ticks};
use sim_types::Addr;

/// Half the FIFO in bytes, `H` (RM0456 r7 §17.3.1 Table 135 p.687: 8-byte FIFO on channels 0..11, 32-byte on
/// 12..15; the source rule of §17.4.10 p.716).
pub(super) const fn half_fifo(x: Channel) -> u32 {
    if x.number() < FIRST_2D { 4 } else { 16 }
}

/// The access a channel offers at a slot (GPDMA-051-slot-offers).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Beat {
    /// One source read of `sw` bytes at `SAR`.
    Read,
    /// One destination write of `dw` bytes at `DAR`: the oldest item, converted.
    Write(u32),
}

/// How [`Model::run_slots`] makes the slots due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Making {
    /// Every one, as an event (in an action, which collects their effects).
    Events,
    /// A catch-up (machine-description.md "Deferred writers"): every one up to the first whose access may not be
    /// deferred, which stays due for the slot action.
    Deferred,
    /// A catch-up that may make a run of one channel's slots in one step (`CatchUpRequest::batch`,
    /// specs/architecture/dma-batch.md; `batch`).
    Batched,
}

impl Model {
    /// Makes the slots due by `now` (cycles of `clock` up to the one running at `now`, from [`Model::next`]) as
    /// `making` says.
    pub(super) fn run_slots(&mut self, now: Instant, mut making: Making, bus: &mut dyn Bus) {
        let due = Ticks::new(self.clock.value_at(now));
        while let Some(n) = self.next.filter(|&n| n <= due) {
            let Some(made) = self.make(n, due, making, bus) else {
                return;
            };
            // The batch test is made once per entry (dma-batch.md "Performance"): the slots after it go one by one.
            if making == Making::Batched {
                making = Making::Deferred;
            }
            let after = Ticks::new(n.get().saturating_add(u64::from(made)));
            *self.next = self.needs_slot(after).then_some(after);
        }
    }

    /// Some channel will need slot `after` (an access to offer or a suspension to complete), the next slot after
    /// those just made: the cached sets, unless a request change is still noted, which the cached offers don't hold
    /// yet (a catch-up before the model takes it, [`Model::present`]).
    fn needs_slot(&self, after: Ticks) -> bool {
        if !self.req.is_noted() {
            return self.needs_slots();
        }
        self.offering(slot_instant(&self.clock, after)) | self.masks.suspending != 0
    }

    /// Makes the slot `n` (or, batched, the run of slots from `n` on, the last due one `due`) as `making` says;
    /// the slots made, `None` if slot `n` may not be deferred.
    fn make(&mut self, n: Ticks, due: Ticks, making: Making, bus: &mut dyn Bus) -> Option<u32> {
        let at = slot_instant(&self.clock, n);
        if making == Making::Batched
            && let Some(batch) = self.batch((n, at), due)
        {
            return Some(self.run_ahead(batch, n, bus));
        }
        if making == Making::Events {
            self.beat(at, bus);
            return Some(1);
        }
        self.deferred_beat(at, bus).then_some(1)
    }

    /// One slot at `now` (a cycle of `clock`): suspensions requested before it take effect
    /// (GPDMA-100-suspend-active), then the arbiter grants one offered access, made through `bus` at `now`
    /// (GPDMA-050-bus-slots, GPDMA-080-arbitration-grant). The one transaction function: a catch-up makes the
    /// deferred slots with it, slot by slot (GPDMA-064-instant-timing).
    fn beat(&mut self, now: Instant, bus: &mut dyn Bus) {
        for x in members(self.masks.suspending) {
            self.suspend(x);
        }
        if let Some((x, beat, arbiter)) = self.grant(now) {
            *self.arbiter = arbiter;
            self.access(x, beat, now, bus);
        }
    }

    /// The slot at `now` as a deferred one (machine-description.md "Deferred writers"): made as [`Model::beat`]
    /// makes it if no suspension takes effect and the granted access, if any, may be deferred
    /// ([`Model::deferrable`]); whether it was made.
    fn deferred_beat(&mut self, now: Instant, bus: &mut dyn Bus) -> bool {
        if self.masks.suspending != 0 {
            return false;
        }
        let Some((x, beat, arbiter)) = self.grant(now) else {
            return true;
        };
        if !self.deferrable(x, beat) {
            return false;
        }
        *self.arbiter = arbiter;
        self.access(x, beat, now, bus);
        true
    }

    /// The arbiter's grant at the slot `now` (GPDMA-080-arbitration-grant..GPDMA-083-low-priority-queues): the
    /// channel, the access it offers and the arbitration state after the grant; `None` if no channel offers one.
    fn grant(&self, now: Instant) -> Option<(Channel, Beat, Arbiter)> {
        let mut arbiter = *self.arbiter;
        let x = arbiter.grant(self.offering(now), self.masks.priorities)?;
        self.offer(x, Some(now)).map(|beat| (x, beat, arbiter))
    }

    /// The access `beat` of channel `x` at `now`.
    fn access(&mut self, x: Channel, beat: Beat, now: Instant, bus: &mut dyn Bus) {
        match beat {
            Beat::Write(value) => self.write(x, value, now, bus),
            Beat::Read => self.read(x, now, bus),
        }
        self.sync(x);
    }

    /// `SUSP` = 1 was written to active channel `x` and the suspension has not taken effect.
    pub(super) fn suspension_pending(&self, x: Channel) -> bool {
        self.cr(x) & (EN | SUSP) == EN | SUSP && !self.channels[x].suspended
    }

    /// The suspension of channel `x` takes effect: no access from now, SUSPF and IDLEF; EN, the FIFO, BNDT, SAR
    /// and DAR stay (GPDMA-100-suspend-active). A `RESET` written meanwhile acts now (GPDMA-103-abort-active).
    fn suspend(&mut self, x: Channel) {
        self.channels[x].suspended = true;
        self.set_flags(x, SUSPF | IDLEF);
        if self.channels[x].reset_pending {
            self.reset_channel(x);
        }
        self.sync(x);
    }

    /// The access channel `x` offers at the slot `slot` (`None`: the next slot from now): the write of its oldest
    /// item when it holds one and, with a destination request (`DREQ` = 1), a request is present; otherwise the
    /// read of the next item when bytes remain, the FIFO has room (`L ≤ H − sw`) and the request rule allows it
    /// (GPDMA-051-slot-offers, GPDMA-052-software-request, GPDMA-073-source-request,
    /// GPDMA-074-destination-request) [RM0456 r7 §17.4.10 p.716, §17.4.11 pp.720-721]. The deferred beats' bound
    /// (`defer.rs`) follows the same rules.
    pub(super) fn offer(&self, x: Channel, slot: Option<Instant>) -> Option<Beat> {
        if self.cr(x) & (EN | SUSP) != EN {
            return None;
        }
        let cfg = self.cfg(x);
        let channel = &self.channels[x];
        let hardware = cfg.hardware();
        let present = hardware && self.present(cfg.reqsel(), slot);
        if let Some(item) = channel.fifo.front()
            && (!cfg.dreq() || !hardware || present)
        {
            return Some(Beat::Write(cfg.convert(item)));
        }
        let bndt = self.bndt(x);
        let level = channel.fifo.len() * cfg.sw();
        let requested = !hardware || present || cfg.dreq() && bndt < channel.bndt0;
        (bndt > 0 && level + cfg.sw() <= half_fifo(x) && requested).then_some(Beat::Read)
    }

    /// A request is present on line `line` at the slot `slot` (`None`: the next slot from now): the line is high
    /// with the value it had before the slot (a change at the slot's instant or later is seen from the next one);
    /// lines 126 and 127 never request (GPDMA-070-request-line-select, GPDMA-072-request-presence).
    ///
    /// The changes the model has not taken yet are still noted (a catch-up runs before them, `light-catch-up`):
    /// the line's value is its source's latest, and each change at the slot's instant or later, noted or the last
    /// one taken, is undone (a request has two values, so each change flips it).
    pub(super) fn present(&self, line: usize, slot: Option<Instant>) -> bool {
        Line::from_index(line).is_some_and(|line| self.requested_at(line, slot))
    }

    /// [`Model::present`] of a line of the request group.
    fn requested_at(&self, line: Line, slot: Option<Instant>) -> bool {
        let latest = self.req.request(line).is_requested();
        let Some(slot) = slot else {
            return latest;
        };
        let noted = (self.req.pending())
            .filter(|n| n.line == line.index() && n.at >= slot)
            .count();
        let taken = usize::from(*self.request_changed[line] >= slot);
        latest != ((noted + taken) % 2 == 1)
    }

    /// The instant a request line last changed, taken or still noted.
    pub(super) fn latest_change(&self) -> Instant {
        (self.req.pending())
            .map(|n| n.at)
            .fold(*self.request_edge, Instant::max)
    }

    /// The source read of channel `x`: the item goes to the FIFO, `BNDT` decreases by `sw`, `SAR` advances with
    /// `SINC` (GPDMA-053-address-increment, GPDMA-056-bndt-countdown); a bus error is a data transfer error
    /// (GPDMA-095-source-bus-error).
    fn read(&mut self, x: Channel, now: Instant, bus: &mut dyn Bus) {
        let cfg = self.cfg(x);
        let (sw, sar) = (cfg.sw(), self.sar(x));
        let access = master(sar, sw, now, self.attrs(x));
        if let Ok(item) = bus.on(cfg.source_port()).read(access) {
            self.channels[x].fifo.push(item);
            self.set_bndt(x, self.bndt(x) - sw);
            if cfg.sinc() {
                self.set_sar(x, sar.wrapping_add(sw));
            }
        } else {
            self.transfer_error(x);
        }
    }

    /// The destination write of `value`, the oldest item of channel `x`: `DAR` advances with `DINC`
    /// (GPDMA-053-address-increment, GPDMA-056-bndt-countdown), HTF at the half and TCF at the end of the block
    /// (GPDMA-057-block-completion, GPDMA-058-half-transfer), the acknowledge of a hardware request, `last` on the
    /// block's last write (GPDMA-075-ack-pulse); a bus error is a data transfer error without an acknowledge
    /// (GPDMA-096-destination-bus-error).
    fn write(&mut self, x: Channel, value: u32, now: Instant, bus: &mut dyn Bus) {
        let cfg = self.cfg(x);
        let (dw, dar) = (cfg.dw(), self.dar(x));
        let access = master(dar, dw, now, self.attrs(x));
        if bus.on(cfg.destination_port()).write(access, value).is_err() {
            self.transfer_error(x);
            return;
        }
        self.channels[x].fifo.pop();
        if cfg.dinc() {
            self.set_dar(x, dar.wrapping_add(dw));
        }
        if self.half_written(x, cfg.sw()) {
            self.set_flags(x, HTF);
        }
        let complete = self.bndt(x) == 0 && self.channels[x].fifo.is_empty();
        if let Some(line) = Line::from_index(cfg.reqsel()).filter(|_| cfg.hardware()) {
            self.req.ack(line, Ack { last: complete });
        }
        if complete {
            self.set_flags(x, TCF);
            self.finish(x);
        }
    }

    /// The write just made by channel `x` (items of `sw` source bytes) is the one after which the items written
    /// stand for half the block, `ceil(BNDT0 / 2)` source bytes, or more (GPDMA-058-half-transfer) [RM0456 r7 §17.7
    /// p.733].
    fn half_written(&self, x: Channel, sw: u32) -> bool {
        let channel = &self.channels[x];
        let level = channel.fifo.len() * sw;
        let written = channel.bndt0 - self.bndt(x) - level;
        self.crosses_half(x, written - sw, written)
    }

    /// Writes of channel `x` that take the items written from `before` to `after` source bytes reach half the
    /// block, `ceil(BNDT0 / 2)` source bytes, in one of them (GPDMA-058-half-transfer) [RM0456 r7 §17.7 p.733].
    pub(super) fn crosses_half(&self, x: Channel, before: u32, after: u32) -> bool {
        let half = self.channels[x].bndt0.div_ceil(2);
        before < half && half <= after
    }

    /// A data transfer error of channel `x`: DTEF, and the channel stops (GPDMA-095-source-bus-error,
    /// GPDMA-096-destination-bus-error).
    pub(super) fn transfer_error(&mut self, x: Channel) {
        self.set_flags(x, DTEF);
        self.finish(x);
    }

    /// The block of channel `x` ended (completion or error): `EN` cleared, `IDLEF` set, the FIFO empty, and a
    /// `RESET` written meanwhile acts (GPDMA-057-block-completion, GPDMA-095-source-bus-error,
    /// GPDMA-096-destination-bus-error, GPDMA-103-abort-active); its ranges are no longer covered.
    fn finish(&mut self, x: Channel) {
        self.set_cr(x, self.cr(x) & !EN);
        self.set_flags(x, IDLEF);
        self.channels[x].fifo.clear();
        if self.channels[x].reset_pending {
            self.reset_channel(x);
        }
        self.cover_channels();
    }
}

/// The instant of slot `n`, an edge of `clock` (GPDMA-050-bus-slots). The machine makes the deferred slots before
/// `clock` takes a new value (it catches a deferred writer up before each of its handlers), and the slot action
/// makes the others at their edges, so a slot not made yet is no edge before the clock's anchor
/// (`slot-after-anchor`).
pub(super) fn slot_instant(clock: &Anchored<Clock>, n: Ticks) -> Instant {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: slot-after-anchor (the machine makes the deferred slots before the clock \
                  changes, so a slot not made yet lies after the clock's anchor)"
    )]
    clock
        .edge_instant(n.get())
        .expect("a slot after the clock's anchor")
}

/// An access of `bytes` at `addr` at `now` with the channel's attributes `attrs` ([`Model::attrs`]).
pub(super) const fn master(
    addr: u32,
    bytes: u32,
    now: Instant,
    attrs: NeutralAttrs,
) -> MasterAccess {
    MasterAccess {
        addr: Addr::new(addr),
        size: size(bytes),
        now,
        attrs,
    }
}

#[cfg(test)]
mod tests {
    use super::super::Gpdma;
    use super::*;
    use sim_iface::DmaRequest;
    use sim_machine::Harness;
    use sim_periph::{Freq, Level, SimDuration};

    /// A harness of a GPDMA on a 4 MHz clock, with line 60 driven high at 1 us, and that instant.
    fn line_60_high() -> (Harness, Instant) {
        let gpdma = Gpdma::default();
        let (clock, line) = (gpdma.clock(), gpdma.req(60));
        let mut h = Harness::of(gpdma).expect("the harness builds");
        h.clock(&clock, Freq::hz(4_000_000).ok());
        let partner = h.partner(&line);
        h.advance_to(Instant::from_ps(1_000_000));
        h.drive(partner.output(), DmaRequest::from(Level::High));
        (h, Instant::from_ps(1_000_000))
    }

    /// GPDMA-072-request-presence on a noted line: a change the model has not taken yet is still noted,
    /// and a slot reads it where it is: at the change's instant (and before it) the line has its old value, after
    /// it the new one.
    #[test]
    fn a_noted_change_is_seen_from_after_its_instant() {
        let (h, at) = line_60_high();
        let after = at + SimDuration::from_ps(1);
        h.inspect(|m: &Model| {
            assert!(m.req.is_noted(), "not taken yet");
            assert!(
                !m.present(60, Some(at)),
                "still low at the change's instant"
            );
            assert!(m.present(60, Some(after)), "high after it");
            assert!(m.present(60, None), "high from the next slot");
            assert!(!m.present(61, Some(after)), "line 61 did not change");
            assert_eq!(m.latest_change(), at, "the noted change's instant");
        });
    }

    /// GPDMA-072-request-presence: once the model took the change, a slot at its instant still sees the value
    /// before it, and lines 126 and 127 never request.
    #[test]
    fn a_taken_change_is_seen_from_the_next_slot() {
        let (mut h, at) = line_60_high();
        h.advance(SimDuration::from_ps(1_000_000));
        h.inspect(|m: &Model| {
            assert!(!m.req.is_noted(), "taken at the wake");
            assert_eq!(*m.request_changed[Line::from_index(60).unwrap()], at);
            assert!(!m.present(60, Some(at)), "low at the change's instant");
            assert!(m.present(60, None), "high from the next slot");
            assert!(!m.present(126, None), "REQSEL 126 is no line");
            assert_eq!(m.latest_change(), at);
        });
    }
}

#[cfg(test)]
mod slot_runs {
    use super::super::Gpdma;
    use super::*;
    use sim_iface::DmaRequest;
    use sim_machine::{Accessed, Harness, Memory};
    use sim_periph::access::Request;
    use sim_periph::model::Reply;
    use sim_periph::{Freq, Level, Size};

    const BASE: u32 = 0x4002_0000;
    const SRAM: u32 = 0x2000_0000;
    /// The instant of GPDMA clock cycle `k` at 4 MHz.
    const fn cycle(k: u64) -> Instant {
        Instant::from_ps(k * 250_000)
    }

    /// The register `offset` of channel `x`.
    const fn ch(x: u32, offset: u32) -> u32 {
        BASE + 0x50 + 0x80 * x + offset - 0x50
    }

    /// A GPDMA at `BASE` on a 4 MHz clock with 4 KiB of memory at `SRAM`.
    fn harness(gpdma: Gpdma) -> Harness {
        let clock = gpdma.clock();
        let mut h = Harness::default()
            .at(BASE, gpdma)
            .at(SRAM, Memory::new(0x1000))
            .build()
            .expect("the harness builds");
        h.clock(&clock, Freq::hz(4_000_000).ok());
        h
    }

    /// Channel `x` set up for a word copy of `bytes` from `SRAM` to `SRAM + 0x100` on `tr2`.
    fn setup(h: &mut Harness, x: u32, tr2: u32, bytes: u32) {
        for (offset, value) in [
            (0x90, 0x000A_000A),
            (0x94, tr2),
            (0x98, bytes),
            (0x9C, SRAM),
            (0xA0, SRAM + 0x100),
        ] {
            assert_eq!(h.access(Request::write(ch(x, offset), value)), Reply::ok(0));
        }
    }

    /// The GPDMA's accesses of the memory: (cycle, address, written value).
    fn beats(h: &Harness) -> Vec<(u64, u32, Option<u32>)> {
        let ours = |a: &Accessed| a.size == Size::Word && a.at > Instant::ZERO;
        (h.accesses(SRAM..SRAM + 0x1000).iter())
            .filter(|a| ours(a))
            .map(|a| (a.at.as_ps() / 250_000, a.addr, a.value))
            .collect()
    }

    /// GPDMA-052-software-request, GPDMA-057-block-completion: a software-request copy reads and writes in turn
    /// from the slot after the enable, and the last write completes the block (TCF, IDLEF, the interrupt line).
    #[test]
    fn a_software_copy_runs_from_the_next_slot_and_completes() {
        let gpdma = Gpdma::default();
        let irq = gpdma.irq(0);
        let mut h = harness(gpdma);
        h.advance_to(cycle(1));
        setup(&mut h, 0, 0x200, 8);
        h.advance_to(cycle(10));
        assert_eq!(
            h.access(Request::write(ch(0, 0x64), 0x101)),
            Reply::ok(0),
            "EN, TCIE"
        );
        h.advance_to(cycle(20));
        assert_eq!(
            beats(&h),
            [
                (11, SRAM, None),
                (12, SRAM + 0x100, Some(0)),
                (13, SRAM + 4, None),
                (14, SRAM + 0x104, Some(0)),
            ]
        );
        assert_eq!(
            h.access(Request::read(ch(0, 0x60))),
            Reply::ok(0x301),
            "TCF, HTF and IDLEF"
        );
        assert_eq!(h.history(&irq), [(cycle(14), Level::High)]);
    }

    /// GPDMA-072-request-presence, GPDMA-075-ack-pulse: a request line that rises at cycle 20 is seen from cycle 21,
    /// and each write of a hardware-request beat is acknowledged in its instant, the last one with `last`.
    #[test]
    fn a_request_is_seen_from_the_next_cycle_and_each_write_acknowledged() {
        let gpdma = Gpdma::default();
        let line = gpdma.req(60);
        let mut h = harness(gpdma);
        let partner = h.partner(&line);
        h.advance_to(cycle(1));
        setup(&mut h, 1, 60, 8);
        assert_eq!(
            h.access(Request::write(ch(1, 0x64), 0x1)),
            Reply::ok(0),
            "EN"
        );
        h.advance_to(cycle(20));
        assert_eq!(beats(&h), [], "no request: no access");
        h.drive(partner.output(), DmaRequest::from(Level::High));
        h.advance_to(cycle(30));
        assert_eq!(
            beats(&h),
            [
                (21, SRAM, None),
                (22, SRAM + 0x100, Some(0)),
                (23, SRAM + 4, None),
                (24, SRAM + 0x104, Some(0)),
            ]
        );
        let acks = h.history(partner.input());
        let at: Vec<_> = acks.iter().map(|(t, a)| (*t, a.last)).collect();
        assert_eq!(at, [(cycle(22), false), (cycle(24), true)]);
    }
}

//! The GPDMA model, [`gpdma`]: its `#[model]` module sits inline in this file, which the crate root loads.

/// The STM32U585 GPDMA1 model (crates/sim-periph-stm32/spec/gpdma/spec.md, conflicts.md).
///
/// The registers come from the generated register list (SVD and `regs/gpdma.overrides.toml`, whose `[[fold]]`
/// entries make the flat channel registers arrays indexed by [`Channel`], [`LinearChannel`] and [`TwoDChannel`]:
/// `GPDMA_CXCR[16]`, ...). The model adds the behavior of the `v1: in` requirements: the register rules (fields
/// read-only while `EN` = 1, the flag clear register, the secure registers RAZ/WI with TZEN = 0), the channel
/// states (idle, active, suspended; enable, completion, errors, suspend, resume, reset), single-block linear
/// transfers with the FIFO and the width conversions, hardware requests with the acknowledge, the arbiter and the
/// interrupt lines. `v1: stub` features (linked lists, 2D addressing, bursts, packing and exchange, triggers, block
/// requests) raise one warning at the enable and the transfer runs without them
/// (GPDMA-117-stub-feature-use).
///
/// The beat engine is kept in its word form until phase 5 rebuilds it on a transfer master: it decodes and locks
/// whole register words through the hidden word view, masters the bus through the hidden `bus` parameter of its slot
/// action and catch-up, and reads the instant of the running action through `fx.instant()`; the rebuild replaces all
/// three. Every register word access sits in this file (the helpers below); the child modules call the helpers.
///
/// Timing (spec.md "Timing", ESC-2): every slot (a cycle of `clock` at which some channel has an access to offer
/// or a suspension to complete) is one call of the one transaction function `beat` (suspensions, arbitration, at
/// most one bus access at the slot instant). Register writes act in the access instant (convention 1a) and ask for
/// a slot from the next cycle on (1b); a request line is seen at a slot with the value it had before the slot
/// (GPDMA-072-request-presence: a change at `t` is seen from `next(t)`).
///
/// The request lines are noted, not sampled, until phase 5 rebuilds the DMA handshake: a change wakes the model at
/// the next edge of `clock` unless an entry of it comes no later, and every entry first takes the changes with their
/// instants (`requested`), which keeps GPDMA-072's `next(t)` the line's one synchronizer.
///
/// Deferred beats (GPDMA-064-instant-timing, ESC-2: an observably identical optimization; machine-description.md
/// "Deferred writers"): the model is a deferred writer. It asks to cover the bytes its enabled channels read and
/// write (`deferral`); an access into granted (plain memory) bytes that changes nothing outside the memory and the
/// model (no acknowledge, no completion, no HTF with HTIE: `defer`) need not be an event. The slot action runs only
/// at the first slot whose access may not be deferred (a lower bound from each channel's own accesses,
/// `effect_bound`); the slots before it are made by catch-ups (`#[catch_up]`, replaying `beat` slot by slot with
/// the same arbitration), which the machine runs before every entry of the model, when another master's access
/// reaches covered bytes and at the end of a run. A catch-up asked to batch (`CatchUpRequest::batch`,
/// specs/architecture/dma-batch.md) makes a run of deferred slots that all go to one software-request channel alone
/// in one step, with the same accesses at the same instants (`batch`). The pairs of a read and a write of a plain
/// byte copy (equal widths, both addresses incremented) are asked of the bus as one `Bus::copy`; a bus that
/// refuses, or any other shape, makes the items one by one.
///
/// Submodules: `cfg` (register bits, the decoded transfer configuration), `fifo` (a channel's items), `arbiter`
/// (GPDMA-080-arbitration-grant..GPDMA-083-low-priority-queues), `masks` (the channel sets a slot works from),
/// `control` (register rules and channel state changes), `transfer` (the slot: offers, accesses, completion),
/// `defer` (the deferred beats: covered ranges, which accesses may be deferred, where the slot action runs), `batch`
/// (a run of one channel's deferred slots in one step).
///
/// Ports (spec.md "Ports"):
/// - `clock`: the GPDMA's clock line (RCC `gpdma1_hclk`, RCC-050-bus-clock-gating..RCC-052-clock-disable-latency);
///   the slots are cycles of it (GPDMA-010-clock-off, GPDMA-050-bus-slots). It is also the bus clock: while it is
///   off, the registers read 0 and ignore writes (GPDMA-012-hclk-gating, RCC-054-board-clock-wiring).
/// - `reset`: the reset input (GPDMA-009-reset-input; v1 wiring: the system reset line), sampled on the root clock
///   with `k = 1`.
/// - `req`: one DMA handshake per REQSEL value, [`Line`] 0..125 (Table 137; GPDMA-011-request-indexing,
///   GPDMA-070-request-line-select, GPDMA-072-request-presence): the request in, noted; the acknowledge out, one
///   per destination write of a hardware-request beat, in the instant of that write (GPDMA-075-ack-pulse, ESC-1;
///   specs/architecture/external-interfaces.md "DMA request acknowledge"). Level requesters leave it unread.
/// - `irq`: one interrupt line per channel (GPDMA-002-channel-interrupts, GPDMA-091-interrupt-line-level).
///
/// Warnings (`fx.warn`): the decided policies and unimplemented features (GPDMA-014-privcfgr-storage,
/// GPDMA-022-cr-locked-fields, GPDMA-023-config-locked-while-enabled, GPDMA-117-stub-feature-use). A sub-word
/// access raises none (GPDMA-006-byte-lane-access).
///
/// The master ports, [`GpdmaPort`]: the GPDMA masters the bus only from its slot action and its catch-up, never
/// from a register method (machine-description.md "Access path"; GPDMA-050-bus-slots, GPDMA-052-software-request,
/// GPDMA-064-instant-timing), through `bus.on(port)`: a source read on the port `SAP` names, a destination write on
/// the one `DAP` names (GPDMA-084-master-ports; RM0456 r7 §17.8.10 pp.743-744). Each access carries its channel's
/// attributes: privileged with `PRIVx` = 1 (GPDMA-018-privileged-channels; RM0456 r7 §17.8.2 p.735), and nonsecure,
/// as the channel and both sides are with `SECx`, `SSEC` and `DSEC` at 0, which TZEN = 0 keeps
/// (GPDMA-013-seccfgr-tzen0, GPDMA-025-tr1-fields; RM0456 r7 §3.5.5 Table 11 pp.162-163). `LAP` routes nothing, as
/// no linked list is loaded (GPDMA-086-link-transfer-port, GPDMA-110-linked-list-mode). A privileged channel's
/// registers are hidden from an unprivileged access by an access rule per index type (`Channel`, `LinearChannel`,
/// `TwoDChannel`): a read gives 0 and a write has no effect; `MISx` of such a channel reads 0 to it, and an
/// unprivileged write of `PRIVCFGR` changes no bit; all of it silently, without a warning
/// (GPDMA-118-privileged-field-reads, GPDMA-119-privileged-field-writes, GPDMA-124-privcfgr-unprivileged-write;
/// RM0456 r7 §17.4.15 p.728, §3.6.3 p.172). Not declared (stub): the trigger inputs, `gpdma_chx_tc` and the RCC
/// clock request (GPDMA-113-trigger-gating, GPDMA-115-autonomous-clock).
#[sim_regs_macro::model(regs = crate::gpdma_regs)]
pub mod gpdma {
    mod arbiter;
    mod batch;
    mod cfg;
    mod control;
    mod defer;
    mod fifo;
    mod masks;
    mod transfer;

    #[cfg(test)]
    mod slot_tests;
    #[cfg(test)]
    mod tests;

    use crate::due::due;
    use arbiter::Arbiter;
    use cfg::{BNDT, Cfg, FLAGS};
    use fifo::Fifo;
    use masks::Masks;
    use serde::{Deserialize, Serialize};
    use sim_iface::DmaRequest;
    use sim_periph::access::{NeutralAttrs, RegisterAccess};
    use sim_periph::middleware::MasterPorts;
    use sim_periph::model::noted::Note;
    use sim_periph::model::{Effects, Handshake};
    use sim_periph::time::Timeline;
    use sim_periph::{
        Bus, BusError, CatchUpRequest, Clock, Deferral, Each, Instant, Level, Polled,
        PortIndex as _, PortNumber, Reset, Sampled, State, Ticks,
    };
    use sim_regs_macro::{ModelWarning, PortIndex};
    use sim_types::mem::Domain;
    use transfer::Making;

    /// The warnings of the GPDMA.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ModelWarning)]
    pub enum GpdmaWarning {
        /// The enabled configuration uses a feature not modeled in v1, which is ignored.
        StubFeatureUsed,
        /// A write to a field that is read-only while the channel is enabled: ignored (P1;
        /// GPDMA-022-cr-locked-fields, GPDMA-023-config-locked-while-enabled).
        LockedFieldWrite,
    }

    /// A channel, 0..15 (RM0456 r7 §17.3.1 Table 135 p.687).
    pub type Channel = PortNumber<0, 15>;

    /// A channel with linear addressing and the 8-byte FIFO, 0..11: the index of `CxBR1` and `CxLLR` of these
    /// channels.
    pub type LinearChannel = PortNumber<0, 11>;

    /// A channel with 2D addressing and the 32-byte FIFO, 12..15: the index of their `CxBR1`, `CxLLR`, `CxTR3`
    /// and `CxBR2` (element 0 is channel 12).
    pub type TwoDChannel = PortNumber<12, 15>;

    /// A hardware request line, REQSEL 0..125 (RM0456 r7 Table 137; GPDMA-011-request-indexing).
    pub type Line = PortNumber<0, 125>;

    /// The GPDMA's two AHB master ports (GPDMA-084-master-ports; RM0456 r7 §17.3.1 Table 135 p.687, §17.4.10
    /// p.716).
    #[derive(Hash, PortIndex)]
    pub enum GpdmaPort {
        /// Port 0 (`SAP`, `DAP`, `LAP` = 0).
        P0,
        /// Port 1 (`SAP`, `DAP`, `LAP` = 1).
        P1,
    }

    impl GpdmaPort {
        /// The port an allocated-port bit names: port 1 if it is set.
        pub(super) const fn of(bit: bool) -> Self {
            if bit { Self::P1 } else { Self::P0 }
        }
    }

    impl MasterPorts for Model {
        type Port = GpdmaPort;
    }

    /// GPDMA1: no parameters, the 16 channels and 126 request lines are fixed.
    pub struct Gpdma {}

    /// The first channel with 2D addressing and the 32-byte FIFO (RM0456 r7 §17.3.1 Table 135 p.687).
    const FIRST_2D: usize = 12;

    /// The nonsecure domain (Cortex-M with the Security Extension: domain 1, the Non-secure state).
    const NONSECURE: Domain = Domain(1);

    /// The transfer state of one channel beyond its registers.
    #[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
    struct ChannelState {
        /// The items read and not yet written, oldest first (each one source read, right-aligned;
        /// GPDMA-030-sr-flags, GPDMA-051-slot-offers).
        fifo: Fifo,
        /// `BNDT` at the enable (GPDMA-058-half-transfer, GPDMA-074-destination-request).
        bndt0: u32,
        /// The suspension requested by `SUSP` has taken effect (GPDMA-100-suspend-active).
        suspended: bool,
        /// `RESET` was written while the channel was active: it acts at the next steady state
        /// (GPDMA-103-abort-active).
        reset_pending: bool,
    }

    struct Model {
        /// The clock line (GPDMA-010-clock-off): the base of every slot.
        pub clock: Polled<Clock>,
        /// The reset line (GPDMA-009-reset-input).
        pub reset: Sampled<Reset>,
        /// The handshakes, index = REQSEL (GPDMA-011-request-indexing, GPDMA-072-request-presence,
        /// GPDMA-075-ack-pulse): the requests noted until the handshake rebuild of phase 5, with a wake at the next
        /// edge of `clock`. On a noted input, the attribute's clock names that wake clock: the requests are not
        /// sampled on it.
        #[sampled(clock = *self.clock)]
        pub req: Each<Line, Handshake<DmaRequest>>,
        /// The instant each request line last changed, as the model took it: a slot at that instant still sees
        /// the value before (GPDMA-072-request-presence). The engine's copy of the note's instant, kept with the
        /// engine until phase 5.
        request_changed: Each<Line, State<Instant>>,
        /// The channels' transfer state.
        channels: Each<Channel, State<ChannelState>>,
        /// The instant a request line last changed (the latest of `request_changed`).
        request_edge: State<Instant>,
        /// The round-robin state of the arbiter (GPDMA-080-arbitration-grant..GPDMA-083-low-priority-queues).
        arbiter: State<Arbiter>,
        /// The channel sets a slot works from, kept by `sync`: a cache of the registers and the channels' state,
        /// and snapshot state, as a cell of the beat engine kept until the transfers rebuild of phase 5.
        masks: State<Masks>,
        /// The next slot not made yet (a cycle of `clock`) at which some channel has an access to offer or a
        /// suspension to complete (GPDMA-050-bus-slots), `None` while none needs one.
        next: State<Option<Ticks>>,
        /// The cycle of `clock` the slot action [`Model::slot`] runs at: the first slot whose access may not be
        /// deferred (every slot without granted ranges); the slots up to it are made there, the ones before it by
        /// catch-ups too. `None` while no slot is due. Always after the cycle running when it is set.
        slot_at: State<Option<Ticks>>,
        /// The bytes the enabled channels read and write, covered for deferred beats (machine-description.md
        /// "Deferred writers").
        deferral: Deferral,
    }

    impl Model {
        /// The reset input: every register returns to its reset value, every channel is idle without a flag, the
        /// FIFOs and the arbitration state are dropped, no further access or acknowledge (GPDMA-009-reset-input).
        ///
        /// [RM0456 r7 §17.4.2 p.694; §17.8.8 p.740]
        #[on(reset)]
        fn system_reset(&mut self) {
            if self.reset.is_asserted() {
                self.reset();
                self.deferral.clear();
            }
        }

        /// A change of a request line, taken at the model's next entry with the instant it happened: noted for the
        /// sampling of GPDMA-072-request-presence, and a waiting channel may offer an access at the next slot after
        /// the change (or one that offered stops). The line is one of the group (`noted-line-in-range`).
        #[on_noted(req)]
        fn requested(&mut self, note: Note<DmaRequest>) {
            #[expect(
                clippy::expect_used,
                reason = "invariant-not-enforced: noted-line-in-range (the framework notes only lines of the group \
                          `req`, so the index is a `Line`; `Note` carries the line as a `usize`)"
            )]
            let line = Line::from_index(note.line).expect("a noted line of the group");
            *self.request_changed[line] = note.at;
            *self.request_edge = self.request_edge.max(note.at);
            for x in masks::members(self.masks.enabled) {
                self.sync(x);
            }
            self.plan(note.at);
        }

        /// The interrupt line of channel `x` (GPDMA-002-channel-interrupts, GPDMA-091-interrupt-line-level).
        #[must_use]
        pub fn irq(&self, x: Channel) -> Level {
            Level::from(self.irq_pending(x))
        }

        /// False until `clock` reaches the cycle `slot_at`, true from it on: the timeline of the slot action, which
        /// runs at that edge.
        fn slot_due(&self) -> impl Timeline<Value = bool> {
            due(*self.clock, self.slot_at.map(Ticks::get))
        }

        /// The slots due by now, each with its suspensions and at most one bus access, made through `bus` at its
        /// instant (GPDMA-050-bus-slots..GPDMA-052-software-request, GPDMA-064-instant-timing,
        /// GPDMA-100-suspend-active): the slot of this instant and the deferred ones before it. The kept engine
        /// reads the instant through `fx.instant()` until the transfers rebuild.
        #[on(self.slot_due())]
        fn slot(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {
            let now = fx.instant();
            *self.slot_at = None;
            self.run_slots(now, Making::Events, bus);
            self.plan(now);
        }

        /// The deferred slots due by the instant of the catch-up, up to the first whose access may not be deferred
        /// (machine-description.md "Deferred writers"), a run of one channel's slots in one step if `req.batch`
        /// lets it (`batch`); asked to go exact (an instruction fetch of covered bytes, a tap on them) it uncovers
        /// its ranges and makes every slot as an event again (GPDMA-064-instant-timing). A light catch-up: the
        /// request changes not taken yet stay noted, and the slots read them where they are (`present`).
        #[catch_up]
        fn catch_up(&mut self, req: CatchUpRequest, bus: &mut dyn Bus) {
            let making = if req.batch {
                Making::Batched
            } else {
                Making::Deferred
            };
            let now = req.now().instant();
            self.run_slots(now, making, bus);
            if req.exact {
                self.deferral.clear();
                self.plan(now);
            }
        }

        /// `SECCFGR`: RAZ/WI while TZEN = 0 (GPDMA-013-seccfgr-tzen0): the write stores nothing.
        ///
        /// [RM0456 r7 §17.8.1 p.734; §3.5.7 p.169]
        #[write(GPDMA_SECCFGR)]
        fn seccfgr_written(&mut self) {}

        /// `PRIVCFGR`: storage; `PRIVx` is read-only while channel x is enabled (GPDMA-014-privcfgr-storage). An
        /// unprivileged write changes no bit and warns nothing (GPDMA-124-privcfgr-unprivileged-write).
        ///
        /// [RM0456 r7 §17.8.2 p.735; §3.6.3 p.172]
        #[write(GPDMA_PRIVCFGR)]
        fn privcfgr_written(&mut self, fx: &mut Effects, req: GpdmaPrivcfgrWrite) {
            if !req.attrs().is_privileged() {
                return;
            }
            let old = self.__word_gpdma_privcfgr();
            self.__set_word_gpdma_privcfgr(req.written().bits());
            let new = self.__word_gpdma_privcfgr();
            let enabled = masks::members(u16::MAX)
                .filter(|&x| self.enabled(x))
                .fold(0, |m, x| m | 1 << x.index());
            let kept = Self::lock(fx, enabled, Change { old, new });
            self.__set_word_gpdma_privcfgr(kept);
        }

        /// `RCFGLOCKR`: RAZ/WI while TZEN = 0 (GPDMA-015-rcfglockr-tzen0): the write stores nothing.
        ///
        /// [RM0456 r7 §17.8.3 p.736]
        #[write(GPDMA_RCFGLOCKR)]
        fn rcfglockr_written(&mut self) {}

        /// `MISR`: bit x = interrupt line x (GPDMA-016-misr-interrupt-lines); `MISx` of a privileged channel reads 0
        /// to an unprivileged access (GPDMA-118-privileged-field-reads). In the read method, not in a rule: a rule
        /// hides a register with a register read method whole. The attributes are read only while a privileged
        /// channel's line is high, so every other read keeps its memo.
        ///
        /// [RM0456 r7 §17.8.4 p.736; §17.4.15 p.728]
        #[read(GPDMA_MISR)]
        fn misr(&self, req: GpdmaMisrRequest) -> u32 {
            let pending = masks::members(u16::MAX)
                .filter(|&x| self.irq_pending(x))
                .fold(0, |m, x| m | 1 << x.index());
            let privileged = pending & self.__word_gpdma_privcfgr();
            if privileged != 0 && !req.attrs().is_privileged() {
                pending & !privileged
            } else {
                pending
            }
        }

        /// The rule over the registers of the 16-channel arrays: channel `x`'s, hidden by `PRIVx`
        /// ([`Model::channel_access`]).
        #[access(
            GPDMA_CXLBAR[x],
            GPDMA_CXFCR[x],
            GPDMA_CXSR[x],
            GPDMA_CXCR[x],
            GPDMA_CXTR1[x],
            GPDMA_CXTR2[x],
            GPDMA_CXSAR[x],
            GPDMA_CXDAR[x]
        )]
        fn channel_rule(&self, attrs: &NeutralAttrs, x: Channel) -> RegisterAccess<BusError> {
            self.channel_access(x, *attrs)
        }

        /// The rule over `CxBR1` and `CxLLR` of channels 0..11, hidden by their `PRIVx`
        /// ([`Model::channel_access`]).
        #[access(GPDMA_CXBR1[n], GPDMA_CXLLR[n])]
        fn linear_rule(&self, attrs: &NeutralAttrs, n: LinearChannel) -> RegisterAccess<BusError> {
            self.channel_access(channel(n), *attrs)
        }

        /// The rule over the registers of channels 12..15 (element 0 is channel 12), hidden by their `PRIVx`
        /// ([`Model::channel_access`]).
        #[access(GPDMA_CXBR1_2D[n], GPDMA_CXTR3[n], GPDMA_CXBR2[n], GPDMA_CXLLR_2D[n])]
        fn two_d_rule(&self, attrs: &NeutralAttrs, n: TwoDChannel) -> RegisterAccess<BusError> {
            self.channel_access(channel(n), *attrs)
        }

        /// `CxSR.FIFOL`: the items in the FIFO, read over the stored flags (GPDMA-030-sr-flags).
        ///
        /// [RM0456 r7 §17.8.8 pp.739-740]
        #[read(GPDMA_CXSR[n].FIFOL)]
        fn fifol(&self, n: Channel) -> u32 {
            self.channels[n].fifo.len()
        }

        /// `CxFCR`: each flag written 1 clears in the write instant (GPDMA-031-fcr-clear-flags); the write stores
        /// nothing, so the register reads 0.
        ///
        /// [RM0456 r7 §17.8.7 pp.738-739]
        #[write(GPDMA_CXFCR[n])]
        fn fcr_written(&mut self, req: GpdmaCxfcrWrite, n: Channel) {
            self.clear_flags(n, req.written().bits() & FLAGS);
        }

        /// `CxCR`: the locked fields, `RESET`, `EN` and `SUSP` (GPDMA-021-cr-fields, GPDMA-022-cr-locked-fields,
        /// GPDMA-024-interrupt-enable-writes, GPDMA-040-enable-start..GPDMA-043-invalid-config-usef,
        /// GPDMA-100-suspend-active..GPDMA-103-abort-active).
        ///
        /// [RM0456 r7 §17.8.9 pp.740-742]
        #[write(GPDMA_CXCR[n])]
        fn cr_written(&mut self, fx: &mut Effects, req: GpdmaCxcrWrite, n: Channel) {
            let old = self.cr(n);
            let new = req.written().bits();
            self.control(fx, n, Change { old, new });
        }

        /// `CxLBAR`: read-only while `EN` = 1 (GPDMA-023-config-locked-while-enabled).
        #[write(GPDMA_CXLBAR[n])]
        fn lbar_written(&mut self, fx: &mut Effects, req: GpdmaCxlbarWrite, n: Channel) {
            let word = Word::of(Self::__word_gpdma_cxlbar, Self::__set_word_gpdma_cxlbar);
            self.keep(fx, n, word.written(n, req.written().bits()));
        }

        /// `CxTR1`: read-only while `EN` = 1 (GPDMA-023-config-locked-while-enabled).
        #[write(GPDMA_CXTR1[n])]
        fn tr1_written(&mut self, fx: &mut Effects, req: GpdmaCxtr1Write, n: Channel) {
            let word = Word::of(Self::__word_gpdma_cxtr1, Self::__set_word_gpdma_cxtr1);
            self.keep(fx, n, word.written(n, req.written().bits()));
        }

        /// `CxTR2`: read-only while `EN` = 1 (GPDMA-023-config-locked-while-enabled).
        #[write(GPDMA_CXTR2[n])]
        fn tr2_written(&mut self, fx: &mut Effects, req: GpdmaCxtr2Write, n: Channel) {
            let word = Word::of(Self::__word_gpdma_cxtr2, Self::__set_word_gpdma_cxtr2);
            self.keep(fx, n, word.written(n, req.written().bits()));
        }

        /// `CxBR1` of channels 0..11: read-only while `EN` = 1 (GPDMA-023-config-locked-while-enabled).
        #[write(GPDMA_CXBR1[n])]
        fn br1_written(&mut self, fx: &mut Effects, req: GpdmaCxbr1Write, n: LinearChannel) {
            let word = Word::of(Self::__word_gpdma_cxbr1, Self::__set_word_gpdma_cxbr1);
            self.keep(fx, channel(n), word.written(n, req.written().bits()));
        }

        /// `CxBR1` of channels 12..15: read-only while `EN` = 1 (GPDMA-023-config-locked-while-enabled).
        #[write(GPDMA_CXBR1_2D[n])]
        fn br1_2d_written(&mut self, fx: &mut Effects, req: GpdmaCxbr12dWrite, n: TwoDChannel) {
            let word = Word::of(Self::__word_gpdma_cxbr1_2d, Self::__set_word_gpdma_cxbr1_2d);
            self.keep(fx, channel(n), word.written(n, req.written().bits()));
        }

        /// `CxSAR`: read-only while `EN` = 1 (GPDMA-023-config-locked-while-enabled).
        #[write(GPDMA_CXSAR[n])]
        fn sar_written(&mut self, fx: &mut Effects, req: GpdmaCxsarWrite, n: Channel) {
            let word = Word::of(Self::__word_gpdma_cxsar, Self::__set_word_gpdma_cxsar);
            self.keep(fx, n, word.written(n, req.written().bits()));
        }

        /// `CxDAR`: read-only while `EN` = 1 (GPDMA-023-config-locked-while-enabled).
        #[write(GPDMA_CXDAR[n])]
        fn dar_written(&mut self, fx: &mut Effects, req: GpdmaCxdarWrite, n: Channel) {
            let word = Word::of(Self::__word_gpdma_cxdar, Self::__set_word_gpdma_cxdar);
            self.keep(fx, n, word.written(n, req.written().bits()));
        }

        /// `CxTR3` (channels 12..15): read-only while `EN` = 1 (GPDMA-023-config-locked-while-enabled).
        #[write(GPDMA_CXTR3[n])]
        fn tr3_written(&mut self, fx: &mut Effects, req: GpdmaCxtr3Write, n: TwoDChannel) {
            let word = Word::of(Self::__word_gpdma_cxtr3, Self::__set_word_gpdma_cxtr3);
            self.keep(fx, channel(n), word.written(n, req.written().bits()));
        }

        /// `CxBR2` (channels 12..15): read-only while `EN` = 1 (GPDMA-023-config-locked-while-enabled).
        #[write(GPDMA_CXBR2[n])]
        fn br2_written(&mut self, fx: &mut Effects, req: GpdmaCxbr2Write, n: TwoDChannel) {
            let word = Word::of(Self::__word_gpdma_cxbr2, Self::__set_word_gpdma_cxbr2);
            self.keep(fx, channel(n), word.written(n, req.written().bits()));
        }

        /// `CxLLR` of channels 0..11: read-only while `EN` = 1 (GPDMA-023-config-locked-while-enabled).
        #[write(GPDMA_CXLLR[n])]
        fn llr_written(&mut self, fx: &mut Effects, req: GpdmaCxllrWrite, n: LinearChannel) {
            let word = Word::of(Self::__word_gpdma_cxllr, Self::__set_word_gpdma_cxllr);
            self.keep(fx, channel(n), word.written(n, req.written().bits()));
        }

        /// `CxLLR` of channels 12..15: read-only while `EN` = 1 (GPDMA-023-config-locked-while-enabled).
        #[write(GPDMA_CXLLR_2D[n])]
        fn llr_2d_written(&mut self, fx: &mut Effects, req: GpdmaCxllr2dWrite, n: TwoDChannel) {
            let word = Word::of(Self::__word_gpdma_cxllr_2d, Self::__set_word_gpdma_cxllr_2d);
            self.keep(fx, channel(n), word.written(n, req.written().bits()));
        }
    }

    /// The word access of one register array through the hidden word view, which the kept engine uses until the
    /// transfers rebuild: its word read and its word write.
    #[derive(Clone, Copy)]
    struct Word<I> {
        read: fn(&Model, I) -> u32,
        write: fn(&mut Model, I, u32),
    }

    impl<I> Word<I> {
        /// The word access with the read `read` and the write `write`.
        const fn of(read: fn(&Model, I) -> u32, write: fn(&mut Model, I, u32)) -> Self {
            Self { read, write }
        }

        /// A write of the word `value` to element `index` through this word access.
        const fn written(self, index: I, value: u32) -> ArrayWrite<I> {
            ArrayWrite {
                index,
                value,
                word: self,
            }
        }
    }

    /// A write of the word `value` to element `index` of a register array, with the array's word access `word`:
    /// the write request's written value, its lanes already merged over the stored word.
    #[derive(Clone, Copy)]
    struct ArrayWrite<I> {
        index: I,
        value: u32,
        word: Word<I>,
    }

    /// A register word before and after a write.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Change {
        old: u32,
        new: u32,
    }

    /// The register words of the kept engine, through the hidden word view until the transfers rebuild: the one
    /// place that reads and writes them, for the child modules.
    impl Model {
        /// The element of a register array of channel `channel` that `write` writes, read-only while that channel
        /// is enabled (GPDMA-023-config-locked-while-enabled): the stored word (only its implemented bits), or the
        /// word before where the write would change it while enabled.
        fn keep<I: Copy>(&mut self, fx: &mut Effects, channel: Channel, write: ArrayWrite<I>) {
            let ArrayWrite { index, value, word } = write;
            let old = (word.read)(self, index);
            (word.write)(self, index, value);
            let new = (word.read)(self, index);
            let locked = if self.enabled(channel) { u32::MAX } else { 0 };
            let kept = Self::lock(fx, locked, Change { old, new });
            (word.write)(self, index, kept);
        }

        /// Interrupt line x is high: a flag of channel x with its enable (GPDMA-091-interrupt-line-level) [RM0456
        /// r7 §17.7 Table 143 p.732]. Each enable comes before its flag: with no enable set, the line reads no flag,
        /// so a flag that sets leaves its value valid.
        fn irq_pending(&self, x: Channel) -> bool {
            let (sr, cr) = (&self.gpdma_cxsr[x], &self.gpdma_cxcr[x]);
            (bool::from(*cr.tcie) && bool::from(*sr.tcf))
                || (bool::from(*cr.htie) && bool::from(*sr.htf))
                || (bool::from(*cr.dteie) && bool::from(*sr.dtef))
                || (bool::from(*cr.uleie) && bool::from(*sr.ulef))
                || (bool::from(*cr.useie) && bool::from(*sr.usef))
                || (bool::from(*cr.suspie) && bool::from(*sr.suspf))
                || (bool::from(*cr.toie) && bool::from(*sr.tof))
        }

        /// `CxCR` of channel `x`.
        fn cr(&self, x: Channel) -> u32 {
            self.__word_gpdma_cxcr(x)
        }

        /// Writes `value` into `CxCR` of channel `x` (its implemented bits).
        fn set_cr(&mut self, x: Channel, value: u32) {
            self.__set_word_gpdma_cxcr(x, value);
        }

        /// The transfer configuration of channel `x`: its `CxTR1` and `CxTR2`.
        fn cfg(&self, x: Channel) -> Cfg {
            Cfg {
                tr1: self.__word_gpdma_cxtr1(x),
                tr2: self.__word_gpdma_cxtr2(x),
            }
        }

        /// `CxBR1` of channel `x`.
        fn br1_word(&self, x: Channel) -> u32 {
            match Kind::of(x) {
                Kind::Linear(n) => self.__word_gpdma_cxbr1(n),
                Kind::TwoD(n) => self.__word_gpdma_cxbr1_2d(n),
            }
        }

        /// `BNDT` of channel `x`.
        fn bndt(&self, x: Channel) -> u32 {
            self.br1_word(x) & BNDT
        }

        /// Sets `BNDT` of channel `x`, keeping the other fields of its `CxBR1`.
        fn set_bndt(&mut self, x: Channel, bndt: u32) {
            let word = self.br1_word(x) & !BNDT | bndt;
            match Kind::of(x) {
                Kind::Linear(n) => self.__set_word_gpdma_cxbr1(n, word),
                Kind::TwoD(n) => self.__set_word_gpdma_cxbr1_2d(n, word),
            }
        }

        /// `CxLLR` of channel `x`.
        fn llr(&self, x: Channel) -> u32 {
            match Kind::of(x) {
                Kind::Linear(n) => self.__word_gpdma_cxllr(n),
                Kind::TwoD(n) => self.__word_gpdma_cxllr_2d(n),
            }
        }

        /// Whether 2D channel `n` has 2D addressing or repetitions set (`CxBR1` beyond `BNDT`, `CxTR3`, `CxBR2`;
        /// GPDMA-111-channels-12-15-2d).
        fn two_d_set(&self, n: TwoDChannel) -> bool {
            self.__word_gpdma_cxbr1_2d(n) & !BNDT != 0
                || self.__word_gpdma_cxtr3(n) != 0
                || self.__word_gpdma_cxbr2(n) != 0
        }

        /// `PRIVx` of channel `x` (GPDMA-018-privileged-channels).
        fn privileged(&self, x: Channel) -> bool {
            self.__word_gpdma_privcfgr() >> x.index() & 1 != 0
        }

        /// How channel `x`'s registers behave for an access with the attributes `attrs`: hidden from an unprivileged
        /// access while `PRIVx` = 1, so a read gives 0 and a write has no effect, silently, with no bus error and no
        /// warning (GPDMA-118-privileged-field-reads, GPDMA-119-privileged-field-writes).
        ///
        /// [RM0456 r7 §17.4.15 p.728; §3.6.3 p.172]
        fn channel_access(&self, x: Channel, attrs: NeutralAttrs) -> RegisterAccess<BusError> {
            if self.privileged(x) && !attrs.is_privileged() {
                RegisterAccess::Hide
            } else {
                RegisterAccess::Allow
            }
        }

        /// The attributes of channel `x`'s accesses: privileged with `PRIVx` = 1 (GPDMA-018-privileged-channels; `PRIVx` is
        /// read-only while the channel is enabled, GPDMA-014-privcfgr-storage),
        /// nonsecure (`SECx`, `SSEC` and `DSEC` read 0 with TZEN = 0, GPDMA-013-seccfgr-tzen0, GPDMA-025-tr1-fields:
        /// a nonsecure channel's source and destination transfers, RM0456 r7 §3.5.5 Table 11 pp.162-163).
        fn attrs(&self, x: Channel) -> NeutralAttrs {
            let base = if self.privileged(x) {
                NeutralAttrs::PRIVILEGED
            } else {
                NeutralAttrs::UNPRIVILEGED
            };
            NeutralAttrs {
                security: NONSECURE,
                ..base
            }
        }

        /// `SAR` of channel `x`.
        fn sar(&self, x: Channel) -> u32 {
            self.__word_gpdma_cxsar(x)
        }

        /// Sets `SAR` of channel `x`.
        fn set_sar(&mut self, x: Channel, sar: u32) {
            self.__set_word_gpdma_cxsar(x, sar);
        }

        /// `DAR` of channel `x`.
        fn dar(&self, x: Channel) -> u32 {
            self.__word_gpdma_cxdar(x)
        }

        /// Sets `DAR` of channel `x`.
        fn set_dar(&mut self, x: Channel, dar: u32) {
            self.__set_word_gpdma_cxdar(x, dar);
        }

        /// Sets the flags `flags` in `CxSR` of channel `x`.
        fn set_flags(&mut self, x: Channel, flags: u32) {
            let sr = self.__word_gpdma_cxsr(x);
            self.__set_word_gpdma_cxsr(x, sr | flags);
        }

        /// Clears the flags `flags` in `CxSR` of channel `x`.
        fn clear_flags(&mut self, x: Channel, flags: u32) {
            let sr = self.__word_gpdma_cxsr(x);
            self.__set_word_gpdma_cxsr(x, sr & !flags);
        }
    }

    /// A channel as the index of the register arrays of its kind (RM0456 r7 §17.3.1 Table 135 p.687).
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Kind {
        /// A channel with linear addressing, 0..11.
        Linear(LinearChannel),
        /// A channel with 2D addressing, 12..15.
        TwoD(TwoDChannel),
    }

    impl Kind {
        /// The kind of channel `x`.
        fn of(x: Channel) -> Self {
            if x.number() < FIRST_2D {
                Self::Linear(port(x.number()))
            } else {
                Self::TwoD(port(x.number()))
            }
        }
    }

    /// The channel of a linear or a 2D channel `n`.
    fn channel<const FIRST: usize, const LAST: usize>(n: PortNumber<FIRST, LAST>) -> Channel {
        port(n.number())
    }

    /// The port numbered `number` of a range that holds it by the model's construction (`gpdma-channel-number`):
    /// a bit position of a 16-bit channel set, the number of a linear or a 2D channel, or a channel's number on
    /// the side of [`FIRST_2D`] that [`Kind::of`] tests.
    fn port<const FIRST: usize, const LAST: usize>(number: usize) -> PortNumber<FIRST, LAST> {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: gpdma-channel-number (the number lies in the range by the model's \
                      construction; `PortNumber` has no conversion from a bit position or between ranges)"
        )]
        PortNumber::try_from(number).expect("a channel number in its range")
    }

    /// The read-only inspection of the model for machine and board tests, until phase 6 moves them to ports: a
    /// trait, so that it is no port of the model.
    #[doc(hidden)]
    pub trait Inspect {
        /// Whether the model holds a granted range, so a channel copies with deferred beats
        /// (machine-description.md "Deferred writers").
        fn deferring(&self) -> bool;
    }

    impl Inspect for Model {
        fn deferring(&self) -> bool {
            self.deferral.any_granted()
        }
    }
}

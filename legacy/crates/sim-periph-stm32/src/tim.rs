//! The TIM model, [`tim`]: its `#[model]` module sits inline in this file, which the crate root loads.

/// The STM32U585 general-purpose timer model (TIM2, TIM3, TIM4: 32-bit instances of one IP with the same features,
/// RM0456 r7 Table 556 p.2236, TIM-006-counter-width) (crates/sim-periph-stm32/spec/tim/spec.md, conflicts.md).
///
/// The register list is generated from the SVD and `regs/tim.overrides.toml`; the model adds the behavior of the
/// `v1: in` requirements: the up-counting time base (prescaler, auto-reload with its preload, CNT), update events
/// (overflow, `EGR.UG`, URS, UDIS), UIF and the update interrupt line, the update DMA request held until
/// acknowledged, the DMAR alias, the kernel clock and the reset input. The `v1: stub` features (down and
/// center-aligned counting, one-pulse, slave modes, capture/compare, TRGO, encoder, ...) are register storage plus
/// one trace warning per write that selects one (TIM-072-stub-control-warning).
///
/// The time base is a set of timelines (specs/architecture/timelines.md "Concepts"): nothing happens per counter
/// edge or per overflow. `ck_cnt` is the kernel clock gated by `CNT_EN` and divided by `PSC_buf` + 1; `cnt` counts
/// its edges up to `ARR_act`, in the counter's register width. Both are `#[continuous]`, so a change of their form
/// (a preload taking effect, `CNT_EN` following `CEN`, a kernel clock change) continues the count. UIF and the
/// update DMA request are latches over the update events (the wraps while `UDIS` = 0, and the recorded `EGR.UG`
/// writes), each cleared by recording the clear in a `Stamp`. The CNT and SR reads return timelines and the event
/// output and `upd_dma` are timeline outputs, so an overflow nobody observes costs no event. The triggers are the
/// preload at the wrap, watched only while a preload value differs from the active one, and the two delays of one
/// kernel cycle, `CNT_EN` following `CEN` and `ARR_act` following `ARR` while `ARPE` = 0, each a recorded
/// kernel-clock count.
///
/// ```text
///  kernel_clock ─► gate(CNT_EN) ─► divide(PSC_buf + 1) ─► gate(ARR_act != 0)    ck_cnt
///                                                               │
///                                                               ▼
///                       Counter::on(ck_cnt).wrap(ARR_act).width(32)              cnt
///                                                               │ wraps()
///                       UDIS = 0 ┌──────────────────────────────┘
///                                ▼
///            update events: wraps, EGR.UG (URS = 0) ─► Latch since SR clear      UIF ─► event(Update) (UIE)
///                                                  └─► Latch since ack or UDE clear (UDE)   ─► upd_dma
/// ```
///
/// Ports (spec.md "Ports"):
/// - `kernel_clock`: the kernel clock line (RCC `tim2_ker_ck` for TIM2); the counter and the prescaler count its
///   cycles (TIM-022-cen-start-instant..TIM-033-clock-frequency-change).
/// - `reset`: the reset input (TIM-011-reset-input; v1 wiring: the system reset line), sampled on the root clock
///   with `k = 1`.
/// - `event(Event::Update)`: the update interrupt line `tim_it`, UIF and UIE (TIM-054-irq-level).
/// - `upd_dma`: the update DMA request `tim_upd_dma`, a level held until acknowledged
///   (TIM-060-dma-request-raise..TIM-064-ude-gating); its input half takes the acknowledges of the GPDMA1 request
///   line as noted occurrences (TIM-061-dma-ack-lower), an interim form: the rewrite of the DMA handshake on
///   transfers samples them (docs/reference/model/ports.md "The DMA handshake").
///
/// Not declared: the capture/compare, trigger and break events, `cc1_dma`..`cc4_dma`, `trg_dma`, `trgo`, the
/// channel, trigger and external-clock inputs (stub, TIM-083-slave-modes..TIM-086-encoder-mode; their tests are
/// `[stub]`, policy P5, so the ports come with their promotion).
#[sim_regs_macro::model(regs = crate::tim_regs)]
pub mod tim {
    use crate::due::due;
    use sim_iface::DmaRequest;
    use sim_periph::model::noted::Note;
    use sim_periph::model::{Effects, Requester};
    use sim_periph::time::{self, Latch, LatchSource, Stamp, Step, Timeline, TimelineExt};
    use sim_periph::{
        Anchored, Clock, ClockEnable, Either, FieldWrite, Level, Polled, Reset, Sampled, State,
    };
    use sim_regs_macro::{ModelWarning, PortIndex};

    /// The warnings of the TIM: a write that sets a control of a stubbed behavior to a non-reset value; the value
    /// is stored and the model keeps counting up (TIM-072-stub-control-warning).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ModelWarning)]
    pub enum TimWarning {
        /// CR1 DIR, CMS, OPM, UIFREMAP, or DITHEN, which are not modeled.
        Cr1StubControl,
        /// CR2 MMS (TRGO), which is not modeled.
        Cr2MmsNotModeled,
        /// SMCR SMS (slave mode) or ECE (external clock), which are not modeled.
        SmcrNotModeled,
        /// A DIER interrupt or DMA enable other than UIE and UDE, which are not modeled.
        DierStubEnable,
        /// EGR TG or `CCxG` (trigger, capture/compare event), which are not modeled.
        EgrStubEvent,
        /// CCER `CCxE` (capture/compare channel), which is not modeled.
        CcerNotModeled,
    }

    /// The events of the TIM with an output: the update event. The capture/compare, trigger and break events are
    /// stubbed, so their outputs come with their promotion.
    #[derive(PortIndex)]
    pub enum Event {
        /// The update event: UIF while UIE = 1 (TIM-054-irq-level).
        Update,
    }

    /// A TIM2, TIM3, or TIM4: no parameters, the instances are alike (TIM-006-counter-width).
    pub struct Tim {}

    /// The width of `CNT` in every instance (TIM-006-counter-width).
    const CNT_BITS: u32 = 32;

    /// A byte lane of a register, lowest first.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Lane {
        /// Bits 7:0.
        B0,
        /// Bits 15:8.
        B1,
        /// Bits 23:16.
        B2,
        /// Bits 31:24.
        B3,
    }

    impl Lane {
        /// The register bits of the lanes above it.
        const fn above(self) -> u32 {
            match self {
                Self::B0 => 0xFFFF_FF00,
                Self::B1 => 0xFFFF_0000,
                Self::B2 => 0xFF00_0000,
                Self::B3 => 0,
            }
        }
    }

    /// The check of a register's stubbed controls, one trace warning per write that sets one to a non-reset value
    /// (TIM-072-stub-control-warning): the warning and the bits of the byte lanes that hold a stubbed control. Each
    /// of these lanes has the check in the write method of one of its fields, which runs only when a write covers the
    /// lane; the method of the highest such lane the write covers warns, so a write warns once.
    #[derive(Clone, Copy, Debug)]
    struct StubCheck {
        warning: TimWarning,
        lanes: u32,
    }

    impl StubCheck {
        /// `CR1`: `DIR`, `CMS`, `OPM` (low byte), `UIFREMAP`, `DITHEN` (second byte).
        const CR1: Self = Self {
            warning: TimWarning::Cr1StubControl,
            lanes: 0x0000_FFFF,
        };
        /// `CR2`: `MMS` (low byte), `MMS_3` (high byte).
        const CR2: Self = Self {
            warning: TimWarning::Cr2MmsNotModeled,
            lanes: 0xFF00_00FF,
        };
        /// `SMCR`: `SMS` (low byte), `ECE` (second), `SMS_BIT3` (third).
        const SMCR: Self = Self {
            warning: TimWarning::SmcrNotModeled,
            lanes: 0x00FF_FFFF,
        };
        /// `DIER`: the enables other than `UIE` and `UDE`, in the low three bytes.
        const DIER: Self = Self {
            warning: TimWarning::DierStubEnable,
            lanes: 0x00FF_FFFF,
        };
        /// `CCER`: `CCxE` (low and second byte).
        const CCER: Self = Self {
            warning: TimWarning::CcerNotModeled,
            lanes: 0x0000_FFFF,
        };

        /// The check in the write method of lane `lane`, after a write to the bits `written` (its lanes) that
        /// sets a stubbed control if `stubbed`: a warning if no lane of the check above `lane` is written.
        fn check(self, fx: &mut Effects, lane: Lane, written: u32, stubbed: bool) {
            if written & self.lanes & lane.above() == 0 && stubbed {
                fx.warn(self.warning);
            }
        }
    }

    /// `EGR.UG`.
    const EGR_UG: u32 = 1;
    /// `EGR.TG` and `EGR.CCxG`.
    const EGR_STUB: u32 = 0x5E;

    #[alias(DMAR, offset = u32::from(*self.dcr.dba) * 4)]
    struct Model {
        /// The kernel clock line `tim_ker_ck` (TIM-022-cen-start-instant..TIM-033-clock-frequency-change).
        pub kernel_clock: Polled<Clock>,
        /// The reset line (TIM-011-reset-input).
        pub reset: Sampled<Reset>,
        /// The update DMA request: the request out (`upd_dma()`), the acknowledges of the GPDMA1 request line in,
        /// noted until the rewrite of the DMA handshake on transfers (TIM-060-dma-request-raise..TIM-064-ude-gating).
        #[sampled(clock = *self.kernel_clock)]
        pub upd_dma: Requester<DmaRequest>,
        /// `CNT_EN`: the counter enable, which follows `CR1.CEN` one kernel cycle late (TIM-022-cen-start-instant,
        /// TIM-030-cen-stop-instant).
        cnt_en: State<bool>,
        /// `PSC_buf`: the active prescaler value (TIM-040-psc-preload).
        psc_active: State<u32>,
        /// `ARR_act`: the active auto-reload value (TIM-041-arr-immediate, TIM-042-arr-preload); reset: the
        /// reset value of `ARR`.
        #[default(u32::MAX)]
        arr_active: State<u32>,
        /// The kernel-clock edge at which `CNT_EN` takes `CR1.CEN`, while a `CEN` change is on its way.
        cen_at: State<Option<u64>>,
        /// The kernel-clock edge at which `ARR_act` takes `ARR` (`ARPE` = 0), while a write is on its way.
        arr_at: State<Option<u64>>,
        /// The last clear of UIF by an `SR` write (TIM-053-uif-clear).
        uif_cleared: Stamp,
        /// The last `EGR.UG` write that set UIF (`URS` = 0, `UDIS` = 0: TIM-046-ug-sets-uif).
        ug: Stamp,
        /// The last end of the update DMA request: its acknowledge or a clear of `UDE` (TIM-061-dma-ack-lower,
        /// TIM-064-ude-gating).
        dma_cleared: Stamp,
    }

    impl Model {
        /// The reset input: every register, the counter and the request return to their reset state
        /// (TIM-011-reset-input).
        ///
        /// [RM0456 r7 §55.5 "Reset value" of every register; §11.3.2 p.484]
        #[on(reset)]
        fn system_reset(&mut self) {
            if self.reset.is_asserted() {
                self.reset();
            }
        }

        /// The acknowledge of the GPDMA1 request line of `upd_dma`: the request ends at the open of the
        /// acknowledge's instant, so an update event of TIM's own in that instant, or later, requests again
        /// (TIM-061-dma-ack-lower; decisions.md "Acknowledge and update event in one instant";
        /// specs/architecture/timelines.md "Details and edge cases").
        #[on_noted(upd_dma)]
        fn acknowledged(&mut self, note: Note<()>) {
            self.dma_cleared.record_note(&note);
        }

        /// `CK_CNT`: the kernel clock behind `CNT_EN` and the prescaler
        /// (TIM-021-disabled-counter-holds..TIM-023-prescaler-ticks, TIM-031-cen-resume, TIM-032-kernel-clock-off,
        /// TIM-033-clock-frequency-change). The gate of `ARR_act` = 0 sits behind the prescaler, which keeps running
        /// (TIM-027-arr-zero-blocked).
        ///
        /// [RM0456 r7 §55.4.3 p.2243 (`CK_PSC`, `CNT_EN`, `CK_CNT`); §55.5.14 p.2336]
        #[continuous]
        fn ck_cnt(&self) -> time::Clock {
            self.kernel_clock
                .gate(ClockEnable::from(*self.cnt_en))
                .divide(*self.psc_active + 1)
                .gate(ClockEnable::from(*self.arr_active != 0))
        }

        /// `CNT`: counts up to `ARR_act`, the tick after it is the overflow
        /// (TIM-024-count-up-overflow..TIM-026-full-range-overflow); a value above `ARR_act` counts on to the top of
        /// the register and rolls over without an overflow (TIM-034-cnt-above-arr).
        ///
        /// [RM0456 r7 §55.4.4 p.2244; Fig. 602 p.2245]
        #[continuous]
        fn cnt(&self) -> time::Counter {
            time::Counter::on(self.ck_cnt())
                .wrap(*self.arr_active)
                .width(CNT_BITS)
        }

        /// UIF: set by every update event and kept until software clears it (TIM-046-ug-sets-uif,
        /// TIM-050-overflow-uev..TIM-053-uif-clear).
        ///
        /// [RM0456 r7 §55.5.5 UIF p.2324]
        #[continuous]
        fn uif_flag(&self) -> Latch<impl LatchSource> {
            Latch::since(self.update_events(true), &self.uif_cleared)
        }

        /// The update DMA request: set by every update event while `UDE` = 1, until its acknowledge or a clear of
        /// `UDE` (TIM-060-dma-request-raise..TIM-064-ude-gating).
        ///
        /// [RM0456 r7 §55.4.26 Table 571 p.2312; §55.5.4 UDE p.2321]
        #[continuous]
        fn dma_request(&self) -> Latch<impl LatchSource> {
            Latch::since(self.update_events(*self.dier.ude), &self.dma_cleared).noted(&self.upd_dma)
        }

        /// The interrupt line of each `Event`: the update interrupt line `tim_it` (TIM-054-irq-level).
        #[must_use]
        pub fn event(&self, e: Event) -> impl Timeline<Value = Level> {
            match e {
                Event::Update => self.irq_line(),
            }
        }

        /// The update DMA request `tim_upd_dma` (TIM-060-dma-request-raise): held until acknowledged; an
        /// acknowledge lowers it from its instant on, before TIM takes it (TIM-061-dma-ack-lower).
        #[must_use]
        pub fn upd_dma(&self) -> impl Timeline<Value = DmaRequest> {
            self.dma_request()
                .map(|raised| DmaRequest::from(Level::from(raised)))
        }

        /// The overflow loads `PSC_buf` and `ARR_act` from their preload registers; watched only while one differs
        /// and `UDIS` = 0 (TIM-040-psc-preload, TIM-042-arr-preload, TIM-043-uev-reload, TIM-049-overflow-udis).
        #[on(self.cnt().wraps(), when = self.preload_pending())]
        fn apply_preload(&mut self) {
            self.load_preload();
        }

        /// `CNT_EN` takes `CR1.CEN`, one kernel cycle after the write (TIM-022-cen-start-instant,
        /// TIM-030-cen-stop-instant).
        #[on(due(*self.kernel_clock, *self.cen_at))]
        fn cnt_enable(&mut self) {
            *self.cen_at = None;
            *self.cnt_en = *self.cr1.cen;
        }

        /// `ARR_act` takes `ARR` one kernel cycle after the write while `ARPE` = 0, unless `UDIS` = 1 at that
        /// instant (TIM-041-arr-immediate).
        #[on(due(*self.kernel_clock, *self.arr_at))]
        fn arr_follow(&mut self) {
            *self.arr_at = None;
            if !*self.cr1.udis {
                *self.arr_active = self.arr();
            }
        }

        /// `CNT`: the counter value as of the read instant (TIM-028-cnt-read-instant).
        ///
        /// [RM0456 r7 §55.5.12 p.2335; Fig. 602 p.2245]
        #[read(CNT)]
        fn cnt_value(&self) -> Anchored<time::Counter> {
            self.cnt()
        }

        /// `SR.UIF`: the latch of the update events (TIM-017-sr-fields, TIM-051-uif-set-instant).
        ///
        /// [RM0456 r7 §55.5.5 pp.2322-2324]
        #[read(SR.UIF)]
        fn uif(&self) -> impl Timeline<Value = bool> {
            self.uif_flag()
        }

        /// `SR.UIF` is `rc_w0`: a 0 written to it records its clear, a 1 changes nothing (TIM-053-uif-clear).
        ///
        /// [RM0456 r7 §55.5.5 pp.2322-2324]
        #[write(SR.UIF)]
        fn uif_written(&mut self, req: FieldWrite<TimSr, bool>) {
            if !req.written() {
                self.uif_cleared.record();
            }
        }

        /// `CNT`: the written lanes are the counter from now on; the prescaler counter is not changed
        /// (TIM-029-cnt-write).
        ///
        /// [RM0456 r7 §55.4.3 p.2242, §55.5.12 p.2335]
        #[write(CNT)]
        fn cnt_written(&mut self, fx: &mut Effects, req: TimCntWrite) {
            let lanes = req.lanes();
            let cnt = fx.value(&self.cnt());
            self.cnt_mut()
                .load((cnt & !lanes) | (req.written().bits() & lanes));
        }

        /// `CR1.CEN`: a change reaches `CNT_EN` one kernel cycle later (TIM-022-cen-start-instant,
        /// TIM-030-cen-stop-instant).
        ///
        /// [RM0456 r7 §55.4.3 p.2243, §55.5.1 pp.2314-2315]
        #[write(CR1.CEN)]
        fn cen(&mut self, fx: &mut Effects, req: FieldWrite<TimCr1, bool>) {
            let cen = req.written();
            if cen != *self.cr1.cen {
                *self.cen_at = Some(self.next_kernel_edge(fx));
            }
            *self.cr1.cen = cen;
        }

        /// `CR1.DIR`, the check of the stubbed controls in the low byte (TIM-072-stub-control-warning).
        ///
        /// [RM0456 r7 §55.5.1 pp.2314-2315]
        #[write(CR1.DIR)]
        fn dir(&mut self, fx: &mut Effects, req: FieldWrite<TimCr1, bool>) {
            *self.cr1.dir = req.written();
            StubCheck::CR1.check(fx, Lane::B0, req.lanes(), cr1_stubbed(req.register()));
        }

        /// `CR1.DITHEN`, the check of the stubbed controls in the second byte (TIM-072-stub-control-warning).
        ///
        /// [RM0456 r7 §55.5.1 pp.2314-2315]
        #[write(CR1.DITHEN)]
        fn dithen(&mut self, fx: &mut Effects, req: FieldWrite<TimCr1, bool>) {
            *self.cr1.dithen = req.written();
            StubCheck::CR1.check(fx, Lane::B1, req.lanes(), cr1_stubbed(req.register()));
        }

        /// `CR2.MMS`, the check of the low byte (TIM-072-stub-control-warning).
        ///
        /// [RM0456 r7 §55.5.2 p.2316]
        #[write(CR2.MMS)]
        fn mms(&mut self, fx: &mut Effects, req: FieldWrite<TimCr2, u8>) {
            *self.cr2.mms = req.written();
            StubCheck::CR2.check(fx, Lane::B0, req.lanes(), cr2_stubbed(req.register()));
        }

        /// `CR2.MMS_3`, the check of the high byte (TIM-072-stub-control-warning).
        ///
        /// [RM0456 r7 §55.5.2 p.2316]
        #[write(CR2.MMS_3)]
        fn mms_3(&mut self, fx: &mut Effects, req: FieldWrite<TimCr2, bool>) {
            *self.cr2.mms_3 = req.written();
            StubCheck::CR2.check(fx, Lane::B3, req.lanes(), cr2_stubbed(req.register()));
        }

        /// `SMCR.SMS`, the check of the low byte (TIM-072-stub-control-warning).
        ///
        /// [RM0456 r7 §55.5.3 p.2317]
        #[write(SMCR.SMS)]
        fn sms(&mut self, fx: &mut Effects, req: FieldWrite<TimSmcr, SmcrSms>) {
            *self.smcr.sms = req.written();
            StubCheck::SMCR.check(fx, Lane::B0, req.lanes(), smcr_stubbed(req.register()));
        }

        /// `SMCR.ECE`, the check of the second byte (TIM-072-stub-control-warning).
        ///
        /// [RM0456 r7 §55.5.3 p.2317]
        #[write(SMCR.ECE)]
        fn ece(&mut self, fx: &mut Effects, req: FieldWrite<TimSmcr, bool>) {
            *self.smcr.ece = req.written();
            StubCheck::SMCR.check(fx, Lane::B1, req.lanes(), smcr_stubbed(req.register()));
        }

        /// `SMCR.SMS_BIT3`, the check of the third byte (TIM-072-stub-control-warning).
        ///
        /// [RM0456 r7 §55.5.3 p.2317]
        #[write(SMCR.SMS_BIT3)]
        fn sms_bit3(&mut self, fx: &mut Effects, req: FieldWrite<TimSmcr, SmcrSmsBit3>) {
            *self.smcr.sms_bit3 = req.written();
            StubCheck::SMCR.check(fx, Lane::B2, req.lanes(), smcr_stubbed(req.register()));
        }

        /// `DIER.TIE`, the check of the low byte (TIM-072-stub-control-warning).
        ///
        /// [RM0456 r7 §55.5.4 pp.2321-2322]
        #[write(DIER.TIE)]
        fn tie(&mut self, fx: &mut Effects, req: FieldWrite<TimDier, bool>) {
            *self.dier.tie = req.written();
            StubCheck::DIER.check(fx, Lane::B0, req.lanes(), dier_stubbed(req.register()));
        }

        /// `DIER.UDE`: clearing it ends a held request (TIM-064-ude-gating).
        ///
        /// [RM0456 r7 §55.5.4 pp.2321-2322]
        #[write(DIER.UDE)]
        fn ude(&mut self, req: FieldWrite<TimDier, bool>) {
            let ude = req.written();
            if *self.dier.ude && !ude {
                self.dma_cleared.record();
            }
            *self.dier.ude = ude;
        }

        /// `DIER.TDE`, the check of the second byte (TIM-072-stub-control-warning).
        ///
        /// [RM0456 r7 §55.5.4 pp.2321-2322]
        #[write(DIER.TDE)]
        fn tde(&mut self, fx: &mut Effects, req: FieldWrite<TimDier, bool>) {
            *self.dier.tde = req.written();
            StubCheck::DIER.check(fx, Lane::B1, req.lanes(), dier_stubbed(req.register()));
        }

        /// `DIER.TERRIE`, the check of the third byte (TIM-072-stub-control-warning).
        ///
        /// [RM0456 r7 §55.5.4 pp.2321-2322]
        #[write(DIER.TERRIE)]
        fn terrie(&mut self, fx: &mut Effects, req: FieldWrite<TimDier, bool>) {
            *self.dier.terrie = req.written();
            StubCheck::DIER.check(fx, Lane::B2, req.lanes(), dier_stubbed(req.register()));
        }

        /// `EGR`: `UG` generates an update (TIM-044-ug-clears-counter..TIM-048-ug-udis); a 1 to `TG` or `CCxG` is
        /// reported (TIM-072-stub-control-warning). Every field is write-only and reads 0, so nothing is stored.
        ///
        /// [RM0456 r7 §55.5.6 pp.2324-2325]
        #[write(EGR)]
        fn egr(&mut self, fx: &mut Effects, req: TimEgrWrite) {
            let written = req.written().bits();
            if written & EGR_STUB != 0 {
                fx.warn(TimWarning::EgrStubEvent);
            }
            if written & EGR_UG != 0 {
                self.update_generated();
            }
        }

        /// `CCER.CC2E`, the check of the low byte (TIM-072-stub-control-warning).
        ///
        /// [RM0456 r7 §55.5.11 p.2334]
        #[write(CCER.CC2E)]
        fn cc2e(&mut self, fx: &mut Effects, req: FieldWrite<TimCcer, bool>) {
            *self.ccer.cc2e = req.written();
            StubCheck::CCER.check(fx, Lane::B0, req.lanes(), ccer_stubbed(req.register()));
        }

        /// `CCER.CC4E`, the check of the second byte (TIM-072-stub-control-warning).
        ///
        /// [RM0456 r7 §55.5.11 p.2334]
        #[write(CCER.CC4E)]
        fn cc4e(&mut self, fx: &mut Effects, req: FieldWrite<TimCcer, bool>) {
            *self.ccer.cc4e = req.written();
            StubCheck::CCER.check(fx, Lane::B1, req.lanes(), ccer_stubbed(req.register()));
        }

        /// `ARR` (low half): with `ARPE` = 0 the active value follows one kernel cycle later
        /// (TIM-041-arr-immediate); with `ARPE` = 1 only the preload changes (TIM-042-arr-preload).
        ///
        /// [RM0456 r7 §55.4.3 p.2242, §55.5.14 p.2336]
        #[write(ARR.ARR_L)]
        fn arr_l(&mut self, fx: &mut Effects, req: FieldWrite<TimArr, u16>) {
            *self.arr.arr_l = req.written();
            self.arr_written(fx);
        }

        /// `ARR` (high half), as the low half.
        ///
        /// [RM0456 r7 §55.4.3 p.2242, §55.5.14 p.2336]
        #[write(ARR.ARR_H)]
        fn arr_h(&mut self, fx: &mut Effects, req: FieldWrite<TimArr, u16>) {
            *self.arr.arr_h = req.written();
            self.arr_written(fx);
        }

        /// A write of `ARR`: with `ARPE` = 0, `ARR_act` follows at the next kernel edge.
        fn arr_written(&mut self, fx: &mut Effects) {
            if !*self.cr1.arpe {
                *self.arr_at = Some(self.next_kernel_edge(fx));
            }
        }

        /// `ARR`, both halves.
        fn arr(&self) -> u32 {
            u32::from(*self.arr.arr_l) | u32::from(*self.arr.arr_h) << 16
        }

        /// The kernel-clock edge one cycle after the running action (TIM-022-cen-start-instant,
        /// TIM-030-cen-stop-instant, TIM-041-arr-immediate).
        fn next_kernel_edge(&self, fx: &mut Effects) -> u64 {
            fx.value(&*self.kernel_clock).saturating_add(1)
        }

        /// The update events that set a latch (TIM-046-ug-sets-uif, TIM-050-overflow-uev): the overflows while
        /// `UDIS` = 0 and the `EGR.UG` writes recorded for UIF, while they request (`requesting`, the gate of `UDE`
        /// for the DMA request), or none. The cells are those after the accesses of an instant, so a write of
        /// `UDIS` or `UDE` at an overflow's instant decides that overflow (spec "Timing", TIM-049-overflow-udis,
        /// TIM-064-ude-gating).
        fn update_events(&self, requesting: bool) -> impl LatchSource {
            let ug = Step::events(&self.ug);
            match (requesting, *self.cr1.udis) {
                (false, _) => Either::Left(Step::now(false)),
                (true, true) => Either::Right(Either::Left(ug)),
                (true, false) => Either::Right(Either::Right(self.cnt().wraps().either(ug))),
            }
        }

        /// A preload value differs from the active one and an overflow is an update event (TIM-043-uev-reload,
        /// TIM-049-overflow-udis).
        fn preload_pending(&self) -> bool {
            !*self.cr1.udis
                && (*self.psc_active != u32::from(*self.psc.psc) || *self.arr_active != self.arr())
        }

        /// `PSC_buf` and `ARR_act` take their preload values (TIM-043-uev-reload, TIM-045-ug-reloads).
        fn load_preload(&mut self) {
            *self.psc_active = u32::from(*self.psc.psc);
            *self.arr_active = self.arr();
        }

        /// `EGR.UG`: the counter and the prescaler counter restart; with `UDIS` = 0 the update event follows, and
        /// UIF only with `URS` = 0 (TIM-044-ug-clears-counter..TIM-048-ug-udis).
        fn update_generated(&mut self) {
            self.ck_cnt_mut().restart();
            self.cnt_mut().load(0);
            if *self.cr1.udis {
                return;
            }
            self.load_preload();
            if !*self.cr1.urs {
                self.ug.record();
            }
        }

        /// The update interrupt line `tim_it`: UIF while UIE = 1 (TIM-054-irq-level). With UIE = 0 it has no
        /// change, so a set of UIF costs no event.
        fn irq_line(&self) -> impl Timeline<Value = Level> {
            if *self.dier.uie {
                self.uif_flag().map(Level::from).left()
            } else {
                Step::now(Level::Low).right()
            }
        }
    }

    /// Whether a write of `CR1` sets a stubbed control: `DIR`, `CMS`, `OPM`, `UIFREMAP`, `DITHEN`.
    fn cr1_stubbed(w: TimCr1Written) -> bool {
        w.dir() || w.cms() != 0 || w.opm() || w.uifremap() || w.dithen()
    }

    /// Whether a write of `CR2` sets `MMS` to a non-reset value.
    fn cr2_stubbed(w: TimCr2Written) -> bool {
        w.mms() != 0 || w.mms_3()
    }

    /// Whether a write of `SMCR` sets `SMS` or `ECE`.
    fn smcr_stubbed(w: TimSmcrWritten) -> bool {
        w.sms() != SmcrSms::B0x0 || w.sms_bit3() != SmcrSmsBit3::B0x0 || w.ece()
    }

    /// Whether a write of `DIER` sets an enable other than `UIE` and `UDE`.
    fn dier_stubbed(w: TimDierWritten) -> bool {
        let low = w.cc1ie() || w.cc2ie() || w.cc3ie() || w.cc4ie();
        let dma = w.cc1de() || w.cc2de() || w.cc3de() || w.cc4de();
        let index = w.idxie() || w.dirie() || w.ierrie() || w.terrie();
        low || dma || index || w.tie() || w.tde()
    }

    /// Whether a write of `CCER` sets a `CCxE`.
    fn ccer_stubbed(w: TimCcerWritten) -> bool {
        w.cc1e() || w.cc2e() || w.cc3e() || w.cc4e()
    }

    #[cfg(test)]
    mod tests;
}

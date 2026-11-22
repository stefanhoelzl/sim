//! The USART model, [`usart`]: its `#[model]` module sits inline in this file, which the crate root loads.

/// The STM32U585 USART model (USART1..3, UART4/5) (crates/sim-periph-stm32/spec/usart/spec.md, decisions.md).
///
/// The registers come from the generated register list (SVD and `regs/usart_v4.overrides.toml`); the parameters
/// `synchronous` and `smartcard` decide which fields exist (`Usart::usart()` for USART1..3, `Usart::uart()` for
/// UART4/5). The model adds the behavior of the `v1: in` requirements: the register rules (fields written only
/// while `UE` = 0, the clear and request registers), the transmitter (idle frame, characters, break, TXFIFO), the
/// receiver (start-bit validation, flags, RXFIFO, idle line, receiver timeout, character match), the interrupt and
/// DMA request lines and the line interface of uart.md (characters in and out as `Symbol`s, no bits). `v1: stub`
/// features (flow control, RS485, mute mode, LIN break detection, synchronous, SPI slave, smartcard, `IrDA`, auto
/// baud rate, block length, the autonomous triggers, Stop mode) are register storage only. Silicon errata 2.21.2
/// and 2.21.7 are behind the parameters `erratum_2_21_2` and `erratum_2_21_7`.
///
/// Child modules: `cfg` (decoded registers, bit instants), `isr` (flags, interrupt and DMA lines), `access`
/// (register rules), `tx` and `rx` (the two directions), `timed` (flags set by the passing of time). The register
/// fields are read only here, in the module file, through the accessors the children call.
///
/// Ports (spec.md "Ports"):
/// - `kernel_clock`: the kernel clock input (RCC `usart1_ker_ck` for USART1), root-sampled: every bit time, sample
///   time and idle or timeout length is counted in its cycles (USART-126-kc-time-base); a change of its form (a
///   rate, a stop, a start) reacts 1 ps later and cuts a character in flight
///   (USART-127-clock-change-tx-char..USART-143-partner-truncated).
/// - `reset`: the reset input (USART-117-reset-input; v1 wiring: the system reset line), root-sampled.
/// - `tx`: uart.md `drive` (`BusDrive::Start(Symbol)`, `BusDrive::Abort`;
///   USART-121-line-drive-char..USART-123-line-drive-cut).
/// - `rx`: the received items, root-sampled: a `Symbol` at its start-bit middle (USART-124-line-start-receive) and
///   a `Truncated` (USART-125-line-end-truncated), each taken at its emission, 1 ps before its reaction.
/// - `irq`: the interrupt line (USART-086-interrupt-level); `dma_tx`, `dma_rx`: the DMA requests
///   (USART-087-tx-dma-request..USART-091-ddre-0-errors, USART-116-dmat-clear-erratum), whose acknowledges are
///   noted and change nothing: a `TDR` write or an `RDR` read serves the request. Noting is interim: the rewrite
///   of the DMA handshake on transfers samples them (docs/reference/model/ports.md "The DMA handshake").
///
/// Not declared: `rts` and `cts` (stub, USART-092-rts-flow-control..USART-094-cts-flags; kind
/// `sim_iface::Ready`). Their tests are `[stub]` (policy P5), so the ports come with the promotion of
/// USART-092-rts-flow-control..USART-094-cts-flags (crates/sim-periph-stm32/tests/usart/DEFERRED.md).
#[sim_regs_macro::model(regs = crate::usart_regs)]
pub mod usart {
    mod access;
    mod cfg;
    #[cfg(feature = "check")]
    pub mod check;
    mod isr;
    mod rx;
    mod timed;
    mod tx;

    use access::{Protected, icr_clears, store_changed};
    use cfg::{Cfg, Fields, Order};
    use isr::{
        CMF, CTSIF, EOBF, FE, LBDF, NE, ORE, PE, RXFF, RXFT, RXNE, TC, TCBGT, TXE, TXFE, TXFT, UDR,
        flag,
    };
    use rx::{Reception, RxChar};
    use serde::{Deserialize, Serialize};
    use sim_iface::{BusDrive, DmaRequest, Truncated, UartDrive, UartRx};
    use sim_periph::model::{Effects, Requester};
    use sim_periph::time::{Change, Stamp, Timeline};
    use sim_periph::{Anchored, Clock, Freq, Level, Reset, Sampled, State, Stream};
    use sim_regs_macro::ModelWarning;
    use std::collections::VecDeque;
    use timed::SetFrom;
    use tx::Tx;

    /// The warnings of the USART (`fx.warn`).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ModelWarning)]
    pub enum UsartWarning {
        /// A write to a field that is changeable only while UE = 0, made while UE = 1: ignored (P1).
        ProtectedWhileEnabled,
        /// M = 11 at UE 0 → 1: taken as 8 data bits (P9).
        WordLength11,
        /// OVER8 = 1 with BRR\[3\] set or USARTDIV < 16 at UE 0 → 1: BRR is used as given (P10).
        Over8BrrAsGiven,
        /// TXINV at UE 0 → 1: not modeled, symbols are sent unchanged (U4).
        TxinvNotModeled,
        /// RXINV at UE 0 → 1: not modeled, symbols are received unchanged (U4).
        RxinvNotModeled,
        /// SWAP at UE 0 → 1: not modeled, it routes the pins (U4).
        SwapNotModeled,
        /// MSBFIRST with parity at UE 0 → 1: the parity bit is sent after the data bits (U4).
        MsbfirstParityAfterData,
        /// TXFTCFG is reserved (110, 111) at UE 0 → 1: taken as 101.
        TxftcfgReserved,
        /// RXFTCFG is reserved (110, 111) at UE 0 → 1: taken as 101.
        RxftcfgReserved,
        /// SCEN at UE 0 → 1: only TCBGT is modeled, not the guard time, NACK, and retries.
        ScenPartlyModeled,
        /// DMAT cleared while UE = 1: no DMA requests until UE is cleared (erratum 2.21.2,
        /// USART-116-dmat-clear-erratum).
        DmatClearedWhileEnabled,
        /// AUTOCR.TECLREN cleared: it is storage only.
        TeclrenStorageOnly,
        /// A received symbol while a character is being received: the symbol is lost.
        StartWhileReceiving,
        /// A running transmitter or receiver whose kernel clock gives a bit time past 64-bit fractions: the simulator
        /// cannot send or receive at it, a limit of the simulator, not RM0456 behavior.
        BitTimeLimit,
        /// The kernel clock both stopped and resumed between a received symbol's start edge and its emission (inside
        /// the first half bit): the receiver judges the clock's state at the edge from the last stop and the last
        /// resume only, a limit of the simulator, not RM0456 behavior (USART-141-clock-off-rx).
        ClockToggledInStartBit,
        /// TDR written while the transmit queue is full.
        TdrWhileFull,
    }

    /// Whether a feature of the IP is there: a parameter with two values.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Feature {
        /// The feature is there.
        Present,
        /// The feature isn't there.
        Absent,
    }

    /// One USART or UART instance.
    pub struct Usart {
        /// The synchronous mode: `CR2.SLVEN`, `DIS_NSS`, `LBCL`, `CPHA`, `CPOL`, `CLKEN` and `ISR.UDR` exist
        /// (USART1..3; RM0456 r7 Table 677 p.2759).
        synchronous: Feature,
        /// The smartcard mode: `CR3.SCEN`, `NACK`, `SCARCNT`, `TCBGTIE`, `GTPR.GT` and their flags exist
        /// (USART1..3; RM0456 r7 Table 677 p.2759).
        smartcard: Feature,
        /// ES0499 r12 §2.21.2 p.33: no DMA requests after DMAT is cleared and set again while UE = 1
        /// (USART-116-dmat-clear-erratum, USART-087-tx-dma-request); `Absent` is the RM behavior.
        #[default(Feature::Present)]
        erratum_2_21_2: Feature,
        /// ES0499 r12 §2.21.7 p.34: NE is set on start-bit noise while ONEBIT = 1 (USART-064-onebit-sampling);
        /// `Symbol` carries no noise, so no behavior of v1 depends on it.
        #[default(Feature::Present)]
        erratum_2_21_7: Feature,
    }

    impl Usart {
        /// The builder of a USART1..3: synchronous and smartcard modes present, both errata on (rev U).
        #[must_use]
        pub fn usart() -> UsartBuilder<Complete> {
            Self::builder()
                .synchronous(Feature::Present)
                .smartcard(Feature::Present)
        }

        /// The builder of a UART4/5: no synchronous and no smartcard mode, both errata on (rev U).
        #[must_use]
        pub fn uart() -> UsartBuilder<Complete> {
            Self::builder()
                .synchronous(Feature::Absent)
                .smartcard(Feature::Absent)
        }
    }

    /// Where `DMAT` stands for erratum 2.21.2 during the current `UE` = 1 period (USART-116-dmat-clear-erratum).
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    enum Dmat {
        /// `DMAT` has not been 1 since `UE` was set.
        Fresh,
        /// `DMAT` has been 1 since `UE` was set.
        Armed,
        /// `DMAT` was cleared after being 1: no transmit DMA requests until `UE` is cleared.
        Locked,
    }

    /// The reset value of `ISR`: `0x0280_00C0` (TCBGT set), or `0x0080_00C0` without the smartcard mode, where TCBGT
    /// doesn't exist (USART-007-isr-reset-usart, USART-008-isr-reset-uart).
    const fn isr_reset(smartcard: Feature) -> u32 {
        match smartcard {
            Feature::Present => 0x0280_00C0,
            Feature::Absent => 0x0080_00C0,
        }
    }

    /// `CR1.UE`, `CR1.RE`, `CR1.TE` as one write found or left them.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Enables {
        ue: bool,
        re: bool,
        te: bool,
    }

    impl Enables {
        /// The transmitter runs, given a baud rate: `UE` and `TE`.
        const fn tx(self) -> bool {
            self.ue && self.te
        }

        /// The receiver runs, given a baud rate: `UE` and `RE`.
        const fn rx(self) -> bool {
            self.ue && self.re
        }
    }

    struct Model {
        /// The kernel clock input (USART-126-kc-time-base).
        pub kernel_clock: Sampled<Clock>,
        /// The reset line (USART-117-reset-input).
        pub reset: Sampled<Reset>,
        /// uart.md `drive`: the characters and breaks the transmitter starts, and `Abort`
        /// (USART-121-line-drive-char..USART-123-line-drive-cut).
        pub tx: Stream<UartDrive>,
        /// The received items: each character at its start-bit middle, each abort of its sender
        /// (USART-124-line-start-receive, USART-125-line-end-truncated).
        pub rx: Sampled<Stream<UartRx>>,
        /// The transmit DMA request `usart_tx_dma` (`dma_tx()`), its acknowledges noted (USART-087-tx-dma-request).
        #[sampled(clock = *self.kernel_clock)]
        pub dma_tx: Requester<DmaRequest>,
        /// The receive DMA request `usart_rx_dma` (`dma_rx()`), its acknowledges noted (USART-088-rx-dma-request).
        #[sampled(clock = *self.kernel_clock)]
        pub dma_rx: Requester<DmaRequest>,
        /// What the transmitter is doing; `tx_due` ends the stage.
        #[default(Tx::Free)]
        transmitter: State<Tx>,
        /// The kernel-clock count the current transmitter stage ends at.
        tx_due: State<u64>,
        /// The values written to `TDR` that wait for the shift register: the one in `TDR` without the FIFO, up to 8
        /// with it (USART-044-tdr-write-clears-txe..USART-046-tdr-held-during-frame, USART-054-txfifo-queue).
        #[default(VecDeque::with_capacity(isr::TX_DEPTH))]
        txq: State<VecDeque<u16>>,
        /// TXFE as an event flag (USART-056-txfe-flag, P13); without the FIFO TXFE follows TXE.
        #[default(true)]
        txfe: State<bool>,
        /// The transmitter owes an idle frame (USART-039-te-idle-frame, USART-041-te-toggle-idle-frame).
        idle_pending: State<bool>,
        /// A break was requested and not started (USART-050-sbkrq-sets-sbkf).
        break_req: State<bool>,
        /// The character being received, with the counts of its events; RXNE ends it.
        reception: State<Option<Reception>>,
        /// The partner aborted the character being received (uart.md rule 6).
        trunc: State<Option<Truncated>>,
        /// The unread characters, the oldest in `RDR` (USART-065-rdr-load, USART-081-rxfifo-status,
        /// USART-083-rxfifo-depth).
        #[default(VecDeque::with_capacity(isr::RX_DEPTH))]
        rxq: State<VecDeque<RxChar>>,
        /// The `RDR` value: the head of the receive queue (the `RDR` field is read-only).
        rdr_value: State<u16>,
        /// The stored `ISR` event flags (the `ISR` fields are read-only); the flags that follow the state are
        /// computed (`isr`).
        #[default(isr_reset(*self.smartcard))]
        isr_stored: State<u32>,
        /// The kernel-clock count the receiver timeout count started at: the end of the last character; it runs
        /// whatever `RTOEN` and `RE` (USART-077-receiver-timeout, USART-079-timeout-re-off).
        rto: State<Option<u64>>,
        /// The DMAT history of erratum 2.21.2.
        #[default(Dmat::Fresh)]
        dmat_state: State<Dmat>,
        /// The kernel-clock count the prescaler started at: `UE` went 0 → 1 (`Cfg::origin`).
        pres_origin: State<u64>,
        /// IDLE: set from one idle frame of high line on (USART-074-idle-detect); not in the stored flags.
        idle: State<SetFrom>,
        /// RTOF: set from the receiver timeout on (USART-077-receiver-timeout); not in the stored flags.
        rtof: State<SetFrom>,
        /// The last frequency change of the running kernel clock: a symbol whose start edge lies at or before it was
        /// timed with the clock before (USART-138-clock-change-rx).
        kernel_changed: Stamp,
        /// The last stop of the kernel clock (USART-141-clock-off-rx).
        kernel_stopped: Stamp,
        /// The last resume or first start of the kernel clock after the build (USART-141-clock-off-rx); a clock
        /// running from the build has its anchor as its start, with no stamp: an input joins without a reaction.
        kernel_resumed: Stamp,
        /// The frequency the kernel clock ran at last, kept over a stop: the format of a symbol whose start edge came
        /// before the stop (USART-141-clock-off-rx); `None` before the clock's first reaction.
        kernel_freq_last: State<Option<Freq>>,
    }

    impl Model {
        /// The reset input: every register returns to its reset value, the transfer state is dropped, and a
        /// character or break in flight is cut short with `Abort` (USART-117-reset-input,
        /// USART-123-line-drive-cut).
        ///
        /// [RM0456 r7 §11.8.27 p.551; uart.md rule 6]
        #[on(reset)]
        fn system_reset(&mut self) {
            if self.reset.is_asserted() {
                if self.tx_in_flight() {
                    self.tx.push(BusDrive::Abort);
                }
                self.reset();
            }
        }

        /// The kernel clock changed its form (a rate, a stop, a start; an unchanged clock causes no reaction,
        /// USART-142-clock-unchanged): a character or break in flight on either direction ends as a corrupted one
        /// (USART-127-clock-change-tx-char..USART-141-clock-off-rx). The change is recorded as a stop, a resume
        /// (or first start), or a frequency change, for the receiver's start edge (USART-138-clock-change-rx,
        /// USART-141-clock-off-rx).
        #[on(kernel_clock)]
        fn kernel_clock_changed(&mut self, fx: &mut Effects, change: &Change<Anchored<Clock>>) {
            let (before, after) = (change.from().freq(), change.to().freq());
            match (before, after) {
                (_, None) => self.kernel_stopped.record(),
                (None, Some(_)) => self.kernel_resumed.record(),
                (Some(_), Some(_)) => self.kernel_changed.record(),
            }
            if let Some(freq) = after.or(before) {
                *self.kernel_freq_last = Some(freq);
            }
            self.tx_clock_changed(fx);
            self.rx_clock_changed(fx);
        }

        /// uart.md `start` and `end`: a character or break of the partner at its start-bit middle
        /// (USART-124-line-start-receive), or the partner's abort of the character in flight
        /// (USART-125-line-end-truncated), in the order they were emitted.
        #[on(rx)]
        fn received(&mut self, fx: &mut Effects, items: &[UartRx]) {
            for item in items {
                match item {
                    UartRx::Symbol(symbol) => self.rx_start(fx, symbol),
                    UartRx::Truncated(truncated) => self.rx_truncated(*truncated),
                }
            }
        }

        /// The interrupt line (USART-086-interrupt-level).
        #[must_use]
        pub fn irq(&self) -> impl Timeline<Value = Level> {
            self.irq_line()
        }

        /// The transmit DMA request `usart_tx_dma` (USART-087-tx-dma-request, USART-116-dmat-clear-erratum).
        #[must_use]
        pub fn dma_tx(&self) -> DmaRequest {
            DmaRequest::from(Level::from(self.tx_dma_request()))
        }

        /// The receive DMA request `usart_rx_dma` (USART-088-rx-dma-request, USART-090-ddre-1-errors,
        /// USART-091-ddre-0-errors).
        #[must_use]
        pub fn dma_rx(&self) -> DmaRequest {
            DmaRequest::from(Level::from(self.rx_dma_request()))
        }

        /// The transmitter stage ended (USART-039-te-idle-frame, USART-045-tdr-to-shifter,
        /// USART-046-tdr-held-during-frame, USART-047-tc-set, USART-051-break-transmit, USART-052-sbkf-clear).
        #[on(self.tx_end())]
        fn tx_stage_ended(&mut self, fx: &mut Effects) {
            self.tx_expired(fx);
        }

        /// The character being received is complete (USART-065-rdr-load, USART-076-busy-flag).
        #[on(self.rx_done())]
        fn rx_char_done(&mut self, fx: &mut Effects) {
            self.rx_expired(fx);
        }

        /// `ISR`: the stored event flags, the flags that follow the state, and BUSY, IDLE and RTOF over time
        /// (USART-010-isr-fifoen-bits, USART-011-isr-fifo-flags-off).
        ///
        /// [RM0456 r7 §66.8.10 pp.2828-2834]
        #[read(ISR)]
        fn isr(&self) -> impl Timeline<Value = u32> {
            self.isr_timeline()
        }

        /// `RDR`: the read returns the head of the receive queue and removes it; the next character becomes the
        /// head (USART-066-rdr-read, USART-081-rxfifo-status, USART-082-rxfifo-error-flags,
        /// USART-089-dma-access-flags).
        ///
        /// [RM0456 r7 §66.5.7 p.2769, §66.8.13 p.2840]
        #[read(RDR)]
        fn rdr_read(&mut self) -> u32 {
            let head = u32::from(*self.rdr_value);
            self.rx_popped();
            head
        }

        /// `CR1`: the fields of `UE` = 0, then the enables and `UE` (USART-012-ue-protected-fields,
        /// USART-013-ue-set-applies-fields, USART-017-ue-clear-stops, USART-039-te-idle-frame,
        /// USART-042-teack-mirror, USART-043-reack-mirror, USART-060-start-bit-search).
        ///
        /// [RM0456 r7 §66.8.1 pp.2806-2809]
        #[write(CR1)]
        fn cr1_written(&mut self, fx: &mut Effects, req: UsartCr1Write) {
            let was = self.enables();
            let mut p = Protected::new(was.ue);
            let is = self.write_cr1(req.written(), was, &mut p);
            p.finish(fx);
            self.cr1_changed(fx, (was, is));
        }

        /// `CR2`: the fields of `UE` = 0 (USART-012-ue-protected-fields), then `RTOEN`, which gates RTOF
        /// (USART-077-receiver-timeout).
        ///
        /// [RM0456 r7 §66.8.3 pp.2814-2817]
        #[write(CR2)]
        fn cr2_written(&mut self, fx: &mut Effects, req: UsartCr2Write) {
            let rtoen = *self.cr2.rtoen;
            let mut p = Protected::new(*self.cr1.ue);
            self.write_cr2(req.written(), &mut p);
            p.finish(fx);
            if rtoen != *self.cr2.rtoen {
                self.rto_rewritten(fx);
            }
        }

        /// `CR3`: the fields of `UE` = 0 (SCARCNT may be written 0), then the `DMAT` history
        /// (USART-012-ue-protected-fields, USART-116-dmat-clear-erratum).
        ///
        /// [RM0456 r7 §66.8.4 pp.2818-2821]
        #[write(CR3)]
        fn cr3_written(&mut self, fx: &mut Effects, req: UsartCr3Write) {
            let dmat = *self.cr3.dmat;
            let mut p = Protected::new(*self.cr1.ue);
            self.write_cr3(req.written(), &mut p);
            p.finish(fx);
            if dmat != *self.cr3.dmat {
                self.dmat_track(fx);
            }
        }

        /// `BRR`: written only while `UE` = 0 (USART-012-ue-protected-fields).
        ///
        /// [RM0456 r7 §66.8.6 p.2824]
        #[write(BRR)]
        fn brr_written(&mut self, fx: &mut Effects, req: UsartBrrWrite) {
            let mut p = Protected::new(*self.cr1.ue);
            p.keep(*self.brr.brr, req.written().brr(), |v| *self.brr.brr = v);
            p.finish(fx);
        }

        /// `GTPR`: written only while `UE` = 0 (USART-012-ue-protected-fields).
        ///
        /// [RM0456 r7 §66.8.7 pp.2825-2826]
        #[write(GTPR)]
        fn gtpr_written(&mut self, fx: &mut Effects, req: UsartGtprWrite) {
            let (w, mut p) = (req.written(), Protected::new(*self.cr1.ue));
            p.keep(*self.gtpr.psc, w.psc(), |v| *self.gtpr.psc = v);
            p.keep(*self.gtpr.gt, w.gt(), |v| *self.gtpr.gt = v);
            p.finish(fx);
        }

        /// `PRESC`: written only while `UE` = 0 (USART-012-ue-protected-fields).
        ///
        /// [RM0456 r7 §66.8.15 p.2842]
        #[write(PRESC)]
        fn presc_written(&mut self, fx: &mut Effects, req: UsartPrescWrite) {
            let (old, mut p) = (*self.presc.prescaler, Protected::new(*self.cr1.ue));
            p.keep(old, req.written().prescaler(), |v| {
                *self.presc.prescaler = v;
            });
            p.finish(fx);
        }

        /// `AUTOCR`: written only while `UE` = 0, except TECLREN, which is storage; clearing it is reported
        /// (USART-006-reset-values, USART-012-ue-protected-fields, P15).
        ///
        /// [RM0456 r7 §66.8.16 pp.2842-2843]
        #[write(AUTOCR)]
        fn autocr_written(&mut self, fx: &mut Effects, req: UsartAutocrWrite) {
            let teclren = *self.autocr.teclren;
            let (w, mut p) = (req.written(), Protected::new(*self.cr1.ue));
            p.keep(*self.autocr.tdn, w.tdn(), |v| *self.autocr.tdn = v);
            p.keep(*self.autocr.trigpol, w.trigpol(), |v| {
                *self.autocr.trigpol = v;
            });
            p.keep(*self.autocr.trigen, w.trigen(), |v| *self.autocr.trigen = v);
            p.keep(*self.autocr.idledis, w.idledis(), |v| {
                *self.autocr.idledis = v;
            });
            p.keep(*self.autocr.trigsel, w.trigsel(), |v| {
                *self.autocr.trigsel = v;
            });
            store_changed(teclren, w.teclren(), |v| *self.autocr.teclren = v);
            p.finish(fx);
            if teclren && !*self.autocr.teclren {
                fx.warn(UsartWarning::TeclrenStorageOnly);
            }
        }

        /// `RTOR`: a value not above the running timeout count sets RTOF (USART-078-rtor-write-timeout).
        ///
        /// [RM0456 r7 §66.8.8 p.2827]
        #[write(RTOR)]
        fn rtor_written(&mut self, fx: &mut Effects, req: UsartRtorWrite) {
            let w = req.written();
            *self.rtor.rto = w.rto();
            *self.rtor.blen = w.blen();
            self.rto_rewritten(fx);
        }

        /// `RQR`: the requests written 1 (USART-016-rqr-requests, USART-050-sbkrq-sets-sbkf, USART-058-txfrq-fifo,
        /// USART-059-txfrq-no-fifo, USART-067-rxfrq-discard). Every field is write-only and reads 0, so nothing is
        /// stored.
        ///
        /// [RM0456 r7 §66.8.9 pp.2827-2828]
        #[write(RQR)]
        fn rqr_written(&mut self, fx: &mut Effects, req: UsartRqrWrite) {
            let rqr = req.written();
            if rqr.sbkrq() {
                self.tx_break_requested(fx);
            }
            if rqr.rxfrq() {
                self.rxq.clear();
            }
            if rqr.txfrq() {
                self.tx_flush();
            }
        }

        /// `ICR`: each bit written 1 clears its flag, in the write instant (USART-014-icr-clears-flags). Every field
        /// is write-only and reads 0, so nothing is stored.
        ///
        /// [RM0456 r7 §66.8.12 pp.2839-2840]
        #[write(ICR)]
        fn icr_written(&mut self, fx: &mut Effects, req: UsartIcrWrite) {
            let written = req.written().bits();
            self.icr_cleared_timed(fx, written);
            self.clear_isr(icr_clears(written));
            self.icr_written_txfe(written);
        }

        /// `TDR`: the value goes to the transmit queue and TC / TCBGT clear, in the write instant
        /// (USART-044-tdr-write-clears-txe, USART-049-tc-clear, USART-089-dma-access-flags,
        /// USART-119-tdr-write-te-off, USART-120-tdr-overwrite).
        ///
        /// [RM0456 r7 §66.5.6 p.2766, §66.8.14 p.2841]
        #[write(TDR)]
        fn tdr_written(&mut self, fx: &mut Effects, req: UsartTdrWrite) {
            let tdr = req.written().tdr();
            *self.tdr.tdr = tdr;
            if *self.cr1.ue {
                self.clear_isr(TC | TCBGT);
            }
            self.tx_push(fx, tdr);
        }
    }

    /// The effects of a `CR1` write.
    impl Model {
        /// The effects of a `CR1` write that changed the enables from `was` to `is`: `UE`, `TE` and `RE` seen from
        /// the transmitter, the receiver and the DMA lock. Only a changed enable has an effect here, so a write that
        /// changes none decodes no configuration; the other fields act where they are read (the interrupt line,
        /// the flags, the configuration at `UE` 0 → 1).
        fn cr1_changed(&mut self, fx: &mut Effects, (was, is): (Enables, Enables)) {
            if !was.ue && is.ue {
                *self.pres_origin = self.ticks(fx);
                self.apply_config(fx);
                self.tx_held_at_enable();
            }
            let (tx, rx) = (was.tx() != is.tx(), was.rx() != is.rx());
            if (tx || rx) && self.cfg().tbit > 0 {
                if tx {
                    self.tx_enable_changed(fx, is.tx());
                }
                if rx {
                    self.rx_enable_changed(fx, is.rx());
                }
            }
            if was.ue && !is.ue {
                self.stop();
            }
            if was.ue != is.ue {
                self.dmat_track(fx);
            }
        }
    }

    /// The field writes of the registers with protected fields: each field from the written value's getter, stored
    /// only where it changes ([`store_changed`]), the fields only a disabled USART accepts through
    /// [`Protected::keep`].
    impl Model {
        /// `CR1.UE`, `CR1.RE`, `CR1.TE` as the fields hold them [RM0456 r7 §66.8.1 pp.2806-2809].
        fn enables(&self) -> Enables {
            Enables {
                ue: *self.cr1.ue,
                re: *self.cr1.re,
                te: *self.cr1.te,
            }
        }

        /// Every field of `CR1` after the write of `w` over the enables `was`; FIFOEN, M1, M0, DEAT, DEDT, OVER8,
        /// WAKE, PCE and PS only while `UE` was 0, which `p` holds [RM0456 r7 §66.8.1 pp.2806-2808]; the enables it
        /// wrote.
        fn write_cr1(&mut self, w: UsartCr1Written, was: Enables, p: &mut Protected) -> Enables {
            store_changed(was.ue, w.ue(), |v| *self.cr1.ue = v);
            store_changed(*self.cr1.uesm, w.uesm(), |v| *self.cr1.uesm = v);
            store_changed(was.re, w.re(), |v| *self.cr1.re = v);
            store_changed(was.te, w.te(), |v| *self.cr1.te = v);
            store_changed(*self.cr1.idleie, w.idleie(), |v| *self.cr1.idleie = v);
            store_changed(*self.cr1.rxfneie, w.rxfneie(), |v| *self.cr1.rxfneie = v);
            store_changed(*self.cr1.tcie, w.tcie(), |v| *self.cr1.tcie = v);
            store_changed(*self.cr1.txfnfie, w.txfnfie(), |v| *self.cr1.txfnfie = v);
            store_changed(*self.cr1.peie, w.peie(), |v| *self.cr1.peie = v);
            store_changed(*self.cr1.mme, w.mme(), |v| *self.cr1.mme = v);
            store_changed(*self.cr1.cmie, w.cmie(), |v| *self.cr1.cmie = v);
            store_changed(*self.cr1.rtoie, w.rtoie(), |v| *self.cr1.rtoie = v);
            store_changed(*self.cr1.eobie, w.eobie(), |v| *self.cr1.eobie = v);
            store_changed(*self.cr1.txfeie, w.txfeie(), |v| *self.cr1.txfeie = v);
            store_changed(*self.cr1.rxffie, w.rxffie(), |v| *self.cr1.rxffie = v);
            p.keep(*self.cr1.ps, w.ps(), |v| *self.cr1.ps = v);
            p.keep(*self.cr1.pce, w.pce(), |v| *self.cr1.pce = v);
            p.keep(*self.cr1.wake, w.wake(), |v| *self.cr1.wake = v);
            p.keep(*self.cr1.m0, w.m0(), |v| *self.cr1.m0 = v);
            p.keep(*self.cr1.over8, w.over8(), |v| *self.cr1.over8 = v);
            p.keep(*self.cr1.dedt, w.dedt(), |v| *self.cr1.dedt = v);
            p.keep(*self.cr1.deat, w.deat(), |v| *self.cr1.deat = v);
            p.keep(*self.cr1.m1, w.m1(), |v| *self.cr1.m1 = v);
            p.keep(*self.cr1.fifoen, w.fifoen(), |v| *self.cr1.fifoen = v);
            Enables {
                ue: w.ue(),
                re: w.re(),
                te: w.te(),
            }
        }

        /// Every field of `CR2` after the write of `w`; all but LBDIE, ABREN and RTOEN only while `UE` was 0, which
        /// `p` holds, ABRMOD only while `ABREN` was also set before the write [RM0456 r7 §66.8.3 pp.2814-2817].
        fn write_cr2(&mut self, w: UsartCr2Written, p: &mut Protected) {
            let abrmod = (*self.cr2.abrmod, w.abrmod());
            if *self.cr2.abren {
                p.keep(abrmod.0, abrmod.1, |v| *self.cr2.abrmod = v);
            } else {
                store_changed(abrmod.0, abrmod.1, |v| *self.cr2.abrmod = v);
            }
            p.keep(*self.cr2.slven, w.slven(), |v| *self.cr2.slven = v);
            p.keep(*self.cr2.dis_nss, w.dis_nss(), |v| *self.cr2.dis_nss = v);
            p.keep(*self.cr2.addm7, w.addm7(), |v| *self.cr2.addm7 = v);
            p.keep(*self.cr2.lbdl, w.lbdl(), |v| *self.cr2.lbdl = v);
            store_changed(*self.cr2.lbdie, w.lbdie(), |v| *self.cr2.lbdie = v);
            p.keep(*self.cr2.lbcl, w.lbcl(), |v| *self.cr2.lbcl = v);
            p.keep(*self.cr2.cpha, w.cpha(), |v| *self.cr2.cpha = v);
            p.keep(*self.cr2.cpol, w.cpol(), |v| *self.cr2.cpol = v);
            p.keep(*self.cr2.clken, w.clken(), |v| *self.cr2.clken = v);
            p.keep(*self.cr2.stop, w.stop(), |v| *self.cr2.stop = v);
            p.keep(*self.cr2.linen, w.linen(), |v| *self.cr2.linen = v);
            p.keep(*self.cr2.swap, w.swap(), |v| *self.cr2.swap = v);
            p.keep(*self.cr2.rxinv, w.rxinv(), |v| *self.cr2.rxinv = v);
            p.keep(*self.cr2.txinv, w.txinv(), |v| *self.cr2.txinv = v);
            p.keep(*self.cr2.datainv, w.datainv(), |v| *self.cr2.datainv = v);
            p.keep(*self.cr2.msbfirst, w.msbfirst(), |v| *self.cr2.msbfirst = v);
            store_changed(*self.cr2.abren, w.abren(), |v| *self.cr2.abren = v);
            store_changed(*self.cr2.rtoen, w.rtoen(), |v| *self.cr2.rtoen = v);
            p.keep(*self.cr2.add, w.add(), |v| *self.cr2.add = v);
        }

        /// Every field of `CR3` after the write of `w`; TXFTCFG, RXFTCFG, SCARCNT (but for a write of 0), DEP, DEM,
        /// DDRE, OVRDIS, ONEBIT, CTSE, RTSE, SCEN, NACK, HDSEL, IRLP and IREN only while `UE` was 0, which `p` holds
        /// [RM0456 r7 §66.8.4 pp.2818-2821].
        fn write_cr3(&mut self, w: UsartCr3Written, p: &mut Protected) {
            store_changed(*self.cr3.eie, w.eie(), |v| *self.cr3.eie = v);
            p.keep(*self.cr3.iren, w.iren(), |v| *self.cr3.iren = v);
            p.keep(*self.cr3.irlp, w.irlp(), |v| *self.cr3.irlp = v);
            p.keep(*self.cr3.hdsel, w.hdsel(), |v| *self.cr3.hdsel = v);
            p.keep(*self.cr3.nack, w.nack(), |v| *self.cr3.nack = v);
            p.keep(*self.cr3.scen, w.scen(), |v| *self.cr3.scen = v);
            store_changed(*self.cr3.dmar, w.dmar(), |v| *self.cr3.dmar = v);
            store_changed(*self.cr3.dmat, w.dmat(), |v| *self.cr3.dmat = v);
            p.keep(*self.cr3.rtse, w.rtse(), |v| *self.cr3.rtse = v);
            p.keep(*self.cr3.ctse, w.ctse(), |v| *self.cr3.ctse = v);
            store_changed(*self.cr3.ctsie, w.ctsie(), |v| *self.cr3.ctsie = v);
            p.keep(*self.cr3.onebit, w.onebit(), |v| *self.cr3.onebit = v);
            p.keep(*self.cr3.ovrdis, w.ovrdis(), |v| *self.cr3.ovrdis = v);
            p.keep(*self.cr3.ddre, w.ddre(), |v| *self.cr3.ddre = v);
            p.keep(*self.cr3.dem, w.dem(), |v| *self.cr3.dem = v);
            p.keep(*self.cr3.dep, w.dep(), |v| *self.cr3.dep = v);
            let scarcnt = (*self.cr3.scarcnt, w.scarcnt());
            if scarcnt.1 == 0 {
                store_changed(scarcnt.0, 0, |v| *self.cr3.scarcnt = v);
            } else {
                p.keep(scarcnt.0, scarcnt.1, |v| *self.cr3.scarcnt = v);
            }
            store_changed(*self.cr3.txftie, w.txftie(), |v| *self.cr3.txftie = v);
            store_changed(*self.cr3.tcbgtie, w.tcbgtie(), |v| *self.cr3.tcbgtie = v);
            p.keep(*self.cr3.rxftcfg, w.rxftcfg(), |v| *self.cr3.rxftcfg = v);
            store_changed(*self.cr3.rxftie, w.rxftie(), |v| *self.cr3.rxftie = v);
            p.keep(*self.cr3.txftcfg, w.txftcfg(), |v| *self.cr3.txftcfg = v);
        }
    }

    /// The register fields the child modules read: `#[model]` makes a field path a field cell in the module file
    /// only.
    impl Model {
        /// The configuration the registers hold now.
        fn cfg(&self) -> Cfg {
            Cfg::decode(Fields {
                over8: *self.cr1.over8,
                m: (*self.cr1.m1, *self.cr1.m0),
                parity: (*self.cr1.pce, *self.cr1.ps),
                stop: *self.cr2.stop,
                order: Order {
                    msb_first: *self.cr2.msbfirst,
                    inverted: *self.cr2.datainv,
                },
                brr: *self.brr.brr,
                prescaler: *self.presc.prescaler,
                origin: *self.pres_origin,
            })
        }

        /// The `ISR` flags whose interrupt enable is set [RM0456 r7 §66.7 Table 683 pp.2804-2805]: FE, NE, ORE and
        /// UDR have `EIE`; ORE also has the receive interrupt enable. IDLE and RTOF, set by the passing of time, are
        /// [`Model::idleie`] and [`Model::rtoie`].
        fn irq_sources(&self) -> u32 {
            flag(*self.cr1.peie, PE)
                | flag(*self.cr1.rxfneie, RXNE | ORE)
                | flag(*self.cr1.tcie, TC)
                | flag(*self.cr1.txfnfie, TXE)
                | flag(*self.cr1.cmie, CMF)
                | flag(*self.cr1.eobie, EOBF)
                | flag(*self.cr1.txfeie, TXFE)
                | flag(*self.cr1.rxffie, RXFF)
                | flag(*self.cr2.lbdie, LBDF)
                | flag(*self.cr3.eie, FE | NE | ORE | UDR)
                | flag(*self.cr3.ctsie, CTSIF)
                | flag(*self.cr3.txftie, TXFT)
                | flag(*self.cr3.tcbgtie, TCBGT)
                | flag(*self.cr3.rxftie, RXFT)
        }

        /// `CR1.UE`.
        fn ue(&self) -> bool {
            *self.cr1.ue
        }

        /// `CR1.RE`.
        fn re(&self) -> bool {
            *self.cr1.re
        }

        /// `CR1.TE`.
        fn te(&self) -> bool {
            *self.cr1.te
        }

        /// `CR1.FIFOEN`.
        fn fifoen(&self) -> bool {
            *self.cr1.fifoen
        }

        /// `CR1.IDLEIE`.
        fn idleie(&self) -> bool {
            *self.cr1.idleie
        }

        /// `CR1.RTOIE`.
        fn rtoie(&self) -> bool {
            *self.cr1.rtoie
        }

        /// `CR1.M` = 11, a word length the manual excludes (P9).
        fn word_length_11(&self) -> bool {
            *self.cr1.m1 && *self.cr1.m0
        }

        /// `CR2.RTOEN`.
        fn rtoen(&self) -> bool {
            *self.cr2.rtoen
        }

        /// `CR2.LINEN`.
        fn linen(&self) -> bool {
            *self.cr2.linen
        }

        /// `CR2.TXINV`.
        fn txinv(&self) -> bool {
            *self.cr2.txinv
        }

        /// `CR2.RXINV`.
        fn rxinv(&self) -> bool {
            *self.cr2.rxinv
        }

        /// `CR2.SWAP`.
        fn swap(&self) -> bool {
            *self.cr2.swap
        }

        /// `CR2.ADD`.
        fn add(&self) -> u8 {
            *self.cr2.add
        }

        /// `CR3.DMAT`.
        fn dmat(&self) -> bool {
            *self.cr3.dmat
        }

        /// `CR3.DMAR`.
        fn dmar(&self) -> bool {
            *self.cr3.dmar
        }

        /// `CR3.DDRE`.
        fn ddre(&self) -> bool {
            *self.cr3.ddre
        }

        /// `CR3.OVRDIS`.
        fn ovrdis(&self) -> bool {
            *self.cr3.ovrdis
        }

        /// `CR3.SCEN`.
        fn scen(&self) -> bool {
            *self.cr3.scen
        }

        /// `CR3.RXFTCFG`.
        fn rxftcfg(&self) -> u8 {
            *self.cr3.rxftcfg
        }

        /// `CR3.TXFTCFG`.
        fn txftcfg(&self) -> u8 {
            *self.cr3.txftcfg
        }

        /// `BRR.BRR`.
        fn brr(&self) -> u16 {
            *self.brr.brr
        }

        /// `RTOR.RTO`.
        fn rto_value(&self) -> u32 {
            *self.rtor.rto
        }

        /// `AUTOCR.IDLEDIS`.
        fn idledis(&self) -> bool {
            *self.autocr.idledis
        }
    }

    #[cfg(test)]
    mod tests;
}

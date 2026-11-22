//! The core's model module `cortex_m`: the core's description, its warnings and reset kinds, its cells, the
//! accessors through which its child modules reach the register fields, and its handlers.

/// The Cortex-M core as a `#[model(core)]` description (specs/architecture/core-machine.md "Concepts",
/// core-model.md "Concepts", power-and-reset.md "The core"): the exception state, the registers of its window
/// 0xE000_0000-0xE000_EFFF (the register list [`ppb_regs`](crate::ppb), with its read and write methods here, each
/// delegating to the child module that owns the register: `dwt`, `fpb`, `systick`, `exceptions` for the NVIC, `scb`,
/// `mpu`, `dcb`), and ports for the external signals only. The guest registers generated code works on sit beside
/// the core, not in it (core-machine.md "Registers in place"): [`Pe`] is the core with them, for `on_event`, the
/// helpers and the debugger's register transfer.
///
/// The child modules reach the register fields only through the accessors of this file (a field path becomes a field
/// cell in this file only), and keep their cells, helpers, and the core's `Cpu` implementation (`cpu`).
///
/// Ports:
/// - `processor_clock`: the processor clock (RCC HCLK on the U585): the machine's budget, `SysTick` with
///   CLKSOURCE = 1, DWT `CYCCNT`;
/// - `reference_clock`: `SysTick`'s reference clock (CLKSOURCE = 0, [DDI0553 rB.z §B11.1 p.291]; HCLK/8 on the
///   U585);
/// - `power`: the supply, root-sampled with `k = 1`: power-on is a Cold reset, power-off holds the core off;
/// - `reset`: the reset line, root-sampled with `k = 1`: while asserted the core is held in reset (a Warm reset);
/// - `irq[n]`: the interrupt lines, noted (the core takes their changes at its next event); lines beyond the
///   configured count warn;
/// - `rxev`: events from the system (WFE wakeup), root-sampled with `k = 1`;
/// - `txev`: one item per `SEV` [DDI0553 rB.z §B2.1.1 p.63];
/// - `sysresetreq`: one item per `AIRCR.SYSRESETREQ` write [DDI0553 rB.z §D1.2.3 p.1461];
/// - `lockup`: high while the core is locked up.
#[sim_regs_macro::model(
    core,
    regs = ppb_regs,
    check = Model::check
)]
#[path = "."]
pub mod cortex_m {
    #[path = "cpu.rs"]
    mod cpu;
    #[path = "dcb.rs"]
    pub(crate) mod dcb;
    #[path = "debug.rs"]
    pub(crate) mod debug;
    #[path = "dwt.rs"]
    mod dwt;
    #[path = "exception.rs"]
    pub(crate) mod exception;
    #[path = "exceptions.rs"]
    pub(crate) mod exceptions;
    #[path = "fpb.rs"]
    mod fpb;
    #[path = "mpu.rs"]
    pub(crate) mod mpu;
    #[path = "scb.rs"]
    pub(crate) mod scb;
    #[path = "sysreg.rs"]
    mod sysreg;
    #[path = "systick.rs"]
    mod systick;

    /// The core's anchors and triggers on a processor clock that changes in a machine.
    #[cfg(test)]
    #[path = "clock_tests.rs"]
    mod clock_tests;
    #[cfg(test)]
    #[path = "core/tests.rs"]
    mod tests;
    /// The tests of the window's access check, its access rules, and its register read and write methods.
    #[cfg(test)]
    #[path = "window/tests.rs"]
    mod window_tests;

    use std::ops::{Deref, DerefMut};

    use serde::{Deserialize, Serialize};
    use sim_isa_thumb::{Config, FpCheckKind, Helper, ItState, Thumb, Trap, UsageFault, costs};
    use sim_periph::FieldRead;
    use sim_periph::access::{NeutralAttrs, RegisterAccess};
    use sim_periph::middleware::MasterPorts;
    use sim_periph::model::Effects;
    use sim_periph::model::noted::Note;
    use sim_periph::regs::{AccessDir, RegId};
    use sim_periph::time::{Change, Counter, Latch, LatchSource, Stamp};
    use sim_periph::{
        Attrs, BusError, Clock, Each, FieldWrite, HelperCall, Level, Polled, PortNumber, Power,
        Reset, Sampled, State, Stream,
    };
    use sim_regs_macro::{ModelWarning, PortIndex, ResetKind};
    use sim_types::{CoreBus, CoreEvent, CoreModel, Cycles, LayoutOf, RunMode, WaitFor};

    use crate::registers::{CortexMRegisters, FPCA, LAYOUT, Masks, MasksCopy, NPRIV};
    use crate::spec::CortexMSpec;
    use dcb::{Dcb, DebugConfig};
    use debug::{CatchStatus, DebugStatus, SteppingAllowed, VectorCatch};
    use exception::{FPCCR_RESET, FaultStatus, FpccrFlag, FpccrUpdate, LOCKUP_PC};
    use exceptions::{ExcNum, ExceptionState, IrqWord, LineChange, Mode, Rises};
    use mpu::{LaneWrite, RegionReg, Regions};

    /// The Thumb instruction set of this core, with the Cortex-M33 cost table.
    const ISA: Thumb = Thumb::new(&costs::CORTEX_M33);

    /// An interrupt line of the core: the architectural maximum of external interrupt lines of the M33
    /// [100230 r1p0-08 §1.3 p.11], 0..479; lines beyond the configured count warn.
    pub type Irq = PortNumber<0, 479>;

    /// A master port of the core: C-AHB, S-AHB, and the external part of the private peripheral bus (PPB).
    ///
    /// C-AHB serves the Code region, EPPB the external PPB, and S-AHB every other region but the internal PPB (NVIC,
    /// SCB, `SysTick`, the debug blocks), which is the core's private part, inside the core and on no port.
    ///
    /// The port rule by address ([`Cpu::port_of`](sim_periph::Cpu::port_of)): below `0x2000_0000` on C-AHB,
    /// `0xE000_0000-0xE004_3FFF`, the internal PPB, on no port, `0xE004_4000-0xE00F_FFFF`, the external PPB, on
    /// EPPB, and every other address on S-AHB [RM0456 r7 Table 1 p.129, Figure 1 p.131, §2.1.1 p.131, §2.1.3
    /// p.132] [PM0264 r8 §2.3.1 p.21]. The core's bus interfaces split the same way: the vendor-specific region
    /// from `0xE010_0000` on S-AHB, the internal PPB inside the core, and the external PPB on its external PPB
    /// interface [100230 r1p0-08 §2.4 p.24-25].
    ///
    /// ```
    /// use sim_cortex_m::CorePort;
    /// use sim_periph::model::PortIndex;
    ///
    /// let ports = [CorePort::CAhb, CorePort::SAhb, CorePort::Eppb];
    /// assert_eq!(ports.map(PortIndex::index), [0, 1, 2]);
    /// ```
    #[derive(Hash, PortIndex)]
    pub enum CorePort {
        /// The Code AHB: the instruction fetches and data accesses of the Code region.
        CAhb,
        /// The System AHB: the SRAM, peripheral, external, and vendor-specific regions.
        SAhb,
        /// The external PPB interface: the PPB's part outside the core, such as a vendor's debug blocks.
        Eppb,
    }

    impl CorePort {
        /// The end of the Code region: C-AHB serves the addresses below it [PM0264 r8 §2.3.1 p.21].
        const CODE_END: u32 = 0x2000_0000;
        /// The internal PPB, the core's private part: 0xE0000000-0xE0043FFF "are handled within the processor"
        /// [100230 r1p0-08 §2.4 p.24-25, the PPB row of the memory map]; the TPIU at 0xE0040000 is among them.
        const INTERNAL_PPB: std::ops::RangeInclusive<u32> = 0xE000_0000..=0xE004_3FFF;
        /// The external PPB: 0xE0044000-0xE00FFFFF "appear as APB transactions on the EPPB interface"
        /// [100230 r1p0-08 §2.4 p.24-25, the PPB row of the memory map].
        const EXTERNAL_PPB: std::ops::RangeInclusive<u32> = 0xE004_4000..=0xE00F_FFFF;

        /// The port of an access at `addr` by the port rule; `None` in the internal PPB.
        pub(crate) fn of(addr: u32) -> Option<Self> {
            if addr < Self::CODE_END {
                Some(Self::CAhb)
            } else if Self::INTERNAL_PPB.contains(&addr) {
                None
            } else if Self::EXTERNAL_PPB.contains(&addr) {
                Some(Self::Eppb)
            } else {
                Some(Self::SAhb)
            }
        }
    }

    /// The core issues its accesses on C-AHB and S-AHB by the port rule ([`CorePort`]), and the debugger takes the
    /// same rule.
    impl MasterPorts for Model {
        type Port = CorePort;
    }

    /// The warnings of the core.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, ModelWarning)]
    pub enum CoreWarning {
        /// An interrupt line beyond the core's configured lines rose.
        IrqLineBeyondLines,
        /// `MPU_CTRL.ENABLE` set: the regions are not enforced (core-model.md "MPU").
        MpuNotEnforced,
        /// FPCCR: a *RDY bit set with HFRDY clear, which is UNPREDICTABLE.
        FpccrRdyWithoutHfrdy,
    }

    /// The core's reset kinds [DDI0553 rB.z §B1.1 p.61]: a Cold reset (power-on) resets everything; a Warm reset
    /// (the reset line) keeps the state that only a Cold reset resets (spec/ref/debug.md "Reset summary") and the
    /// guest registers' power-on state (`cold`).
    #[derive(ResetKind)]
    pub enum CoreReset {
        /// Power-on: everything resets.
        Cold,
        /// The reset line: the state that only a Cold reset resets stays.
        Warm,
    }

    /// Whether the core executes, sleeps, is locked up or is halted in Debug state; held off (in reset or
    /// unpowered) it is none of these: `held` reads that from its inputs.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
    pub(crate) enum Run {
        Running,
        Sleeping(WaitFor),
        LockedUp,
        Halted,
    }

    /// A stack pointer: `SP_main` or `SP_process` [DDI0553 rB.z §B3.8 p.78].
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Stack {
        Main,
        Process,
    }

    /// The Cortex-M core: the registers of its window 0xE000_0000-0xE000_EFFF and the state behind them, with the
    /// configuration `spec`.
    ///
    /// The state is the exception state, `SysTick` and DWT counters, MPU regions, FPB breakpoints and the Debug
    /// Control Block, plus its run state and the ports of its external signals. The guest registers
    /// ([`CortexMRegisters`]) are not part of it (core-machine.md "The run loop"): `on_event`, the helpers and the
    /// debugger's register transfer get them.
    ///
    /// ```
    /// use sim_cortex_m::{CortexM, CortexMSpec};
    /// let core = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    /// let _ = core.processor_clock();
    /// assert_eq!(CortexM::LAYOUT.find("sp").map(|r| r.0), Some(13));
    /// assert_eq!((CortexM::BASE, CortexM::SIZE), (0xE000_0000, 0xF000));
    /// ```
    pub struct CortexM {
        /// The configuration: interrupt lines, priority bits, FPU, boot address, MPU regions, comparators.
        spec: CortexMSpec,
    }

    impl CortexM {
        /// Base address of the core's window [DDI0553 rB.z §D1.1 p.1443].
        pub const BASE: u32 = 0xE000_0000;
        /// Size of the core's window: the part of the internal PPB that its registers take. The internal PPB runs to
        /// `0xE004_3FFF` and the external PPB starts at `0xE004_4000` ([`CorePort::Eppb`]); the ROM table at
        /// `0xE00F_F000` is outside the window.
        pub const SIZE: u32 = 0xF000;
        /// The layout of the guest registers ([`CortexMRegisters`]) by name, for debuggers and traces.
        pub const LAYOUT: &'static LayoutOf<CortexMRegisters> = LAYOUT;
    }

    /// The list fits the window.
    // compile-time: the register list (from the TRM) and the 0xF000 window (from the architecture) are separate
    // facts that no type relates
    const _: () = assert!(match <Model as sim_periph::model::ModelDef>::REGISTERS {
        Some(table) => table.extent <= CortexM::SIZE,
        None => false,
    });

    struct Model {
        /// The processor clock (`Cpu`'s budget, `SysTick` with CLKSOURCE = 1, DWT `CYCCNT`).
        pub processor_clock: Polled<Clock>,
        /// `SysTick`'s reference clock (CLKSOURCE = 0).
        pub reference_clock: Polled<Clock>,
        /// The supply: power-on is a Cold reset, power-off holds the core off.
        pub power: Sampled<Power>,
        /// The reset line: while asserted the core is held in reset (a Warm reset).
        pub reset: Sampled<Reset>,
        /// The external interrupt lines (NVIC inputs), taken at the core's next event.
        #[noted]
        pub irq: Each<Irq, Polled<Level>>,
        /// An event from the system sets the event register (WFE wakeup) [DDI0553 rB.z §B2.1.1 p.63].
        pub rxev: Sampled<Stream<()>>,
        /// SEV signals an event to the system [DDI0553 rB.z §B2.1.1 p.63].
        pub txev: Stream<()>,
        /// `AIRCR.SYSRESETREQ`: a system reset request to the reset controller [DDI0553 rB.z §D1.2.3 p.1461].
        pub sysresetreq: Stream<()>,
        /// The register-visible exception state (pending, active and enable bits, priorities, PRIGROUP, `IPSR`).
        exc: State<ExceptionState>,
        /// PRIMASK, FAULTMASK and BASEPRI, the copy their writer keeps (`CortexMRegisters::set_masks`), from the
        /// power-on register block at the build. Kept over every reset: the guest registers keep their masks until
        /// the reset sequence (`take_reset`) writes them, together with this copy.
        #[default(CortexMRegisters::default().masks_copy())]
        #[survives(Cold, Warm)]
        masks: State<MasksCopy>,
        /// An exception went from inactive to pending since `take_pended` (SEVONPEND wakeup event).
        pended: State<bool>,
        /// The open rises of the interrupt lines (the pulse rule; the levels are the noted store's).
        irq_rise: State<Rises>,
        /// The last clear of `SysTick`'s COUNTFLAG (a `SYST_CSR` read that returned 1, a `SYST_CVR` write): the flag
        /// is the latch `countflag` since it.
        countflag_cleared: Stamp,
        /// The MPU region registers.
        regions: State<Regions>,
        /// `C_DEBUGEN`, `C_MASKINTS` and `C_STEP`: kept over a Warm reset
        /// (spec/ref/debug.md "Reset summary").
        #[survives(Warm)]
        debug_config: State<DebugConfig>,
        /// How often the core left Debug state (wrapping), the resume token of `Cpu::debug_restarts`: kept over every
        /// reset, since the machine compares it with the count it saw run instructions (debug.md "Run control"), so a
        /// count back at 0 would make the first run after a reset a resume that skips the breakpoint check.
        #[survives(Cold, Warm)]
        restarts: State<u32>,
        /// The rest of the Debug Control Block's state.
        #[default(Dcb::new())]
        dcb: State<Dcb>,
        /// The run state.
        #[default(Run::Running)]
        run: State<Run>,
        /// `TakeReset()` is due at the next `on_event`: after construction and after the release of a reset.
        #[default(true)]
        reset_pending: State<bool>,
        /// The guest registers take their power-on value at the next `TakeReset`: set after power-on (a Cold
        /// reset), kept over a Warm reset (which keeps the registers).
        #[default(true)]
        #[survives(Warm)]
        cold: State<bool>,
        /// The event register (WFE) [DDI0553 rB.z §B2.1.1 p.63-64].
        event: State<bool>,
        /// A CPACR or FPCCR write since the last `on_event`: the register methods cannot reach the guest registers
        /// (core-machine.md "Registers in place"), so the next `on_event` clears `fp_ready` for them. The write is a
        /// non-pure core-window access, so it ends the block, and `on_event` runs before the next one
        /// (fp-and-stack-limit.md "Concepts", "First FP instruction of a block").
        fp_changed: State<bool>,
        /// Sticky until reset: a stack limit (`MSPLIM`/`PSPLIM`) was written non-zero, so translated code checks its
        /// SP writes (`Config::stack_limits`, fp-and-stack-limit.md "Stack limits"). Set by [`Pe::set_limit`] only.
        stack_limits: State<bool>,
        /// The exception processing cycles of the current `on_event` (entries, returns, tail chains); 0 outside it.
        spent: State<u64>,
    }

    /// The reactions, the timelines, and the output.
    impl Model {
        /// The changes of the interrupt lines, one per call in the drain of the core's entry or in an overflow wake:
        /// the pulse rule ([`Model::line_changed`]: a rise records, a fall whose pulse covers a processor clock edge
        /// pends; the core's step pends the lines still high, [`Model::pend_open_lines`]); a rise of a line beyond
        /// the configured ones warns.
        #[on_noted(irq)]
        fn line(&mut self, fx: &mut Effects, note: Note<Level>) {
            let change = LineChange::of(&note);
            if !self.line_changed(change) && change.high {
                fx.warn(CoreWarning::IrqLineBeyondLines);
            }
        }

        /// An event from the system sets the event register (WFE wakeup) [DDI0553 rB.z §B2.1.1 p.63].
        #[on(rxev)]
        fn rxev(&mut self) {
            *self.event = true;
        }

        /// Power-on is a Cold reset: the core at its reset values, its reset sequence pending (held in reset while the
        /// reset line is asserted, `held`). Power-off holds the core off until power-on, so no run is going
        /// (`Model::power_off`).
        #[on(power)]
        fn power(&mut self) {
            if self.power.is_on() {
                self.reset(CoreReset::Cold);
            } else {
                self.power_off();
            }
        }

        /// An asserted reset line resets the core (a Warm reset) and holds it in reset (`held`), also out of Debug
        /// state or a sleep (power-and-reset.md "The core"); at its release (with power on) the reset sequence is
        /// pending for the next `on_event`.
        #[on(reset)]
        fn reset_line(&mut self) {
            if self.reset.is_asserted() {
                self.reset(CoreReset::Warm);
            }
        }

        /// `SYST_CVR`: the `SysTick` counter (`systick_counter`).
        #[continuous]
        fn cvr(&self) -> Counter {
            self.systick_counter()
        }

        /// `SYST_CSR.COUNTFLAG`: the counter counted from 1 to 0 since the flag was last cleared [DDI0553 rB.z
        /// §D1.2.241 p.1855].
        #[continuous]
        fn countflag(&self) -> Latch<impl LatchSource> {
            Latch::since(self.cvr().reaches(0), &self.countflag_cleared)
        }

        /// `DWT_CYCCNT`: the cycle counter (`cycle_counter`).
        #[continuous]
        fn cyccnt(&self) -> Counter {
            self.cycle_counter()
        }

        /// The count to 0 with TICKINT set pends `SysTick` [DDI0553 rB.z §B11.1 p.291] (the core takes it at its next
        /// event): the step into 0, the instant COUNTFLAG sets, not the step out of it.
        #[on(self.cvr().reaches(0), when = self.tickint())]
        fn systick_zero(&mut self, change: &Change<bool>) {
            if change.to() {
                self.set_pending(ExcNum::SYSTICK, true);
            }
        }

        /// High while the core is locked up (held off, it is not).
        pub fn lockup(&self) -> Level {
            Level::from(!self.held() && *self.run == Run::LockedUp)
        }
    }

    /// Word `n` of an interrupt bit array, written with `ones`.
    const fn irq_word(n: usize, ones: u32) -> IrqWord {
        IrqWord {
            first: 32 * n,
            ones,
        }
    }

    /// `value` written into the lanes `lanes` of `old`.
    const fn merge(old: u32, lanes: u32, value: u32) -> u32 {
        old & !lanes | value & lanes
    }

    /// The access check, the access rules, and the read and write methods of the window, each method delegating to
    /// the child module that owns the register. Writes that change interrupt state, the translation configuration,
    /// the breakpoints or the debug configuration end the translated block (core-machine.md "Block end"). A register
    /// without a method is storage in its fields.
    impl Model {
        /// The window's offsets without a register are privileged-only [DDI0553 rB.z §B8.2 p.267]
        /// (system-registers.md §1; debug.md §1, §4); a debugger reaches them [RM0456 r7 §75.1 p.3498]. The access
        /// rules decide the registers (`DV3-model-check`: the check stays for the offsets without a register until
        /// the core's private part refuses them on the core's side).
        #[expect(
            clippy::unused_self,
            reason = "the signature `check =` takes; the rule reads the access only"
        )]
        fn check(&self, reg: Option<RegId>, attrs: Attrs, _: AccessDir) -> Result<(), BusError> {
            if reg.is_some() || attrs.is_privileged() || attrs.debug {
                Ok(())
            } else {
                Err(BusError::Denied)
            }
        }

        /// Every register but `STIR` is privileged-only [DDI0553 rB.z §B8.2 p.267] (system-registers.md §1;
        /// debug.md §1, §4); a debugger reaches every register [RM0456 r7 §75.1 p.3498]. `STIR` has no rule: whether
        /// it takes an unprivileged write depends on `CCR.USERSETMPEND`, so its read and write methods refuse.
        #[access(
            DWT_CTRL, DWT_CYCCNT, FP_CTRL, FP_REMAP, FP_COMP[n], FP_DEVARCH, FP_DEVTYPE, ICTR, SYST_CSR, SYST_RVR,
            SYST_CVR, SYST_CALIB, ISER[n], ICER[n], ISPR[n], ICPR[n], IABR[n], IPR[n], CPUID, ICSR, VTOR, AIRCR,
            SCR, CCR, SHPR[n], SHCSR, CFSR, HFSR, DFSR, MMFAR, BFAR, AFSR, ID_PFR0, ID_PFR1, ID_DFR0, ID_AFR0,
            ID_MMFR0, ID_MMFR1, ID_MMFR2, ID_MMFR3, ID_ISAR0, ID_ISAR1, ID_ISAR2, ID_ISAR3, ID_ISAR4, ID_ISAR5,
            CPACR, NSACR, MPU_TYPE, MPU_CTRL, MPU_RNR, MPU_RBAR[n], MPU_RLAR[n], MPU_MAIR0, MPU_MAIR1, DHCSR,
            DCRSR, DCRDR, DEMCR, DAUTHCTRL, DSCSR, FPCCR, FPCAR, FPDSCR, MVFR0, MVFR1, MVFR2
        )]
        fn privileged_only(&self, attrs: &NeutralAttrs) -> RegisterAccess<BusError> {
            if attrs.is_privileged() || attrs.debug {
                RegisterAccess::Allow
            } else {
                RegisterAccess::Refuse(BusError::Denied)
            }
        }

        // ------------------------------------------------------------ DWT

        /// `DWT_CTRL.NUMCOMP`: the configured comparator count.
        #[read(DWT_CTRL.NUMCOMP)]
        fn numcomp(&self) -> u8 {
            self.spec.dwt_comparators()
        }

        #[read(DWT_CYCCNT)]
        fn dwt_cyccnt(&self) -> sim_periph::Anchored<Counter> {
            self.cyccnt()
        }

        /// A `DWT_CYCCNT` write: the written lanes are the count from now on.
        #[write(DWT_CYCCNT)]
        fn dwt_cyccnt_written(&mut self, fx: &mut Effects, req: CortexMDwtCyccntWrite) {
            let count = fx.value(&self.cyccnt());
            self.cyccnt_mut()
                .load(merge(count, req.lanes(), req.written().bits()));
        }

        // ------------------------------------------------------------ FPB

        /// `FP_CTRL.NUM_CODE` [7:4]: the configured comparator count, low bits [DDI0553 rB.z §D1.2.109 p.1654].
        #[read(FP_CTRL.NUM_CODE_LO)]
        fn num_code_lo(&self) -> u8 {
            self.spec.fpb_comparators() & 0xF
        }

        /// `FP_CTRL.NUM_CODE` [14:12]: the configured comparator count, high bits.
        #[read(FP_CTRL.NUM_CODE_HI)]
        fn num_code_hi(&self) -> u8 {
            self.spec.fpb_comparators() >> 4
        }

        /// `FP_CTRL.ENABLE`: a write without KEY is ignored [DDI0553 rB.z §D1.2.109 p.1655].
        #[write(FP_CTRL.ENABLE)]
        fn fp_enable(&mut self, req: FieldWrite<CortexMFpCtrl, bool>) {
            if req.register().key() {
                *self.fp_ctrl.enable = req.written();
            }
        }

        /// `FP_COMPn`: a comparator beyond the configured count ignores writes [100230 r1p0-08 §13.3 p.83], so it keeps
        /// its reset value 0 and reads as zero from storage.
        #[write(FP_COMP[n])]
        fn fp_comp_written(&mut self, req: CortexMFpCompWrite, n: usize) {
            if n < self.comparators() {
                let comp = req.written();
                *self.fp_comp[n].bpaddr = comp.bpaddr();
                *self.fp_comp[n].be = comp.be();
            }
        }

        // ------------------------------------------------------------ ICB, SysTick

        /// INTLINESNUM: the configured number of 32-line groups minus one [DDI0553 rB.z §D1.2.127 p.1681].
        #[read(ICTR)]
        fn ictr(&self) -> u32 {
            u32::from((self.spec.irqs() - 1) / 32)
        }

        /// The read clears `COUNTFLAG` once its value is taken (`countflag_read`).
        #[read(SYST_CSR.COUNTFLAG)]
        fn countflag_value(&mut self, fx: &mut Effects) -> bool {
            let set = fx.value(&self.countflag());
            self.countflag_read(set)
        }

        #[read(SYST_CVR)]
        fn syst_cvr_value(&self) -> sim_periph::Anchored<Counter> {
            self.cvr()
        }

        #[write(SYST_CVR)]
        fn syst_cvr_write(&mut self) {
            self.syst_cvr_written();
        }

        #[read(SYST_CALIB)]
        fn syst_calib(&self) -> u32 {
            self.spec.features().syst_calib
        }

        // ------------------------------------------------------------ NVIC

        #[read(ISER[n])]
        fn iser(&self, n: usize) -> u32 {
            self.exc.enabled.word(16 + 32 * n)
        }

        #[read(ICER[n])]
        fn icer(&self, n: usize) -> u32 {
            self.exc.enabled.word(16 + 32 * n)
        }

        /// The pending bits with the lines the core's next step pends ([`Model::pending_view`]).
        #[read(ISPR[n])]
        fn ispr(&self, n: usize) -> u32 {
            self.pending_view().word(16 + 32 * n)
        }

        #[read(ICPR[n])]
        fn icpr(&self, n: usize) -> u32 {
            self.pending_view().word(16 + 32 * n)
        }

        #[read(IABR[n])]
        fn iabr(&self, n: usize) -> u32 {
            self.exc.active.word(16 + 32 * n)
        }

        /// `NVIC_IPRn`: priorities of interrupts 4n..4n+3 (exceptions 16 + 4n…).
        #[read(IPR[n])]
        fn ipr(&self, n: usize) -> u32 {
            self.exc.priority.word(16 + 4 * n)
        }

        #[write(ISER[n])]
        fn iser_written(&mut self, req: CortexMIserWrite, n: usize) {
            self.write_enables(irq_word(n, req.written().bits()), true);
        }

        #[write(ICER[n])]
        fn icer_written(&mut self, req: CortexMIcerWrite, n: usize) {
            self.write_enables(irq_word(n, req.written().bits()), false);
        }

        #[write(ISPR[n])]
        fn ispr_written(&mut self, req: CortexMIsprWrite, n: usize) {
            self.write_pending(irq_word(n, req.written().bits()), true);
        }

        #[write(ICPR[n])]
        fn icpr_written(&mut self, req: CortexMIcprWrite, n: usize) {
            self.write_pending(irq_word(n, req.written().bits()), false);
        }

        #[write(IPR[n])]
        fn ipr_written(&mut self, req: CortexMIprWrite, n: usize) {
            self.priorities_written(16 + 4 * n, req.lanes(), req.written().bits());
        }

        /// `STIR.INTID` reads 0, write-only [DDI0553 rB.z §D1.2.239 p.1851]; `CCR.USERSETMPEND` opens it to
        /// unprivileged writes only, so an unprivileged read is refused [DDI0553 rB.z §B8.2 p.267].
        #[read(STIR.INTID)]
        fn stir_read(&self, req: FieldRead<CortexMStir>) -> Result<u16, BusError> {
            let attrs = req.attrs();
            if attrs.is_privileged() || attrs.debug {
                Ok(0)
            } else {
                Err(BusError::Denied)
            }
        }

        /// `STIR`: pends interrupt INTID [DDI0553 rB.z §D1.2.239 p.1851]; an unprivileged write only while
        /// `CCR.USERSETMPEND` is set, else it's refused [DDI0553 rB.z §B8.2 p.267].
        ///
        /// # Errors
        /// [`BusError::Denied`] for an unprivileged write while `CCR.USERSETMPEND` is clear.
        #[write(STIR.INTID)]
        fn stir_written(&mut self, req: FieldWrite<CortexMStir, u16>) -> Result<(), BusError> {
            let attrs = req.attrs();
            if !(attrs.is_privileged() || attrs.debug || *self.ccr.usersetmpend) {
                return Err(BusError::Denied);
            }
            let first = usize::from(req.written());
            self.write_pending(IrqWord { first, ones: 1 }, true);
            Ok(())
        }

        // ------------------------------------------------------------ SCB

        #[read(CPUID)]
        fn cpuid(&self) -> u32 {
            self.spec.cpuid()
        }

        #[read(ICSR.VECTACTIVE)]
        fn vectactive(&self) -> u16 {
            self.exc.ipsr
        }

        #[read(ICSR.RETTOBASE)]
        fn rettobase(&self) -> bool {
            self.exc.ret_to_base()
        }

        #[read(ICSR.VECTPENDING)]
        fn vectpending(&self) -> u16 {
            self.icsr_vectpending()
        }

        #[read(ICSR.ISRPENDING)]
        fn isrpending(&self) -> bool {
            self.exc_view().isr_pending()
        }

        #[read(ICSR.ISRPREEMPT)]
        fn isrpreempt(&self) -> bool {
            self.icsr_isrpreempt()
        }

        #[read(ICSR.PENDSTSET)]
        fn pendstset(&self) -> bool {
            self.exc_view().is_pending(ExcNum::SYSTICK)
        }

        #[read(ICSR.PENDSVSET)]
        fn pendsvset(&self) -> bool {
            self.exc_view().is_pending(ExcNum::PENDSV)
        }

        #[read(ICSR.PENDNMISET)]
        fn pendnmiset(&self) -> bool {
            self.exc_view().is_pending(ExcNum::NMI)
        }

        #[write(ICSR)]
        fn icsr_write(&mut self, req: CortexMIcsrWrite) {
            let w = req.written();
            self.icsr_written([
                (w.pendnmiset(), w.pendnmiclr(), ExcNum::NMI),
                (w.pendsvset(), w.pendsvclr(), ExcNum::PENDSV),
                (w.pendstset(), w.pendstclr(), ExcNum::SYSTICK),
            ]);
        }

        /// `VTOR` resets to the configured boot address [DDI0553 rB.z §D1.2.272 p.1902]; its bits [6:0] are RES0,
        /// outside the list's `TBLOFF`.
        #[reset(VTOR)]
        fn vtor_reset(&self) -> u32 {
            self.spec.vtor()
        }

        /// `AIRCR.VECTKEYSTAT` reads 0xFA05 [DDI0553 rB.z §D1.2.3 p.1458].
        #[read(AIRCR.VECTKEY)]
        fn vectkeystat(&self) -> u16 {
            0xFA05
        }

        /// `AIRCR.BFHFNMINS` is RAO without the Security Extension [DDI0553 rB.z §D1.2.3 p.1458-1461].
        #[read(AIRCR.BFHFNMINS)]
        fn bfhfnmins(&self) -> bool {
            true
        }

        #[read(AIRCR.PRIGROUP)]
        fn prigroup(&self) -> u8 {
            self.exc.prigroup
        }

        #[write(AIRCR)]
        fn aircr_write(&mut self, req: CortexMAircrWrite) {
            let w = req.written();
            self.aircr_written(w.vectkey(), w.prigroup(), w.sysresetreq());
        }

        /// `SHPRn` (n = 0-2 for SHPR1-3): priorities of exceptions 4 + 4n…
        #[read(SHPR[n])]
        fn shpr(&self, n: usize) -> u32 {
            self.exc.priority.word(4 + 4 * n)
        }

        #[write(SHPR[n])]
        fn shpr_written(&mut self, req: CortexMShprWrite, n: usize) {
            self.priorities_written(4 + 4 * n, req.lanes(), req.written().bits());
        }

        // `SHCSR`: the active, pended and enable bits of the system exceptions [DDI0553 rB.z §D1.2.233
        // p.1836-1842]. A sub-word write changes only the fields of its lanes; NMIACT and HARDFAULTACT ignore
        // writes without the Security Extension, so they have no write method.

        #[read(SHCSR.MEMFAULTACT)]
        fn memfaultact(&self) -> bool {
            self.exc.is_active(ExcNum::MEM_MANAGE)
        }

        #[read(SHCSR.BUSFAULTACT)]
        fn busfaultact(&self) -> bool {
            self.exc.is_active(ExcNum::BUS_FAULT)
        }

        #[read(SHCSR.HARDFAULTACT)]
        fn hardfaultact(&self) -> bool {
            self.exc.is_active(ExcNum::HARD_FAULT)
        }

        #[read(SHCSR.USGFAULTACT)]
        fn usgfaultact(&self) -> bool {
            self.exc.is_active(ExcNum::USAGE_FAULT)
        }

        #[read(SHCSR.NMIACT)]
        fn nmiact(&self) -> bool {
            self.exc.is_active(ExcNum::NMI)
        }

        #[read(SHCSR.SVCALLACT)]
        fn svcallact(&self) -> bool {
            self.exc.is_active(ExcNum::SVCALL)
        }

        #[read(SHCSR.MONITORACT)]
        fn monitoract(&self) -> bool {
            self.exc.is_active(ExcNum::DEBUG_MONITOR)
        }

        #[read(SHCSR.PENDSVACT)]
        fn pendsvact(&self) -> bool {
            self.exc.is_active(ExcNum::PENDSV)
        }

        #[read(SHCSR.SYSTICKACT)]
        fn systickact(&self) -> bool {
            self.exc.is_active(ExcNum::SYSTICK)
        }

        #[read(SHCSR.USGFAULTPENDED)]
        fn usgfaultpended(&self) -> bool {
            self.exc.is_pending(ExcNum::USAGE_FAULT)
        }

        #[read(SHCSR.MEMFAULTPENDED)]
        fn memfaultpended(&self) -> bool {
            self.exc.is_pending(ExcNum::MEM_MANAGE)
        }

        #[read(SHCSR.BUSFAULTPENDED)]
        fn busfaultpended(&self) -> bool {
            self.exc.is_pending(ExcNum::BUS_FAULT)
        }

        #[read(SHCSR.SVCALLPENDED)]
        fn svcallpended(&self) -> bool {
            self.exc.is_pending(ExcNum::SVCALL)
        }

        #[read(SHCSR.HARDFAULTPENDED)]
        fn hardfaultpended(&self) -> bool {
            self.exc.is_pending(ExcNum::HARD_FAULT)
        }

        #[read(SHCSR.MEMFAULTENA)]
        fn memfaultena(&self) -> bool {
            self.exc.fault_enabled(ExcNum::MEM_MANAGE)
        }

        #[read(SHCSR.BUSFAULTENA)]
        fn busfaultena(&self) -> bool {
            self.exc.fault_enabled(ExcNum::BUS_FAULT)
        }

        #[read(SHCSR.USGFAULTENA)]
        fn usgfaultena(&self) -> bool {
            self.exc.fault_enabled(ExcNum::USAGE_FAULT)
        }

        #[write(SHCSR.MEMFAULTACT)]
        fn memfaultact_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.set_active(ExcNum::MEM_MANAGE, req.written());
        }

        #[write(SHCSR.BUSFAULTACT)]
        fn busfaultact_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.set_active(ExcNum::BUS_FAULT, req.written());
        }

        #[write(SHCSR.USGFAULTACT)]
        fn usgfaultact_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.set_active(ExcNum::USAGE_FAULT, req.written());
        }

        #[write(SHCSR.SVCALLACT)]
        fn svcallact_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.set_active(ExcNum::SVCALL, req.written());
        }

        #[write(SHCSR.MONITORACT)]
        fn monitoract_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.set_active(ExcNum::DEBUG_MONITOR, req.written());
        }

        #[write(SHCSR.PENDSVACT)]
        fn pendsvact_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.set_active(ExcNum::PENDSV, req.written());
        }

        #[write(SHCSR.SYSTICKACT)]
        fn systickact_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.set_active(ExcNum::SYSTICK, req.written());
        }

        #[write(SHCSR.USGFAULTPENDED)]
        fn usgfaultpended_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.set_pending(ExcNum::USAGE_FAULT, req.written());
        }

        #[write(SHCSR.MEMFAULTPENDED)]
        fn memfaultpended_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.set_pending(ExcNum::MEM_MANAGE, req.written());
        }

        #[write(SHCSR.BUSFAULTPENDED)]
        fn busfaultpended_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.set_pending(ExcNum::BUS_FAULT, req.written());
        }

        #[write(SHCSR.SVCALLPENDED)]
        fn svcallpended_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.set_pending(ExcNum::SVCALL, req.written());
        }

        #[write(SHCSR.HARDFAULTPENDED)]
        fn hardfaultpended_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.set_pending(ExcNum::HARD_FAULT, req.written());
        }

        #[write(SHCSR.MEMFAULTENA)]
        fn memfaultena_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.exc.set_fault_enable(ExcNum::MEM_MANAGE, req.written());
        }

        #[write(SHCSR.BUSFAULTENA)]
        fn busfaultena_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.exc.set_fault_enable(ExcNum::BUS_FAULT, req.written());
        }

        #[write(SHCSR.USGFAULTENA)]
        fn usgfaultena_written(&mut self, req: FieldWrite<CortexMShcsr, bool>) {
            self.exc
                .set_fault_enable(ExcNum::USAGE_FAULT, req.written());
        }

        #[read(ID_PFR0)]
        fn id_pfr0(&self) -> u32 {
            self.spec.features().pfr[0]
        }

        #[read(ID_PFR1)]
        fn id_pfr1(&self) -> u32 {
            self.spec.features().pfr[1]
        }

        #[read(ID_DFR0)]
        fn id_dfr0(&self) -> u32 {
            self.spec.features().dfr0
        }

        #[read(ID_AFR0)]
        fn id_afr0(&self) -> u32 {
            self.spec.features().afr0
        }

        #[read(ID_MMFR0)]
        fn id_mmfr0(&self) -> u32 {
            self.spec.features().mmfr[0]
        }

        #[read(ID_MMFR1)]
        fn id_mmfr1(&self) -> u32 {
            self.spec.features().mmfr[1]
        }

        #[read(ID_MMFR2)]
        fn id_mmfr2(&self) -> u32 {
            self.spec.features().mmfr[2]
        }

        #[read(ID_MMFR3)]
        fn id_mmfr3(&self) -> u32 {
            self.spec.features().mmfr[3]
        }

        #[read(ID_ISAR0)]
        fn id_isar0(&self) -> u32 {
            self.spec.features().isar[0]
        }

        #[read(ID_ISAR1)]
        fn id_isar1(&self) -> u32 {
            self.spec.features().isar[1]
        }

        #[read(ID_ISAR2)]
        fn id_isar2(&self) -> u32 {
            self.spec.features().isar[2]
        }

        #[read(ID_ISAR3)]
        fn id_isar3(&self) -> u32 {
            self.spec.features().isar[3]
        }

        #[read(ID_ISAR4)]
        fn id_isar4(&self) -> u32 {
            self.spec.features().isar[4]
        }

        #[read(ID_ISAR5)]
        fn id_isar5(&self) -> u32 {
            self.spec.features().isar[5]
        }

        // ------------------------------------------------------------ FP control

        /// CPACR: the CP10 access decides NOCP, so the FP fast test becomes stale (`fp_ready`, cleared by the next
        /// `on_event`; fp-and-stack-limit.md "First FP instruction of a block"). A core without an FPU has no
        /// CP10/CP11: the register stays 0 (simulator choice, the Arm ARM leaves the fields to the Floating-point
        /// Extension).
        #[write(CPACR.CP10)]
        fn cp10_written(&mut self, req: FieldWrite<CortexMCpacr, u8>) {
            if self.spec.fpu() {
                *self.cpacr.cp10 = req.written();
            }
            *self.fp_changed = true;
        }

        /// CP11: as CP10 (`cp10_written`).
        #[write(CPACR.CP11)]
        fn cp11_written(&mut self, req: FieldWrite<CortexMCpacr, u8>) {
            if self.spec.fpu() {
                *self.cpacr.cp11 = req.written();
            }
            *self.fp_changed = true;
        }

        /// `FPCCR` resets to ASPEN and LSPEN with an FPU [100230 r1p0-08 §6.3.1 p.52], to 0 without one (RAZ/WI,
        /// as `fpccr_written`).
        #[reset(FPCCR)]
        fn fpccr_reset(&self) -> u32 {
            if self.spec.fpu() { FPCCR_RESET } else { 0 }
        }

        /// FPCCR: LSPACT and ASPEN decide lazy preservation and a new FP context, so the FP fast test becomes stale
        /// (as `CPACR`). Without an FPU `FPCCR`, `FPCAR` and `FPDSCR` are RAZ/WI [DDI0553 rB.z §D1.2.99 p.1632]
        /// [DDI0553 rB.z §D1.2.100 p.1633-1638] [DDI0553 rB.z §D1.2.102 p.1641].
        #[write(FPCCR)]
        fn fpccr_written(&mut self, req: CortexMFpccrWrite) {
            if self.spec.fpu() {
                let w = req.written();
                *self.fpccr.lspact = w.lspact();
                *self.fpccr.user = w.user();
                *self.fpccr.thread = w.thread();
                *self.fpccr.hfrdy = w.hfrdy();
                *self.fpccr.mmrdy = w.mmrdy();
                *self.fpccr.bfrdy = w.bfrdy();
                *self.fpccr.monrdy = w.monrdy();
                *self.fpccr.splimviol = w.splimviol();
                *self.fpccr.ufrdy = w.ufrdy();
                *self.fpccr.clronret = w.clronret();
                *self.fpccr.lspen = w.lspen();
                *self.fpccr.aspen = w.aspen();
            }
            *self.fp_changed = true;
        }

        #[write(FPCAR)]
        fn fpcar_written(&mut self, req: CortexMFpcarWrite) {
            if self.spec.fpu() {
                *self.fpcar.address = req.written().address();
            }
        }

        /// `FPDSCR.RMode`: RAZ/WI without an FPU (as `FPCCR`).
        #[write(FPDSCR.RMODE)]
        fn rmode_written(&mut self, req: FieldWrite<CortexMFpdscr, u8>) {
            if self.spec.fpu() {
                *self.fpdscr.rmode = req.written();
            }
        }

        #[write(FPDSCR.FZ)]
        fn fz_written(&mut self, req: FieldWrite<CortexMFpdscr, bool>) {
            if self.spec.fpu() {
                *self.fpdscr.fz = req.written();
            }
        }

        #[write(FPDSCR.DN)]
        fn dn_written(&mut self, req: FieldWrite<CortexMFpdscr, bool>) {
            if self.spec.fpu() {
                *self.fpdscr.dn = req.written();
            }
        }

        #[write(FPDSCR.AHP)]
        fn ahp_written(&mut self, req: FieldWrite<CortexMFpdscr, bool>) {
            if self.spec.fpu() {
                *self.fpdscr.ahp = req.written();
            }
        }

        #[read(MVFR0)]
        fn mvfr0(&self) -> u32 {
            self.spec.features().mvfr[0]
        }

        #[read(MVFR1)]
        fn mvfr1(&self) -> u32 {
            self.spec.features().mvfr[1]
        }

        #[read(MVFR2)]
        fn mvfr2(&self) -> u32 {
            self.spec.features().mvfr[2]
        }

        // ------------------------------------------------------------ MPU

        #[read(MPU_TYPE)]
        fn mpu_type(&self) -> u32 {
            u32::from(self.spec.mpu_regions()) << 8
        }

        /// Setting `MPU_CTRL.ENABLE` warns: regions are not enforced (core-model.md "MPU").
        #[write(MPU_CTRL.ENABLE)]
        fn mpu_enable(&mut self, fx: &mut Effects, req: FieldWrite<CortexMMpuCtrl, bool>) {
            let enable = req.written();
            if enable && !*self.mpu_ctrl.enable {
                fx.warn(CoreWarning::MpuNotEnforced);
            }
            *self.mpu_ctrl.enable = enable;
        }

        #[read(MPU_RBAR[n])]
        fn mpu_rbar(&self, n: usize) -> u32 {
            self.region_register(RegionReg::Base, n)
        }

        #[write(MPU_RBAR[n])]
        fn mpu_rbar_written(&mut self, req: CortexMMpuRbarWrite, n: usize) {
            self.region_register_written(
                RegionReg::Base,
                n,
                LaneWrite {
                    lanes: req.lanes(),
                    value: req.written().bits(),
                },
            );
        }

        #[read(MPU_RLAR[n])]
        fn mpu_rlar(&self, n: usize) -> u32 {
            self.region_register(RegionReg::Limit, n)
        }

        #[write(MPU_RLAR[n])]
        fn mpu_rlar_written(&mut self, req: CortexMMpuRlarWrite, n: usize) {
            self.region_register_written(
                RegionReg::Limit,
                n,
                LaneWrite {
                    lanes: req.lanes(),
                    value: req.written().bits(),
                },
            );
        }

        // ------------------------------------------------------------ DCB

        // `DHCSR` [DDI0553 rB.z §D1.2.39 p.1531-1537]: the control bits as the PE holds them, and the status
        // bits; the read clears the sticky status bits once their values are taken.

        #[read(DHCSR.C_DEBUGEN)]
        fn c_debugen(&self) -> bool {
            self.debug_config.debugen()
        }

        #[read(DHCSR.C_HALT)]
        fn c_halt(&self) -> bool {
            self.dcb.halt.is_some()
        }

        #[read(DHCSR.C_STEP)]
        fn c_step(&self) -> bool {
            self.debug_config.step
        }

        #[read(DHCSR.C_MASKINTS)]
        fn c_maskints(&self) -> bool {
            self.debug_config.maskints()
        }

        /// `S_REGRDY` always reads 1: transfers complete at once (debug.md §1.1).
        #[read(DHCSR.S_REGRDY)]
        fn s_regrdy(&self) -> bool {
            true
        }

        #[read(DHCSR.S_HALT)]
        fn s_halt(&self) -> bool {
            *self.run == Run::Halted
        }

        #[read(DHCSR.S_SLEEP)]
        fn s_sleep(&self) -> bool {
            matches!(*self.run, Run::Sleeping(_))
        }

        #[read(DHCSR.S_LOCKUP)]
        fn s_lockup(&self) -> bool {
            *self.run == Run::LockedUp
        }

        /// `S_RETIRE_ST` at the read's instant (`retire_st`); the read clears it (`retire_st_read`).
        #[read(DHCSR.S_RETIRE_ST)]
        fn s_retire_st(&mut self, fx: &mut Effects) -> bool {
            let retired = fx.value(&self.retire_st());
            let ran = self.run_cycles(fx);
            self.retire_st_read(retired, ran)
        }

        #[read(DHCSR.S_RESET_ST)]
        fn s_reset_st(&mut self) -> bool {
            self.reset_st_read()
        }

        #[read(DHCSR.S_RESTART_ST)]
        fn s_restart_st(&mut self) -> bool {
            self.restart_st_read()
        }

        #[write(DHCSR)]
        fn dhcsr_write(&mut self, req: CortexMDhcsrWrite) {
            self.dhcsr_written(req.attrs().debug, req.written());
        }

        #[write(DCRSR)]
        fn dcrsr_write(&mut self, req: CortexMDcrsrWrite) {
            self.dcrsr_written(req.attrs().debug, req.written());
        }

        /// `DEMCR.MON_PEND`: the `DebugMonitor`'s pending bit [DDI0553 rB.z §D1.2.37 p.1524].
        #[read(DEMCR.MON_PEND)]
        fn mon_pend(&self) -> bool {
            self.exc.is_pending(ExcNum::DEBUG_MONITOR)
        }

        /// A write that reaches `MON_PEND` pends or unpends the `DebugMonitor` [DDI0553 rB.z §D1.2.37 p.1524].
        #[write(DEMCR.MON_PEND)]
        fn mon_pend_written(&mut self, req: FieldWrite<CortexMDemcr, bool>) {
            self.set_pending(ExcNum::DEBUG_MONITOR, req.written());
        }
    }

    /// The register accessors: the child modules reach the register fields of the core's window only through these,
    /// since a field path is a field cell only in this file.
    impl Model {
        /// `CCR.BFHFNMIGN`: precise data bus faults are ignored at negative priority.
        pub(crate) fn bfhfnmign(&self) -> bool {
            *self.ccr.bfhfnmign
        }

        /// `CCR.STKOFHFNMIGN`: stack limit violations are ignored at negative priority.
        pub(crate) fn stkofhfnmign(&self) -> bool {
            *self.ccr.stkofhfnmign
        }

        /// `SCR.SLEEPONEXIT`: the return to Thread mode from the last active handler sleeps.
        pub(crate) fn sleeponexit(&self) -> bool {
            *self.scr.sleeponexit
        }

        /// `SCR.SEVONPEND`: an exception going from inactive to pending is a wakeup event.
        pub(crate) fn sevonpend(&self) -> bool {
            *self.scr.sevonpend
        }

        /// `CPACR.CP10`: the access to the FPU.
        pub(crate) fn cp10(&self) -> u8 {
            *self.cpacr.cp10
        }

        /// `VTOR`: the vector table's address, `TBLOFF` its bits [31:7].
        pub(crate) fn vtor(&self) -> u32 {
            *self.vtor.tbloff << 7
        }

        /// Sets the fault status flag `flag` of `CFSR` or `HFSR`; software clears it with a write of 1 (`w1c`).
        pub(crate) fn set_fault_status(&mut self, flag: FaultStatus) {
            match flag {
                FaultStatus::IBusErr => *self.cfsr.ibuserr = true,
                FaultStatus::PreciseErr => *self.cfsr.preciserr = true,
                FaultStatus::UnstkErr => *self.cfsr.unstkerr = true,
                FaultStatus::StkErr => *self.cfsr.stkerr = true,
                FaultStatus::LspErr => *self.cfsr.lsperr = true,
                FaultStatus::BfarValid => *self.cfsr.bfarvalid = true,
                FaultStatus::UndefInstr => *self.cfsr.undefinstr = true,
                FaultStatus::Usage(cause) => self.set_usage_status(cause),
                FaultStatus::VectTbl => *self.hfsr.vecttbl = true,
                FaultStatus::Forced => *self.hfsr.forced = true,
                FaultStatus::DebugEvt => *self.hfsr.debugevt = true,
            }
        }

        /// Sets the `UFSR` flag of the `UsageFault` cause `cause` [DDI0553 rB.z §D1.2.270 p.1897-1899].
        fn set_usage_status(&mut self, cause: UsageFault) {
            match cause {
                UsageFault::InvState => *self.cfsr.invstate = true,
                UsageFault::InvPc => *self.cfsr.invpc = true,
                UsageFault::NoCp => *self.cfsr.nocp = true,
                UsageFault::StackOverflow => *self.cfsr.stkof = true,
                UsageFault::Unaligned => *self.cfsr.unaligned = true,
                UsageFault::DivByZero => *self.cfsr.divbyzero = true,
            }
        }

        /// Sets `CFSR.IACCVIOL`, which the core never sets (it enforces no MPU region): for the vector catch's tests.
        #[cfg(test)]
        pub(crate) fn set_iaccviol(&mut self) {
            *self.cfsr.iaccviol = true;
        }

        /// Sets `CFSR.MSTKERR`, which the core never sets (as `set_iaccviol`).
        #[cfg(test)]
        pub(crate) fn set_mstkerr(&mut self) {
            *self.cfsr.mstkerr = true;
        }

        /// Sets the debug event flag `flag` of `DFSR`; software clears it with a write of 1 (`w1c`).
        pub(crate) fn set_debug_status(&mut self, flag: DebugStatus) {
            match flag {
                DebugStatus::Halted => *self.dfsr.halted = true,
                DebugStatus::Bkpt => *self.dfsr.bkpt = true,
                DebugStatus::VCatch => *self.dfsr.vcatch = true,
            }
        }

        /// Whether a fault status flag of `group` is set (`VectorCatchDebug()`).
        pub(crate) fn catch_status(&self, group: CatchStatus) -> bool {
            match group {
                CatchStatus::Escalated => *self.hfsr.forced || *self.hfsr.debugevt,
                CatchStatus::VectorTable => *self.hfsr.vecttbl,
                CatchStatus::MemAccess => *self.cfsr.iaccviol || *self.cfsr.daccviol,
                CatchStatus::MemStacking => {
                    *self.cfsr.munstkerr || *self.cfsr.mstkerr || *self.cfsr.mlsperr
                }
                CatchStatus::BusAccess => {
                    *self.cfsr.ibuserr || *self.cfsr.preciserr || *self.cfsr.impreciserr
                }
                CatchStatus::BusStacking => {
                    *self.cfsr.unstkerr || *self.cfsr.stkerr || *self.cfsr.lsperr
                }
                CatchStatus::State => {
                    *self.cfsr.undefinstr || *self.cfsr.invstate || *self.cfsr.invpc
                }
                CatchStatus::Check => *self.cfsr.unaligned || *self.cfsr.divbyzero,
                CatchStatus::StackOverflow => *self.cfsr.stkof,
                CatchStatus::NoCoprocessor => *self.cfsr.nocp,
            }
        }

        /// Whether the `FPCCR` bit `flag` is set.
        pub(crate) fn fpccr_flag(&self, flag: FpccrFlag) -> bool {
            match flag {
                FpccrFlag::Lspact => *self.fpccr.lspact,
                FpccrFlag::User => *self.fpccr.user,
                FpccrFlag::Hfrdy => *self.fpccr.hfrdy,
                FpccrFlag::Mmrdy => *self.fpccr.mmrdy,
                FpccrFlag::Bfrdy => *self.fpccr.bfrdy,
                FpccrFlag::Monrdy => *self.fpccr.monrdy,
                FpccrFlag::Splimviol => *self.fpccr.splimviol,
                FpccrFlag::Ufrdy => *self.fpccr.ufrdy,
                FpccrFlag::Clronret => *self.fpccr.clronret,
                FpccrFlag::Lspen => *self.fpccr.lspen,
                FpccrFlag::Aspen => *self.fpccr.aspen,
            }
        }

        /// Assigns `on` to the `FPCCR` bit `flag`: the field store of [`Pe::set_fpccr_flag`], its only caller, which
        /// clears `fp_ready` with it (only `impl Model` blocks reach the register's field cells).
        fn assign_fpccr(&mut self, flag: FpccrUpdate, on: bool) {
            match flag {
                FpccrUpdate::Lspact => *self.fpccr.lspact = on,
                FpccrUpdate::User => *self.fpccr.user = on,
                FpccrUpdate::Thread => *self.fpccr.thread = on,
                FpccrUpdate::Hfrdy => *self.fpccr.hfrdy = on,
                FpccrUpdate::Mmrdy => *self.fpccr.mmrdy = on,
                FpccrUpdate::Bfrdy => *self.fpccr.bfrdy = on,
                FpccrUpdate::Monrdy => *self.fpccr.monrdy = on,
                FpccrUpdate::Splimviol => *self.fpccr.splimviol = on,
                FpccrUpdate::Ufrdy => *self.fpccr.ufrdy = on,
            }
        }

        /// Stores `value` in `BFAR`.
        pub(crate) fn write_bfar(&mut self, value: u32) {
            *self.bfar.address = value;
        }

        /// `FPCAR`.
        pub(crate) fn fpcar(&self) -> u32 {
            *self.fpcar.address << 3
        }

        /// Stores `value` in `FPCAR` (bits [2:0] RES0).
        pub(crate) fn write_fpcar(&mut self, value: u32) {
            *self.fpcar.address = value >> 3;
        }

        /// The `FPSCR` value a new FP context starts with (`ExecuteFPCheck`): `FPDSCR`'s AHP, DN, FZ and `RMode`,
        /// which sit at the same bits of both registers.
        pub(crate) fn fpdscr(&self) -> u32 {
            u32::from(*self.fpdscr.rmode) << 22
                | u32::from(*self.fpdscr.fz) << 24
                | u32::from(*self.fpdscr.dn) << 25
                | u32::from(*self.fpdscr.ahp) << 26
        }

        /// `DEMCR.MON_EN`: debug events may pend the `DebugMonitor`.
        pub(crate) fn mon_en(&self) -> bool {
            *self.demcr.mon_en
        }

        /// `DEMCR.MON_STEP`: `DebugMonitor` stepping.
        pub(crate) fn mon_step(&self) -> bool {
            *self.demcr.mon_step
        }

        /// `DEMCR.TRCENA`: the DWT is enabled.
        pub(crate) fn trcena(&self) -> bool {
            *self.demcr.trcena
        }

        /// The `DEMCR` enable of the vector catch `catch`.
        pub(crate) fn vector_catch_enabled(&self, catch: VectorCatch) -> bool {
            match catch {
                VectorCatch::CoreReset => *self.demcr.vc_corereset,
                VectorCatch::MemManage => *self.demcr.vc_mmerr,
                VectorCatch::NoCoprocessor => *self.demcr.vc_nocperr,
                VectorCatch::Check => *self.demcr.vc_chkerr,
                VectorCatch::State => *self.demcr.vc_staterr,
                VectorCatch::BusFault => *self.demcr.vc_buserr,
                VectorCatch::Interrupt => *self.demcr.vc_interr,
                VectorCatch::HardFault => *self.demcr.vc_harderr,
            }
        }

        /// `DCRDR`.
        pub(crate) fn dcrdr(&self) -> u32 {
            *self.dcrdr.dbgtmp
        }

        /// Stores `value` in `DCRDR`.
        pub(crate) fn write_dcrdr(&mut self, value: u32) {
            *self.dcrdr.dbgtmp = value;
        }

        /// `MPU_RNR`.
        pub(crate) fn mpu_rnr(&self) -> u32 {
            u32::from(*self.mpu_rnr.region)
        }

        /// `SYST_CSR.ENABLE`: the counter counts.
        pub(crate) fn syst_enable(&self) -> bool {
            *self.syst_csr.enable
        }

        /// `SYST_CSR.TICKINT`: a count to 0 pends `SysTick`.
        pub(crate) fn tickint(&self) -> bool {
            *self.syst_csr.tickint
        }

        /// `SYST_CSR.CLKSOURCE`: the counter counts the processor clock, not the reference clock.
        pub(crate) fn syst_clksource(&self) -> bool {
            *self.syst_csr.clksource
        }

        /// `SYST_RVR`.
        pub(crate) fn syst_rvr(&self) -> u32 {
            *self.syst_rvr.reload
        }

        /// `DWT_CTRL.CYCCNTENA`.
        pub(crate) fn cyccntena(&self) -> bool {
            *self.dwt_ctrl.cyccntena
        }

        /// `FP_CTRL.ENABLE`.
        pub(crate) fn fpb_enabled(&self) -> bool {
            *self.fp_ctrl.enable
        }

        /// `FP_COMPn.BE`: comparator `n` is a breakpoint.
        pub(crate) fn fp_comp_enabled(&self, n: usize) -> bool {
            *self.fp_comp[n].be
        }

        /// The address comparator `n` matches: `FP_COMPn.BPADDR` holds its bits [31:1].
        pub(crate) fn fp_comp_address(&self, n: usize) -> u32 {
            *self.fp_comp[n].bpaddr << 1
        }
    }

    /// The run state, the mode and privilege.
    impl Model {
        /// The rarely changing state translated code depends on (core-machine.md "Translation inputs"): `EPSR.T` and
        /// the `CCR` trap enables. Every change ends the block (a `CCR` write is a core-window write, the branch to Arm
        /// state a helper that may make work due) or happens outside a run (exception entry and return), so the JIT
        /// compares it once per run. `EPSR.T` is in the guest registers `regs`.
        fn translation_config(&self, regs: &CortexMRegisters) -> Config {
            Config {
                thumb: regs.t != 0,
                unalign_trp: *self.ccr.unalign_trp,
                div_0_trp: *self.ccr.div_0_trp,
                stack_limits: *self.stack_limits,
            }
        }

        /// The state the next translated block is entered in beyond the PC (core-machine.md "Translation inputs"):
        /// ITSTATE of the guest registers `regs`.
        const fn entry_state(regs: &CortexMRegisters) -> ItState {
            ItState::new(regs.it)
        }

        #[inline]
        pub(crate) fn mode(&self) -> Mode {
            self.exc.mode()
        }

        /// `CurrentModeIsPrivileged()` [DDI0553 rB.z §E2.1.82 p.1951] with the guest registers `regs`: the privilege
        /// of the core's accesses.
        #[inline]
        fn privileged(&self, regs: &CortexMRegisters) -> bool {
            privileged_in(self.mode(), regs.control())
        }

        /// Records a wait instruction: WFE consumes a set event register, otherwise the core sleeps
        /// [DDI0553 rB.z §B2.1.1 p.63] [DDI0553 rB.z §B2.1.2 p.64].
        fn wait(&mut self, w: WaitFor) {
            if w == WaitFor::Event && *self.event {
                *self.event = false;
            } else {
                *self.run = Run::Sleeping(w);
            }
        }

        /// Ends a sleep on a wakeup condition: WFI on an exception that would preempt with PRIMASK taken as 0, WFE
        /// also on the event register or a preempting exception [DDI0553 rB.z §B2.1.1 p.63]
        /// [DDI0553 rB.z §B2.1.2 p.64].
        fn wake(&mut self) {
            let woken = match *self.run {
                Run::Sleeping(WaitFor::Interrupt) => {
                    self.pending_priority() < self.execution_priority_without_primask()
                }
                Run::Sleeping(WaitFor::Event) => {
                    let event = *self.event;
                    *self.event = false;
                    event || self.pending_exception().is_some()
                }
                Run::Running | Run::LockedUp | Run::Halted => false,
            };
            if woken {
                *self.run = Run::Running;
            }
        }

        /// An interrupt going from inactive to pending is a wakeup event when `SCR.SEVONPEND` is set
        /// [DDI0553 rB.z §B2.1.1 p.63].
        fn note_pend_events(&mut self) {
            if self.take_pended() && self.sevonpend() {
                *self.event = true;
            }
        }

        /// Whether the core is held off: unpowered, or held in reset by its asserted reset line (power-and-reset.md
        /// "The core"). Read from the inputs, not kept in `run`: a release in the instant of the reset's reaction
        /// joins again without a reaction of its own (model.md "Reset"), and still ends the hold.
        fn held(&self) -> bool {
            !self.power.is_on() || self.reset.is_asserted()
        }

        /// Whether nothing is due after an event's own effect without an exception return (the fast path of
        /// `on_event`, core-model.md "Concepts"): running (no wakeup or lockup to leave), no pending exception that
        /// preempts (`C_MASKINTS` folded in), no halt request and no step. The slow path would then only take the
        /// record of having left Debug state.
        fn nothing_due(&self) -> bool {
            *self.run == Run::Running
                && self.pending_exception().is_none()
                && self.dcb.halt.is_none()
                && !self.stepping()
        }
    }

    /// The privilege of `mode` with `CONTROL` = `control`: Handler mode, or Thread mode with nPRIV 0
    /// [DDI0553 rB.z §E2.1.82 p.1951].
    #[inline]
    fn privileged_in(mode: Mode, control: u8) -> bool {
        mode != Mode::Thread || control & NPRIV == 0
    }

    /// The core with its guest registers (core-machine.md "Registers in place"): what `on_event` (exception entry
    /// and return, the reset sequence), the helpers of translated code and the debugger's register transfer run on.
    /// The core's register methods, timelines and reactions have the core alone, so they cannot reach the guest
    /// registers. Derefs to the core.
    pub(crate) struct Pe<'a> {
        core: &'a mut Model,
        pub(crate) regs: &'a mut CortexMRegisters,
    }

    impl Deref for Pe<'_> {
        type Target = Model;

        fn deref(&self) -> &Model {
            self.core
        }
    }

    impl DerefMut for Pe<'_> {
        fn deref_mut(&mut self) -> &mut Model {
            self.core
        }
    }

    impl<'a> Pe<'a> {
        /// `core` with its guest registers `regs`.
        const fn new(core: &'a mut Model, regs: &'a mut CortexMRegisters) -> Self {
            Self { core, regs }
        }

        /// Executes a helper call of translated code: `MRS`, `MSR`, `CPS`, `SEV`, an interworking branch to Arm
        /// state, a trap on a run-time condition, the FP check (its lazy preservation stores go to `bus`, its
        /// warning to `fx`) or a pure soft-float operation. Argument layouts: [`Helper`]. The machine ends the block
        /// after every helper that may make work due (`Helper::may_make_work_due`: not after `MRS`, `CPSID`, the
        /// trap, the FP helpers), for example after `SEV` (an output) and the branch to Arm state (`EPSR.T` is part
        /// of the translation configuration).
        ///
        /// # Errors
        /// The trap a [`Helper::Trap`] call raises, or NOCP and [`Trap::Abandoned`] of [`Helper::FpCheck`] (the
        /// machine hands it to `on_event` as `CoreEvent::Trap`).
        fn helper(
            &mut self,
            fx: &mut Effects<'_>,
            HelperCall { id, args }: HelperCall<'_, Helper>,
            bus: &mut dyn CoreBus,
        ) -> Result<u64, Trap> {
            let arg = |i: usize| {
                #[expect(
                    clippy::expect_used,
                    reason = "invariant-not-enforced: helper-arity (the front-end calls each helper with the \
                              arguments its `Helper` variant lists)"
                )]
                let arg = args.get(i).expect("an argument the helper's layout lists");
                *arg
            };
            let byte = |x: u64| {
                let [low, ..] = x.to_le_bytes();
                low
            };
            let word = |x: u64| {
                let [b0, b1, b2, b3, ..] = x.to_le_bytes();
                u32::from_le_bytes([b0, b1, b2, b3])
            };
            match id {
                Helper::ReadSpecial => return Ok(u64::from(self.mrs(byte(arg(0))))),
                Helper::WriteSpecial => self.msr(byte(arg(0)), byte(arg(0) >> 8), word(arg(1))),
                Helper::ChangeProcessorState => {
                    let bits = arg(0);
                    self.cps(bits & 1 != 0, bits & 2 != 0, bits & 4 != 0);
                }
                Helper::SendEvent => {
                    *self.event = true;
                    self.txev.push(());
                }
                Helper::ArmStateBranch => {
                    self.regs.t = 0;
                }
                Helper::Trap => return Err(Trap::of_helper_call(arg(0))),
                Helper::FpCheck => self.fp_check(fx, FpCheckKind::of_arg(arg(0)), bus)?,
                Helper::StackCheck => self.stack_check(word(arg(0)))?,
                Helper::Fp(op) => return Ok(op.eval(args)),
            }
            Ok(0)
        }

        /// [`Helper::StackCheck`]: `ViolatesSPLim(_SP, value)` for a new SP value below the active limit (translated
        /// code calls it only then) [DDI0553 rB.z §E2.1.356 p.2067]. A violation is STKOF; the limit is ignored at
        /// negative priority with `CCR.STKOFHFNMIGN`.
        ///
        /// # Errors
        /// [`UsageFault::StackOverflow`], raised by `on_event` as the instruction's fault.
        fn stack_check(&self, value: u32) -> Result<(), Trap> {
            if self.violates_limit(self.current_stack(), value) {
                Err(Trap::Usage(UsageFault::StackOverflow))
            } else {
                Ok(())
            }
        }

        // ------------------------------------------------------------ privilege, stacks

        /// `CurrentModeIsPrivileged()` [DDI0553 rB.z §E2.1.82 p.1951].
        pub(crate) fn privileged(&self) -> bool {
            self.privileged_in(self.mode())
        }

        /// The privilege of `mode` with the current `CONTROL.nPRIV` [DDI0553 rB.z §E2.1.82 p.1951].
        pub(crate) fn privileged_in(&self, mode: Mode) -> bool {
            privileged_in(mode, self.regs.control())
        }

        /// The stack pointer `mode` uses with the current `CONTROL.SPSEL` [DDI0553 rB.z §E2.1.277 p.2036].
        pub(crate) fn stack_for(&self, mode: Mode) -> Stack {
            self.regs.stack_of(mode)
        }

        /// `LookUpSP()`.
        pub(crate) fn current_stack(&self) -> Stack {
            self.stack_for(self.mode())
        }

        /// `_SP(spreg)`.
        pub(crate) fn sp(&self, which: Stack) -> u32 {
            if which == self.current_stack() {
                self.regs.r[13]
            } else {
                self.regs.sp_inactive
            }
        }

        /// Stores a stack pointer value (bits [1:0] cleared) without a limit check.
        pub(crate) fn set_sp(&mut self, which: Stack, value: u32) {
            let value = value & !3;
            if which == self.current_stack() {
                self.regs.r[13] = value;
            } else {
                self.regs.sp_inactive = value;
            }
        }

        /// Changes the mode. The register block swaps the stack pointers, rewrites `splim` and clears `fp_ready`
        /// (fp-and-stack-limit.md "Concepts").
        pub(crate) fn set_mode(&mut self, mode: Mode) {
            let from = self.mode();
            self.exc.set_mode(mode);
            self.regs.change_mode(from, mode);
        }

        /// Sets the CONTROL bits in `bits` to `on` (as [`Pe::set_mode`]).
        pub(crate) fn set_control(&mut self, bits: u8, on: bool) {
            let mode = self.mode();
            self.regs.change_control(mode, bits, on);
        }

        pub(crate) fn fpca(&self) -> bool {
            self.spec.fpu() && self.regs.control() & FPCA != 0
        }

        /// The stack limit of `which` [DDI0553 rB.z §E2.1.278 p.2036].
        pub(crate) fn limit(&self, which: Stack) -> u32 {
            match which {
                Stack::Main => self.regs.msplim(),
                Stack::Process => self.regs.psplim(),
            }
        }

        /// Writes `MSPLIM` or `PSPLIM` (bits [2:0] RES0) [DDI0553 rB.z §D1.2.99 p.1633]: the register, the limit of
        /// the active stack (`splim`) and, for a non-zero value, the sticky `stack_limits`: a change that adds the
        /// stack limit checks to translated code (fp-and-stack-limit.md "Stack limits"). All writers (MSR, the
        /// debugger's DCRSR) come through here.
        pub(crate) fn set_limit(&mut self, which: Stack, value: u32) {
            let value = value & !7;
            *self.stack_limits |= value != 0;
            self.regs.write_limit(which, value, self.mode());
        }

        /// `IsReqExcPriNeg()`: NMI or `HardFault` active, or FAULTMASK set [DDI0553 rB.z §E2.1.262 p.2032].
        pub(crate) fn req_exc_pri_neg(&self) -> bool {
            self.exc.is_active(ExcNum::NMI)
                || self.exc.is_active(ExcNum::HARD_FAULT)
                || self.regs.masks().faultmask
        }

        /// `ViolatesSPLim(spreg, value)` [DDI0553 rB.z §E2.1.432 p.2093].
        pub(crate) fn violates_limit(&self, which: Stack, value: u32) -> bool {
            value < self.limit_floor(which)
        }

        /// The lowest value of `which` that does not violate its limit: the limit, or 0 where the limit is ignored
        /// (`IsReqExcPriNeg()` with `CCR.STKOFHFNMIGN`) [DDI0553 rB.z §E2.1.432 p.2093].
        pub(crate) fn limit_floor(&self, which: Stack) -> u32 {
            let ignored = self.req_exc_pri_neg() && self.stkofhfnmign();
            if ignored { 0 } else { self.limit(which) }
        }

        /// Writes PRIMASK, FAULTMASK and BASEPRI and the core's copy `masks`, which the execution priority reads
        /// ([`CortexMRegisters::set_masks`]): `MSR`, `CPS`, the deactivation at an exception return, the reset
        /// sequence, and a debugger's `DCRSR` transfer.
        pub(crate) fn set_masks(&mut self, masks: Masks) {
            self.regs.set_masks(masks, &mut self.core.masks);
        }

        /// Sets (`on`) or clears the `FPCCR` bit `flag` (hardware-side) and clears `fp_ready`, which its condition
        /// reads (`LSPACT`, `ASPEN`): every hardware write of `FPCCR` comes through here (and the guest's through its
        /// write method, which sets `fp_changed`), so no write path leaves `fp_ready` stale.
        pub(crate) fn set_fpccr_flag(&mut self, flag: FpccrUpdate, on: bool) {
            self.regs.clear_fp_ready();
            self.core.assign_fpccr(flag, on);
        }

        // ------------------------------------------------------------ events

        /// The event's own effect; returns a pended exception return.
        fn handle_event(&mut self, ev: CoreEvent<Trap>, bus: &mut dyn CoreBus) -> Option<u32> {
            match ev {
                CoreEvent::Pending | CoreEvent::Ran => {}
                CoreEvent::Trap(Trap::Svc) => self.call_supervisor(),
                CoreEvent::Trap(Trap::Bkpt(_)) => self.breakpoint_instruction(),
                CoreEvent::Trap(Trap::Undefined) => self.raise_undefined(),
                CoreEvent::Trap(Trap::Usage(cause)) => self.raise_usage(cause),
                CoreEvent::Trap(Trap::Abandoned) => self.abandoned(),
                CoreEvent::BusFault(fault) => self.raise_bus_fault(fault, bus),
                CoreEvent::IndirectBranch {
                    target,
                    stop_cycles,
                } => return self.branch_return(target, stop_cycles),
                CoreEvent::Wait(w) => self.wait(w),
                CoreEvent::Breakpoint(_) => self.fpb_event(),
            }
            None
        }

        /// Lockup ends when an exception (NMI) moved the program counter away from the lockup address
        /// [DDI0553 rB.z §E2.1.407 p.2083].
        fn leave_lockup(&mut self) {
            if *self.run == Run::LockedUp && self.regs.r[15] != LOCKUP_PC {
                *self.run = Run::Running;
            }
        }

        /// Nothing happens while off or halted. The interrupt lines still high since a rise pend first (the level at
        /// the step, [`Model::pend_open_lines`]). A pending reset sequence runs next (`TakeReset`, with the core's own
        /// `VTOR`), which replaces the event by `Pending` (nothing ran since) and ends the call if the reset vector
        /// catch halted the core; what is due then (an interrupt enabled and pending before the reset sequence ran,
        /// a halt request) is taken before the reset handler's first instruction. Then: the event's own effect and
        /// the `SEVONPEND` event latch; if then nothing is due (`nothing_due`), that is all. Else: a wakeup,
        /// `HandleExceptionTransitions` [DDI0553 rB.z §E2.1.196 p.2011-2013] (a pended exception return, then the
        /// highest-priority pending exception if it preempts), then the debug events in `TopLevel` order (step,
        /// vector catch; a step completes only after instructions ran, not on `Pending`, or with an exception taken)
        /// and entry to Debug state. Returns the exception processing cycles spent (`approx:m4`, see `exception`);
        /// the reset sequence counts none. Before all that, a CPACR or FPCCR write since the last call clears
        /// `fp_ready` (`fp_changed`).
        fn on_event(&mut self, ev: CoreEvent<Trap>, bus: &mut dyn CoreBus) -> Cycles {
            if *self.fp_changed {
                *self.fp_changed = false;
                self.regs.clear_fp_ready();
            }
            self.handle(ev, bus)
        }

        /// [`Pe::on_event`] after a stale `fp_ready` was cleared.
        fn handle(&mut self, ev: CoreEvent<Trap>, bus: &mut dyn CoreBus) -> Cycles {
            if self.held() || *self.run == Run::Halted {
                return Cycles::ZERO;
            }
            self.pend_open_lines();
            let ev = if *self.reset_pending {
                self.take_reset(bus);
                if *self.run == Run::Halted {
                    return Cycles::ZERO;
                }
                CoreEvent::Pending
            } else {
                ev
            };
            let pending_return = self.handle_event(ev, bus);
            self.note_pend_events();
            if pending_return.is_none() && self.nothing_due() {
                self.dcb.resumed = false;
                return Cycles::ZERO;
            }
            *self.spent = 0;
            self.wake();
            let allowed = self.take_stepping_allowed(!matches!(ev, CoreEvent::Pending));
            let taken = self.handle_exception_transitions(pending_return, bus);
            self.debug_events(
                if taken { SteppingAllowed::ALL } else { allowed },
                taken,
                bus,
            );
            self.leave_lockup();
            let spent = *self.spent;
            *self.spent = 0;
            Cycles::new(spent)
        }
    }

    impl CoreModel for Model {
        type Registers = CortexMRegisters;
        type Trap = Trap;
        const LAYOUT: &'static LayoutOf<CortexMRegisters> = LAYOUT;

        #[inline]
        fn run_mode(&self) -> RunMode {
            if self.held() {
                return RunMode::Off;
            }
            match *self.run {
                Run::Running if self.stepping() => RunMode::Stepping,
                Run::Running => RunMode::Running,
                Run::Sleeping(w) => RunMode::Sleeping(w),
                Run::LockedUp => RunMode::LockedUp,
                Run::Halted => RunMode::Halted,
            }
        }
    }
}

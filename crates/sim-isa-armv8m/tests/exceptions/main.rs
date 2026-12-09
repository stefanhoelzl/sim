//! The author's tests of synchronous exceptions (specs/planned/exceptions/synchronous-exceptions.md, "Tests that decide
//! done"): each exception kind's entry, escalation and lockup, the return and its INVPC, the `EXC_RETURN` values taken as
//! addresses, SPREALIGN, a vector with bit 0 clear, a raise in an IT block, DEBUGEVT, the cost classes, and the engine's
//! side: the exception block after a flush, raises and returns with no exit to Rust, and a steady state that allocates
//! nothing. Every expected value is worked out by hand from the pseudocode of DDI0553 rB.z, the rule cited at its test,
//! never taken from a run of the code. Each core starts from `TakeReset` [DDI0553 rB.z §E2.1.402 p.2080-2081]: every
//! fault enable and priority 0, so every fault escalates to `HardFault`. The instruction encodings are T32's
//! [DDI0553 rB.z §C2.4].

#![expect(
    clippy::expect_used,
    reason = "test helpers: a fixture that fails to build fails its test"
)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
use sim_test_support as _;

use sim::memory::{Bus, Chip, Shape, Target, Width};
use sim::time::{Clock, CycleCount, Cycles1, Freq, Instant};
use sim::{Budget, CoreState, Transfers};
use sim_engine::{Core, Translator};
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, CostClass, PriorityBits, Stop};
use sim_model_bench::memory::{Flash, Ram};
use sim_model_cortex_m::unpredictable::m33;

/// The flash: the vector table at its start, VTOR's reset value; the code at `CODE`; handler `n` at `handler(n)`.
const FLASH: u32 = 0x0800_0000;
const FLASH_SIZE: u32 = 0x1000;
const CODE: u32 = FLASH + 0x100;
const HANDLERS: u32 = FLASH + 0x200;
/// The RAM, and the two stacks in it.
const RAM: u32 = 0x2000_0000;
const RAM_SIZE: u32 = 0x1_0000;
const MSP: u32 = RAM + 0x8000;
const PSP: u32 = RAM + 0x4000;

/// The exception numbers [DDI0553 rB.z §B3.9 p.80].
const HARD_FAULT: u32 = 3;
const USAGE_FAULT: u32 = 6;
const SV_CALL: u32 = 11;

/// CFSR's bits: UFSR at 31:16, BFSR at 15:8, MMFSR at 7:0 [DDI0553 rB.z §D1.2.11 p.1477]: UNDEFINSTR, INVSTATE, INVPC,
/// NOCP, UNALIGNED [§D1.2.270 p.1897-1899]; IBUSERR, PRECISERR, BFARVALID [§D1.2.7 p.1467-1469]; IACCVIOL [§D1.2.167
/// p.1741].
const UNDEFINSTR: u32 = 1 << 16;
const INVSTATE: u32 = 1 << 17;
const INVPC: u32 = 1 << 18;
const NOCP: u32 = 1 << 19;
const UNALIGNED: u32 = 1 << 24;
const IBUSERR: u32 = 1 << 8;
const PRECISERR: u32 = 1 << 9;
const BFARVALID: u32 = 1 << 15;
const IACCVIOL: u32 = 1;
/// HFSR's DEBUGEVT and FORCED [DDI0553 rB.z §D1.2.123 p.1671].
const DEBUGEVT: u32 = 1 << 31;
const FORCED: u32 = 1 << 30;
/// The xPSR's T and SPREALIGN bits [DDI0553 rB.z §D1.2.221 p.1817-1818].
const T: u32 = 1 << 24;
const SPREALIGN: u32 = 1 << 9;
/// The `EXC_RETURN` values without the Security Extension, from Thread mode on the main stack, on the process stack,
/// and from Handler mode (specs/hardware/cortex-m33/ref/tzen0.md, section 2).
const THREAD_MSP: u32 = 0xFFFF_FFB8;
const THREAD_PSP: u32 = 0xFFFF_FFBC;
const HANDLER: u32 = 0xFFFF_FFB0;
/// The pc of a locked-up core [DDI0553 rB.z §B3.33 p.146].
const LOCKUP: u32 = 0xEFFF_FFFE;

/// The halfwords of the instructions the tests use.
const BKPT: u16 = 0xBE00;
const SVC: u16 = 0xDF00;
const UDF: u16 = 0xDE00;
const BX_LR: u16 = 0x4770;
const BX_R0: u16 = 0x4700;
/// `BLX r0` (T1 [DDI0553 rB.z §C2.4.27 p.581]).
const BLX_R0: u16 = 0x4780;
/// `MOV pc, r0` (T1, `BranchWritePC` [DDI0553 rB.z §C2.4.92 p.700]).
const MOV_PC_R0: u16 = 0x4687;
/// `B .` (T2): a loop on itself.
const LOOP: u16 = 0xE7FE;

/// The test's cycles of each class: distinct ones for the classes a test sums, 1 for the others.
fn cost(class: CostClass) -> Cycles1 {
    let cycles = match class {
        CostClass::Exception => 3,
        CostClass::ExceptionEntry => 12,
        CostClass::ExceptionReturn => 10,
        CostClass::Refill => 2,
        _ => 1,
    };
    Cycles1::new(cycles).expect("a nonzero cost")
}

/// The test chip's memories.
#[derive(Clone, Debug, PartialEq)]
struct Memories {
    flash: Flash<FLASH_SIZE>,
    ram: Ram<RAM_SIZE>,
}

impl Chip for Memories {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<Flash<FLASH_SIZE>>(),
            read: |m, view, access| sim::memory::read(&mut m.flash, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.flash, view, access, value),
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<RAM_SIZE>>(),
            read: |m, view, access| sim::memory::read(&mut m.ram, view, access),
            write: |m, view, access, value| sim::memory::write(&mut m.ram, view, access, value),
        },
    ];
}

/// The address of the handler of exception `n`.
const fn handler(n: u32) -> u32 {
    HANDLERS + 4 * n
}

/// A machine: the core and its translator, and the cycles it ran.
struct Machine {
    core: Core<Armv8m, Bus<Memories>>,
    translator: Translator<Armv8m, Memories>,
    cycles: u64,
}

/// The parts of a machine's flash.
#[derive(Clone, Copy)]
struct Flashed<'a> {
    /// The code at `CODE`.
    code: &'a [u16],
    /// The handlers that aren't a BKPT, with their exception numbers.
    handlers: &'a [(u32, &'a [u16])],
    /// Whether halting debug is enabled, so that the handlers' BKPT halts.
    halting_debug: bool,
}

impl Flashed<'_> {
    /// A machine after `TakeReset`: `SP_main` `MSP`, the pc `CODE`, every vector `n` from 2 to 15 `handler(n)` with bit 0
    /// set, each handler a BKPT but those given.
    fn machine(self) -> Machine {
        let mut flash = vec![0_u8; FLASH_SIZE as usize];
        let mut put = |addr: u32, bytes: &[u8]| {
            let at = (addr - FLASH) as usize;
            flash[at..at + bytes.len()].copy_from_slice(bytes);
        };
        put(FLASH, &MSP.to_le_bytes());
        put(FLASH + 4, &(CODE | 1).to_le_bytes());
        for n in 2..16 {
            put(FLASH + 4 * n, &(handler(n) | 1).to_le_bytes());
            put(handler(n), &BKPT.to_le_bytes());
        }
        for &(n, code) in self.handlers {
            put(handler(n), &halfwords(code));
        }
        put(CODE, &halfwords(self.code));
        let mut bus = Bus::new(Memories {
            flash: Flash,
            ram: Ram,
        });
        bus.view_mut(FLASH)
            .expect("the flash has a view")
            .copy_from_slice(&flash);
        let priority_bits = PriorityBits::new(4).expect("4 priority bits are valid");
        let config = Armv8mConfig {
            priority_bits,
            dsp: true,
        };
        let mut isa = Armv8m::new(config, cost)
            .expect("the test's costs fit a charge")
            .with_unpredictable(m33);
        isa.reset(&bus, FLASH, self.halting_debug);
        Machine {
            core: Core::new(isa, bus),
            translator: Translator::new().expect("the translator builds"),
            cycles: 0,
        }
    }
}

/// The bytes of `code`, little-endian halfwords.
fn halfwords(code: &[u16]) -> Vec<u8> {
    code.iter().flat_map(|h| h.to_le_bytes()).collect()
}

/// A machine with `code` and `handlers`, halting debug enabled.
fn machine(code: &[u16], handlers: &[(u32, &[u16])]) -> Machine {
    Flashed {
        code,
        handlers,
        halting_debug: true,
    }
    .machine()
}

impl Machine {
    /// The state, through the `testing` seam.
    fn state(&self) -> &Armv8mState {
        self.core.isa().state()
    }

    /// The state, to set it.
    fn state_mut(&mut self) -> &mut Armv8mState {
        self.core.isa_mut().state_mut()
    }

    /// Runs the core for `cycles` at 160 MHz from the cycles it ran.
    fn run(&mut self, cycles: u64) -> CoreState<Stop> {
        let clock = Clock::new(Freq::from_hz(160_000_000).expect("a nonzero frequency"))
            .expect("a clock at 160 MHz");
        let start = clock
            .after(Instant::from_ps(0), CycleCount::new(self.cycles))
            .expect("an instant");
        let budget = Budget {
            start,
            clock,
            cycles: CycleCount::new(cycles),
        };
        let progress = self.translator.run(&mut self.core, budget);
        self.cycles += progress.cycles.get();
        progress.core
    }

    /// Runs the core until it halts, at most 10 000 cycles; the pc it halted at.
    fn halt(&mut self) -> u32 {
        let end = self.run(10_000);
        let pc = match end {
            CoreState::Stopped { pc, .. } => pc,
            CoreState::Running => 0,
        };
        let halted = CoreState::Stopped {
            stop: Stop::Halted,
            pc,
        };
        assert_eq!(end, halted, "a halt");
        pc
    }

    /// The word at `addr`.
    fn word(&self, addr: u32) -> u32 {
        let mut bus = self.core.bus().clone();
        Transfers::split(addr, Width::W32)
            .read(&mut |t| bus.read(t, || Instant::from_ps(0)).map(|(v, _)| v))
            .expect("the word reads")
    }

    /// Writes `value` at `addr` of the flash or the RAM, through the bus's views, outside a run.
    fn set_word(&mut self, addr: u32, value: u32) {
        let base = if addr >= RAM { RAM } else { FLASH };
        let view = self.core.bus_mut().view_mut(base).expect("a view");
        let at = (addr - base) as usize;
        view[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    /// The 8 words of the frame at `at`: R0 to R3, R12, LR, the return address, and RETPSR [DDI0553 rB.z §E2.1.335
    /// p.2061 lines 32-41].
    fn frame(&self, at: u32) -> [u32; 8] {
        core::array::from_fn(|k| self.word(at + 4 * u32::try_from(k).expect("a frame word")))
    }

    /// The exception state: IPSR, the active bits, the pending bits, CFSR, and HFSR.
    fn taken(&self) -> (u32, u32, u32, u32, u32) {
        let s = self.state();
        (s.ipsr, s.active, s.pending, s.cfsr, s.hfsr)
    }
}

/// SVC from Thread mode on the main stack, no mask, no exception active: `CallSupervisor` [§E2.1.38 p.1939] creates
/// `SVCall`, which doesn't escalate: its priority 0 is above the execution priority 256 [§E2.1.117 p.1969-1970, §E2.1.128
/// p.1978]. `PushStack` [§E2.1.335 p.2061-2062]: the frame at (SP - 0x20) AND NOT 4, R0 to R3, R12, LR, the return
/// address, the next instruction's for SVC [§B3.18 p.105], and RETPSR, the xPSR with SPREALIGN 0; `EXC_RETURN` 0xFFFFFFB8
/// (Mode 1, SPSEL 0). `ExceptionTaken` [§E2.1.122 p.1973-1974]: LR, the vector at VTOR + 4 x 11 [§E2.1.426 p.2091],
/// IPSR 11, `SVCall` active and not pending, the monitor open, the event register set [§E2.1.16 p.1932-1933].
#[test]
fn svc_from_thread_mode_enters_its_handler_with_its_frame_on_the_main_stack() {
    // MOVS r0, #1; MOVS r1, #2; MOVS r2, #3; MOVS r3, #4; SVC #0: the SVC at CODE + 8.
    let mut m = machine(&[0x2001, 0x2102, 0x2203, 0x2304, SVC, BKPT], &[]);
    let s = m.state_mut();
    (s.r[12], s.lr, s.c, s.v, s.q, s.ge) = (0x1212, 0x0800_0F01, 1, 1, 1, 0xA);
    (s.exclusive, s.event) = (1, 0);
    assert_eq!(m.halt(), handler(SV_CALL));
    let frame = MSP - 0x20;
    // N 0, Z 0 after MOVS of 4; C, V, Q 1 (bits 29 to 27), T, GE 0xA (19:16), IPSR 0.
    let retpsr = 0x3800_0000 | T | 0xA << 16;
    assert_eq!(
        m.frame(frame),
        [1, 2, 3, 4, 0x1212, 0x0800_0F01, CODE + 10, retpsr]
    );
    let s = m.state();
    assert_eq!(
        (s.sp, s.lr, s.control, s.itstate),
        (frame, THREAD_MSP, 0, 0)
    );
    assert_eq!((s.exclusive, s.event, s.t), (0, 1, 1));
    assert_eq!(m.taken(), (SV_CALL, 1 << SV_CALL, 0, 0, 0));
}

/// SVC from Thread mode on the process stack: `PushStack` stacks on the active stack, the process one [§E2.1.335 p.2061
/// line 23]; `EXC_RETURN.SPSEL` is CONTROL.SPSEL, 1: 0xFFFFFFBC [§E2.1.122 p.1973 lines 33-36]; `ActivateException`
/// clears CONTROL.SPSEL and keeps nPRIV [§E2.1.16 p.1932-1933 lines 20-22], so the handler runs on the main stack.
#[test]
fn svc_on_the_process_stack_stacks_there_and_the_handler_runs_on_the_main_stack() {
    let mut m = machine(&[SVC, BKPT], &[]);
    let s = m.state_mut();
    (s.control, s.sp, s.other_sp) = (0b11, PSP, MSP);
    assert_eq!(m.halt(), handler(SV_CALL));
    let s = m.state();
    assert_eq!(
        (s.sp, s.other_sp, s.lr, s.control),
        (MSP, PSP - 0x20, THREAD_PSP, 0b01)
    );
    assert_eq!(m.frame(PSP - 0x20)[6], CODE + 2);
}

/// The return by `BX LR` from the SVC handler: `BXWritePC` in Handler mode with the prefix 0xFF is an exception return
/// [§E2.1.34 p.1937, §E2.1.263 p.2033]; `ExceptionReturn` [§E2.1.121 p.1972-1973]: `SVCall` is active, `DeActivate` clears
/// it [§E2.1.91 p.1953-1954]; `PopStack` [§E2.1.330 p.2056-2058] restores R0 to R3, R12, LR, the flags from RETPSR, IPSR
/// 0, SP past the frame, and branches to the return address. The cycles: MOVS 1, SVC 3 (`Exception`), the entry 12, the
/// handler's two MOVS 2, BX 1 + 2, the return 10, BKPT 3.
#[test]
fn a_return_from_handler_mode_restores_the_frame_and_charges_its_cost_classes() {
    // MOVS r0, #1; SVC; BKPT. The handler: MOVS r0, #0 (Z 1); MOVS r1, #9; BX LR.
    let mut m = machine(&[0x2001, SVC, BKPT], &[(SV_CALL, &[0x2000, 0x2109, BX_LR])]);
    let s = m.state_mut();
    (s.r[1], s.lr) = (0x11, 0x0800_0F01);
    assert_eq!(m.halt(), CODE + 4);
    let s = m.state();
    assert_eq!((s.r[0], s.r[1], s.lr, s.sp), (1, 0x11, 0x0800_0F01, MSP));
    assert_eq!((s.z, s.ipsr, s.active, s.control), (0, 0, 0, 0));
    assert_eq!(m.cycles, 1 + 3 + 12 + 2 + 3 + 10 + 3);
}

/// The return to the process stack: `EXC_RETURN` 0xFFFFFFBC sets CONTROL.SPSEL [§E2.1.121 p.1972 line 22], `PopStack`
/// pops from the process stack, Thread mode with SPSEL 1 [§E2.1.330 p.2056 lines 12-15], and consumes it.
#[test]
fn a_return_to_the_process_stack_pops_it_and_selects_it() {
    let mut m = machine(&[SVC, BKPT], &[(SV_CALL, &[BX_LR])]);
    let s = m.state_mut();
    (s.control, s.sp, s.other_sp) = (0b10, PSP, MSP);
    assert_eq!(m.halt(), CODE + 2);
    let s = m.state();
    assert_eq!((s.sp, s.other_sp, s.control, s.ipsr), (PSP, MSP, 0b10, 0));
}

/// The return by POP {pc}: `LoadWritePC` in Handler mode returns as `BranchReturn` does [§E2.1.272 p.2035 line 15], and
/// the POP writes SP back before the return pops the frame [§E2.1.196 p.2012 lines 8-10]. The handler: PUSH {lr}, which
/// stacks the `EXC_RETURN` value at the frame less 4; MOVS r0, #9; POP {pc}, which leaves SP at the frame, so the return
/// pops it: R0 restored, SP above it.
#[test]
fn a_return_by_pop_writes_sp_back_before_it_pops_the_frame() {
    let mut m = machine(&[SVC, BKPT], &[(SV_CALL, &[0xB500, 0x2009, 0xBD00])]);
    m.state_mut().r[0] = 0x55;
    assert_eq!(m.halt(), CODE + 2);
    let s = m.state();
    assert_eq!((s.r[0], s.sp, s.ipsr, s.active), (0x55, MSP, 0, 0));
}

/// The returns by LDM r1, {r2, pc} (T2 [§C2.4.76 p.659]), the value the second word at r1, and LDR pc, \[r1\] (T3
/// [§C2.4.78 p.667]), the value the word at r1: `LoadWritePC` in Handler mode returns [§E2.1.272 p.2035 line 15], R1 and
/// R2 restored from the frame.
#[test]
fn a_return_by_ldm_or_ldr_into_the_pc_pops_the_frame() {
    let words = RAM + 0x100;
    for (code, r1) in [([0xE891, 0x8004], words), ([0xF8D1, 0xF000], words + 4)] {
        let mut m = machine(&[SVC, BKPT], &[(SV_CALL, &code)]);
        m.set_word(words, 0x22);
        m.set_word(words + 4, THREAD_MSP);
        let s = m.state_mut();
        (s.r[1], s.r[2]) = (r1, 0x77);
        assert_eq!(m.halt(), CODE + 2, "{code:x?}");
        let s = m.state();
        let restored = (s.r[1], s.r[2], s.sp, s.ipsr, s.active);
        assert_eq!(restored, (r1, 0x77, MSP, 0, 0), "{code:x?}");
    }
}

/// UDF raises UNDEFINSTR [§C2.4.259 p.971]: `CreateException(UsageFault)` with `USGFAULTENA` 0 can't pend, so it
/// escalates to `HardFault` [§E2.1.117 p.1969-1970, §E2.1.78 p.1950 lines 32-37]; `HandleException` sets HFSR.FORCED
/// [§E2.1.195 p.2011 lines 13-14]. The return address is the UDF's own [§B3.18 p.105]. The cycles: UDF 3, the entry 12,
/// the handler's BKPT 3.
#[test]
fn an_undefined_instruction_from_reset_escalates_to_hard_fault_forced() {
    let mut m = machine(&[UDF, BKPT], &[]);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(
        m.taken(),
        (HARD_FAULT, 1 << HARD_FAULT, 0, UNDEFINSTR, FORCED)
    );
    assert_eq!(
        m.frame(MSP - 0x20)[6..],
        [CODE, T],
        "the return address and RETPSR"
    );
    assert_eq!(m.state().lr, THREAD_MSP);
    assert_eq!(m.cycles, 3 + 12 + 3);
}

/// With SHCSR.USGFAULTENA set, `UsageFault` can pend, and its priority 0 is above the execution priority 256: it is
/// taken as itself, without FORCED [§E2.1.117 p.1969-1970].
#[test]
fn an_enabled_usage_fault_is_taken_as_itself() {
    let mut m = machine(&[UDF, BKPT], &[]);
    m.state_mut().shcsr = 1 << 18;
    assert_eq!(m.halt(), handler(USAGE_FAULT));
    assert_eq!(m.taken(), (USAGE_FAULT, 1 << USAGE_FAULT, 0, UNDEFINSTR, 0));
}

/// What a fault of `code`, with `setup` of the state, gives: the escalated `HardFault`'s CFSR and the frame's return
/// address.
fn fault_of(code: &[u16], setup: impl FnOnce(&mut Armv8mState)) -> (u32, u32, u32) {
    let mut m = machine(code, &[]);
    setup(m.state_mut());
    assert_eq!(m.halt(), handler(HARD_FAULT));
    let (ipsr, _, _, cfsr, hfsr) = m.taken();
    assert_eq!((ipsr, hfsr), (HARD_FAULT, FORCED));
    (cfsr, m.frame(MSP - 0x20)[6], m.frame(MSP - 0x20)[7])
}

/// NOCP: MCR p0, which no coprocessor answers [§D1.2.270 p.1898]; the return address the MCR's.
#[test]
fn a_coprocessor_instruction_takes_nocp() {
    assert_eq!(fault_of(&[0xEE00, 0x0010], |_| {}), (NOCP, CODE, T));
}

/// INVSTATE: BX to an even address clears EPSR.T [§E2.1.33 p.1937 line 15]; the instruction there raises INVSTATE
/// [§B3.5.2 p.75], its return address its own, `RETPSR.T` 0.
#[test]
fn a_branch_to_epsr_t_0_takes_invstate_at_its_target() {
    let target = CODE + 0x40;
    let fault = fault_of(&[BX_R0], |s| s.r[0] = target);
    assert_eq!(fault, (INVSTATE, target, 0));
}

/// UNALIGNED: LDREX of an unaligned address [§E2.1.419 p.2088]: the LDREX's return address.
#[test]
fn an_unaligned_exclusive_load_takes_unaligned() {
    // LDREX r0, [r1] (T1, §C2.4.103).
    let fault = fault_of(&[0xE851, 0x0F00], |s| s.r[1] = RAM + 1);
    assert_eq!(fault, (UNALIGNED, CODE, T));
}

/// A precise data bus fault: LDR from an address no target holds; PRECISERR with BFARVALID and BFAR the address
/// [§D1.2.7 p.1467-1469, §D1.2.6 p.1466].
#[test]
fn a_load_outside_every_target_takes_a_precise_bus_fault() {
    // LDR r1, [r2] (T1, §C2.4.78).
    let mut m = machine(&[0x6811], &[]);
    m.state_mut().r[2] = 0x4000_0000;
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(m.state().cfsr, PRECISERR | BFARVALID);
    assert_eq!(
        (m.state().bfar, m.frame(MSP - 0x20)[6]),
        (0x4000_0000, CODE)
    );
}

/// A fetch fault: BX to an address no target holds; IBUSERR, the return address the fetched one [§D1.2.7 p.1469].
#[test]
fn a_fetch_outside_every_target_takes_ibuserr() {
    let fault = fault_of(&[BX_R0], |s| s.r[0] = 0x1000_0001);
    assert_eq!(fault, (IBUSERR, 0x1000_0000, T));
}

/// An execute-never fault: BX to the Peripheral region, execute-never in the default map [§E2.1.102 p.1961]: IACCVIOL,
/// a `MemManage` fault, which escalates [§D1.2.167 p.1741].
#[test]
fn a_fetch_from_an_execute_never_address_takes_iaccviol() {
    let fault = fault_of(&[BX_R0], |s| s.r[0] = 0x4000_0001);
    assert_eq!(fault, (IACCVIOL, 0x4000_0000, T));
}

/// BKPT without halting debug: `DebugMonitor` can't pend without `DEMCR.MON_EN`, so it escalates to `HardFault` with
/// HFSR.DEBUGEVT, not FORCED [§B13.4.1 p.322, §E2.1.117 p.1970 lines 43-48, §E2.1.195 p.2011 lines 11-12]; the return
/// address the BKPT's own.
#[test]
fn a_breakpoint_without_halting_debug_takes_debugevt() {
    let mut m = Flashed {
        code: &[BKPT],
        handlers: &[(HARD_FAULT, &[LOOP])],
        halting_debug: false,
    }
    .machine();
    assert_eq!(m.run(100), CoreState::Running);
    assert_eq!(m.taken(), (HARD_FAULT, 1 << HARD_FAULT, 0, 0, DEBUGEVT));
    assert_eq!(m.frame(MSP - 0x20)[6], CODE);
}

/// UDF in the `HardFault` handler: `UsageFault` escalates, and `HardFault` at the execution priority -1 must escalate
/// too, so the core locks up [§E2.1.78 p.1950 lines 43-44, §E2.1.274 p.2035]: at 0xEFFFFFFE, the first fault's state
/// kept [§B3.33 p.147].
#[test]
fn a_hard_fault_in_the_hard_fault_handler_locks_the_core_up() {
    let mut m = machine(&[UDF], &[(HARD_FAULT, &[UDF])]);
    assert_eq!(
        m.run(10_000),
        CoreState::Stopped {
            stop: Stop::Lockup,
            pc: LOCKUP
        }
    );
    assert_eq!(
        m.taken(),
        (HARD_FAULT, 1 << HARD_FAULT, 0, UNDEFINSTR, FORCED)
    );
}

/// SVC in the SVC handler: `SVCall's` priority 0 is not above the execution priority 0, so it escalates [§E2.1.117
/// p.1970 lines 59-63]; its return address stays the next instruction's [§B3.18 p.105]; the frame of Handler mode,
/// `EXC_RETURN` 0xFFFFFFB0, RETPSR's IPSR 11.
#[test]
fn an_svc_in_its_own_handler_escalates_with_the_next_instruction_s_address() {
    let mut m = machine(&[SVC, BKPT], &[(SV_CALL, &[SVC, BKPT])]);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    let frame = m.frame(MSP - 0x40);
    assert_eq!((frame[6], frame[7]), (handler(SV_CALL) + 2, T | SV_CALL));
    assert_eq!(m.state().lr, HANDLER);
    assert_eq!(
        m.taken(),
        (HARD_FAULT, 1 << HARD_FAULT | 1 << SV_CALL, 0, 0, FORCED)
    );
}

/// A return from an exception that isn't active: `ValidateExceptionReturn` raises INVPC after `DeActivate` and
/// CONTROL.SPSEL [§E2.1.420 p.2089-2090]; it escalates to `HardFault`, FORCED, and with the frame still on the stack the
/// exception is taken by `TailChain`, no frame pushed, LR the `EXC_RETURN` value [§E2.1.196 p.2011-2012 lines 17-21, 61-67,
/// 81-90; §E2.1.400 p.2079].
#[test]
fn a_return_from_an_exception_that_is_not_active_takes_invpc_without_a_frame() {
    let mut m = machine(&[BX_LR], &[]);
    let s = m.state_mut();
    (s.ipsr, s.active, s.lr) = (SV_CALL, 0, THREAD_MSP);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!((m.state().sp, m.state().lr), (MSP, THREAD_MSP));
    assert_eq!(m.taken(), (HARD_FAULT, 1 << HARD_FAULT, 0, INVPC, FORCED));
}

/// With SHCSR.USGFAULTENA set, the INVPC of a return from an exception that isn't active can pend: `UsageFault`, its
/// priority 0 above the execution priority 256 once `SVCall` is deactivated, is taken by `TailChain` as itself, without
/// FORCED [§E2.1.420 p.2089-2090, §E2.1.117 p.1969-1970, §E2.1.196 p.2012 lines 61-67].
#[test]
fn an_enabled_invpc_is_taken_as_a_usage_fault() {
    let mut m = machine(&[BX_LR], &[]);
    let s = m.state_mut();
    (s.ipsr, s.active, s.lr, s.shcsr) = (SV_CALL, 0, THREAD_MSP, 1 << 18);
    assert_eq!(m.halt(), handler(USAGE_FAULT));
    assert_eq!((m.state().sp, m.state().lr), (MSP, THREAD_MSP));
    assert_eq!(m.taken(), (USAGE_FAULT, 1 << USAGE_FAULT, 0, INVPC, 0));
}

/// A frame whose RETPSR names an exception, returned to Thread mode: `PopStack` loads the registers, then raises INVPC
/// with the frame not consumed [§E2.1.330 p.2057 lines 51-71]; taken by `TailChain` as above.
#[test]
fn a_frame_that_does_not_match_the_mode_takes_invpc_with_its_registers_loaded() {
    let mut m = machine(&[BX_LR], &[]);
    let frame = MSP - 0x20;
    for (k, word) in [0xA0, 0xA1, 0xA2, 0xA3, 0xAC, 0xAE, CODE + 0x40, T | 5]
        .into_iter()
        .enumerate()
    {
        m.set_word(frame + 4 * u32::try_from(k).expect("a frame word"), word);
    }
    let s = m.state_mut();
    (s.ipsr, s.active, s.lr, s.sp) = (SV_CALL, 1 << SV_CALL, THREAD_MSP, frame);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    let s = m.state();
    assert_eq!(
        (s.r[0], s.r[1], s.r[2], s.r[3], s.r[12]),
        (0xA0, 0xA1, 0xA2, 0xA3, 0xAC)
    );
    assert_eq!((s.sp, s.lr), (frame, THREAD_MSP));
    assert_eq!(m.taken(), (HARD_FAULT, 1 << HARD_FAULT, 0, INVPC, FORCED));
}

/// An `EXC_RETURN` value in Thread mode is an address [§B3.22 p.118, §E2.1.263 p.2033]: BX sets EPSR.T from its bit 0
/// [§E2.1.33 p.1937], and the fetch from it, execute-never, faults first [§E2.1.137 p.1981]: IACCVIOL at the value,
/// `RETPSR.T` 0.
#[test]
fn an_exc_return_value_in_thread_mode_is_an_address_that_faults() {
    let mut m = machine(&[BX_LR], &[]);
    m.state_mut().lr = THREAD_MSP;
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(m.frame(MSP - 0x20)[6..], [THREAD_MSP, 0]);
    assert_eq!(m.state().cfsr, IACCVIOL);
}

/// `MOV pc` in Handler mode doesn't interwork: `BranchTo` takes an `EXC_RETURN` value as an address, bit 0 cleared
/// [§E2.1.35 p.1938], and the fetch faults: IACCVIOL, which escalates from the SVC handler [§E2.1.117 p.1970].
#[test]
fn mov_pc_of_an_exc_return_value_in_handler_mode_is_an_address_that_faults() {
    let mut m = machine(&[SVC, BKPT], &[(SV_CALL, &[MOV_PC_R0])]);
    m.state_mut().r[0] = THREAD_MSP | 1;
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(m.frame(MSP - 0x40)[6..], [THREAD_MSP, T | SV_CALL]);
    assert_eq!((m.state().cfsr, m.state().lr), (IACCVIOL, HANDLER));
}

/// BLX in Handler mode doesn't return: `BranchCall` sets EPSR.T from bit 0 and branches to the value, bit 0 cleared,
/// with no `IsReturn` [§C2.4.27 p.582 line 34, §E2.1.33 p.1937], and the fetch faults before EPSR.T is tested [§E2.1.137
/// p.1981]: IACCVIOL, escalated from the SVC handler, the frame's LR the BLX's next instruction with bit 0 set, its
/// return address the value, `RETPSR.T` bit 0.
#[test]
fn blx_of_an_exc_return_value_in_handler_mode_is_an_address_that_faults() {
    for (target, t) in [(THREAD_MSP, 0), (THREAD_MSP | 1, T)] {
        let mut m = machine(&[SVC, BKPT], &[(SV_CALL, &[BLX_R0])]);
        m.state_mut().r[0] = target;
        assert_eq!(m.halt(), handler(HARD_FAULT), "{target:#x}");
        let frame = m.frame(MSP - 0x40);
        let stacked = [handler(SV_CALL) + 3, THREAD_MSP, t | SV_CALL];
        assert_eq!(frame[5..], stacked, "{target:#x}");
        assert_eq!(
            m.taken(),
            (
                HARD_FAULT,
                1 << HARD_FAULT | 1 << SV_CALL,
                0,
                IACCVIOL,
                FORCED
            )
        );
    }
}

/// An SP not 8-byte aligned: the frame at (SP - 0x20) AND NOT 4, RETPSR.SPREALIGN 1 [§E2.1.335 p.2061 lines 21-27]; the
/// return consumes 0x20 bytes OR SPREALIGN x 4 [§E2.1.62 p.1947 lines 23-24], the SP as before.
#[test]
fn an_sp_not_8_byte_aligned_is_realigned_and_restored() {
    let mut m = machine(&[SVC, BKPT], &[(SV_CALL, &[BX_LR])]);
    m.state_mut().sp = MSP - 4;
    assert_eq!(m.halt(), CODE + 2);
    let frame = MSP - 0x28;
    assert_eq!(m.frame(frame)[6..], [CODE + 2, T | SPREALIGN]);
    assert_eq!(m.state().sp, MSP - 4);
}

/// A vector with bit 0 clear: EPSR.T 0 [§E2.1.122 p.1974 line 88], so the handler's first instruction raises INVSTATE
/// [§B3.30 p.142], which escalates from `SVCall`: a second frame with the handler's address and `RETPSR.T` 0.
#[test]
fn a_vector_with_bit_0_clear_takes_invstate_at_the_handler() {
    let mut m = machine(&[SVC, BKPT], &[]);
    m.set_word(FLASH + 4 * SV_CALL, handler(SV_CALL));
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(m.frame(MSP - 0x40)[6..], [handler(SV_CALL), SV_CALL]);
    assert_eq!(m.state().cfsr, INVSTATE);
}

/// SVC in an IT block: ITT EQ, then SVC: RETPSR holds the advanced `ITSTATE`, 0x08 (IT\[7:2\] 0b000010 at bits 15:10)
/// [§C1.3.7 p.465, §E2.1.335 p.2061 line 26]; the return restores it [§E2.1.330 p.2058 line 167], and the next
/// instruction, ADD r0, #1, runs under EQ.
#[test]
fn a_raise_in_an_it_block_stacks_itstate_and_the_return_restores_it() {
    // MOVS r0, #0 (Z 1); ITT EQ; SVC #0; ADDEQ r0, #1; BKPT.
    let mut m = machine(&[0x2000, 0xBF04, SVC, 0x3001, BKPT], &[(SV_CALL, &[BX_LR])]);
    assert_eq!(m.halt(), CODE + 8);
    assert_eq!(m.frame(MSP - 0x20)[7], 1 << 30 | T | 0b10 << 10);
    let s = m.state();
    assert_eq!((s.r[0], s.itstate), (1, 0));
}

/// A store of the frame that faults stops the core until derived exceptions (synchronous-exceptions.md, "Out"), at the
/// return address of the exception being taken.
#[test]
fn a_frame_store_that_faults_stops_the_core() {
    let mut m = machine(&[SVC, BKPT], &[]);
    m.state_mut().sp = 0x3000_0000;
    assert_eq!(
        m.run(10_000),
        CoreState::Stopped {
            stop: Stop::Derived,
            pc: CODE + 2
        }
    );
}

/// A load of the frame that faults on a return stops the core until derived exceptions, at the `EXC_RETURN` value.
#[test]
fn a_frame_load_that_faults_stops_the_core() {
    let mut m = machine(&[BX_LR], &[]);
    let s = m.state_mut();
    (s.ipsr, s.active, s.lr, s.sp) = (SV_CALL, 1 << SV_CALL, THREAD_MSP, 0x3000_0000);
    assert_eq!(
        m.run(10_000),
        CoreState::Stopped {
            stop: Stop::Derived,
            pc: THREAD_MSP
        }
    );
}

/// A frame at the end of the RAM is stacked and popped whole; one 8 bytes higher, across the end, faults on its words
/// past it, the store's at the SVC's return address, the load's at the `EXC_RETURN` value: the frame's one test of its
/// memory is against the end less the frame.
#[test]
fn a_frame_across_the_end_of_its_memory_faults() {
    let end = RAM + RAM_SIZE;
    let derived = |pc| CoreState::Stopped {
        stop: Stop::Derived,
        pc,
    };
    let mut m = machine(&[SVC, BKPT], &[(SV_CALL, &[BX_LR])]);
    m.state_mut().r[0] = 0xA0;
    m.state_mut().sp = end;
    assert_eq!(m.halt(), CODE + 2);
    assert_eq!((m.state().sp, m.word(end - 0x20)), (end, 0xA0));
    let mut m = machine(&[SVC, BKPT], &[]);
    m.state_mut().sp = end + 8;
    assert_eq!(m.run(10_000), derived(CODE + 2));
    let mut m = machine(&[BX_LR], &[]);
    let s = m.state_mut();
    (s.ipsr, s.active, s.lr, s.sp) = (SV_CALL, 1 << SV_CALL, THREAD_MSP, end - 0x18);
    assert_eq!(m.run(10_000), derived(THREAD_MSP));
}

/// A frame stacked over translated code: the store leaves by the exit for changed code, so the code runs as written.
/// From `F` in the RAM: B to `F` + 0x20; there SVC, its frame at `F`, R0 the two BKPTs 0xBE00BE00, then B back to `F`.
/// The return reaches `F`'s new BKPT, not the B translated before.
#[test]
fn a_frame_stacked_over_translated_code_runs_the_code_as_written() {
    let f = RAM + 0x1000;
    let mut m = machine(&[], &[(SV_CALL, &[BX_LR])]);
    // B to F + 0x20 (T2, imm11 (0x20 - 4) / 2); SVC; B to F (imm11 -0x26 / 2).
    m.set_word(f, 0xE00E);
    m.set_word(f + 0x20, u32::from(SVC) | 0xE7ED << 16);
    let s = m.state_mut();
    (s.pc, s.sp, s.r[0]) = (f, f + 0x20, 0xBE00_BE00);
    assert_eq!(m.halt(), f);
    let s = m.state();
    assert_eq!((s.sp, s.ipsr, s.active), (f + 0x20, 0, 0));
}

/// The tail chain of an INVPC whose vector's load faults stops the core until derived exceptions at the `EXC_RETURN`
/// value, the return address of the exception being taken [§E2.1.196 p.2012 lines 81-90]: VTOR at an address no target
/// holds.
#[test]
fn a_tail_chain_whose_vector_faults_stops_at_the_exc_return_value() {
    let mut m = machine(&[BX_LR], &[]);
    let s = m.state_mut();
    (s.ipsr, s.active, s.lr, s.vtor) = (SV_CALL, 0, THREAD_MSP, 0x3000_0000);
    assert_eq!(
        m.run(10_000),
        CoreState::Stopped {
            stop: Stop::Derived,
            pc: THREAD_MSP
        }
    );
    assert_eq!(m.state().cfsr, INVPC);
}

/// SVC with PRIMASK set: the execution priority is 0 [§E2.1.128 p.1978-1979], which `SVCall's` 0 isn't above, so it
/// escalates to `HardFault`, FORCED, its return address the next instruction's [§E2.1.117 p.1970, §B3.18 p.105].
#[test]
fn an_svc_with_primask_set_escalates() {
    let mut m = machine(&[SVC, BKPT], &[]);
    m.state_mut().primask = 1;
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(m.taken(), (HARD_FAULT, 1 << HARD_FAULT, 0, 0, FORCED));
    assert_eq!(m.frame(MSP - 0x20)[6], CODE + 2);
}

/// BASEPRI 0x80 boosts the execution priority to 0x80 [§E2.1.128 p.1978 lines 11-18]: `SVCall` at `SHPR2's` 0x80 (byte 3
/// of SHPR2, `PRI_11`) escalates; at 0x40 it is taken [§E2.1.120 p.1971-1972, §E2.1.117 p.1970].
#[test]
fn basepri_escalates_an_svc_not_above_it() {
    for (svcall, taken) in [(0x80, HARD_FAULT), (0x40, SV_CALL)] {
        let mut m = machine(&[SVC, BKPT], &[]);
        let s = m.state_mut();
        (s.basepri, s.shpr[1]) = (0x80, svcall << 24);
        assert_eq!(m.halt(), handler(taken), "{svcall:#x}");
    }
}

/// A return from `HardFault`: `DeActivate` with the raw execution priority -1 clears `HardFault` and keeps FAULTMASK;
/// from `SVCall`, the priority 0, it clears `SVCall` and FAULTMASK [§E2.1.91 p.1953-1954]. The frame returns to the BKPT
/// after BX.
#[test]
fn a_return_from_hard_fault_keeps_faultmask_and_one_from_svcall_clears_it() {
    for (ipsr, faultmask) in [(HARD_FAULT, 1), (SV_CALL, 0)] {
        let mut m = machine(&[BX_LR, BKPT], &[]);
        let frame = MSP - 0x20;
        for (k, word) in [0, 0, 0, 0, 0, 0, CODE + 2, T].into_iter().enumerate() {
            m.set_word(frame + 4 * u32::try_from(k).expect("a frame word"), word);
        }
        let s = m.state_mut();
        (s.ipsr, s.active, s.faultmask) = (ipsr, 1 << ipsr, 1);
        (s.lr, s.sp) = (THREAD_MSP, frame);
        assert_eq!(m.halt(), CODE + 2, "{ipsr}");
        let s = m.state();
        assert_eq!(
            (s.faultmask, s.active, s.ipsr, s.sp),
            (faultmask, 0, 0, MSP)
        );
    }
}

/// INVPC that must escalate from `HardFault`'s priority locks up: returning from `SVCall`, not active, with `HardFault`
/// active and FAULTMASK set, `DeActivate` clears `HardFault` but not FAULTMASK, and `UsageFault`, escalated, can't preempt
/// -1 [§E2.1.420 p.2089-2090, §E2.1.91 p.1953-1954, §E2.1.78 p.1950]. A fault while returning locks up with the frame
/// consumed on the stack of the return's mode and SPSEL, and IPSR 0 for Thread mode [§E2.1.196 p.2011-2012 lines
/// 23-60]; on the process stack, Thread mode then runs on it.
#[test]
fn an_invpc_that_must_escalate_from_faultmask_locks_up_with_the_frame_consumed() {
    // The value, CONTROL after it, both stacks after the lockup, the active one first, and IPSR: 0 to Thread mode,
    // `HardFault`'s 3 to Handler mode (line 55-56).
    for (value, control, stacks, ipsr) in [
        (THREAD_MSP, 0, (MSP, PSP - 0x20), 0),
        (THREAD_PSP, 0b10, (PSP, MSP - 0x20), 0),
        (HANDLER, 0, (MSP, PSP - 0x20), HARD_FAULT),
    ] {
        let mut m = machine(&[BX_LR], &[]);
        let s = m.state_mut();
        (s.ipsr, s.active, s.faultmask, s.lr) = (SV_CALL, 1 << HARD_FAULT, 1, value);
        (s.sp, s.other_sp) = (MSP - 0x20, PSP - 0x20);
        let lockup = CoreState::Stopped {
            stop: Stop::Lockup,
            pc: LOCKUP,
        };
        assert_eq!(m.run(10_000), lockup, "{value:#x}");
        let s = m.state();
        assert_eq!((s.sp, s.other_sp), stacks, "{value:#x}");
        assert_eq!((s.control, s.faultmask), (control, 1), "{value:#x}");
        assert_eq!(m.taken(), (ipsr, 0, 0, INVPC, 0), "{value:#x}");
    }
}

/// A deadline inside the exception block or the return block: the block's check doesn't fit, and the run goes on in its
/// stepping version, whose one boundary is its start, so the block runs whole (stepping-version.md). MOVS 1 and SVC 3
/// leave 1 of a budget of 5 for the entry's 12; the handler's BX 3 leaves 3 of the next budget of 6 for the return's 10.
#[test]
fn a_deadline_inside_the_entry_or_the_return_runs_the_block_whole() {
    let mut m = machine(&[0x2001, SVC, BKPT], &[(SV_CALL, &[BX_LR])]);
    assert_eq!(m.run(5), CoreState::Running);
    let s = m.state();
    assert_eq!((m.cycles, s.ipsr, s.pc), (16, SV_CALL, handler(SV_CALL)));
    assert_eq!(m.run(6), CoreState::Running);
    let s = m.state();
    assert_eq!((m.cycles, s.ipsr, s.pc), (29, 0, CODE + 4));
}

/// A return from IPSR 40, an exception no bit records, is a return from one not active: INVPC [§E2.1.420 p.2089].
#[test]
fn a_return_from_an_unknown_exception_number_takes_invpc() {
    let mut m = machine(&[BX_LR], &[]);
    let s = m.state_mut();
    (s.ipsr, s.lr) = (40, THREAD_MSP);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(m.state().cfsr, INVPC);
}

/// A vector with the prefix 0xFF is an address: the fetch from it, execute-never, faults [§E2.1.122 p.1974 line 92,
/// §E2.1.137 p.1981]: IACCVIOL in `SVCall's` handler, escalated, its frame's return address the vector's, `RETPSR.T` 1.
#[test]
fn a_vector_with_the_prefix_takes_the_fetch_s_fault() {
    let mut m = machine(&[SVC, BKPT], &[]);
    m.set_word(FLASH + 4 * SV_CALL, 0xFFFF_FFF1);
    assert_eq!(m.halt(), handler(HARD_FAULT));
    assert_eq!(m.frame(MSP - 0x40)[6..], [0xFFFF_FFF0, T | SV_CALL]);
    assert_eq!(m.state().cfsr, IACCVIOL);
}

/// A return to an address with the prefix faults on its fetch, IACCVIOL [§E2.1.330 p.2057 line 60, §E2.1.137 p.1981];
/// one to `RETPSR.T` 0 raises INVSTATE there [§E2.1.330 p.2058 line 164, §B3.5.2 p.75].
#[test]
fn a_return_to_the_prefix_or_to_epsr_t_0_faults_there() {
    for (pc, retpsr, cfsr) in [(0xFFFF_FFF0, T, IACCVIOL), (CODE + 0x40, 0, INVSTATE)] {
        let mut m = machine(&[BX_LR], &[]);
        let frame = MSP - 0x20;
        for (k, word) in [0, 0, 0, 0, 0, 0, pc, retpsr].into_iter().enumerate() {
            m.set_word(frame + 4 * u32::try_from(k).expect("a frame word"), word);
        }
        let s = m.state_mut();
        (s.ipsr, s.active, s.lr, s.sp) = (SV_CALL, 1 << SV_CALL, THREAD_MSP, frame);
        assert_eq!(m.halt(), handler(HARD_FAULT), "{pc:#x}");
        assert_eq!(m.frame(MSP - 0x20)[6..], [pc, retpsr], "{pc:#x}");
        assert_eq!(m.state().cfsr, cfsr, "{pc:#x}");
    }
}

/// With the fast path off, every word of the frame goes through the engine's access: the same entry and return.
#[test]
fn an_entry_and_a_return_without_the_fast_path_are_the_same() {
    let mut m = machine(&[0x2001, SVC, BKPT], &[(SV_CALL, &[0x2000, 0x2109, BX_LR])]);
    m.translator = sim_engine::__private::without_fast_path().expect("a translator");
    assert_eq!(m.halt(), CODE + 4);
    let s = m.state();
    assert_eq!((s.r[0], s.sp, s.ipsr, s.active), (1, MSP, 0, 0));
    assert_eq!(m.cycles, 1 + 3 + 12 + 2 + 3 + 10 + 3);
}

/// SVC; B back to it; the handler BX LR: 31 cycles a loop (SVC 3, the entry 12, BX 3, the return 10, B 3).
fn svc_loop() -> Machine {
    machine(&[SVC, 0xE7FD], &[(SV_CALL, &[BX_LR])])
}

/// A warm loop of raises and returns runs in generated code: a run of 100 loops enters once and leaves only at its
/// end, with no block compiled, no exit patched, and no miss of the indirect table (the engine's stats).
#[test]
fn raises_and_returns_run_with_no_exit_to_rust() {
    let mut m = svc_loop();
    assert_eq!(m.run(3100), CoreState::Running);
    assert_eq!(m.run(3100), CoreState::Running);
    let before = sim_engine::__private::stats(&m.translator);
    assert_eq!(m.run(3100), CoreState::Running);
    let after = sim_engine::__private::stats(&m.translator);
    let entries = before.entries + 1;
    assert_eq!(after, sim_engine::__private::Stats { entries, ..before });
    assert_eq!(m.cycles, 3 * 3100);
}

/// The steady state of raises and returns allocates nothing (coding-guidelines.md, "Runtime hygiene").
#[test]
fn a_steady_state_of_raises_and_returns_allocates_nothing() {
    let mut m = svc_loop();
    assert_eq!(m.run(3100), CoreState::Running);
    let mut end = None;
    let counted = sim_test_support::allocations(|| end = Some(m.run(3100)));
    assert_eq!((end, counted), (Some(CoreState::Running), 0));
}

/// The exception block is a block like any: a flush forgets it, and the next raise compiles it again.
#[test]
fn the_exception_block_is_compiled_again_after_a_flush() {
    let exception_block = |m: &Machine| {
        sim_engine::__private::blocks(&m.translator)
            .iter()
            .filter(|b| b.pc == u32::MAX)
            .count()
    };
    let mut m = machine(&[SVC, BKPT], &[]);
    assert_eq!(m.halt(), handler(SV_CALL));
    assert_eq!(exception_block(&m), 1);
    sim_engine::__private::flush(&mut m.translator);
    assert_eq!(exception_block(&m), 0);
    let s = m.state_mut();
    (s.pc, s.ipsr, s.active, s.sp, s.execution_state) = (CODE, 0, 0, MSP, 0);
    assert_eq!(m.halt(), handler(SV_CALL));
    assert_eq!(exception_block(&m), 1);
}

//! `run_until`: the stop at the first instruction boundary at or after `t` at 160 MHz and the overshoot it returns;
//! each stop reason with its instant; a stopped core's instant unchanged by later runs. The cycles of each
//! instruction are its class's in `costs::m4` [100166 r0p1-04 §3.3.1 Table 3-1 p.3-30 to 3-34], cited by row; a
//! faulting instruction is charged nothing (framework-core.md, "The traits and the core").

use sim::memory::{AccessKind, Fault, FaultKind};
use sim::time::{CycleAt, CycleCount, Instant};
use sim::{Core, Executor, RunEnd};
use sim_engine_interpreter::Interpreter;
use sim_isa_armv8m::{Armv8m, Armv8mSlot as S, Exception};
use sim_model_cortex_m::{CortexM, Stop, StopReason};

use crate::{BKPT, ENTRY, FLASH, Flash, PS_PER_CYCLE, STACK, at, config, core, core_with};

/// A deadline past every test program's end.
const LATE: u64 = 1_000;

/// Runs `core` to `at(LATE)`, which a stopped core returns.
fn run(core: &mut CortexM<Interpreter<Armv8m>>) {
    assert_eq!(core.run_until(at(LATE)), at(LATE));
}

fn stop(reason: StopReason, cycles: u64) -> Stop {
    Stop {
        reason,
        at: at(cycles),
    }
}

/// Runs `core` until `t` and checks the instant it returns, its cycles, and its pc.
fn reaches(core: &mut CortexM<Interpreter<Armv8m>>, t: Instant, (edge, pc): (u64, u32)) {
    assert_eq!(core.run_until(t), at(edge), "{t:?}");
    assert_eq!((core.cycles(), core.state().pc()), (CycleAt::new(edge), pc));
}

/// `adds r0, #1` (ADD 1, p.3-31), `push {r0, r1, r2}` (PUSH 1+N = 4, p.3-33), `adds r0, #1`, `bkpt` (the stated 1):
/// boundaries at cycles 0, 1, 5, 6, 7.
const OVERSHOOT: [u16; 4] = [0x3001, 0xB407, 0x3001, BKPT];

/// A run ends at the first boundary at or after the deadline cycle, the first cycle whose edge is at or after `t`
/// (framework-core.md "The budget"), and returns that boundary's edge: 6 251 ps is past cycle 1's edge (6 250 ps),
/// so the deadline is cycle 2, inside PUSH, which ends at cycle 5.
#[test]
fn a_run_ends_at_the_first_boundary_at_or_after_t_and_returns_its_edge() {
    let mut core = core(&OVERSHOOT);
    reaches(&mut core, at(0), (0, ENTRY));
    reaches(&mut core, at(1), (1, ENTRY + 2));
    reaches(&mut core, Instant::from_ps(6_251), (5, ENTRY + 4));
    reaches(&mut core, at(3), (5, ENTRY + 4));
    reaches(&mut core, at(5), (5, ENTRY + 4));
    assert_eq!((core.state()[S::R0], core.stop()), (1, None));
}

/// The rest of `OVERSHOOT`: `adds` 5 to 6, `bkpt` 6 to 7, the stop at cycle 7's edge.
#[test]
fn a_run_after_an_overshoot_goes_on_from_the_boundary_it_reached() {
    let mut core = core(&OVERSHOOT);
    reaches(&mut core, at(2), (5, ENTRY + 4));
    assert_eq!(core.run_until(at(7)), at(7));
    assert_eq!(core.stop(), Some(stop(StopReason::Halted, 7)));
    assert_eq!(core.state()[S::R0], 2);
}

/// A sync with the core running and no exception goes on, here the sync after CPSIE [DDI0553 rB.z §C2.4.43 p.606]
/// (armv8m-isa.md: a write that can unmask ends in `Sync`): `cpsie i`
/// (CPSIE, the stated 2, p.3-34), `movs r0, #1` (MOV 1, p.3-30), `bkpt` (1).
#[test]
fn a_sync_while_running_goes_on() {
    let mut core = core(&[0xB662, 0x2001, BKPT]);
    run(&mut core);
    assert_eq!(core.stop(), Some(stop(StopReason::Halted, 4)));
    assert_eq!(core.state()[S::R0], 1);
}

/// BKPT halts with halting debug enabled [DDI0553 rB.z §B13.4.4 p.334], at its own address; `movs` 1 and `bkpt` 1.
#[test]
fn bkpt_with_halting_debug_halts() {
    let mut core = core(&[0x2001, BKPT]);
    run(&mut core);
    assert_eq!(core.stop(), Some(stop(StopReason::Halted, 2)));
    assert_eq!(core.state().pc(), ENTRY + 2);
    assert_eq!(core.cycles(), CycleAt::new(2));
}

/// Without halting debug, BKPT escalates to `HardFault` DEBUGEVT [DDI0553 rB.z §B13.4.1 p.322 RDVCR].
#[test]
fn bkpt_without_halting_debug_stops_with_debug_event() {
    let mut core = core_with(&[0x2001, BKPT], false);
    run(&mut core);
    assert_eq!(
        core.stop(),
        Some(stop(StopReason::Exception(Exception::DebugEvent), 2))
    );
    assert_eq!(core.state().pc(), ENTRY + 2);
}

/// WFI sleeps [DDI0553 rB.z §B2.1.2 p.64]: the core stops, the pc at the next instruction; WFI 1+W, the waiting
/// outside the instruction.
#[test]
fn wfi_stops_the_core_sleeping() {
    let mut core = core(&[0x2001, 0xBF30, 0x2002]); // movs r0, #1; wfi; movs r0, #2
    run(&mut core);
    assert_eq!(core.stop(), Some(stop(StopReason::Sleeping, 2)));
    assert_eq!((core.state().pc(), core.state()[S::R0]), (ENTRY + 4, 1));
}

/// SVC raises `SVCall` with the pc at the next instruction [DDI0553 rB.z §C1.3.7 p.465]; SVC "-", the stated 1.
#[test]
fn svc_stops_with_svcall() {
    let mut core = core(&[0x2001, 0xDF00, 0x2002]); // movs r0, #1; svc #0; movs r0, #2
    run(&mut core);
    assert_eq!(
        core.stop(),
        Some(stop(StopReason::Exception(Exception::Svc), 2))
    );
    assert_eq!((core.state().pc(), core.state()[S::R0]), (ENTRY + 4, 1));
}

/// UDF raises UNDEFINSTR at its own address [DDI0553 rB.z §C2.4.259 p.971]; the stated 1.
#[test]
fn udf_stops_with_undefinstr() {
    let mut core = core(&[0x2001, 0xDE00]); // movs r0, #1; udf #0
    run(&mut core);
    assert_eq!(
        core.stop(),
        Some(stop(StopReason::Exception(Exception::UndefInstr), 2))
    );
    assert_eq!(core.state().pc(), ENTRY + 2);
}

/// A coprocessor instruction of an absent coprocessor raises NOCP at its own address (armv8m-isa.md); the stated 1.
#[test]
fn a_coprocessor_instruction_stops_with_nocp() {
    let mut core = core(&[0x2001, 0xEE00, 0x0010]); // movs r0, #1; mcr p0, 0, r0, c0, c0, 0
    run(&mut core);
    assert_eq!(
        core.stop(),
        Some(stop(StopReason::Exception(Exception::NoCp), 2))
    );
    assert_eq!(core.state().pc(), ENTRY + 2);
}

/// BX to an even address clears EPSR.T [DDI0553 rB.z §C2.4.29 p.584]; the next instruction raises INVSTATE at its
/// own address [§B3.5.2 p.75]. `mov r0, pc` reads its address + 4 [p.468 IQXNP] (MOV 1), `bx r0` (BX 1+P = 3),
/// then the INVSTATE instruction (the stated 1).
#[test]
fn a_bx_to_an_even_address_stops_with_invstate() {
    let mut core = core(&[0x4678, 0x4700, 0x2001]); // mov r0, pc; bx r0; movs r0, #1
    run(&mut core);
    assert_eq!(
        core.stop(),
        Some(stop(StopReason::Exception(Exception::InvState), 5))
    );
    assert_eq!((core.state().pc(), core.state()[S::T]), (ENTRY + 4, 0));
}

/// LDM at an address that isn't word-aligned raises UNALIGNED [DDI0553 rB.z §B7.6 p.228 RCWNS, RRNDS]; the faulting
/// LDM is charged nothing and writes back nothing. `mov r1, sp` 1, `adds r1, #2` 1.
#[test]
fn an_unaligned_ldm_stops_with_unaligned() {
    let mut core = core(&[0x4669, 0x3102, 0xC901]); // mov r1, sp; adds r1, #2; ldm r1!, {r0}
    run(&mut core);
    assert_eq!(
        core.stop(),
        Some(stop(StopReason::Exception(Exception::Unaligned), 2))
    );
    assert_eq!(
        (core.state().pc(), core.state()[S::R1]),
        (ENTRY + 4, STACK + 2)
    );
}

/// A fetch outside every region is a bus error on the instruction fetch, IBUSERR [DDI0553 rB.z §D1.2.7 p.1469]:
/// `movs r0, #1` 1, `bx r0` 1+P = 3, then the fetch at 0 faults, charged nothing.
#[test]
fn a_fetch_from_unmapped_memory_stops_with_ibuserr() {
    let mut core = core(&[0x2001, 0x4700]); // movs r0, #1; bx r0
    run(&mut core);
    assert_eq!(
        core.stop(),
        Some(stop(
            StopReason::Exception(Exception::InstructionBusError),
            4
        ))
    );
    assert_eq!(core.state().pc(), 0);
}

/// A data access outside every region is a precise bus error, PRECISERR [DDI0553 rB.z §D1.2.7 p.1469]; `movs` 1, the
/// faulting LDR nothing.
#[test]
fn a_data_access_to_unmapped_memory_stops_with_preciserr() {
    let mut core = core(&[0x2000, 0x6801]); // movs r0, #0; ldr r1, [r0]
    run(&mut core);
    assert_eq!(
        core.stop(),
        Some(stop(StopReason::Exception(Exception::PreciseBusError), 1))
    );
    assert_eq!(core.state().pc(), ENTRY + 2);
}

/// A write to flash is the milestone's limit of plain memory, not a guest exception (armv8m-isa.md,
/// `exception_for`): the core stops with the fault. `mov r0, pc` gives ENTRY + 4 [p.468 IQXNP], MOV 1.
#[test]
fn a_write_to_flash_stops_unsupported() {
    let mut core = core(&[0x4678, 0x6001]); // mov r0, pc; str r1, [r0]
    run(&mut core);
    let fault = Fault {
        kind: FaultKind::ReadOnly,
        addr: ENTRY + 4,
        access: AccessKind::Write,
    };
    assert_eq!(core.stop(), Some(stop(StopReason::Unsupported(fault), 1)));
    assert_eq!(core.state().pc(), ENTRY + 2);
}

/// Code in SRAM is the milestone's limit (README "Limits"): the fetch faults, and the core stops with the fault.
/// `mov r0, sp` 1, `adds r0, #1` 1, `bx r0` 1+P = 3.
#[test]
fn code_in_sram_stops_unsupported() {
    let mut core = core(&[0x4668, 0x3001, 0x4700]); // mov r0, sp; adds r0, #1; bx r0
    run(&mut core);
    let fault = Fault {
        kind: FaultKind::NotExecutable,
        addr: STACK,
        access: AccessKind::Fetch,
    };
    assert_eq!(core.stop(), Some(stop(StopReason::Unsupported(fault), 5)));
    assert_eq!(core.state().pc(), STACK);
}

/// In Thread mode an `EXC_RETURN` value loaded into the pc is an address [DDI0553 rB.z §B3.22 p.118 RKPSS]: BX goes
/// there, and the fetch at 0xFFFFFFF8, System space, execute-never in the default memory map, raises `MemManage`
/// IACCVIOL [DDI0553 rB.z §B8.1 p.265 RFQSD] [§E2.1.102 p.1961 lines 28-29] [§E2.1.48 p.1942 lines 8, 26].
/// `movs r0, #6` 1, `mvns r0, r0` (MVN 1, p.3-31) gives 0xFFFFFFF9, `bx r0` 1+P = 3.
#[test]
fn a_bx_to_exc_return_in_thread_mode_branches_and_the_fetch_faults() {
    let mut core = core(&[0x2006, 0x43C0, 0x4700]); // movs r0, #6; mvns r0, r0; bx r0
    run(&mut core);
    assert_eq!(
        core.stop(),
        Some(stop(
            StopReason::Exception(Exception::InstructionAccessViolation),
            5
        ))
    );
    assert_eq!(core.state().pc(), 0xFFFF_FFF8);
    assert_eq!((core.state()[S::R0], core.state()[S::T]), (0xFFFF_FFF9, 1));
}

/// A stopped core's `run_until` returns `t` at once, for any `t` up to `Instant::MAX`, and its stop, cycles, and
/// state stay (A-idle-run-granules).
#[test]
fn a_stopped_core_returns_t_and_keeps_its_stop() {
    let mut core = core(&[0x2001, BKPT]);
    run(&mut core);
    let (stopped, cycles, state) = (core.stop(), core.cycles(), core.state().clone());
    for t in [at(1), at(2), at(LATE + 1), at(1 << 40), Instant::MAX] {
        assert_eq!(core.run_until(t), t);
        assert_eq!(core.stop(), stopped);
        assert_eq!(core.cycles(), cycles);
        assert_eq!(core.state(), &state);
    }
    assert_eq!(stopped, Some(stop(StopReason::Halted, 2)));
}

/// A core that stops during a call is stopped: the call returns `t` (the note's "or `t` for a stopped core"), here
/// before the stop's instant, and the stop keeps the edge after BKPT. 1 ps past cycle 6's edge, the deadline is cycle
/// 7: BKPT starts at cycle 6 and ends at 7.
#[test]
fn a_run_in_which_the_core_stops_returns_t() {
    let mut core = core(&OVERSHOOT);
    let t = Instant::from_ps(6 * PS_PER_CYCLE + 1);
    assert_eq!(core.run_until(t), t);
    assert_eq!(core.stop(), Some(stop(StopReason::Halted, 7)));
    assert_eq!(core.cycles(), CycleAt::new(7));
}

/// A test executor whose every run charges the most cycles there are and spends the budget.
#[derive(Debug)]
struct Overrun;

impl Executor<Armv8m> for Overrun {
    fn run(&mut self, core: &mut Core<Armv8m>) -> RunEnd {
        core.budget.charge(CycleCount::new(u64::MAX));
        RunEnd::BudgetSpent
    }
}

/// A cycle count whose edge is past the last instant, `u64::MAX` cycles at 6 250 ps each, makes `run_until` return
/// the last instant (the note's "past its range, `Instant::MAX`").
#[test]
fn a_run_past_the_range_of_instants_returns_the_last_instant() {
    let mut core = CortexM::new(config(FLASH, true), Flash::table().space(), Overrun);
    assert_eq!(core.run_until(at(1)), Instant::MAX);
    assert_eq!(core.cycles(), CycleAt::new(u64::MAX));
    assert_eq!(core.stop(), None);
}

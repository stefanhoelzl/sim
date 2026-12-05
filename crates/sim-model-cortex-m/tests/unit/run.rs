//! `run_until`: the stop at the first instruction boundary at or after `t` at 160 MHz and the overshoot it returns;
//! each stop reason with its instant; a stopped core's instant unchanged by later runs. The cycles of each
//! instruction are its class's in `costs::m4` [100166 r0p1-04 §3.3.1 Table 3-1 p.3-30 to 3-34], cited by row; a
//! faulting instruction is charged nothing (framework-core.md, "The traits and the core").

use sim::memory::{ExecutableMemory, Width};
use sim::time::{CycleAt, Instant};

use sim_engine::__private::blocks;
use sim_isa_armv8m::Exception;
use sim_model_cortex_m::__private::translator;
use sim_model_cortex_m::{CortexM, Stop, StopReason};

use crate::{BKPT, ENTRY, PS_PER_CYCLE, STACK, at, core, core_with};

/// A deadline past every test program's end.
const LATE: u64 = 1_000;

/// Runs `core` to `at(LATE)`, which a stopped core returns.
fn run<C: sim::memory::Chip>(core: &mut CortexM<C>) {
    assert_eq!(core.run_until(at(LATE)), at(LATE));
}

fn stop(reason: StopReason, cycles: u64) -> Stop {
    Stop {
        reason,
        at: at(cycles),
    }
}

/// Runs `core` until `t` and checks the instant it returns, its cycles, and its pc.
fn reaches<C: sim::memory::Chip>(core: &mut CortexM<C>, t: Instant, (edge, pc): (u64, u32)) {
    assert_eq!(core.run_until(t), at(edge), "{t:?}");
    assert_eq!((core.cycles(), core.state().pc), (CycleAt::new(edge), pc));
}

/// Three blocks, each ended by a branch to the next instruction or by BKPT:
/// `adds r0, #1` (ADD 1, p.3-31), `b .+2` (B 1+P = 3, p.3-33); `push {r0, r1, r2}` (PUSH 1+N = 4, p.3-33), `b .+2`
/// (3); `adds r0, #1` (1), `bkpt` (the stated 1): boundaries at cycles 0, 1, 4, 8, 11, 12, and the stop at 13.
const OVERSHOOT: [u16; 6] = [0x3001, 0xE7FF, 0xB407, 0xE7FF, 0x3001, BKPT];

/// A run ends at the first boundary at or after the deadline cycle, the first cycle whose edge is at or after `t`
/// (framework-core.md "The budget"), and returns that boundary's edge: 6 251 ps is past cycle 1's edge (6 250 ps),
/// so the deadline is cycle 2, inside the first `b`, which ends at cycle 4; cycle 5 is inside the `push`, which ends at
/// 8.
#[test]
fn a_run_ends_at_the_first_boundary_at_or_after_t_and_returns_its_edge() {
    let mut core = core(&OVERSHOOT);
    reaches(&mut core, at(0), (0, ENTRY));
    reaches(&mut core, Instant::from_ps(6_251), (4, ENTRY + 4));
    reaches(&mut core, at(3), (4, ENTRY + 4));
    reaches(&mut core, at(4), (4, ENTRY + 4));
    reaches(&mut core, at(5), (8, ENTRY + 6));
    assert_eq!((core.state().r[0], core.stop()), (1, None));
}

/// The rest of `OVERSHOOT` from cycle 4: the second block to 11, `adds` 11 to 12, `bkpt` 12 to 13, the stop at
/// cycle 13's edge.
#[test]
fn a_run_after_an_overshoot_goes_on_from_the_boundary_it_reached() {
    let mut core = core(&OVERSHOOT);
    reaches(&mut core, at(2), (4, ENTRY + 4));
    assert_eq!(core.run_until(at(13)), at(13));
    assert_eq!(core.stop(), Some(stop(StopReason::Halted, 13)));
    assert_eq!(core.state().r[0], 2);
}

/// The translator the profile reads is the one that ran the core: it holds `OVERSHOOT`'s three blocks, compiled in
/// the order they ran.
#[test]
fn the_core_s_translator_holds_the_blocks_it_ran() {
    let mut core = core(&OVERSHOOT);
    run(&mut core);
    let pcs: Vec<u32> = blocks(translator(&core)).iter().map(|b| b.pc).collect();
    assert_eq!(pcs, [ENTRY, ENTRY + 4, ENTRY + 8]);
}

/// A sync with the core running and no exception goes on, here the sync after CPSIE [DDI0553 rB.z §C2.4.43 p.606]
/// (armv8m-isa.md: a write that can unmask ends in `Sync`): `cpsie i`
/// (CPSIE, the stated 2, p.3-34), `movs r0, #1` (MOV 1, p.3-30), `bkpt` (1).
#[test]
fn a_sync_while_running_goes_on() {
    let mut core = core(&[0xB662, 0x2001, BKPT]);
    run(&mut core);
    assert_eq!(core.stop(), Some(stop(StopReason::Halted, 4)));
    assert_eq!(core.state().r[0], 1);
}

/// BKPT halts with halting debug enabled [DDI0553 rB.z §B13.4.4 p.334], at its own address; `movs` 1 and `bkpt` 1.
#[test]
fn bkpt_with_halting_debug_halts() {
    let mut core = core(&[0x2001, BKPT]);
    run(&mut core);
    assert_eq!(core.stop(), Some(stop(StopReason::Halted, 2)));
    assert_eq!(core.state().pc, ENTRY + 2);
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
    assert_eq!(core.state().pc, ENTRY + 2);
}

/// WFI sleeps [DDI0553 rB.z §B2.1.2 p.64]: the core stops, the pc at the next instruction; WFI 1+W, the waiting
/// outside the instruction.
#[test]
fn wfi_stops_the_core_sleeping() {
    let mut core = core(&[0x2001, 0xBF30, 0x2002]); // movs r0, #1; wfi; movs r0, #2
    run(&mut core);
    assert_eq!(core.stop(), Some(stop(StopReason::Sleeping, 2)));
    assert_eq!((core.state().pc, core.state().r[0]), (ENTRY + 4, 1));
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
    assert_eq!((core.state().pc, core.state().r[0]), (ENTRY + 4, 1));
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
    assert_eq!(core.state().pc, ENTRY + 2);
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
    assert_eq!(core.state().pc, ENTRY + 2);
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
    assert_eq!((core.state().pc, core.state().t), (ENTRY + 4, 0));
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
    assert_eq!((core.state().pc, core.state().r[1]), (ENTRY + 4, STACK + 2));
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
    assert_eq!(core.state().pc, 0);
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
    assert_eq!(core.state().pc, ENTRY + 2);
}

/// The flash ignores a write (specs/planned/memory-access/models.md, `Flash`): the program runs on to its BKPT, which
/// the STR wrote 0 over, and the flash keeps its bytes. `mov r0, pc` gives ENTRY + 4 [p.468 IQXNP]; MOV 1, STR 2,
/// BKPT 1.
#[test]
fn a_write_to_flash_is_ignored_and_the_program_runs_on() {
    let mut core = core(&[0x4678, 0x6001, BKPT]); // mov r0, pc; str r1, [r0]; bkpt
    run(&mut core);
    assert_eq!(core.stop(), Some(stop(StopReason::Halted, 4)));
    assert_eq!(core.state().pc, ENTRY + 4);
    assert_eq!(core.bus().peek(ENTRY + 4, Width::W16), Ok(u32::from(BKPT)));
}

/// The test chip's RAM has no `peek`: the fetch from it is a bus fault, and the core stops with IBUSERR [DDI0553 rB.z
/// §D1.2.7 p.1469] (code-in-ram.md). `mov r0, sp` 1, `adds r0, #1` 1, `bx r0` 1+P = 3.
#[test]
fn code_in_a_ram_without_peek_stops_with_ibuserr() {
    let mut core = core(&[0x4668, 0x3001, 0x4700]); // mov r0, sp; adds r0, #1; bx r0
    run(&mut core);
    let ibuserr = StopReason::Exception(Exception::InstructionBusError);
    assert_eq!(core.stop(), Some(stop(ibuserr, 5)));
    assert_eq!(core.state().pc, STACK);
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
    assert_eq!(core.state().pc, 0xFFFF_FFF8);
    assert_eq!((core.state().r[0], core.state().t), (0xFFFF_FFF9, 1));
}

/// A stopped core's `run_until` returns `t` at once, for any `t` up to `Instant::MAX`, and its stop, cycles, and
/// state stay (A-idle-run-granules).
#[test]
fn a_stopped_core_returns_t_and_keeps_its_stop() {
    let mut core = core(&[0x2001, BKPT]);
    run(&mut core);
    let (stopped, cycles, state) = (core.stop(), core.cycles(), *core.state());
    for t in [at(1), at(2), at(LATE + 1), at(1 << 40), Instant::MAX] {
        assert_eq!(core.run_until(t), t);
        assert_eq!(core.stop(), stopped);
        assert_eq!(core.cycles(), cycles);
        assert_eq!(core.state(), &state);
    }
    assert_eq!(stopped, Some(stop(StopReason::Halted, 2)));
}

/// A core that stops during a call is stopped: the call returns `t` (the note's "or `t` for a stopped core"), here
/// before the stop's instant, and the stop keeps the edge after BKPT. 1 ps past cycle 12's edge, the deadline is
/// cycle 13: BKPT starts at cycle 12 and ends at 13.
#[test]
fn a_run_in_which_the_core_stops_returns_t() {
    let mut core = core(&OVERSHOOT);
    let t = Instant::from_ps(12 * PS_PER_CYCLE + 1);
    assert_eq!(core.run_until(t), t);
    assert_eq!(core.stop(), Some(stop(StopReason::Halted, 13)));
    assert_eq!(core.cycles(), CycleAt::new(13));
}

//! `run_until`: the stop at the first instruction boundary at or after `t` at 160 MHz and the overshoot it returns;
//! each stop reason with its instant; a stopped core's instant unchanged by later runs. The cycles of each
//! instruction are its class's in `costs::m4` [100166 r0p1-04 §3.3.1 Table 3-1 p.3-30 to 3-34], cited by row; a
//! faulting instruction is charged nothing.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, View, Width,
};
use sim::signal::{Digital, Input};
use sim::time::{CycleAt, Instant};

use sim_arch_armv8m::{Fpu, Stop as Reason};
use sim_engine::__private::blocks;
use sim_engine::Translator;
use sim_model_cortex_m::__private::translator;
use sim_model_cortex_m::{CortexM, CortexMChip, Stop};

use crate::{
    BKPT, ENTRY, FLASH, Flash, HARD_FAULT, PS_PER_CYCLE, RAM, STACK, SV_CALL, at, config, core,
    core_with, handler, return_address,
};

/// A deadline past every test program's end.
const LATE: u64 = 1_000;

/// Runs `core` to `at(LATE)`, which a stopped core returns.
fn run<C: CortexMChip>(core: &mut CortexM<C>) {
    assert_eq!(core.run_until(at(LATE)), at(LATE));
}

fn stop(reason: Reason, cycles: u64, pc: u32) -> Stop {
    Stop {
        reason,
        pc,
        at: at(cycles),
    }
}

/// The stop of a run in which exception `n` was taken after `cycles`, at its handler's BKPT: the entry's 12
/// (`ExceptionEntry`, costs.rs, p.3-48) and the BKPT's 1 after them; a fault escalates to `HardFault` with every enable
/// 0 from reset [DDI0553 rB.z §E2.1.117 p.1969-1970].
fn taken(cycles: u64, n: u32) -> Stop {
    stop(Reason::Halted, cycles + 12 + 1, handler(n))
}

/// CFSR, HFSR, and the return address of the frame stacked below `STACK` [DDI0553 rB.z §E2.1.335 p.2061].
fn syndromes(core: &CortexM<crate::Chip>) -> (u32, u32, u32) {
    let state = core.state();
    (state.cfsr, state.hfsr, return_address(core, STACK))
}

/// HFSR.FORCED and HFSR.DEBUGEVT [DDI0553 rB.z §D1.2.123 p.1671].
const FORCED: u32 = 1 << 30;
const DEBUGEVT: u32 = 1 << 31;

/// Runs `core` until `t` and checks the instant it returns, its cycles, and its pc.
fn reaches<C: CortexMChip>(core: &mut CortexM<C>, t: Instant, (edge, pc): (u64, u32)) {
    assert_eq!(core.run_until(t), at(edge), "{t:?}");
    assert_eq!((core.cycles(), core.state().pc), (CycleAt::new(edge), pc));
}

/// Three blocks, each ended by a branch to the next instruction or by BKPT:
/// `adds r0, #1` (ADD 1, p.3-31), `b .+2` (B 1+P = 3, p.3-33); `push {r0, r1, r2}` (PUSH 1+N = 4, p.3-33), `b .+2`
/// (3); `adds r0, #1` (1), `bkpt` (the stated 1): boundaries at cycles 0, 1, 4, 8, 11, 12, and the stop at 13.
const OVERSHOOT: [u16; 6] = [0x3001, 0xE7FF, 0xB407, 0xE7FF, 0x3001, BKPT];

/// A run ends at the first boundary at or after the deadline cycle, the first cycle whose edge is at or after `t`
/// (specs/architecture/translator.md, "The budget"), and returns that boundary's edge: 6 251 ps is past cycle 1's
/// edge (6 250 ps), so the deadline is cycle 2, inside the first `b`, which ends at cycle 4; cycle 5 is inside the
/// `push`, which ends at 8.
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
    assert_eq!(core.stop(), Some(stop(Reason::Halted, 13, ENTRY + 10)));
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

/// A changed state with the core running and no exception goes on, here the exit after CPSIE [DDI0553 rB.z §C2.4.43
/// p.606] (a write that can unmask leaves by the exit of a changed state): `cpsie i`
/// (CPSIE, the stated 2, p.3-34), `movs r0, #1` (MOV 1, p.3-30), `bkpt` (1).
#[test]
fn a_sync_while_running_goes_on() {
    let mut core = core(&[0xB662, 0x2001, BKPT]);
    run(&mut core);
    assert_eq!(core.stop(), Some(stop(Reason::Halted, 4, ENTRY + 4)));
    assert_eq!(core.state().r[0], 1);
}

/// BKPT halts with halting debug enabled [DDI0553 rB.z §B13.4.4 p.334], at its own address; `movs` 1 and `bkpt` 1.
#[test]
fn bkpt_with_halting_debug_halts() {
    let mut core = core(&[0x2001, BKPT]);
    run(&mut core);
    assert_eq!(core.stop(), Some(stop(Reason::Halted, 2, ENTRY + 2)));
    assert_eq!(core.state().pc, ENTRY + 2);
    assert_eq!(core.cycles(), CycleAt::new(2));
}

/// Without halting debug, BKPT raises `DebugMonitor`, escalated to `HardFault` with DEBUGEVT [DDI0553 rB.z §B13.4.1
/// p.322 RDVCR, §E2.1.195 p.2011 lines 11-12]; the handler's BKPT does the same at the execution priority -1, where
/// `HardFault` must escalate: the core locks up at 0xEFFFFFFE [§E2.1.78 p.1950 lines 43-44, §E2.1.274 p.2035]. `movs`
/// 1, `bkpt` 1, the entry 12, the handler's `bkpt` 1.
#[test]
fn bkpt_without_halting_debug_stops_with_debug_event() {
    let mut core = core_with(&[0x2001, BKPT], false);
    run(&mut core);
    assert_eq!(core.stop(), Some(stop(Reason::Lockup, 15, 0xEFFF_FFFE)));
    assert_eq!(syndromes(&core), (0, DEBUGEVT, ENTRY + 2));
    assert_eq!(core.state().ipsr, HARD_FAULT);
}

/// SVC raises `SVCall` with the return address of the next instruction [DDI0553 rB.z §C1.3.7 p.465, §B3.18 p.105],
/// taken from Thread mode, which nothing masks [§E2.1.117 p.1970]; SVC "-", the stated 1.
#[test]
fn svc_stops_with_svcall() {
    let mut core = core(&[0x2001, 0xDF00, 0x2002]); // movs r0, #1; svc #0; movs r0, #2
    run(&mut core);
    assert_eq!(core.stop(), Some(taken(2, SV_CALL)));
    assert_eq!(syndromes(&core), (0, 0, ENTRY + 4));
    assert_eq!((core.state().ipsr, core.state().r[0]), (SV_CALL, 1));
}

/// UDF raises UNDEFINSTR at its own address [DDI0553 rB.z §C2.4.259 p.971], CFSR bit 16 [§D1.2.270 p.1899]; the
/// stated 1.
#[test]
fn udf_stops_with_undefinstr() {
    let mut core = core(&[0x2001, 0xDE00]); // movs r0, #1; udf #0
    run(&mut core);
    assert_eq!(core.stop(), Some(taken(2, HARD_FAULT)));
    assert_eq!(syndromes(&core), (1 << 16, FORCED, ENTRY + 2));
}

/// A coprocessor instruction of an absent coprocessor raises NOCP at its own address, CFSR bit 19
/// [DDI0553 rB.z §D1.2.270 p.1898]; the stated 1.
#[test]
fn a_coprocessor_instruction_stops_with_nocp() {
    let mut core = core(&[0x2001, 0xEE00, 0x0010]); // movs r0, #1; mcr p0, 0, r0, c0, c0, 0
    run(&mut core);
    assert_eq!(core.stop(), Some(taken(2, HARD_FAULT)));
    assert_eq!(syndromes(&core), (1 << 19, FORCED, ENTRY + 2));
}

/// BX to an even address clears EPSR.T [DDI0553 rB.z §C2.4.29 p.584]; the next instruction raises INVSTATE at its
/// own address [§B3.5.2 p.75], CFSR bit 17 [§D1.2.270 p.1899], RETPSR.T 0 [§E2.1.335 p.2061]. `mov r0, pc` reads its
/// address + 4 [p.468 IQXNP] (MOV 1), `bx r0` (BX 1+P = 3), then the INVSTATE instruction (the stated 1).
#[test]
fn a_bx_to_an_even_address_stops_with_invstate() {
    let mut core = core(&[0x4678, 0x4700, 0x2001]); // mov r0, pc; bx r0; movs r0, #1
    run(&mut core);
    assert_eq!(core.stop(), Some(taken(5, HARD_FAULT)));
    assert_eq!(syndromes(&core), (1 << 17, FORCED, ENTRY + 4));
    assert_eq!(crate::ram_word(&core, STACK - 0x20 + 0x1C) & 1 << 24, 0);
}

/// LDM at an address that isn't word-aligned raises UNALIGNED [DDI0553 rB.z §B7.6 p.228 RCWNS, RRNDS], CFSR bit 24
/// [§D1.2.270 p.1898]; the faulting LDM is charged nothing and writes back nothing. `mov r1, sp` 1, `adds r1, #2` 1.
#[test]
fn an_unaligned_ldm_stops_with_unaligned() {
    let mut core = core(&[0x4669, 0x3102, 0xC901]); // mov r1, sp; adds r1, #2; ldm r1!, {r0}
    run(&mut core);
    assert_eq!(core.stop(), Some(taken(2, HARD_FAULT)));
    assert_eq!(syndromes(&core), (1 << 24, FORCED, ENTRY + 4));
    assert_eq!(core.state().r[1], STACK + 2);
}

/// A fetch outside every region is a bus error on the instruction fetch, IBUSERR, CFSR bit 8 [DDI0553 rB.z §D1.2.7
/// p.1469]: `movs r0, #1` 1, `bx r0` 1+P = 3, then the fetch at 0 faults, charged nothing, its address the return
/// address.
#[test]
fn a_fetch_from_unmapped_memory_stops_with_ibuserr() {
    let mut core = core(&[0x2001, 0x4700]); // movs r0, #1; bx r0
    run(&mut core);
    assert_eq!(core.stop(), Some(taken(4, HARD_FAULT)));
    assert_eq!(syndromes(&core), (1 << 8, FORCED, 0));
}

/// The status word's value, which its read callback answers, whatever its bytes hold.
const STATUS_READ: u32 = 0x5A5A_5A5A;

/// A RAM of 8 bytes whose first word is a status register: a range with callbacks both ways, whose read answers
/// [`STATUS_READ`] and whose write stores into the bytes; the bus holds all 8 bytes.
#[derive(Clone, Debug, PartialEq)]
struct Status;

impl MemoryView for Status {
    const SIZE: u32 = 8;
    const BACKED: u32 = 8;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(STATUS_READ)
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.store(access.offset(), access.width(), value)
    }
}

/// The chip of the status RAM's test: the flash at [`FLASH`], the status RAM at [`RAM`], in executable memory; the
/// core's clock input.
#[derive(Clone, Debug, PartialEq)]
struct WithStatus {
    flash: sim_model_bench::memory::Flash<0x1000>,
    status: Status,
    clock: Input<Digital>,
}

impl CortexMChip for WithStatus {
    const CLOCK: fn(&Self) -> &Input<Digital> = |c| &c.clock;
    const FPU: Fpu = Fpu::NONE;
}

impl Chip for WithStatus {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
            read: |c: &mut Self, view, access| sim::memory::read(&mut c.flash, view, access),
            write: |c: &mut Self, view, access, value| {
                sim::memory::write(&mut c.flash, view, access, value)
            },
        },
        Target {
            base: RAM,
            shape: Shape::of::<Status>(),
            read: |c, view, access| sim::memory::read(&mut c.status, view, access),
            write: |c, view, access, value| sim::memory::write(&mut c.status, view, access, value),
        },
    ];
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): the flash's and the status
/// RAM's.
#[test]
fn each_target_of_the_status_chip_s_shape_is_its_model_s() {
    let shapes: Vec<Shape> = WithStatus::TARGETS.iter().map(|t| t.shape).collect();
    assert_eq!(
        shapes,
        [
            Shape::of::<sim_model_bench::memory::Flash<0x1000>>(),
            Shape::of::<Status>()
        ]
    );
}

/// A fetch from a range with a read callback is a bus error on the instruction fetch, IBUSERR [DDI0553 rB.z §D1.2.7
/// p.1469], though the bus holds bytes there (specs/architecture/memory.md, "The fetch": a fetch reads only bytes, and
/// faults in a range with a read callback): `ldr r0, [pc, #8]` loads `RAM`, `ldr r1, [r0]` reads the status through
/// its callback, `str r1, [r0]` stores it into the bytes through the write callback, so that the bytes there are not
/// zero, `adds r0, #1` sets the Thumb bit, `bx r0` branches to the status word, whose fetch faults, charged nothing.
/// LDR literal 2, LDR 2 (p.3-32), STR 2, BX 1+P = 3 (p.3-33), ADDS 1 (p.3-31): the fault at cycle 10. The chip has
/// no RAM at the stack, so the store of the exception's frame faults, STKERR, whose `BusFault`, escalated, doesn't beat
/// the `HardFault` being entered, which is taken [DDI0553 rB.z §E2.1.103 p.1962 lines 47-50]: its handler's BKPT.
#[test]
fn a_fetch_from_a_read_callback_s_range_stops_with_ibuserr() {
    // ldr r0, [pc, #8]; ldr r1, [r0]; str r1, [r0]; adds r0, #1; bx r0; bkpt, never reached; the word RAM.
    let program = [0x4802, 0x6801, 0x6001, 0x3001, 0x4700, BKPT, 0x0000, 0x2000];
    let mut bus = Bus::<WithStatus>::new(WithStatus {
        flash: sim_model_bench::memory::Flash,
        status: Status,
        clock: crate::clock(),
    });
    let flash = Flash::table().code(ENTRY, &program);
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&flash.0);
    let mut core = CortexM::new(
        config(FLASH, true),
        bus,
        Translator::new().expect("the translator builds"),
    );
    run(&mut core);
    assert_eq!(core.stop(), Some(taken(10, HARD_FAULT)));
    assert_eq!(core.state().r[1], STATUS_READ);
    // The cause, recorded before the entry stacks its frame: BFSR.IBUSERR, CFSR bit 8, and HFSR.FORCED of its
    // escalation [DDI0553 rB.z §D1.2.7 p.1469, §E2.1.195 p.2011]; the frame's STKERR, CFSR bit 12 [§D1.2.7 p.1468].
    assert_eq!(
        (core.state().cfsr, core.state().hfsr),
        (1 << 8 | 1 << 12, 1 << 30)
    );
    assert_eq!(
        core.bus().view(RAM).expect("the RAM has a view")[..4],
        STATUS_READ.to_le_bytes()
    );
}

/// A data access outside every region is a precise bus error, PRECISERR, CFSR bit 9, with BFARVALID, bit 15, and
/// BFAR its address [DDI0553 rB.z §D1.2.7 p.1467-1469, §D1.2.6 p.1466]; `movs` 1, the faulting LDR nothing.
#[test]
fn a_data_access_to_unmapped_memory_stops_with_preciserr() {
    let mut core = core(&[0x2000, 0x6801]); // movs r0, #0; ldr r1, [r0]
    run(&mut core);
    assert_eq!(core.stop(), Some(taken(1, HARD_FAULT)));
    assert_eq!(syndromes(&core), (1 << 9 | 1 << 15, FORCED, ENTRY + 2));
    assert_eq!(core.state().bfar, 0);
}

/// The flash ignores a write (specs/architecture/memory.md, "The memory models and the loader"): the program runs on to
/// its BKPT, which the STR wrote 0 over, and the flash keeps its bytes. `mov r0, pc` gives ENTRY + 4 [p.468 IQXNP]; MOV
/// 1, STR 2, BKPT 1.
#[test]
fn a_write_to_flash_is_ignored_and_the_program_runs_on() {
    let mut core = core(&[0x4678, 0x6001, BKPT]); // mov r0, pc; str r1, [r0]; bkpt
    run(&mut core);
    assert_eq!(core.stop(), Some(stop(Reason::Halted, 4, ENTRY + 4)));
    assert_eq!(core.state().pc, ENTRY + 4);
    assert_eq!(core.bus().fetch(ENTRY + 4, Width::W16), Ok(u32::from(BKPT)));
}

/// The test chip's RAM has no range with a read callback, so a fetch reads its bytes as the flash's
/// (specs/architecture/memory.md, "The fetch"): code there runs, and the core halts at the BKPT at `STACK`
/// (specs/architecture/memory.md, "Execute-never"). `mov r0, sp` 1, `adds r0, #1` 1, `bx r0` 1+P = 3, BKPT 1.
#[test]
fn code_in_the_test_chip_s_ram_runs_to_its_bkpt() {
    // mov r0, sp; adds r0, #1; bx r0
    let mut soc = Flash::table()
        .code(ENTRY, &[0x4668, 0x3001, 0x4700])
        .space();
    let offset = (STACK - RAM) as usize;
    soc.view_mut(RAM).expect("the RAM has a view")[offset..offset + 2]
        .copy_from_slice(&BKPT.to_le_bytes());
    let mut core = CortexM::new(
        config(FLASH, true),
        soc,
        Translator::new().expect("the translator builds"),
    );
    run(&mut core);
    assert_eq!(core.stop(), Some(stop(Reason::Halted, 6, STACK)));
    assert_eq!(core.state().pc, STACK);
}

/// In Thread mode an `EXC_RETURN` value loaded into the pc is an address [DDI0553 rB.z §B3.22 p.118 RKPSS]: BX goes
/// there, and the fetch at 0xFFFFFFF8, System space, execute-never in the default memory map, raises `MemManage`
/// IACCVIOL [DDI0553 rB.z §B8.1 p.265 RFQSD] [§E2.1.102 p.1961 lines 28-29] [§E2.1.48 p.1942 lines 8, 26].
/// `movs r0, #6` 1, `mvns r0, r0` (MVN 1, p.3-31) gives 0xFFFFFFF9, `bx r0` 1+P = 3. IACCVIOL is CFSR bit 0
/// [§D1.2.167 p.1741]; the frame's return address the fetch's, RETPSR.T 1 from the address's bit 0 [§E2.1.33 p.1937].
#[test]
fn a_bx_to_exc_return_in_thread_mode_branches_and_the_fetch_faults() {
    let mut core = core(&[0x2006, 0x43C0, 0x4700]); // movs r0, #6; mvns r0, r0; bx r0
    run(&mut core);
    assert_eq!(core.stop(), Some(taken(5, HARD_FAULT)));
    assert_eq!(syndromes(&core), (1, FORCED, 0xFFFF_FFF8));
    assert_eq!(
        crate::ram_word(&core, STACK - 0x20 + 0x1C) & 1 << 24,
        1 << 24
    );
    assert_eq!(core.state().r[0], 0xFFFF_FFF9);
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
    assert_eq!(stopped, Some(stop(Reason::Halted, 2, ENTRY + 2)));
}

/// A core that stops during a call is stopped: the call returns `t` (the note's "or `t` for a stopped core"), here
/// before the stop's instant, and the stop keeps the edge after BKPT. 1 ps past cycle 12's edge, the deadline is
/// cycle 13: BKPT starts at cycle 12 and ends at 13.
#[test]
fn a_run_in_which_the_core_stops_returns_t() {
    let mut core = core(&OVERSHOOT);
    let t = Instant::from_ps(12 * PS_PER_CYCLE + 1);
    assert_eq!(core.run_until(t), t);
    assert_eq!(core.stop(), Some(stop(Reason::Halted, 13, ENTRY + 10)));
    assert_eq!(core.cycles(), CycleAt::new(13));
}

/// The cycles, the stop, the pc, r0, and the translator's entries of `core`.
fn asleep<C: CortexMChip>(core: &CortexM<C>) -> (CycleAt, Option<Stop>, u32, u32, u64) {
    let entries = sim_engine::__private::stats(translator(core)).entries;
    let state = core.state();
    (core.cycles(), core.stop(), state.pc, state.r[0], entries)
}

/// A core asleep after WFI [DDI0553 rB.z §B2.1.2 p.64] spends each run's budget and stays asleep, with no stop, until an
/// exception wakes it: `movs r0, #1` 1, `wfi` 1, the pc at the `movs r0, #2` after it, which no run reaches.
/// `run_until` returns the edge at or after `t`: 1 ps past cycle `2 * LATE`'s edge, cycle `2 * LATE + 1`'s. The second
/// and third runs run no instruction, and enter no code.
#[test]
fn a_sleeping_core_spends_each_budget_and_runs_no_instruction() {
    let mut core = core(&[0x2001, 0xBF30, 0x2002]); // movs r0, #1; wfi; movs r0, #2
    assert_eq!(core.run_until(at(LATE)), at(LATE));
    let (cycles, stop, pc, r0, entries) = asleep(&core);
    assert_eq!(
        (cycles, stop, pc, r0),
        (CycleAt::new(LATE), None, ENTRY + 4, 1)
    );
    let t = Instant::from_ps(at(2 * LATE).as_ps() + 1);
    assert_eq!(core.run_until(t), at(2 * LATE + 1));
    assert_eq!(core.run_until(at(3 * LATE)), at(3 * LATE));
    let later = (CycleAt::new(3 * LATE), None, ENTRY + 4, 1, entries);
    assert_eq!(asleep(&core), later);
}

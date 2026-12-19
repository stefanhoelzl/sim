//! The stepping version of a block (specs/architecture/exceptions.md, "The stepping version"): a stop inside a block
//! runs its version, compiled at the first stop there, which checks the deadline at each boundary and leaves there; a
//! run that starts at a boundary enters the version there. Every stop equals the run at block cap 1 to the same
//! deadline, the memory compared with the state; what the translator compiles is read through its counters and its
//! block map.

use sim::CoreState;
use sim::time::{CycleAt, Cycles1};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Armv8mState, CostClass, ExecutionState, PriorityBits};
use sim_engine::__private::{blocks, code_range, flush, stats, with_arena};
use sim_engine::Translator;
use sim_test_support::allocations;

use super::{
    NOP, Small, UNMAPPED, at_cap_1, check, check_altered, core, difference, entered,
    fillers_and_span, run_filler, run_from, translators,
};
use crate::{B_SELF, CODE, RAM, arch, chip_of, run, timed_on};

/// The smallest arena, 512 KiB.
const SMALLEST: usize = 512 << 10;

/// The block and its version, compiled at the first stop inside the block.
const BLOCK_AND_VERSION: u64 = 2;

#[test]
fn a_fault_inside_a_version_is_exact() {
    // ADDS r0, #1; ADDS r1, #1; LDR r1, [r2], a fault; B .: the stop after the first ADDS compiles the version, from
    // which each later run goes on to the fault.
    let start = core(
        &[0x3001, 0x3101, 0x6811, B_SELF],
        &[(access!(r[2]), UNMAPPED)],
    );
    let mut translator = Translator::new().expect("the translator builds");
    let (end, stopped) = run_from(&mut translator, &start, 1);
    assert_eq!((end, stopped.state().pc), (CoreState::Running, CODE + 2));
    assert_eq!(stats(&translator).blocks, BLOCK_AND_VERSION);
    let (end, faulted) = run_from(&mut translator, &stopped, 10);
    assert_eq!(
        (end, faulted.now()),
        (entered(&faulted, CODE + 4), CycleAt::new(2 + 50))
    );
    // And the exception block, and its stepping version, where the deadline falls, which the entry runs through.
    assert_eq!(stats(&translator).blocks, BLOCK_AND_VERSION + 2);
    check(&start, 10);
}

/// `ADDS r6, #1`; `STRH r1, [r2]` (T1, §C2.4.228) over the next instruction, `MOVS r0, #1`, which r1 turns into `MOVS r0,
/// #7`; `ADDS r5, r5, r0` (T1, §C2.4.7); `B .`, in the RAM: a core at its start.
fn changing() -> crate::Timed<Small> {
    let program: [u16; 5] = [0x3601, 0x8011, 0x2001, 0x182D, B_SELF];
    let mut ram: Vec<u8> = program.iter().flat_map(|h| h.to_le_bytes()).collect();
    ram.resize(0x80, 0);
    let bus = chip_of(Vec::new(), ram, vec![0x81; 0x40]);
    let regs = [(access!(r[1]), 0x2007), (access!(r[2]), RAM + 4)];
    let mut core = timed_on(bus, &regs);
    core.jump(RAM);
    core
}

#[test]
fn a_change_of_code_inside_a_version_takes_effect_at_the_next_instruction() {
    // ADDS 1, STRH 4, MOVS 1, ADDS 1, B . 120: the stop after ADDS compiles the version, whose STRH changes the next
    // instruction and leaves by the exit patched over the version's code there.
    let start = changing();
    let mut translator = Translator::new().expect("the translator builds");
    let (end, stopped) = run_from(&mut translator, &start, 1);
    assert_eq!((end, stopped.state().pc), (CoreState::Running, RAM + 2));
    let (end, ran) = run_from(&mut translator, &stopped, 8);
    assert_eq!((end, ran.now()), (CoreState::Running, CycleAt::new(127)));
    let s = *ran.state();
    assert_eq!((s.r[0], s.r[5], s.pc), (7, 7, RAM + 8));
    check(&start, 8);
}

#[test]
fn a_flush_while_a_run_stopped_inside_a_version_forgets_it() {
    // ADDS r0, #1 three times; B .: after the stop at 1 the flush forgets the block, its version, and the table, so that
    // the run on from the stop compiles a block from there.
    let start = core(&[0x3001, 0x3001, 0x3001, B_SELF], &[]);
    let expected = at_cap_1(&start, 4);
    let mut translator = Translator::new().expect("the translator builds");
    let (_, stopped) = run_from(&mut translator, &start, 1);
    assert_eq!(stats(&translator).blocks, BLOCK_AND_VERSION);
    flush(&mut translator);
    let ours = run_from(&mut translator, &stopped, 4);
    assert_eq!(difference(&ours, &expected[4]), None);
    assert_eq!(blocks(&translator)[0].pc, CODE + 2);
}

#[test]
fn a_version_placed_in_a_full_arena_flushes_it_and_is_exact() {
    let fillers = 512;
    let (start, spanning) = fillers_and_span(fillers);
    let expected = at_cap_1(&spanning, 40)
        .pop()
        .expect("the run at block cap 1 to 40");
    // The length of the version's code, which a stop at 40 compiles past a run to 60.
    let mut measured = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    run_from(&mut measured, &spanning, 60);
    let before = blocks(&measured).len();
    run_from(&mut measured, &spanning, 40);
    let compiled = blocks(&measured);
    let [.., version] = &compiled[before..] else {
        panic!("the stop compiled no version");
    };
    // The program on the smallest arena, then the fillers until its room is less than the version's code.
    let mut translator =
        with_arena(SMALLEST).expect("the translator with the smallest arena builds");
    run_from(&mut translator, &spanning, 60);
    let mut next = 0..fillers;
    while SMALLEST - code_range(&translator).len() >= version.code.len() {
        run_filler(
            &mut translator,
            &start,
            next.next().expect("a filler left before the arena fills"),
        );
    }
    assert_eq!(stats(&translator).flushes, 0);
    // The version flushes the arena before it is placed, and runs from its start; the next stop runs it again.
    for flushes in [1, 1] {
        let ours = run_from(&mut translator, &spanning, 40);
        assert_eq!(difference(&ours, &expected), None);
        assert_eq!(
            (stats(&translator).flushes, blocks(&translator).len()),
            (flushes, 1)
        );
    }
}

/// ADDS r0, #1; ADCS r1, r0 (T1); CMP r0, #5; ADCS r1, r0; MOVS r3, #0; STR r0, [r2]; B .
const READS_FLAGS: [u16; 7] = [0x3001, 0x4141, 0x2805, 0x4141, 0x2300, 0x6010, B_SELF];

#[test]
fn a_run_on_from_a_version_s_boundary_after_the_state_changed_from_outside_is_exact() {
    let start = core(&READS_FLAGS, &[(access!(r[2]), RAM)]);
    let mut translators = translators(&start, 20);
    let changes: [fn(&mut Armv8mState); 3] = [
        |state| (state.n, state.z, state.c, state.v) = (1, 0, 1, 0),
        |state| (state.r[0], state.r[1], state.c) = (u32::MAX, 7, 1),
        |state| state.itstate = 0x08,
    ];
    for change in changes {
        for first in 1..=5 {
            check_altered(&mut translators, &start, (first, first + 10), &change);
        }
    }
}

/// ADD.W r0, r0, #1 (T3) six times; B .: each 2^22 cycles, so that the boundaries from the second on have the most a
/// block's cycles hold. A core at its start.
fn saturating() -> crate::Timed<Small> {
    let mut program = [0xF100, 0x0001].repeat(6);
    program.push(B_SELF);
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let cost = |class| {
        Cycles1::new(if class == CostClass::Refill {
            1
        } else {
            1 << 22
        })
        .expect("each class costs at least a cycle")
    };
    let mut start = core(&program, &[]);
    start.set_arch(Armv8m::new(config, cost).expect("the Armv8m configuration is valid"));
    start
}

/// The guest pcs of the block map of `translator`.
fn pcs(translator: &Translator<Armv8m, Small>) -> Vec<u32> {
    blocks(translator).iter().map(|block| block.pc).collect()
}

#[test]
fn the_table_holds_no_saturated_boundary() {
    let start = saturating();
    let mut translator = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    let each = 1 << 22;
    // The block and its version; the version stops at CODE + 4, after 2^22 cycles, a boundary in the table.
    let (_, first) = run_from(&mut translator, &start, each);
    assert_eq!((first.state().pc, first.now().get()), (CODE + 4, each));
    // The run from there enters the version at CODE + 4 and compiles nothing; it stops at CODE + 8, where the block's
    // cycles are the most there are, 2^23 - 1, which the run is charged.
    let (_, saturated) = run_from(&mut translator, &first, each + 1);
    let stopped = (saturated.state().pc, saturated.now().get());
    assert_eq!(
        (stopped, pcs(&translator)),
        ((CODE + 8, 2 * each - 1), vec![CODE, CODE])
    );
    // The run from CODE + 8 finds no boundary there in the table: it compiles a block from it, and that block's version,
    // which stops after its first instruction; the next run from there enters that block.
    for _ in 0..2 {
        let (end, ran) = run_from(&mut translator, &saturated, 2 * each);
        let state = (end, ran.state().pc, ran.state().r[0], ran.now().get());
        assert_eq!(state, (CoreState::Running, CODE + 12, 3, 3 * each - 1));
    }
    let after = (pcs(&translator), stats(&translator).flushes);
    assert_eq!(after, (vec![CODE, CODE, CODE + 8, CODE + 8], 0));
}

#[test]
fn a_sleeping_core_s_runs_across_a_version_are_exact() {
    // ADDS r0, #1; ADDS r1, #1; WFI (T1, §C2.4.491); ADDS r2, #1; B .: the stop after the first ADDS compiles the
    // version, whose WFI leaves the core asleep at a boundary of the version; each later run starts asleep and spends
    // its budget.
    let start = core(&[0x3001, 0x3101, 0xBF30, 0x3201, B_SELF], &[]);
    let mut translator = Translator::new().expect("the translator builds");
    let (_, stopped) = run_from(&mut translator, &start, 1);
    let (end, asleep) = run_from(&mut translator, &stopped, 100);
    assert_eq!((end, asleep.now()), (CoreState::Running, CycleAt::new(100)));
    let state = *asleep.state();
    let sleeping = u32::from(ExecutionState::Sleeping);
    assert_eq!(
        (state.pc, state.r[2], state.execution_state),
        (CODE + 6, 0, sleeping)
    );
    let entries = stats(&translator).entries;
    let (_, again) = run_from(&mut translator, &asleep, 200);
    assert_eq!(
        (again.now(), again.state().pc),
        (CycleAt::new(200), CODE + 6)
    );
    assert_eq!(stats(&translator).entries, entries);
    check(&start, 12);
}

#[test]
fn the_memory_a_version_writes_is_exact_at_each_boundary() {
    // MOVS r0, #5; STR r0, [r3]; ADDS r0, #1; STRB r0, [r3, #5] (T1, §C2.4.226); STRH r0, [r3, #6] (T1); B .
    let program = [0x2005, 0x6018, 0x3001, 0x7158, 0x80D8, B_SELF];
    check(&core(&program, &[(access!(r[3]), RAM)]), 16);
}

#[test]
fn repeated_stops_inside_a_block_compile_patch_and_allocate_nothing() {
    // ADDS r0, #1; ADDS r1, #1; ADDS r2, #1; B back (T2): 123 an iteration, the first stops compiling the block's
    // version and patching its check and its back edge.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&[0x3001, 0x3101, 0x3201, 0xE7FB], &[]);
    for deadline in 1..=400 {
        assert_eq!(
            run(&mut translator, &mut core, deadline),
            CoreState::Running
        );
    }
    let warm = stats(&translator);
    let mut ends = Vec::with_capacity(2000);
    let counted = allocations(|| {
        for deadline in 401..2401 {
            ends.push(run(&mut translator, &mut core, deadline));
        }
    });
    assert!(ends.iter().all(|&e| e == CoreState::Running), "{ends:?}");
    // The deadline 2400 falls in the 20th iteration's B, which ends at 20 * 123.
    assert_eq!(core.now(), CycleAt::new(2460));
    assert_eq!(counted, 0);
    let now = stats(&translator);
    assert_eq!(
        (now.blocks, now.patches, now.flushes),
        (warm.blocks, warm.patches, 0)
    );
    assert_eq!(warm.blocks, BLOCK_AND_VERSION);
}

#[test]
fn the_longest_block_and_its_version_fit_the_smallest_arena() {
    // 48 `STMDB r0, {r0-r12, lr}` (T1, §C2.4.223), the emitter that writes the most code, each 10 + 14; then B .: the
    // deadline falls in the last one, after 47 * 24 = 1128 cycles, which the version runs to its end.
    let mut program = [0xE900, 0x5FFF].repeat(48);
    program.push(B_SELF);
    let start = core(&program, &[(access!(r[0]), RAM + 0x100)]);
    let mut reference = start.clone();
    reference.set_arch(arch(1));
    let theirs = run_from(
        &mut with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds"),
        &reference,
        1129,
    );
    let mut translator =
        with_arena(SMALLEST).expect("the translator with the smallest arena builds");
    let ours = run_from(&mut translator, &start, 1129);
    assert_eq!(difference(&ours, &theirs), None);
    assert_eq!(ours.1.state().pc, CODE + 4 * 48);
    let range = code_range(&translator);
    assert!(range.end - range.start <= SMALLEST, "{range:x?}");
    assert_eq!(
        (stats(&translator).blocks, stats(&translator).flushes),
        (BLOCK_AND_VERSION, 0)
    );
}

#[test]
fn the_block_map_lists_a_version_as_a_block_of_its_own() {
    // ADDS r0, #1; NOP; B .: the stop after ADDS compiles the version after the block.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&[0x3001, NOP, B_SELF], &[]);
    assert_eq!(run(&mut translator, &mut core, 1), CoreState::Running);
    let map = blocks(&translator);
    let pcs: Vec<u32> = map.iter().map(|b| b.pc).collect();
    assert_eq!(pcs, [CODE, CODE]);
    assert_eq!(map[0].range.end, map[1].range.start, "{map:x?}");
    let arena = code_range(&translator);
    assert!(map[1].range.end <= arena.end, "{map:x?}");
    for block in &map {
        assert_eq!(block.code, crate::host_bytes(block.range.clone()));
    }
}

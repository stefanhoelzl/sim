//! Code in RAM (specs/planned/memory-access/code-in-ram.md): a store that changes translated code takes effect at the
//! next instruction, also in an IT block and as a block's last instruction, after an `STM` has written all its
//! registers, and at the next pass of the running block's own earlier code; each program in one run and in a run split
//! at every cycle, at the full block cap and at cap 1. The key of the code: the first run takes it without a flush, a
//! core of other code or a clone flushes the cache once, a change flushes once, a write of the same bytes not at all,
//! and a store that changes code and then faults once; a warm run that changes code allocates nothing.
//!
//! The cycles: the test's costs (main.rs, `cost`); the encodings follow DDI0553 rB.z, each at its instruction.

use sim::memory::{
    AccessKind, Chip, ExecutableMemory, Fault, FaultKind, MemoryMapped, Pieces, Ram, Soc, Target,
    Width,
};
use sim::time::{CycleAt, Instant};
use sim::{Core, CycleBudget, RunEnd};
use sim_engine::__private::{stats, with_arena};
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Armv8mState};
use sim_test_support::allocations;

use crate::{B_SELF, Field, RAM, clock, isa};

/// The RAM's bytes: the code and its data.
const SIZE: u32 = 0x100;

/// The test chip: one RAM at [`RAM`], executable.
const CHIP: &[Target<Ram>] = &[Target {
    base: RAM,
    size: SIZE,
    peek: Some(Ram::peek),
    read: Ram::read,
    write: Ram::write,
}];

/// The test chip's type.
struct RamChip;

impl Chip for RamChip {
    type State = Ram;
    const TARGETS: &'static [Target<Ram>] = CHIP;
}

/// `BKPT #0` (§C2.4.25): the run ends at it.
const BKPT: u16 = 0xBE00;

/// `STRH r1, [r2]` (T1, §C2.4.228).
const STRH: u16 = 0x8011;

/// The RAM with `code` at `at`, zero elsewhere.
fn chip(code: &[u16], at: u32) -> Soc<RamChip> {
    let mut bytes = vec![0; SIZE as usize];
    for (k, halfword) in code.iter().enumerate() {
        let offset = at as usize + 2 * k;
        bytes[offset..offset + 2].copy_from_slice(&halfword.to_le_bytes());
    }
    Soc::new(Ram::new(bytes))
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

/// A core at `RAM + at`, which holds `code`, in Thumb state, with the registers `regs`, on blocks of at most `cap`.
fn core_at(code: &[u16], at: u32, regs: &[(Field, u32)], cap: usize) -> Core<Armv8m, Soc<RamChip>> {
    let mut state = Armv8mState {
        t: 1,
        pc: RAM + at,
        ..Armv8mState::default()
    };
    for &(slot, value) in regs {
        *slot(&mut state) = value;
    }
    Core {
        isa: isa(cap),
        state,
        soc: chip(code, at),
        clock: clock(),
        budget: CycleBudget::new(CycleAt::ZERO),
    }
}

/// [`core_at`] the RAM's start.
fn core(code: &[u16], regs: &[(Field, u32)], cap: usize) -> Core<Armv8m, Soc<RamChip>> {
    core_at(code, 0, regs, cap)
}

/// Runs `core` on `translator` to its BKPT, one run per deadline of `slices`; the last end.
fn run_to_bkpt(
    translator: &mut Translator<Armv8m, RamChip>,
    core: &mut Core<Armv8m, Soc<RamChip>>,
    slices: impl IntoIterator<Item = u64>,
) -> RunEnd {
    let mut end = RunEnd::BudgetSpent;
    for deadline in slices {
        core.budget.set_deadline(CycleAt::new(deadline));
        end = translator.run(core);
        if end != RunEnd::BudgetSpent {
            break;
        }
    }
    end
}

/// `start` run to its BKPT in one run and in a run split at every cycle, at block caps 48 and 1: each run ends at the
/// BKPT with the same state, cycles, and memory. The run of cap 48 in one run.
fn check(start: &Core<Armv8m, Soc<RamChip>>) -> Core<Armv8m, Soc<RamChip>> {
    let mut one = start.clone();
    let end = run_to_bkpt(&mut Translator::new().unwrap(), &mut one, [10_000]);
    assert!(matches!(end, RunEnd::Breakpoint { .. }), "{end:?}");
    let cycles = one.budget.now().get();
    for cap in [48, 1] {
        let mut whole = start.clone();
        whole.isa = isa(cap);
        let mut split = whole.clone();
        let end = run_to_bkpt(&mut Translator::new().unwrap(), &mut whole, [10_000]);
        assert_eq!(end, RunEnd::Breakpoint { pc: one.state.pc }, "cap {cap}");
        let split_end = run_to_bkpt(&mut Translator::new().unwrap(), &mut split, 1..=cycles);
        assert_eq!(split_end, end, "cap {cap}, split");
        for (run, name) in [(&whole, "one run"), (&split, "split")] {
            assert_eq!(run.state, one.state, "cap {cap}, {name}");
            assert_eq!(run.budget.now(), one.budget.now(), "cap {cap}, {name}");
            assert_eq!(run.soc, one.soc, "cap {cap}, {name}");
        }
    }
    one
}

/// A loop of three passes whose `STRH` writes r1 over the instruction right after it, no barrier between, `MOVS r0,
/// #1` (T1, §C2.4.119) at first; then `ADDS r5, r5, r0` (T1, §C2.4.7), `EORS r1, r3` (T1, §C2.4.48), `ADDS r4, #1`
/// (T2, §C2.4.5), `CMP r4, #3` (T1, §C2.4.40), `BNE` back (T1, §C2.4.19), and BKPT. r1 starts as `MOVS r0, #1`
/// and turns into `MOVS r0, #7` and back by the EORS with r3 = 6.
const NEXT: [u16; 8] = [STRH, 0x2001, 0x182D, 0x4059, 0x3401, 0x2C03, 0xD1F8, BKPT];

/// The registers of [`NEXT`] whose store writes at `target`: r1 `MOVS r0, #1`, r2 the target, r3 6.
fn next_regs(target: u32) -> [(Field, u32); 3] {
    [
        (access!(r[1]), 0x2001),
        (access!(r[2]), RAM + target),
        (access!(r[3]), 6),
    ]
}

/// The first pass writes the bytes there, the second `MOVS r0, #7`, the third `MOVS r0, #1` again: each pass runs
/// what it wrote, r5 = 1 + 7 + 1.
#[test]
fn a_store_into_the_next_instruction_runs_the_new_one() {
    let end = check(&core(&NEXT, &next_regs(2), 48));
    let s = end.state;
    assert_eq!((s.r[0], s.r[4], s.r[5], s.pc), (1, 3, 9, RAM + 14));
}

/// [`NEXT`] with `MOVS r0, #1` before the store, which writes there: each pass runs the code the pass before wrote, and
/// the pass that writes it goes on with its own: r0 1, 1, 7; r5 = 9.
#[test]
fn a_store_into_the_running_block_s_earlier_code_runs_at_the_next_pass() {
    let earlier = [0x2001, STRH, 0x182D, 0x4059, 0x3401, 0x2C03, 0xD1F8, BKPT];
    let end = check(&core(&earlier, &next_regs(0), 48));
    let s = end.state;
    assert_eq!((s.r[0], s.r[4], s.r[5], s.pc), (7, 3, 9, RAM + 14));
}

/// `CMP r3, r3` (T1, §C2.4.40), `ITTT EQ` (§C2.4.66), `STRHEQ` over the next instruction, `MOVEQ r0, #1` turned into
/// `MOVEQ r0, #7`, `ADDEQ r0, #2` (T2), BKPT: the new instruction runs in the IT block, under its condition, and the
/// one after it too: r0 9, the flags of the CMP.
#[test]
fn a_store_into_the_next_instruction_in_an_it_block_runs_the_new_one() {
    let code = [0x429B, 0xBF02, STRH, 0x2001, 0x3002, BKPT];
    let regs = [(access!(r[1]), 0x2007), (access!(r[2]), RAM + 6)];
    let end = check(&core(&code, &regs, 48));
    let s = end.state;
    assert_eq!((s.r[0], s.z, s.c, s.itstate, s.pc), (9, 1, 1, 0, RAM + 10));
}

/// `STM r2!, {r1, r3}` (T1, §C2.4.222) over the code after it in its block: two words of four instructions, `MOVS r0,
/// #1`, `MOVS r1, #1`, `MOVS r3, #1`, `B .`, become `MOVS r0, #5`, `MOVS r1, #6`, `MOVS r3, #7`, BKPT. The STM writes
/// both registers and its base before the new code runs.
#[test]
fn an_stm_whose_first_store_changes_code_writes_all_its_registers_first() {
    let code = [
        0xC20A, 0x2402, 0x3403, 0x2504, 0x2001, 0x2101, 0x2301, B_SELF,
    ];
    let regs = [
        (access!(r[1]), 0x2106_2005),
        (access!(r[2]), RAM + 8),
        (access!(r[3]), 0xBE00_2307),
    ];
    let end = check(&core(&code, &regs, 48));
    let s = end.state;
    let regs = (s.r[0], s.r[1], s.r[2], s.r[3], s.r[4], s.r[5]);
    assert_eq!(regs, (5, 6, RAM + 16, 7, 5, 4));
    assert_eq!(s.pc, RAM + 14);
}

/// The first run takes the core's key with no flush; each pass of [`NEXT`] that changes the code flushes once, the
/// pass that writes the bytes there none.
#[test]
fn each_change_of_code_flushes_once_and_a_write_of_the_same_bytes_none() {
    let mut translator = Translator::new().unwrap();
    let mut core = core(&NEXT, &next_regs(2), 48);
    // The first pass: STRH 4, MOVS, ADDS, EORS, ADDS, CMP 1 each, BNE 20 and its refill 100.
    assert_eq!(
        run_to_bkpt(&mut translator, &mut core, [129]),
        RunEnd::BudgetSpent
    );
    assert_eq!((core.state.pc, core.state.r[5]), (RAM, 1));
    assert_eq!(stats(&translator).flushes, 0);
    let end = run_to_bkpt(&mut translator, &mut core, [10_000]);
    assert_eq!(end, RunEnd::Breakpoint { pc: RAM + 14 });
    assert_eq!(stats(&translator).flushes, 2);
}

/// `MOVS r0, #1`; `MOVS r1, #2` and `MOVS r0, #3`; `MOVS r1, #4` (T1, §C2.4.119), each with `B .`: two codes.
const FIRST: [u16; 3] = [0x2001, 0x2102, B_SELF];
const SECOND: [u16; 3] = [0x2003, 0x2104, B_SELF];

/// Runs `core` on `translator` to `deadline`, the budget's end; its r0 and r1, and the translator's flushes.
fn ran(
    translator: &mut Translator<Armv8m, RamChip>,
    core: &mut Core<Armv8m, Soc<RamChip>>,
    deadline: u64,
) -> (u32, u32, u64) {
    let end = run_to_bkpt(translator, core, [deadline]);
    assert_eq!(end, RunEnd::BudgetSpent);
    (core.state.r[0], core.state.r[1], stats(translator).flushes)
}

/// A core of other code at the same addresses through one translator runs its own code: its key flushes the first
/// core's blocks, with no full arena; so does a clone's, while a core run on takes none.
#[test]
fn a_core_of_other_code_or_a_clone_flushes_the_cache_once() {
    let mut translator = with_arena(1 << 20).unwrap();
    let mut first = core(&FIRST, &[], 48);
    assert_eq!(ran(&mut translator, &mut first, 3), (1, 2, 0));
    assert_eq!(ran(&mut translator, &mut first, 500), (1, 2, 0));
    let mut second = core(&SECOND, &[], 48);
    assert_eq!(ran(&mut translator, &mut second, 3), (3, 4, 1));
    let (mut clone, mut alone) = (second.clone(), second.clone());
    assert_eq!(ran(&mut translator, &mut clone, 500), (3, 4, 2));
    ran(&mut Translator::new().unwrap(), &mut alone, 500);
    assert_eq!(clone.state, alone.state);
}

/// `STR r1, [r0]` (T1, §C2.4.224) of a word at the RAM's last byte, over the instruction right after it, `MOVS r0, #1`
/// in the RAM's last halfword: its byte in the RAM changes the code, its halfword past the window faults. The run
/// ends with the fault, and the next run flushes once and clears the changed byte.
#[test]
fn a_store_that_changes_code_then_faults_flushes_once() {
    let mut translator = Translator::new().unwrap();
    let mut core = core_at(
        &[0x6001, 0x2001],
        SIZE - 4,
        &[(access!(r[0]), RAM + SIZE - 1)],
        48,
    );
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: RAM + SIZE - 1,
        access: AccessKind::Write,
    };
    let pc = RAM + SIZE - 4;
    assert_eq!(
        run_to_bkpt(&mut translator, &mut core, [100]),
        RunEnd::Fault { pc, fault }
    );
    assert_eq!(stats(&translator).flushes, 0);
    // The byte written, r1's 0: `MOVS r0, #1` became 0x0001.
    let ram = core.soc.state().bytes();
    assert_eq!(ram[(SIZE - 2) as usize..], [0x01, 0x00]);
    // A loop at the start, where no mark is: `STR r1, [r2]` (T1, §C2.4.224) into data that holds no code, and `B` back
    // to it (T2, §C2.4.19), 124 cycles a pass. The first run's key check flushes the cache once and clears the changed
    // byte, so that the loop's store exits no block: a warm run of eight passes enters the code twice, from the stop
    // inside the loop and where the last pass doesn't fit the budget.
    let at = Instant::from_ps(0);
    core.soc
        .write(Pieces::split(RAM, Width::W32), 0xE7FD_6011, at)
        .unwrap();
    core.state.pc = RAM;
    core.state.r[2] = RAM + 0x80;
    assert_eq!(
        run_to_bkpt(&mut translator, &mut core, [1_000]),
        RunEnd::BudgetSpent
    );
    let warm = stats(&translator);
    let deadline = core.budget.now().get() + 8 * 124;
    assert_eq!(
        run_to_bkpt(&mut translator, &mut core, [deadline]),
        RunEnd::BudgetSpent
    );
    let ran = stats(&translator);
    assert_eq!((core.state.pc, ran.flushes), (RAM, 1));
    assert_eq!((ran.entries, ran.blocks), (warm.entries + 2, warm.blocks));
}

/// A warm run of [`NEXT`] for 200 passes, each changing the code, flushes and translates again and allocates nothing.
#[test]
fn a_warm_run_that_changes_code_allocates_nothing() {
    // NEXT with CMP r4, #200 (0x2CC8).
    let mut program = NEXT;
    program[5] = 0x2CC8;
    let mut translator = Translator::new().unwrap();
    let mut core = core(&program, &next_regs(2), 48);
    assert_eq!(
        run_to_bkpt(&mut translator, &mut core, [2_000]),
        RunEnd::BudgetSpent
    );
    let before = stats(&translator).flushes;
    core.budget.set_deadline(CycleAt::new(1_000_000));
    let mut end = None;
    let counted = allocations(|| end = Some(translator.run(&mut core)));
    assert_eq!(end, Some(RunEnd::Breakpoint { pc: RAM + 14 }));
    assert!(stats(&translator).flushes > before + 100);
    assert_eq!(counted, 0);
}

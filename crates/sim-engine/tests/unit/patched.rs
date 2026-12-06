//! The write limit and the patched exit (specs/planned/memory-access/fast-path.md, "The patched exit",
//! `write-below-code`, `patched-exit`): a store just below the code translated from its target is served and changes
//! no code; one at its first byte goes to the helper, changes the code once, and leaves at its instruction's end, the
//! next instruction the new code; in a memory and in a small range. A load whose read callback changes code leaves the
//! same way; a store after a flag setter keeps its flags.
//!
//! The cycles: the test's costs (main.rs, `cost`); the encodings follow DDI0553 rB.z, each at its instruction.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, View, Width,
};
use sim::time::CycleAt;
use sim::{CycleBudget, RunEnd};
use sim_engine::__private::stats;
use sim_engine::{Core, Translator};
use sim_isa_armv8m::{Armv8m, Armv8mState};
use sim_model_bench::memory::Ram;

use crate::{clock, isa};

/// The base of each test chip's one target.
const BASE: u32 = 0x2000_0000;

/// `STRH r1, [r2]` (T1, §C2.4.228), `STRH r4, [r3]`, `MOVS r0, #1` and `#7` (T1, §C2.4.119), `LDR r1, [r2]` (T1,
/// §C2.4.78), `ADDS r5, r5, #1` (T1, §C2.4.5), `BKPT #0` (§C2.4.25).
const STRH: u16 = 0x8011;
const STRH_R4_R3: u16 = 0x801C;
const MOVS_1: u16 = 0x2001;
const MOVS_7: u16 = 0x2007;
const LDR: u16 = 0x6811;
const ADDS: u16 = 0x1C6D;
const BKPT: u16 = 0xBE00;
/// `NOP` (T1, §C2.4.128), which keeps the flags.
const NOP: u16 = 0xBF00;

/// A chip of one target of the model `M` at [`BASE`].
struct One<M>(core::marker::PhantomData<M>);

impl<M: MemoryView + Clone + core::fmt::Debug + Default + PartialEq + 'static> Chip for One<M> {
    type State = M;
    const TARGETS: &'static [Target<M>] = &[Target {
        base: BASE,
        shape: Shape::of::<M>(),
        read: sim::memory::read,
        write: sim::memory::write,
    }];
}

/// A core of `One<M>` with `code` at `at`, the registers `regs` set.
fn core<M>(code: &[u16], at: u32, regs: &[(usize, u32)]) -> Core<Armv8m, Bus<One<M>>>
where
    One<M>: Chip<State = M>,
    M: Default,
{
    let mut bus = Bus::new(M::default());
    let bytes = bus.view_mut(BASE).expect("the target has bytes");
    for (k, halfword) in code.iter().enumerate() {
        let offset = at as usize + 2 * k;
        bytes[offset..offset + 2].copy_from_slice(&halfword.to_le_bytes());
    }
    let mut state = Armv8mState {
        t: 1,
        pc: BASE + at,
        ..Armv8mState::default()
    };
    for &(r, value) in regs {
        state.r[r] = value;
    }
    Core::new(
        isa(48),
        state,
        clock(),
        CycleBudget::new(CycleAt::ZERO),
        bus,
    )
}

/// Runs `core` to its BKPT: its end and the translator's flushes.
fn run<C: Chip>(core: &mut Core<Armv8m, Bus<C>>) -> (RunEnd, u64) {
    let mut translator = Translator::<Armv8m, C>::new().expect("the translator builds");
    core.budget.set_deadline(CycleAt::new(10_000));
    let end = translator.run(core);
    (end, stats(&translator).flushes)
}

/// The halfword at `offset` of the target's bytes.
fn halfword<C: Chip>(core: &Core<Armv8m, Bus<C>>, offset: usize) -> u16 {
    let bytes = core.bus().view(BASE).expect("the target has bytes");
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

/// The program at `at` of a target of `M`: a store just below its code, served, then one over the first instruction
/// with its own bytes, which changes the code: one flush, and the run goes on to the BKPT.
fn below_and_at<M>(at: u32)
where
    One<M>: Chip<State = M>,
    M: Default,
{
    let program = [STRH, STRH_R4_R3, MOVS_1, BKPT];
    let regs = [
        (1, 0xABCD),
        (2, BASE + at - 2),
        (3, BASE + at),
        (4, u32::from(STRH)),
    ];
    let mut core = core::<M>(&program, at, &regs);
    let (end, flushes) = run(&mut core);
    assert_eq!(
        (end, flushes),
        (RunEnd::Breakpoint { pc: BASE + at + 6 }, 1)
    );
    let offset = at as usize;
    assert_eq!(
        (halfword(&core, offset - 2), halfword(&core, offset)),
        (0xABCD, STRH)
    );
    assert_eq!(core.state.r[0], 1);
}

/// In a memory, code at 0x8000 of 64 KiB of RAM.
#[test]
fn a_store_below_the_code_of_a_memory_is_served_and_one_at_it_changes_the_code() {
    below_and_at::<Ram<0x1_0000>>(0x8000);
}

/// In a small range, code at 0x40 of 256 bytes of RAM.
#[test]
fn a_store_below_the_code_of_a_small_range_is_served_and_one_at_it_changes_the_code() {
    below_and_at::<Ram<0x100>>(0x40);
}

/// A store of a NOP over the next instruction after `ADDS r5, r5, #1` from `0xFFFF_FFFF`: the NOP runs, and the flags
/// are the ADDS's, Z and C set.
#[test]
fn a_store_that_changes_code_after_a_flag_setter_keeps_its_flags() {
    let program = [ADDS, STRH, MOVS_1, BKPT];
    let regs = [(1, u32::from(NOP)), (2, BASE + 4), (5, u32::MAX)];
    let mut core = core::<Ram<0x100>>(&program, 0, &regs);
    let (end, _) = run(&mut core);
    let s = core.state;
    assert_eq!(end, RunEnd::Breakpoint { pc: BASE + 6 });
    assert_eq!((s.r[0], s.r[5], s.z, s.c), (0, 0, 1, 1));
}

/// 16 bytes whose last word's read runs a callback that writes `MOVS r0, #7` at offset 2 and answers the address of
/// offset 4 in Thumb state: a load that changes the code a fetch reads.
#[derive(Clone, Debug, Default, PartialEq)]
struct Rewriter;

impl MemoryView for Rewriter {
    const SIZE: u32 = 16;
    const BACKED: u32 = 16;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 12,
        end: 16,
        read: true,
        write: false,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        view.store(2, Width::W16, u32::from(MOVS_7))
            .map(|()| BASE + 5)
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

/// `LDR r1, [r2]` of the rewriting word, `MOVS r0, #1` after it turned into `MOVS r0, #7`, BKPT: the new instruction
/// runs after one flush.
#[test]
fn a_load_whose_callback_changes_code_leaves_at_its_instruction_s_end() {
    let mut core = core::<Rewriter>(&[LDR, MOVS_1, BKPT], 0, &[(2, BASE + 12)]);
    let (end, flushes) = run(&mut core);
    assert_eq!((end, flushes), (RunEnd::Breakpoint { pc: BASE + 4 }, 1));
    assert_eq!((core.state.r[0], core.state.r[1]), (7, BASE + 5));
}

/// `LDR.W pc, [r2]` (T3, §C2.4.78) of the rewriting word, which changes its own second halfword: no code follows a
/// branch, so it passes no exit and patches none; it branches to the BKPT at offset 4, and the change of code flushes
/// once.
#[test]
fn a_load_of_the_pc_that_changes_code_patches_no_exit() {
    let mut core = core::<Rewriter>(&[0xF8D2, 0xF000, BKPT], 0, &[(2, BASE + 12)]);
    let (end, flushes) = run(&mut core);
    assert_eq!((end, flushes), (RunEnd::Breakpoint { pc: BASE + 4 }, 1));
}

/// 32 bytes whose last word's read runs a callback that writes `MOVS r0, #7` (T1, §C2.4.119) at offset 16 and answers
/// the address of offset 16 in Thumb state: a load of the pc that rewrites the block it branches to.
#[derive(Clone, Debug, Default, PartialEq)]
struct Retarget;

impl MemoryView for Retarget {
    const SIZE: u32 = 32;
    const BACKED: u32 = 32;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 28,
        end: 32,
        read: true,
        write: false,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        view.store(16, Width::W16, u32::from(MOVS_7))
            .map(|()| BASE + 17)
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

/// `BX r3` (T1, §C2.4.27) to the block at offset 16, `MOVS r0, #1` and `BX r4`, which returns to `MOV r4, r5` (T1,
/// §C2.4.120) at offset 2, then `LDR.W pc, [r2]` (T3, §C2.4.78) of the rewriting word, which branches to the block at
/// 16, cached and in the indirect table, after its first instruction turned into `MOVS r0, #7`: no code follows the
/// load, so it passes no exit; the branch misses the table and runs the new code, then `BX r4` to the BKPT at 8.
#[test]
fn a_load_of_the_pc_that_rewrites_its_cached_target_runs_the_new_code() {
    let mut program = [BKPT; 10];
    program[..5].copy_from_slice(&[0x4718, 0x462C, 0xF8D2, 0xF000, BKPT]);
    program[8..].copy_from_slice(&[MOVS_1, 0x4720]);
    let regs = [(2, BASE + 28), (3, BASE + 17), (4, BASE + 3), (5, BASE + 9)];
    let mut core = core::<Retarget>(&program, 0, &regs);
    let (end, flushes) = run(&mut core);
    assert_eq!((end, flushes), (RunEnd::Breakpoint { pc: BASE + 8 }, 1));
    assert_eq!(core.state.r[0], 7);
}

/// `start` run to its BKPT in one run and in a run split at every cycle, each on a translator of its own: the split run
/// stops at every boundary, so that a stop's patch lies at the end of each instruction, also at the boundary the
/// patched exit writes over; both end at the BKPT with the same state, cycles, and memory. The run in one run.
fn split_as_one<M>(start: &Core<Armv8m, Bus<One<M>>>) -> Core<Armv8m, Bus<One<M>>>
where
    One<M>: Chip<State = M>,
{
    let mut one = start.clone();
    let (end, _) = run(&mut one);
    assert!(matches!(end, RunEnd::Breakpoint { .. }), "{end:?}");
    let mut split = start.clone();
    let mut translator = Translator::<Armv8m, One<M>>::new().expect("the translator builds");
    let mut split_end = RunEnd::BudgetSpent;
    for deadline in 1..=one.budget.now().get() {
        split.budget.set_deadline(CycleAt::new(deadline));
        split_end = translator.run(&mut split);
        if split_end != RunEnd::BudgetSpent {
            break;
        }
    }
    assert_eq!(split_end, end);
    assert_eq!(split.state, one.state);
    assert_eq!(split.budget.now(), one.budget.now());
    assert_eq!(split.bus(), one.bus());
    one
}

/// `STM r2!, {r1, r3}` (T1, §C2.4.222) at `at`, `MOVS r4, #2`, `ADDS r4, #3` (T2, §C2.4.5), `MOVS r5, #4`, then two
/// words of `MOVS r0, #1`, `MOVS r1, #1`, `MOVS r3, #1`, `B .` (T2, §C2.4.19), which the STM's first word turns into
/// `MOVS r0, #5`, `MOVS r1, #6`, its second into `MOVS r3, #7`, BKPT: the STM writes both words and its base before
/// the new code runs; one flush, in one run and in a run split at every cycle.
fn stm_whose_first_word_changes_code<M>(at: u32)
where
    One<M>: Chip<State = M>,
    M: Default,
{
    let program = [
        0xC20A, 0x2402, 0x3403, 0x2504, MOVS_1, 0x2101, 0x2301, 0xE7FE,
    ];
    let regs = [(1, 0x2106_2005), (2, BASE + at + 8), (3, 0xBE00_2307)];
    let start = core::<M>(&program, at, &regs);
    let (end, flushes) = run(&mut start.clone());
    assert_eq!(
        (end, flushes),
        (RunEnd::Breakpoint { pc: BASE + at + 14 }, 1)
    );
    let s = split_as_one(&start).state;
    let regs = (s.r[0], s.r[1], s.r[2], s.r[3], s.r[4], s.r[5]);
    assert_eq!(regs, (5, 6, BASE + at + 16, 7, 5, 4));
}

/// In a memory, the code at 0x8000 of 64 KiB of RAM.
#[test]
fn an_stm_whose_first_word_changes_code_of_a_memory_writes_all_its_words_first() {
    stm_whose_first_word_changes_code::<Ram<0x1_0000>>(0x8000);
}

/// In a small range, the code at 0x40 of 256 bytes of RAM.
#[test]
fn an_stm_whose_first_word_changes_code_of_a_small_range_writes_all_its_words_first() {
    stm_whose_first_word_changes_code::<Ram<0x100>>(0x40);
}

/// The program of [`below_and_at`] on blocks of two instructions: the store that changes the code is its block's last,
/// so that its patched exit lies before the block's exit, `give_back`'s `add` and the chainable `jmp`; the next block
/// runs the new code. In one run and in a run split at every cycle, whose stop's patch lies at that boundary too.
fn last_of_its_block<M>(at: u32)
where
    One<M>: Chip<State = M>,
    M: Default,
{
    let program = [STRH, STRH_R4_R3, MOVS_1, BKPT];
    let regs = [
        (1, 0xABCD),
        (2, BASE + at - 2),
        (3, BASE + at),
        (4, u32::from(STRH)),
    ];
    let mut start = core::<M>(&program, at, &regs);
    start.isa = isa(2);
    let (end, flushes) = run(&mut start.clone());
    assert_eq!(
        (end, flushes),
        (RunEnd::Breakpoint { pc: BASE + at + 6 }, 1)
    );
    let one = split_as_one(&start);
    let offset = at as usize;
    assert_eq!(
        (
            halfword(&one, offset - 2),
            halfword(&one, offset),
            one.state.r[0]
        ),
        (0xABCD, STRH, 1)
    );
}

#[test]
fn a_store_as_its_block_s_last_instruction_that_changes_code_of_a_memory_leaves_at_its_end() {
    last_of_its_block::<Ram<0x1_0000>>(0x8000);
}

#[test]
fn a_store_as_its_block_s_last_instruction_that_changes_code_of_a_small_range_leaves_at_its_end() {
    last_of_its_block::<Ram<0x100>>(0x40);
}

/// The load of [`a_load_whose_callback_changes_code_leaves_at_its_instruction_s_end`] and the load of the pc of
/// [`a_load_of_the_pc_that_rewrites_its_cached_target_runs_the_new_code`] in a run split at every cycle, whose stop's
/// patch lies at the end of the load too: the same end, state, cycles, and memory as in one run.
#[test]
fn a_load_that_changes_code_in_a_run_split_at_every_cycle_is_as_one_run() {
    let one = split_as_one(&core::<Rewriter>(
        &[LDR, MOVS_1, BKPT],
        0,
        &[(2, BASE + 12)],
    ));
    assert_eq!(one.state.r[0], 7);
    let mut program = [BKPT; 10];
    program[..5].copy_from_slice(&[0x4718, 0x462C, 0xF8D2, 0xF000, BKPT]);
    program[8..].copy_from_slice(&[MOVS_1, 0x4720]);
    let regs = [(2, BASE + 28), (3, BASE + 17), (4, BASE + 3), (5, BASE + 9)];
    let one = split_as_one(&core::<Retarget>(&program, 0, &regs));
    assert_eq!(one.state.r[0], 7);
}

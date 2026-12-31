//! `write-below-code` (specs/architecture/access-site.md, "Invariants not enforced by types") on a chip that lists an
//! interceptor and has no range: the write limits of the blocks lie in the context, which a lowering writes in the
//! middle of a run. The programs are those of lowered.rs and patched.rs: a store just below the translated code is
//! served and changes no code; one at it changes the code, which the next instruction runs; and another translator's
//! lowering reaches the first.
//!
//! The chips: [`One`] of a model `M` at [`BASE`], a RAM of 64 KiB (a memory) or of 4 KiB (a small range), beside a
//! master with an interceptor that never wakes. The encodings follow DDI0553 rB.z, each at its instruction.

use sim::CoreState;
use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Interceptor, Master, MemoryView, Shape, Target,
    View,
};
use sim_arch_armv8m::{Armv8m, Armv8mState};
use sim_engine::__private::{stats, without_fast_path};
use sim_engine::Translator;
use sim_model_bench::memory::Ram;

use crate::{Timed, arch, bkpt, marked};

/// The base of the RAM, and of the master's registers.
const BASE: u32 = 0x2000_0000;
const DMA: u32 = 0x4000_0000;

/// `STRH r1, [r2]` and `STRH r4, [r3]` (T1, §C2.4.228), `MOVS r0, #1` (T1, §C2.4.119), `BKPT #0` (§C2.4.25).
const STRH: u16 = 0x8011;
const STRH_R4_R3: u16 = 0x801C;
const MOVS_1: u16 = 0x2001;
const BKPT: u16 = 0xBE00;

/// A RAM of 64 KiB, a memory, and one of 4 KiB, a small range.
type Memory = Ram<0x1_0000>;
type Small = Ram<0x1000>;

/// 4 bytes of registers, which nothing accesses.
struct Registers;

impl MemoryView for Registers {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// A chip of the model `M` at [`BASE`], and of a master with an interceptor.
struct One<M>(core::marker::PhantomData<M>);

impl<M: MemoryView + Default + 'static> Chip for One<M> {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[
        Target {
            base: BASE,
            shape: Shape::of::<M>(),
            read: |(), view, access| sim::memory::read(&mut M::default(), view, access),
            write: |(), view, access, value| {
                sim::memory::write(&mut M::default(), view, access, value)
            },
        },
        Target {
            base: DMA,
            shape: Shape::of::<Registers>(),
            read: |(), view, access| sim::memory::read(&mut Registers, view, access),
            write: |(), view, access, value| {
                sim::memory::write(&mut Registers, view, access, value)
            },
        },
    ];
    const MASTERS: &'static [Master<()>] = &[Master {
        target: DMA,
        wake: |(), _, _| None,
        answer: |(), _, _, _| None,
    }];
    const INTERCEPTORS: &'static [Interceptor<()>] = &[Interceptor {
        target: DMA,
        catch_up: |(), _, _| {},
    }];
}

/// A core of `One<M>` with each halfword of `code` at its offset, and the registers `regs`.
fn core<M: MemoryView + Default + 'static>(
    code: &[(usize, u16)],
    regs: &[(usize, u32)],
) -> Timed<One<M>> {
    let mut bus = Bus::new(());
    let bytes = bus.view_mut(BASE).expect("the RAM has bytes");
    for &(at, halfword) in code {
        bytes[at..at + 2].copy_from_slice(&halfword.to_le_bytes());
    }
    let mut state = Armv8mState {
        t: 1,
        ..Armv8mState::default()
    };
    for &(r, value) in regs {
        state.r[r] = value;
    }
    crate::timed_of(arch(48), state, bus)
}

/// Runs `core` from `pc` to the `BKPT` at `end`, a store of 0xBE00 at `store` on the way; the flushes so far.
fn run<M: MemoryView + Default + 'static>(
    translator: &mut Translator<Armv8m, One<M>>,
    core: &mut Timed<One<M>>,
    (pc, end): (u32, u32),
    store: u32,
) -> u64 {
    core.jump(BASE + pc);
    core.state_mut().r[1] = u32::from(BKPT);
    core.state_mut().r[2] = BASE + store;
    let deadline = core.now().get() + 1_000;
    let ended: CoreState<_> = crate::run(translator, core, deadline);
    assert_eq!(ended, bkpt(BASE + end));
    stats(translator).flushes
}

/// `STRH r1, [r2]; BKPT` at 0x800 and a `BKPT` at 0x100.
const CODE: [(usize, u16); 3] = [(0x800, STRH), (0x802, BKPT), (0x100, BKPT)];
const STORES: (u32, u32) = (0x800, 0x802);
const LOWERS: (u32, u32) = (0x100, 0x100);

/// The code at 0x100 lowers the limit: a store just below it changes no code and flushes nothing; one at it changes the
/// code; and the limit stays, so that the next just below it changes none.
fn below_and_at_a_lowered_limit<M: MemoryView + Default + 'static>() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core::<M>(&CODE, &[]);
    run(&mut translator, &mut core, STORES, 0x40);
    let lowered = run(&mut translator, &mut core, LOWERS, 0);
    assert_eq!(lowered, 2, "each translation below the last");
    assert_eq!(run(&mut translator, &mut core, STORES, 0xFE), lowered);
    assert!(
        marked(&core, BASE + 0x100),
        "the store below changed no code"
    );
    let changed = run(&mut translator, &mut core, STORES, 0x100);
    assert!(
        !marked(&core, BASE + 0x100),
        "the store at it changed the code"
    );
    assert!(changed > lowered);
    let again = run(&mut translator, &mut core, STORES, 0xFE);
    assert_eq!(run(&mut translator, &mut core, STORES, 0xFE), again);
    assert!(marked(&core, BASE + 0x800), "no store changed the code");
}

#[test]
fn a_store_just_below_a_lowered_limit_of_a_memory_changes_no_code_one_at_it_does() {
    below_and_at_a_lowered_limit::<Memory>();
}

#[test]
fn a_store_just_below_a_lowered_limit_of_a_small_range_changes_no_code_one_at_it_does() {
    below_and_at_a_lowered_limit::<Small>();
}

/// A second translator lowers the bus's limit; the first, whose words are from before, finds it at its next run: its
/// store into the second's code changes the code.
#[test]
fn a_second_translator_s_lowering_reaches_the_first() {
    let [mut first, mut second] =
        [(); 2].map(|()| Translator::new().expect("the translator builds"));
    let mut core = core::<Memory>(&CODE, &[]);
    run(&mut first, &mut core, STORES, 0x400);
    run(&mut second, &mut core, LOWERS, 0);
    assert!(marked(&core, BASE + 0x100));
    run(&mut first, &mut core, STORES, 0x100);
    assert!(!marked(&core, BASE + 0x100), "the store changed the code");
}

/// In one run, whose first block lowers the limit: a store just below the code, served, then one over its first
/// instruction with its own bytes, which changes the code: the lowering's flush and one more.
fn below_and_at<M: MemoryView + Default + 'static>(at: u32) {
    let place = |k: usize| at as usize + 2 * k;
    let program = [STRH, STRH_R4_R3, MOVS_1, BKPT];
    let program: Vec<_> = program
        .into_iter()
        .enumerate()
        .map(|(k, h)| (place(k), h))
        .collect();
    let regs = [(3, BASE + at), (4, u32::from(STRH))];
    let mut core = core::<M>(&program, &regs);
    let mut translator = Translator::new().expect("the translator builds");
    let flushes = run(&mut translator, &mut core, (at, at + 6), at - 2);
    assert_eq!(flushes, 2);
    assert_eq!(core.state().r[0], 1);
    let bytes = core.bus().view(BASE).expect("the RAM has bytes");
    let halfword = |at: usize| u16::from_le_bytes([bytes[at], bytes[at + 1]]);
    assert_eq!((halfword(place(0) - 2), halfword(place(0))), (BKPT, STRH));
}

#[test]
fn a_store_below_the_code_of_a_memory_is_served_and_one_at_it_changes_the_code() {
    below_and_at::<Memory>(0x8000);
}

#[test]
fn a_store_below_the_code_of_a_small_range_is_served_and_one_at_it_changes_the_code() {
    below_and_at::<Small>(0x40);
}

/// `STM r2!, {r1, r3}` (T1, §C2.4.222) at `at`, `MOVS r4, #2`, then `MOVS r0, #1`, `MOVS r1, #1`, `MOVS r3, #1`, `B .`
/// (T2, §C2.4.19), which its words turn into `MOVS r0, #5`, `MOVS r1, #6`, `MOVS r3, #7`, and the `BKPT`: both words are
/// written before the new code runs, whole and cut at every cycle.
fn stm_over_its_block<M: MemoryView + Default + 'static>(at: u32) {
    let program = [0xC20A, 0x2402, MOVS_1, 0x2101, 0x2301, 0xE7FE];
    let place = |(k, h)| (at as usize + 2 * k, h);
    let program: Vec<_> = program.into_iter().enumerate().map(place).collect();
    let regs = [(1, 0x2106_2005), (2, BASE + at + 4), (3, 0xBE00_2307)];
    for slice in [1_000, 1] {
        let mut core = core::<M>(&program, &regs);
        core.state_mut().pc = BASE + at;
        let mut translator = Translator::new().expect("the translator builds");
        let mut end = CoreState::Running;
        while end == CoreState::Running {
            let deadline = core.now().get() + slice;
            end = crate::run(&mut translator, &mut core, deadline);
        }
        assert_eq!(end, bkpt(BASE + at + 10), "slices of {slice}");
        let r = core.state().r;
        assert_eq!((r[0], r[1], r[3], r[4]), (5, 6, 7, 2), "slices of {slice}");
    }
}

#[test]
fn an_stm_that_changes_its_own_block_in_a_memory_writes_all_its_words_first() {
    stm_over_its_block::<Memory>(0x8000);
}

#[test]
fn an_stm_that_changes_its_own_block_in_a_small_range_writes_all_its_words_first() {
    stm_over_its_block::<Small>(0x40);
}

/// The fast path is on for a chip that lists an interceptor: the site's `lea ecx, [rax - base]` (8D 88 and 32 bits) is in
/// the store's block, and isn't with the fast path off.
#[test]
fn the_translator_of_a_chip_that_lists_an_interceptor_has_its_map() {
    let site = [&[0x8D, 0x88][..], &BASE.wrapping_neg().to_le_bytes()].concat();
    for (mut translator, expected) in [
        (Translator::new().expect("the translator builds"), true),
        (without_fast_path().expect("the translator builds"), false),
    ] {
        let mut core = core::<Memory>(&CODE, &[]);
        run(&mut translator, &mut core, STORES, 0x40);
        let blocks = sim_engine::__private::blocks(&translator);
        let found = blocks
            .iter()
            .any(|block| block.code.windows(site.len()).any(|w| w == site));
        assert_eq!(found, expected);
    }
}

//! The lowered write limit (specs/planned/memory-access/site-layout.md, "Lowering", `write-below-code`, Decisions 5 and
//! 6): every write limit is an immediate of the code written; a translation below a writable plain range's limit lowers
//! it with a fresh code key, so that the key check flushes, counted; the lowered limit stays across later changes of
//! code; a second translator of the same core takes the core's limits at its key check. A read stops only at its
//! range's end.
//!
//! The chips: [`One`] of a model `M` at [`BASE`], a RAM of 64 KiB (a memory) or of 4 KiB (a small range); and
//! [`Lying`], whose target's functions answer a constant, so that a value read tells a served read. The encodings
//! follow DDI0553 rB.z, each at its instruction.

use sim::memory::{Bus, Chip, MemoryView, Shape, Target};
use sim::time::CycleAt;
use sim::{CycleBudget, RunEnd};
use sim_engine::__private::{blocks, marked, stats};
use sim_engine::{Core, Translator};
use sim_isa_armv8m::{Armv8m, Armv8mState};
use sim_model_bench::memory::Ram;

use crate::{clock, isa};

/// The base of each test chip's one target.
const BASE: u32 = 0x2000_0000;

/// `STRH r1, [r2]` (T1, §C2.4.228), `BKPT #0` (§C2.4.25).
const STRH: u16 = 0x8011;
const BKPT: u16 = 0xBE00;
/// `B` from 0x800 to 0x100 (T2, §C2.4.15): imm11 of (0x100 - 0x804) / 2.
const B_TO_0X100: u16 = 0xE47E;
/// `LDR r1, [r2]` (T1, §C2.4.78), `LDRH r3, [r4]` (T1, §C2.4.90), `LDRB r5, [r6]` (T1, §C2.4.81), `LDR r7, [r0]`.
const LDR: u16 = 0x6811;
const LDRH: u16 = 0x8823;
const LDRB: u16 = 0x7835;
const LDR_R7: u16 = 0x6807;

/// A RAM of 64 KiB, a memory, and one of 4 KiB, a small range.
type Memory = Ram<0x1_0000>;
type Small = Ram<0x1000>;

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

/// A core of `One<M>` with `STRH r1, [r2]; BKPT` at 0x800 and a `BKPT` at 0x100.
fn core<M>() -> Core<Armv8m, Bus<One<M>>>
where
    One<M>: Chip<State = M>,
    M: Default,
{
    with_code::<M>(&[(0x800, STRH), (0x802, BKPT), (0x100, BKPT)])
}

/// A core of `One<M>` with each halfword of `code` at its offset.
fn with_code<M>(code: &[(usize, u16)]) -> Core<Armv8m, Bus<One<M>>>
where
    One<M>: Chip<State = M>,
    M: Default,
{
    let mut bus = Bus::new(M::default());
    let bytes = bus.view_mut(BASE).expect("the target has bytes");
    for &(at, halfword) in code {
        bytes[at..at + 2].copy_from_slice(&halfword.to_le_bytes());
    }
    Core::new(
        isa(48),
        Armv8mState {
            t: 1,
            ..Armv8mState::default()
        },
        clock(),
        CycleBudget::new(CycleAt::ZERO),
        bus,
    )
}

/// Runs `core` from `pc` on `translator` to its end, a store of 0xBE00 at `store` on the way.
fn run<C: Chip>(
    translator: &mut Translator<Armv8m, C>,
    core: &mut Core<Armv8m, Bus<C>>,
    pc: u32,
    store: u32,
) -> RunEnd {
    core.state.pc = pc;
    core.state.r[1] = u32::from(BKPT);
    core.state.r[2] = store;
    core.budget
        .set_deadline(CycleAt::new(core.budget.now().get() + 1_000));
    translator.run(core)
}

/// The first translation from the RAM lowers its limit: one flush. A translation below it lowers it again: a second,
/// and the block translated before is gone. A translation above both lowers nothing.
#[test]
fn a_translation_below_the_limit_lowers_it_once_and_drops_the_blocks_before() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core::<Memory>();
    let end = run(&mut translator, &mut core, BASE + 0x800, BASE + 0x400);
    assert_eq!(
        (end, stats(&translator).flushes),
        (RunEnd::Breakpoint { pc: BASE + 0x802 }, 1)
    );
    assert_eq!(
        run(&mut translator, &mut core, BASE + 0x100, 0),
        RunEnd::Breakpoint { pc: BASE + 0x100 }
    );
    assert_eq!(stats(&translator).flushes, 2);
    assert!(
        blocks(&translator)
            .iter()
            .all(|block| block.pc != BASE + 0x800),
        "the block at 0x800, written with the old limit, is gone"
    );
    run(&mut translator, &mut core, BASE + 0x800, BASE + 0x40);
    assert_eq!(stats(&translator).flushes, 2);
}

/// A second translator lowers the core's limit; the first, its blocks written with the old one, flushes at its key
/// check, so its store into the second's code is a change of code, not a served store.
#[test]
fn a_second_translator_s_lowering_reaches_the_first() {
    let (mut first, mut second) = (
        Translator::new().expect("the translator builds"),
        Translator::new().expect("the translator builds"),
    );
    let mut core = core::<Memory>();
    run(&mut first, &mut core, BASE + 0x800, BASE + 0x400);
    run(&mut second, &mut core, BASE + 0x100, 0);
    assert!(marked(&core, BASE + 0x100));
    let flushes = stats(&first).flushes;
    let end = run(&mut first, &mut core, BASE + 0x800, BASE + 0x100);
    assert_eq!(end, RunEnd::Breakpoint { pc: BASE + 0x802 });
    assert!(
        !marked(&core, BASE + 0x100),
        "the store into translated code changed the code"
    );
    assert!(stats(&first).flushes > flushes);
}

/// A change of code keeps the lowered limit (Decision 6): after it, the block at 0x800 is written again and lowers
/// nothing, and its store just below the code changes no code.
#[test]
fn a_change_of_code_keeps_the_lowered_limit() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core::<Memory>();
    run(&mut translator, &mut core, BASE + 0x100, 0);
    run(&mut translator, &mut core, BASE + 0x800, BASE + 0x100);
    assert!(!marked(&core, BASE + 0x100), "the store changed the code");
    let flushes = stats(&translator).flushes;
    run(&mut translator, &mut core, BASE + 0x800, BASE + 0xFE);
    run(&mut translator, &mut core, BASE + 0x800, BASE + 0xFE);
    assert_eq!(stats(&translator).flushes, flushes);
    assert!(marked(&core, BASE + 0x800), "no store changed the code");
}

/// After a lowering by the code at 0x100 of `One<M>`, a store just below it changes no code and flushes nothing; one
/// at it changes the code, which the next run's key check flushes.
fn below_and_at_a_lowered_limit<M>()
where
    One<M>: Chip<State = M>,
    M: Default,
{
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core::<M>();
    run(&mut translator, &mut core, BASE + 0x100, 0);
    run(&mut translator, &mut core, BASE + 0x800, BASE + 0x40);
    let flushes = stats(&translator).flushes;
    assert_eq!(flushes, 1, "the lowering of 0x100 alone, 0x800 above it");
    run(&mut translator, &mut core, BASE + 0x800, BASE + 0xFE);
    assert_eq!(stats(&translator).flushes, flushes);
    assert!(
        marked(&core, BASE + 0x100),
        "the store below changed no code"
    );
    let end = run(&mut translator, &mut core, BASE + 0x800, BASE + 0x100);
    assert_eq!(end, RunEnd::Breakpoint { pc: BASE + 0x802 });
    assert!(
        !marked(&core, BASE + 0x100),
        "the store at the limit changed the code"
    );
    assert!(stats(&translator).flushes > flushes);
    let bytes = core.bus().view(BASE).expect("the target has bytes");
    assert_eq!(bytes[0xFE..0x102], [0x00, 0xBE, 0x00, 0xBE]);
}

/// In a memory: its limit an immediate of the block.
#[test]
fn a_store_just_below_a_lowered_limit_of_a_memory_changes_no_code_one_at_it_does() {
    below_and_at_a_lowered_limit::<Memory>();
}

/// In a small range: its limit an immediate of the routine, patched at the lowering.
#[test]
fn a_store_just_below_a_lowered_limit_of_a_small_range_changes_no_code_one_at_it_does() {
    below_and_at_a_lowered_limit::<Small>();
}

/// A block at 0x800 that branches to 0x100: the chain finds the block at 0x100, whose translation lowers the limit
/// inside it and flushes, so the exit stays unpatched and the run goes on to the BKPT at 0x100; the next run, no
/// lowering, patches it.
#[test]
fn a_lowering_inside_the_chain_leaves_its_exit_unpatched_and_the_run_goes_on() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = with_code::<Memory>(&[(0x800, B_TO_0X100), (0x100, BKPT)]);
    let end = run(&mut translator, &mut core, BASE + 0x800, 0);
    let ran = |translator: &Translator<Armv8m, One<Memory>>| {
        (stats(translator).flushes, stats(translator).patches)
    };
    assert_eq!(end, RunEnd::Breakpoint { pc: BASE + 0x100 });
    assert_eq!(ran(&translator), (2, 0));
    let end = run(&mut translator, &mut core, BASE + 0x800, 0);
    assert_eq!(end, RunEnd::Breakpoint { pc: BASE + 0x100 });
    assert_eq!(ran(&translator), (2, 1));
}

/// What the target of [`Lying`] answers a read through its functions: never its bytes, so that a value read tells a
/// read the code served, its bytes, from one through the helper (as `served.rs` does).
const ANSWER: u32 = 0xA5A5_A5A5;

/// A chip of one target at [`BASE`] of the shape of `M`, whose functions answer [`ANSWER`] and take no write.
struct Lying<M>(core::marker::PhantomData<M>);

impl<M: MemoryView + 'static> Chip for Lying<M> {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[Target {
        base: BASE,
        shape: Shape::of::<M>(),
        read: |(), _, _| Ok(ANSWER),
        write: |(), _, _, _| Ok(()),
    }];
}

/// In the target of `Lying<M>`, of `len` bytes, its code at its start: a word, a halfword, and a byte at its last bytes,
/// and a word of its code, are read from its bytes, served, none through its functions: a read's limit is its range's
/// end, not the code translated from it.
fn reads_to_the_end<M: MemoryView + 'static>(len: u32) {
    let mut translator = Translator::<Armv8m, Lying<M>>::new().expect("the translator builds");
    let mut bus = Bus::new(());
    let bytes = bus.view_mut(BASE).expect("the target has bytes");
    for (k, halfword) in [LDR, LDRH, LDRB, LDR_R7, BKPT].iter().enumerate() {
        bytes[2 * k..2 * k + 2].copy_from_slice(&halfword.to_le_bytes());
    }
    let end = len as usize;
    bytes[end - 4..end].copy_from_slice(&[0x44, 0x33, 0x22, 0x11]);
    let mut core = Core::new(
        isa(48),
        Armv8mState {
            t: 1,
            ..Armv8mState::default()
        },
        clock(),
        CycleBudget::new(CycleAt::ZERO),
        bus,
    );
    core.state.r[0] = BASE;
    core.state.r[4] = BASE + len - 2;
    core.state.r[6] = BASE + len - 1;
    let ran = run(&mut translator, &mut core, BASE, BASE + len - 4);
    assert_eq!(ran, RunEnd::Breakpoint { pc: BASE + 8 }, "{len:#x}");
    let state = &core.state;
    assert_eq!(
        (state.r[1], state.r[3], state.r[5], state.r[7]),
        (0x1122_3344, 0x1122, 0x11, 0x8823_6811),
        "{len:#x}: each read served from the bytes, none answered {ANSWER:#x}"
    );
}

/// In a memory: the site's read immediate, `len - bytes`.
#[test]
fn a_read_of_a_memory_stops_at_its_range_s_end_each_width() {
    reads_to_the_end::<Ram<0x1_0000>>(0x1_0000);
}

/// In a small range: the routine's read leaf, its range's end.
#[test]
fn a_read_of_a_small_range_stops_at_its_range_s_end_each_width() {
    reads_to_the_end::<Ram<0x100>>(0x100);
}

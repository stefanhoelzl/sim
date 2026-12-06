//! The synthetic maps (specs/planned/memory-access/fast-path.md, "Tests that decide done", Decision 17): chips made
//! for the fast path's systematic cases, each the test of one case, on which every access of interest gives the
//! helper's answer. The oracle is a translator with the fast path off (`__private::without_fast_path`): every access
//! through the helper.
//!
//! Each chip has its code in a flash of 64 KiB at [`CODE`], a load or a store of each form there, each followed by a
//! `BKPT`, and its targets' bytes filled with a pattern of their addresses. At each address of interest, from 4 bytes
//! before each edge to 4 bytes past it (a window's ends, a callback range's ends, a range's end short of its window's),
//! every form runs once on a core of the fast path and once on a core of the helper: the run's end (a fault with its
//! address), the state, the cycles, and every byte of the bus are the same after each.
//!
//! The encodings follow DDI0553 rB.z, each at its form.

use sim::CycleBudget;
use sim::RunEnd;
use sim::memory::{Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, View};
use sim::time::CycleAt;
use sim_engine::__private::without_fast_path;
use sim_engine::{Core, Translator};
use sim_isa_armv8m::{Armv8m, Armv8mState};
use sim_model_bench::memory::{Absent, Flash, Ram};

use crate::{clock, isa};

/// The flash that holds the forms, a memory of 64 KiB.
const CODE: u32 = 0x0800_0000;
const CODE_SIZE: u32 = 0x1_0000;

/// `BKPT #0` (§C2.4.25).
const BKPT: u16 = 0xBE00;

/// The forms, each an instruction with r1 the register it loads or stores, r2 its base, and r3 an index of 0: its
/// halfwords, the second [`BKPT`] for a 16-bit one.
const FORMS: [[u16; 2]; 12] = [
    // `LDRB r1, [r2]` (T1, §C2.4.81), `STRB r1, [r2]` (T1, §C2.4.226).
    [0x7811, BKPT],
    [0x7011, BKPT],
    // `LDRH r1, [r2]` (T1, §C2.4.90), `STRH r1, [r2]` (T1, §C2.4.233).
    [0x8811, BKPT],
    [0x8011, BKPT],
    // `LDR r1, [r2]` (T1, §C2.4.78), `STR r1, [r2]` (T1, §C2.4.224).
    [0x6811, BKPT],
    [0x6011, BKPT],
    // `LDRSB r1, [r2, r3]` (T1, §C2.4.98), `LDRSH r1, [r2, r3]` (T1, §C2.4.106).
    [0x56D1, BKPT],
    [0x5ED1, BKPT],
    // `LDAH r1, [r2]` (T1, §C2.4.73), `STLH r1, [r2]` (T1, §C2.4.221): aligned or UNALIGNED.
    [0xE8D2, 0x1F9F],
    [0xE8C2, 0x1F9F],
    // `LDA r1, [r2]` (T1, §C2.4.68), `STL r1, [r2]` (T1, §C2.4.216).
    [0xE8D2, 0x1FAF],
    [0xE8C2, 0x1FAF],
];

/// The bytes of a form's place in the flash: its instruction and `BKPT`s after it.
const PLACE: u32 = 8;

/// The value of the pattern at `addr`: a byte of its own for each address near another.
const fn pattern(addr: u32) -> u8 {
    (addr.wrapping_mul(7) ^ addr >> 8 ^ addr >> 16).to_le_bytes()[0]
}

/// A register block of `N` bytes, plain but for the word at `AT`: its read answers a value of its own, its write stores
/// the value's complement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Mid<const N: u32, const AT: u32>;

impl<const N: u32, const AT: u32> MemoryView for Mid<N, AT> {
    const SIZE: u32 = N;
    const BACKED: u32 = N;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: AT,
        end: AT + 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        Ok(0x5A00_0000 | access.offset() << 4 | access.width().bytes())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.store(access.offset(), access.width(), !value)
    }
}

/// `N` bytes whose every access runs a callback: a read answers a value of its own, a write stores the value's
/// complement.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Calls<const N: u32>;

impl<const N: u32> MemoryView for Calls<N> {
    const SIZE: u32 = N;
    const BACKED: u32 = N;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: N,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        Ok(0xA500_0000 | access.offset() << 4 | access.width().bytes())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.store(access.offset(), access.width(), !value)
    }
}

/// A window of `N` bytes whose first `B` the bus holds, the rest a range whose callbacks refuse every access: a plain
/// range that stops short of its window's end.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Short<const N: u32, const B: u32>;

impl<const N: u32, const B: u32> MemoryView for Short<N, B> {
    const SIZE: u32 = N;
    const BACKED: u32 = B;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: B,
        end: N,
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

/// `N` bytes whose reads run a callback and whose writes are plain: a range plain for writes alone, which the map
/// leaves out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Counted<const N: u32>;

impl<const N: u32> MemoryView for Counted<N> {
    const SIZE: u32 = N;
    const BACKED: u32 = N;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: N,
        read: true,
        write: false,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        view.load(access.offset(), access.width())
            .map(|value| value ^ 0x00FF_00FF)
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

/// A block of 64 bytes, its odd words callback registers as [`Mid`]'s: eight plain ranges in one target.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Comb;

/// The callback word at `at`.
const fn word(at: u32) -> CallbackRange {
    CallbackRange {
        start: at,
        end: at + 4,
        read: true,
        write: true,
    }
}

impl MemoryView for Comb {
    const SIZE: u32 = 64;
    const BACKED: u32 = 64;
    const RANGES: &'static [CallbackRange] = &[
        word(4),
        word(12),
        word(20),
        word(28),
        word(36),
        word(44),
        word(52),
        word(60),
    ];

    fn read(&mut self, _: &mut View<'_>, range: usize, access: Access) -> Result<u32, BusFault> {
        Ok(0x3C00_0000
            | u32::try_from(range).unwrap_or(0) << 12
            | access.offset() << 4
            | access.width().bytes())
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.store(access.offset(), access.width(), !value)
    }
}

/// A chip of a synthetic map: its state, and the edges inside its windows (a callback range's ends, a view's end short
/// of its window's), besides the windows' own ends.
trait Synthetic: Chip {
    const INNER: &'static [u32];
    fn state() -> Self::State;
}

/// A target at `base` of the model `M`, a field of the state `S` that `field` reaches.
macro_rules! target {
    ($base:expr, $model:ty, $field:tt) => {
        Target {
            base: $base,
            shape: Shape::of::<$model>(),
            read: |s, view, access| sim::memory::read(&mut s.$field, view, access),
            write: |s, view, access, value| sim::memory::write(&mut s.$field, view, access, value),
        }
    };
}

/// A chip type `$chip` whose state is a tuple struct of the models `$model`, in description order, at `$base`, the code
/// flash first; `$inner` its inner edges.
macro_rules! chip {
    ($chip:ident, $state:ident, [$($index:tt: $base:expr => $model:ty),+ $(,)?], $inner:expr) => {
        #[derive(Clone, Debug, Default, PartialEq)]
        struct $state(Flash<CODE_SIZE>, $($model),+);

        struct $chip;

        impl Chip for $chip {
            type State = $state;
            const TARGETS: &'static [Target<$state>] = &[
                target!(CODE, Flash<CODE_SIZE>, 0),
                $(target!($base, $model, $index)),+
            ];
        }

        impl Synthetic for $chip {
            const INNER: &'static [u32] = $inner;
            fn state() -> $state {
                $state::default()
            }
        }
    };
}

/// A RAM of 64 KiB, a memory.
type Ram64 = Ram<0x1_0000>;

// No small plain range: the memories alone, a range plain for writes alone, and a target of no bytes; no routine.
chip!(NoSmall, NoSmallState, [
    1: 0x2000_0000 => Ram64,
    2: 0x2400_0000 => Ram64,
    3: 0x3000_0000 => Counted<0x100>,
    4: 0x4000_0000 => Absent<0x100>,
], &[]);

// Exactly one small range, in Device memory.
chip!(OneSmall, OneSmallState, [
    1: 0x2000_0000 => Ram64,
    2: 0x4000_0000 => Ram<16>,
], &[]);

// Many targets with small ranges, in Normal and in Device memory, read-write and read-only, beside a target of
// callbacks only.
chip!(ManyTargets, ManyTargetsState, [
    1: 0x2000_0000 => Ram64,
    2: 0x3000_0000 => Ram<8>,
    3: 0x3000_0100 => Flash<8>,
    4: 0x3000_0200 => Ram<8>,
    5: 0x4000_0000 => Ram<8>,
    6: 0x4000_0400 => Ram<8>,
    7: 0x4000_0800 => Calls<16>,
    8: 0x4000_0C00 => Ram<8>,
    9: 0x4000_1000 => Ram<12>,
    10: 0x4000_1400 => Flash<8>,
    11: 0x4000_1800 => Ram<8>,
    12: 0x4000_1C00 => Ram<16>,
    13: 0x4000_2000 => Ram<8>,
    14: 0x4000_2400 => Ram<8>,
], &[]);

// One target with many ranges, in Device memory and in Normal memory.
chip!(OneTargetMany, OneTargetManyState, [
    1: 0x2000_0000 => Ram64,
    2: 0x3000_0000 => Comb,
    3: 0x4000_0000 => Comb,
], &[
    0x3000_0004, 0x3000_0008, 0x3000_000C, 0x3000_0010, 0x3000_0034, 0x3000_0038, 0x3000_003C,
    0x4000_0004, 0x4000_0008, 0x4000_0014, 0x4000_0018, 0x4000_003C,
]);

// Gaps between windows of small ranges: just below 64 KiB (a window leaf goes on), and just above (a gap leaf).
chip!(Gaps, GapsState, [
    1: 0x2000_0000 => Ram64,
    2: 0x4000_0000 => Ram<16>,
    3: 0x4001_000C => Ram<16>,
    4: 0x4002_0020 => Ram<16>,
    5: 0x4003_0034 => Ram<16>,
], &[]);

// Plain ranges adjacent in guest addresses: of one access, across targets, merged (two RAMs into a memory, two small
// RAMs into a small range); of another access, or past a range short of its window's end, not.
chip!(Merges, MergesState, [
    1: 0x2000_0000 => Ram<0x8000>,
    2: 0x2000_8000 => Ram<0x8000>,
    3: 0x2001_0000 => Flash<0x8000>,
    4: 0x2001_8000 => Short<0x100, 0x80>,
    5: 0x2001_8100 => Ram<0x100>,
    6: 0x4000_0000 => Ram<8>,
    7: 0x4000_0008 => Ram<8>,
    8: 0x4000_0010 => Ram<8>,
    9: 0x4000_0018 => Flash<8>,
    10: 0x4000_0020 => Short<16, 8>,
    11: 0x4000_0030 => Ram<8>,
], &[0x2001_8080, 0x4000_0028]);

// A small window at the top of the address space, its last byte at 0xFFFF_FFFF, below it a memory.
chip!(Top, TopState, [
    1: 0x2000_0000 => Ram64,
    2: 0xFFFE_0000 => Ram64,
    3: 0xFFFF_FFF0 => Ram<16>,
], &[]);

// A memory at the top of the address space.
chip!(TopMemory, TopMemoryState, [
    1: 0x2000_0000 => Ram64,
    2: 0xFFFF_0000 => Ram64,
], &[]);

// A callback range between plain ones: in a memory (64 KiB on each side), in a small target, in Normal and in Device
// memory; and a target of callbacks only.
chip!(Callbacks, CallbacksState, [
    1: 0x2000_0000 => Mid<0x2_0004, 0x1_0000>,
    2: 0x3000_0000 => Mid<16, 4>,
    3: 0x4000_0000 => Mid<16, 8>,
    4: 0x4000_0100 => Calls<16>,
], &[0x2001_0000, 0x2001_0004, 0x3000_0004, 0x3000_0008, 0x4000_0008, 0x4000_000C]);

// More memories than the context's slots: the ones past them through the routine.
chip!(Nine, NineState, [
    1: 0x2000_0000 => Ram64,
    2: 0x2002_0000 => Ram64,
    3: 0x2004_0000 => Ram64,
    4: 0x2006_0000 => Ram64,
    5: 0x2008_0000 => Ram64,
    6: 0x200A_0000 => Ram64,
    7: 0x200C_0000 => Ram64,
    8: 0x200E_0000 => Ram64,
    9: 0x4000_0000 => Ram64,
], &[]);

/// A core of `C` at the code, its every target's bytes the pattern, the forms in its flash.
fn core<C: Synthetic>() -> Core<Armv8m, Bus<C>> {
    let mut bus = Bus::new(C::state());
    for target in C::TARGETS {
        if let Some(bytes) = bus.view_mut(target.base) {
            for (k, byte) in bytes.iter_mut().enumerate() {
                let offset = u32::try_from(k).expect("a view's offset fits a u32");
                *byte = pattern(target.base.wrapping_add(offset));
            }
        }
    }
    let code = bus.view_mut(CODE).expect("the code flash has a view");
    for (k, form) in FORMS.iter().enumerate() {
        let halfwords = [form[0], form[1], BKPT, BKPT];
        for (h, halfword) in halfwords.iter().enumerate() {
            let at = k * PLACE as usize + 2 * h;
            code[at..at + 2].copy_from_slice(&halfword.to_le_bytes());
        }
    }
    Core::new(
        isa(48),
        Armv8mState {
            t: 1,
            pc: CODE,
            ..Armv8mState::default()
        },
        clock(),
        CycleBudget::new(CycleAt::ZERO),
        bus,
    )
}

/// Runs form `form` at `addr` on `core`, a store's value `value`: its end.
fn step<C: Chip>(
    translator: &mut Translator<Armv8m, C>,
    core: &mut Core<Armv8m, Bus<C>>,
    (form, addr, value): (usize, u32, u32),
) -> RunEnd {
    let place = u32::try_from(form).expect("a form's index fits a u32") * PLACE;
    core.state.pc = CODE + place;
    core.state.r[1] = value;
    core.state.r[2] = addr;
    core.state.r[3] = 0;
    core.budget
        .set_deadline(CycleAt::new(core.budget.now().get() + 1_000));
    translator.run(core)
}

/// The addresses of interest of `C`: from 4 bytes before each edge to 4 bytes past it.
fn addresses<C: Synthetic>() -> Vec<u32> {
    let mut edges: Vec<u32> = C::TARGETS
        .iter()
        .flat_map(|t| [t.base, t.base.wrapping_add(t.shape.size())])
        .chain(C::INNER.iter().copied())
        .collect();
    edges.sort_unstable();
    edges.dedup();
    let mut addresses: Vec<u32> = edges
        .iter()
        .flat_map(|&edge| (0..=8).map(move |k| edge.wrapping_sub(4).wrapping_add(k)))
        .collect();
    addresses.sort_unstable();
    addresses.dedup();
    addresses
}

/// Every form at every address of interest of `C` gives the same end, state, cycles, and bus on the fast path as
/// through the helper alone.
fn check<C: Synthetic>() {
    let mut fast = Translator::<Armv8m, C>::new().expect("the translator builds");
    let mut helper = without_fast_path::<Armv8m, C>().expect("the translator builds");
    let (mut on_fast, mut on_helper) = (core::<C>(), core::<C>());
    let mut completed = [0; FORMS.len()];
    for addr in addresses::<C>() {
        for (form, done) in completed.iter_mut().enumerate() {
            let value = 0x8C4A_2E19 ^ addr.rotate_left(13);
            let case = (form, addr, value);
            let ends = (
                step(&mut fast, &mut on_fast, case),
                step(&mut helper, &mut on_helper, case),
            );
            let label = format!("form {form} at {addr:#010x}");
            assert_eq!(ends.0, ends.1, "{label}: the end");
            assert_eq!(on_fast.state, on_helper.state, "{label}: the state");
            assert_eq!(
                on_fast.budget.now(),
                on_helper.budget.now(),
                "{label}: the cycles"
            );
            assert!(on_fast.bus() == on_helper.bus(), "{label}: the bus");
            *done += usize::from(matches!(ends.0, RunEnd::Breakpoint { .. }));
        }
    }
    // Every form completes somewhere: the cases reach accesses that succeed, not only faults.
    assert!(completed.iter().all(|&n| n > 0), "{completed:?}");
}

sim_test_support::test_each!(check_chip; [
    no_small_range = NoSmall,
    exactly_one_small_range = OneSmall,
    many_targets_with_small_ranges = ManyTargets,
    one_target_with_many_ranges = OneTargetMany,
    gaps_just_below_and_just_above_64_kib = Gaps,
    adjacent_ranges_merged_or_not = Merges,
    a_window_at_the_top_of_the_address_space = Top,
    a_memory_at_the_top_of_the_address_space = TopMemory,
    a_callback_range_between_plain_ones = Callbacks,
    more_memories_than_the_context_s_slots = Nine,
]);

/// [`check`] of the chip type of the value `_chip`.
fn check_chip<C: Synthetic>(_chip: C) {
    check::<C>();
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`), on one chip of each model.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let shapes =
        |targets: &[Target<CallbacksState>]| targets.iter().map(|t| t.shape).collect::<Vec<_>>();
    assert_eq!(
        shapes(Callbacks::TARGETS),
        [
            Shape::of::<Flash<CODE_SIZE>>(),
            Shape::of::<Mid<0x2_0004, 0x1_0000>>(),
            Shape::of::<Mid<16, 4>>(),
            Shape::of::<Mid<16, 8>>(),
            Shape::of::<Calls<16>>(),
        ]
    );
}

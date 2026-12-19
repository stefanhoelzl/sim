//! Code in RAM (specs/architecture/memory.md, "Code tracking"): a store that changes translated code takes effect at
//! the next instruction, also in an IT block and as a block's last instruction, after an `STM` has written all its
//! registers, and at the next pass of the running block's own earlier code; each program in one run and in a run split
//! at every cycle, at the full block cap and at cap 1. The key of the code: the first run takes it without a flush, a
//! core of other code or a clone flushes the cache once, a change flushes once, a write of the same bytes not at all,
//! and a store that changes code and then faults once; a warm run that changes code allocates nothing.
//!
//! The cycles: the test's costs (main.rs, `cost`); the encodings follow DDI0553 rB.z, each at its instruction.

use crate::End;
use crate::{STKERR, Timed, at_bkpt, bkpt, locked_up};
use sim::CoreState;
use sim::Transfers;
use sim::memory::{Bus, Chip, Shape, Target, Width};
use sim::time::Instant;
use sim_arch_armv8m::{Armv8m, Armv8mState};
use sim_engine::__private::{stats, with_arena};
use sim_engine::Translator;
use sim_model_bench::memory::Ram;
use sim_test_support::allocations;

use crate::{B_SELF, Field, RAM, arch};

/// The RAM's bytes: the code and its data.
const SIZE: u32 = 0x100;

/// The test chip: one RAM at [`RAM`], executable.
const CHIP: &[Target<Ram<SIZE>>] = &[Target {
    base: RAM,
    shape: Shape::of::<Ram<SIZE>>(),
    read: sim::memory::read,
    write: sim::memory::write,
}];

/// The test chip's type.
struct RamChip;

impl Chip for RamChip {
    type State = Ram<SIZE>;
    const TARGETS: &'static [Target<Ram<SIZE>>] = CHIP;
}

/// `BKPT #0` (§C2.4.25): the run ends at it.
const BKPT: u16 = 0xBE00;

/// `STRH r1, [r2]` (T1, §C2.4.228).
const STRH: u16 = 0x8011;

/// The RAM with `code` at `at`, zero elsewhere.
fn chip(code: &[u16], at: u32) -> Bus<RamChip> {
    let mut bytes = vec![0; SIZE as usize];
    for (k, halfword) in code.iter().enumerate() {
        let offset = at as usize + 2 * k;
        bytes[offset..offset + 2].copy_from_slice(&halfword.to_le_bytes());
    }
    let mut bus = Bus::new(Ram);
    bus.view_mut(RAM)
        .expect("the RAM has a view")
        .copy_from_slice(&bytes);
    bus
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

/// A core at `RAM + at`, which holds `code`, in Thumb state, with the registers `regs`, on blocks of at most `cap`.
fn core_at(code: &[u16], at: u32, regs: &[(Field, u32)], cap: usize) -> Timed<RamChip> {
    let mut state = Armv8mState {
        t: 1,
        pc: RAM + at,
        ..Armv8mState::default()
    };
    for &(slot, value) in regs {
        *slot(&mut state) = value;
    }
    crate::timed_of(arch(cap), state, chip(code, at))
}

/// [`core_at`] the RAM's start.
fn core(code: &[u16], regs: &[(Field, u32)], cap: usize) -> Timed<RamChip> {
    core_at(code, 0, regs, cap)
}

/// Runs `core` on `translator` to its BKPT, one run per deadline of `slices`; the last end.
fn run_to_bkpt(
    translator: &mut Translator<Armv8m, RamChip>,
    core: &mut Timed<RamChip>,
    slices: impl IntoIterator<Item = u64>,
) -> End {
    let mut end = CoreState::Running;
    for deadline in slices {
        end = crate::run(translator, core, deadline);
        if end != CoreState::Running {
            break;
        }
    }
    end
}

/// `start` run to its BKPT in one run and in a run split at every cycle, at block caps 48 and 1: each run ends at the
/// BKPT with the same state, cycles, and memory. The run of cap 48 in one run.
fn check(start: &Timed<RamChip>) -> Timed<RamChip> {
    let mut one = start.clone();
    let end = run_to_bkpt(
        &mut Translator::new().expect("the translator builds"),
        &mut one,
        [10_000],
    );
    assert!(at_bkpt(end), "{end:?}");
    let cycles = one.now().get();
    for cap in [48, 1] {
        let mut whole = start.clone();
        whole.set_arch(arch(cap));
        let mut split = whole.clone();
        let end = run_to_bkpt(
            &mut Translator::new().expect("the translator builds"),
            &mut whole,
            [10_000],
        );
        assert_eq!(end, bkpt(one.state().pc), "cap {cap}");
        let split_end = run_to_bkpt(
            &mut Translator::new().expect("the translator builds"),
            &mut split,
            1..=cycles,
        );
        assert_eq!(split_end, end, "cap {cap}, split");
        for (run, name) in [(&whole, "one run"), (&split, "split")] {
            assert_eq!(*run.state(), *one.state(), "cap {cap}, {name}");
            assert_eq!(run.now(), one.now(), "cap {cap}, {name}");
            assert_eq!(run.bus(), one.bus(), "cap {cap}, {name}");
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
    let s = *end.state();
    assert_eq!((s.r[0], s.r[4], s.r[5], s.pc), (1, 3, 9, RAM + 14));
}

/// [`NEXT`] with `MOVS r0, #1` before the store, which writes there: each pass runs the code the pass before wrote, and
/// the pass that writes it goes on with its own: r0 1, 1, 7; r5 = 9.
#[test]
fn a_store_into_the_running_block_s_earlier_code_runs_at_the_next_pass() {
    let earlier = [0x2001, STRH, 0x182D, 0x4059, 0x3401, 0x2C03, 0xD1F8, BKPT];
    let end = check(&core(&earlier, &next_regs(0), 48));
    let s = *end.state();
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
    let s = *end.state();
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
    let s = *end.state();
    let regs = (s.r[0], s.r[1], s.r[2], s.r[3], s.r[4], s.r[5]);
    assert_eq!(regs, (5, 6, RAM + 16, 7, 5, 4));
    assert_eq!(s.pc, RAM + 14);
}

/// The first run takes the core's key, and its first translation lowers the RAM's write limit, one flush; each pass of
/// [`NEXT`] writes into the translated code and flushes once, the pass that writes the bytes there too: the core keeps
/// no rule of the same bytes (study codetrack).
#[test]
fn each_write_into_translated_code_flushes_once_whatever_its_bytes() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&NEXT, &next_regs(2), 48);
    // The first pass: STRH 4, MOVS, ADDS, EORS, ADDS, CMP 1 each, BNE 20 and its refill 100.
    assert_eq!(
        run_to_bkpt(&mut translator, &mut core, [129]),
        CoreState::Running
    );
    assert_eq!((core.state().pc, core.state().r[5]), (RAM, 1));
    assert_eq!(stats(&translator).flushes, 2);
    let end = run_to_bkpt(&mut translator, &mut core, [10_000]);
    assert_eq!(end, bkpt(RAM + 14));
    assert_eq!(stats(&translator).flushes, 4);
}

/// `MOVS r0, #1`; `MOVS r1, #2` and `MOVS r0, #3`; `MOVS r1, #4` (T1, §C2.4.119), each with `B .`: two codes.
const FIRST: [u16; 3] = [0x2001, 0x2102, B_SELF];
const SECOND: [u16; 3] = [0x2003, 0x2104, B_SELF];

/// Runs `core` on `translator` to `deadline`, the budget's end; its r0 and r1, and the translator's flushes.
fn ran(
    translator: &mut Translator<Armv8m, RamChip>,
    core: &mut Timed<RamChip>,
    deadline: u64,
) -> (u32, u32, u64) {
    let end = run_to_bkpt(translator, core, [deadline]);
    assert_eq!(end, CoreState::Running);
    (
        core.state().r[0],
        core.state().r[1],
        stats(translator).flushes,
    )
}

/// A core of other code at the same addresses through one translator runs its own code: its key flushes the first
/// core's blocks, with no full arena; so does a clone's, while a core run on takes none. Each core, the first, the
/// other, and the clone, lowers the RAM's write limit at its first translation, since its hulls start empty: one flush
/// more each.
#[test]
fn a_core_of_other_code_or_a_clone_flushes_the_cache_for_its_key_and_its_lowering() {
    let mut translator = with_arena(1 << 20).expect("a translator with a 1 MiB arena builds");
    let mut first = core(&FIRST, &[], 48);
    assert_eq!(ran(&mut translator, &mut first, 3), (1, 2, 1));
    assert_eq!(ran(&mut translator, &mut first, 500), (1, 2, 1));
    let mut second = core(&SECOND, &[], 48);
    assert_eq!(ran(&mut translator, &mut second, 3), (3, 4, 3));
    let (mut clone, mut alone) = (second.clone(), second.clone());
    assert_eq!(ran(&mut translator, &mut clone, 500), (3, 4, 5));
    ran(
        &mut Translator::new().expect("the translator builds"),
        &mut alone,
        500,
    );
    assert_eq!(*clone.state(), *alone.state());
}

/// `STR r1, [r0]` (T1, §C2.4.224) of a word at the RAM's last byte, over the instruction right after it, `MOVS r0, #1`
/// in the RAM's last halfword: its byte in the RAM changes the code, its halfword past the window faults. The run, whose
/// first translation lowers the RAM's write limit, one flush, flushes once for the change before it takes the fault, and
/// locks up after the frame's store, which no memory holds.
#[test]
fn a_store_that_changes_code_then_faults_flushes_once() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core_at(
        &[0x6001, 0x2001],
        SIZE - 4,
        &[(access!(r[0]), RAM + SIZE - 1)],
        48,
    );
    // The store's bus fault, PRECISERR with BFARVALID [DDI0553 rB.z §D1.2.7 p.1469], is taken: its frame, at SP 0 less 0x20, where the
    // chip has no memory, can't be stacked, STKERR, and the core locks up (`locked_up`).
    assert_eq!(run_to_bkpt(&mut translator, &mut core, [100]), locked_up());
    assert_eq!(core.state().cfsr, 1 << 9 | 1 << 15 | STKERR);
    // The lowering's flush, and the key check's after the fault, before the exception block compiles, which flushes
    // for the change and clears the changed byte.
    assert_eq!(stats(&translator).flushes, 2);
    // The byte written, r1's 0: `MOVS r0, #1` became 0x0001.
    let ram = core.bus().view(RAM).expect("the RAM has a view");
    assert_eq!(ram[(SIZE - 2) as usize..], [0x01, 0x00]);
    // A loop at the start, outside the translated range: `STR r1, [r2]` (T1, §C2.4.224) into data that holds no code, and `B` back
    // to it (T2, §C2.4.19), 124 cycles a pass. The first run's key check flushes the cache once for the write through the
    // bus, and the loop's first block, below every byte translated before, lowers the write limit, one flush more; so
    // the loop's store exits no block: a warm run of eight passes enters the code once, at the stop inside the loop,
    // and goes on through the last pass, which doesn't fit the budget, in the loop's stepping version.
    let at = Instant::from_ps(0);
    Transfers::split(RAM, Width::W32)
        .write(0xE7FD_6011, &mut |t, v| core.bus_mut().write(t, v, || at))
        .expect("the RAM takes the loop's word");
    core.jump(RAM);
    core.state_mut().r[2] = RAM + 0x80;
    assert_eq!(
        run_to_bkpt(&mut translator, &mut core, [1_000]),
        CoreState::Running
    );
    let warm = stats(&translator);
    let deadline = core.now().get() + 8 * 124;
    assert_eq!(
        run_to_bkpt(&mut translator, &mut core, [deadline]),
        CoreState::Running
    );
    let ran = stats(&translator);
    assert_eq!((core.state().pc, ran.flushes), (RAM, 4));
    assert_eq!((ran.entries, ran.blocks), (warm.entries + 1, warm.blocks));
}

/// A warm run of [`NEXT`] for 200 passes, each changing the code, flushes and translates again and allocates nothing.
#[test]
fn a_warm_run_that_changes_code_allocates_nothing() {
    // NEXT with CMP r4, #200 (0x2CC8).
    let mut program = NEXT;
    program[5] = 0x2CC8;
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&program, &next_regs(2), 48);
    assert_eq!(
        run_to_bkpt(&mut translator, &mut core, [2_000]),
        CoreState::Running
    );
    let before = stats(&translator).flushes;
    let deadline = 1_000_000;
    let mut end = None;
    let counted = allocations(|| end = Some(crate::run(&mut translator, &mut core, deadline)));
    assert_eq!(end, Some(bkpt(RAM + 14)));
    assert!(stats(&translator).flushes > before + 100);
    assert_eq!(counted, 0);
}

/// The core's code tracking, moved from sim's tests/unit/code.rs (specs/planned/memory-access/bus.md at 53b89502d,
/// "Tests that decide done"): the translated range of each target over the halfwords a block fetched, through the
/// read-only seam `__private::marked`; the
/// core's writes, through `__private::write`, the function the helpers call, that change its code, read as the flush of
/// the next run, and those that keep it; a clone and `bus_mut`.
mod tracking {
    use sim::Transfers;
    use sim::memory::{
        Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, Transfer, View,
        Width,
    };
    use sim::time::Instant;
    use sim_arch_armv8m::{Armv8m, Armv8mState};
    use sim_engine::__private::{marked, stats};
    use sim_engine::Core;
    use sim_engine::Translator;
    use sim_model_bench::memory::{Flash, Ram};

    use super::BKPT;
    use crate::{STKERR, Timed, arch, bkpt, locked_up};

    /// The flash's window, executable: the 8 bytes of the tests and, past them, the probe's BKPT.
    const FLASH: u32 = 0x0;
    /// The halfword of the probe, a BKPT the tests run to read the key: never written.
    const PROBE: u32 = FLASH + 8;
    /// The RAM's window, executable.
    const RAM: u32 = 0x100;
    /// The window of registers of no bytes.
    const DATA: u32 = 0x200;

    /// Registers of no bytes, which nothing can fetch: one callback range both ways over the window; a read answers 0,
    /// a write takes nothing.
    #[derive(Clone, Debug, PartialEq)]
    struct Registers;

    impl MemoryView for Registers {
        const SIZE: u32 = 8;
        const BACKED: u32 = 0;
        const RANGES: &'static [CallbackRange] = &[CallbackRange {
            start: 0,
            end: 8,
            read: true,
            write: true,
        }];

        fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
            Ok(0)
        }

        fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
            Ok(())
        }
    }

    /// The test chip's state: a flash, a RAM, and registers of no bytes.
    #[derive(Clone, Debug, PartialEq)]
    struct Memories {
        flash: Flash<12>,
        ram: Ram<8>,
        data: Registers,
    }

    const DESCRIPTION: &[Target<Memories>] = &[
        Target {
            base: FLASH,
            shape: Shape::of::<Flash<12>>(),
            read: |c, view, access| sim::memory::read(&mut c.flash, view, access),
            write: |c, view, access, value| sim::memory::write(&mut c.flash, view, access, value),
        },
        Target {
            base: RAM,
            shape: Shape::of::<Ram<8>>(),
            read: |c, view, access| sim::memory::read(&mut c.ram, view, access),
            write: |c, view, access, value| sim::memory::write(&mut c.ram, view, access, value),
        },
        Target {
            base: DATA,
            shape: Shape::of::<Registers>(),
            read: |c, view, access| sim::memory::read(&mut c.data, view, access),
            write: |c, view, access, value| sim::memory::write(&mut c.data, view, access, value),
        },
    ];

    /// The test chip's type.
    struct Three;

    impl Chip for Three {
        type State = Memories;
        const TARGETS: &'static [Target<Memories>] = DESCRIPTION;
    }

    // The route of each access around the windows' ends and the 16 MB boundaries
    // (specs/architecture/route.md, "Guarantees").
    sim_test_support::test_routes!(each_access_takes_its_window_s_route = DESCRIPTION);

    /// Sorted and apart, checked at compile time, of the test chips: each base and size a multiple of 4.
    #[test]
    fn the_test_chips_descriptions_are_sorted_and_their_ends_are_even() {
        for description in [DESCRIPTION
            .iter()
            .map(|t| (t.base, t.shape.size()))
            .collect::<Vec<_>>()]
        .into_iter()
        .chain([ON_WORDS, BELOW].map(|d| d.iter().map(|t| (t.base, t.shape.size())).collect()))
        {
            let sorted = description.windows(2).all(|w| w[0].0 + w[0].1 <= w[1].0);
            let even = description
                .iter()
                .all(|&(base, size)| base % 4 == 0 && size % 4 == 0);
            assert!(sorted && even, "{description:x?}");
        }
    }

    /// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): the RAM chip's RAM's; the
    /// flash's, the RAM's, and the registers' of the three; the ROM's refusing model's; and each window of [`ram_of`]
    /// its RAM's.
    #[test]
    fn each_target_s_shape_is_its_model_s() {
        assert_eq!(super::CHIP[0].shape, Shape::of::<Ram<{ super::SIZE }>>());
        let three: Vec<Shape> = DESCRIPTION.iter().map(|t| t.shape).collect();
        assert_eq!(
            three,
            [
                Shape::of::<Flash<12>>(),
                Shape::of::<Ram<8>>(),
                Shape::of::<Registers>()
            ]
        );
        assert_eq!(ROM[0].shape, Shape::of::<Refusing>());
        let rams: Vec<Shape> = ON_WORDS.iter().chain(BELOW).map(|t| t.shape).collect();
        assert_eq!(
            rams,
            [
                Shape::of::<Ram<0x200>>(),
                Shape::of::<Ram<0x10>>(),
                Shape::of::<Ram<0x200>>()
            ]
        );
    }

    /// `n` bytes of BKPTs.
    fn bkpts(n: usize) -> Vec<u8> {
        BKPT.to_le_bytes().repeat(n / 2)
    }

    /// A core on `bus`.
    fn core_on<C: Chip>(bus: Bus<C>) -> Timed<C> {
        let state = Armv8mState {
            t: 1,
            ..Armv8mState::default()
        };
        crate::timed_of(arch(48), state, bus)
    }

    /// A core on the test chip, its flash and its RAM all BKPTs.
    fn core() -> Timed<Three> {
        let mut bus = Bus::new(Memories {
            flash: Flash,
            ram: Ram,
            data: Registers,
        });
        bus.view_mut(FLASH)
            .expect("the flash has a view")
            .copy_from_slice(&bkpts(12));
        bus.view_mut(RAM)
            .expect("the RAM has a view")
            .copy_from_slice(&bkpts(8));
        core_on(bus)
    }

    /// Runs the BKPT at `pc` on `translator`, which compiles its block and widens its target's range over its halfword, unless cached.
    fn translate<C: Chip>(translator: &mut Translator<Armv8m, C>, core: &mut Timed<C>, pc: u32) {
        core.jump(pc);
        let deadline = core.now().get() + 100;
        assert_eq!(crate::run(translator, core, deadline), bkpt(pc));
    }

    /// Writes `value` of `width` at `addr` as the core does, each transfer through its write, and gives whether the
    /// code changed: whether the next run, the probe's at `probe`, flushes `translator`.
    fn changes<C: Chip>(
        translator: &mut Translator<Armv8m, C>,
        core: &mut Timed<C>,
        (addr, width, value): (u32, Width, u32),
        probe: u32,
    ) -> bool {
        Transfers::split(addr, width)
            .write(value, |t, v| core.write(t, v))
            .expect("the bus accepts the write");
        let flushes = stats(translator).flushes;
        translate(translator, core, probe);
        stats(translator).flushes != flushes
    }

    /// The addresses of the halfwords of a window of 8 bytes at `base` that lie in a translated range.
    fn in_range<B: ?Sized>(core: &Core<Armv8m, B>, base: u32) -> Vec<u32> {
        (base..base + 8)
            .step_by(2)
            .filter(|&addr| marked(core, addr))
            .collect()
    }

    /// A translated block widens its target's range over each halfword it fetched, the start down to a word, and the
    /// range spans the gaps between them; the bus's fetch reads the same and widens none (study codetrack: a range per
    /// target).
    #[test]
    fn a_fetch_widens_its_target_s_range_and_the_bus_s_fetch_none() {
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = core();
        assert_eq!(core.bus().fetch(RAM + 4, Width::W32), Ok(0xBE00_BE00));
        assert_eq!(core.bus().fetch(FLASH + 1, Width::W8), Ok(0xBE));
        assert_eq!(
            (in_range(&core, RAM), in_range(&core, FLASH)),
            (vec![], vec![])
        );
        for pc in [RAM + 4, RAM + 6, RAM, FLASH + 2] {
            translate(&mut translator, &mut core, pc);
        }
        assert_eq!(in_range(&core, RAM), [RAM, RAM + 2, RAM + 4, RAM + 6]);
        assert_eq!(in_range(&core, FLASH), [FLASH, FLASH + 2]);
        // A halfword's either byte is in it; the range ends at the last byte fetched.
        assert!(marked(&core, RAM + 1) && marked(&core, FLASH + 3) && !marked(&core, FLASH + 4));
    }

    /// A run whose pc lies in a target of no bytes or outside every window ends in its fetch's bus fault and widens no
    /// range; the bus's fetch there is a bus fault, and a read of the registers answers 0.
    #[test]
    fn a_fetch_that_reads_nothing_is_a_bus_fault_and_widens_no_range() {
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = core();
        // The second fetch faults in `HardFault`, which the first locked up in: it locks up at once, nothing stacked
        // [DDI0553 rB.z §E2.1.78 p.1950 lines 43-44].
        for (addr, stkerr) in [(DATA, STKERR), (0x80, 0)] {
            core.jump(addr);
            core.state_mut().cfsr = 0;
            let deadline = 100;
            // IBUSERR [DDI0553 rB.z §D1.2.7 p.1469], escalated: its frame, at SP 0 less 0x20, where the chip has no memory,
            // can't be stacked, STKERR, and the core locks up (`locked_up`).
            assert_eq!(
                crate::run(&mut translator, &mut core, deadline),
                locked_up(),
                "{addr:#x}"
            );
            assert_eq!(core.state().cfsr, 1 << 8 | stkerr, "{addr:#x}");
            assert_eq!(
                core.bus().fetch(addr, Width::W16),
                Err(BusFault::new()),
                "{addr:#x}"
            );
        }
        assert!(!marked(&core, DATA) && !marked(&core, 0x80));
        assert_eq!(in_range(&core, RAM), [] as [u32; 0]);
        let word = Transfer::new(DATA, Width::W32).expect("an aligned word transfer");
        let read = core.bus_mut().read(word, || Instant::from_ps(0));
        assert_eq!(read, Ok((0, None)));
    }

    /// A write past the range's end, or to a target of no bytes, keeps the code; one below the fetched halfword in
    /// the range's first word wipes it (study codetrack: the range starts on a word).
    #[test]
    fn a_write_beside_the_range_keeps_the_key() {
        for (write, changed) in [
            ((RAM + 4, Width::W16, 0), false),
            ((DATA + 2, Width::W16, 0), false),
            ((RAM + 1, Width::W8, 0), true),
            ((RAM, Width::W16, 0), true),
        ] {
            let mut translator = Translator::new().expect("the translator builds");
            let mut core = core();
            translate(&mut translator, &mut core, RAM + 2);
            assert_eq!(
                changes(&mut translator, &mut core, write, PROBE),
                changed,
                "{write:x?}"
            );
        }
    }

    /// A write inside the range that leaves its bytes wipes the code all the same (study codetrack: no rule of the
    /// same bytes).
    #[test]
    fn a_write_of_the_same_bytes_inside_the_range_wipes() {
        for write in [(RAM, Width::W32, 0xBE00_BE00), (RAM + 3, Width::W8, 0xBE)] {
            let mut translator = Translator::new().expect("the translator builds");
            let mut core = core();
            translate(&mut translator, &mut core, RAM);
            translate(&mut translator, &mut core, RAM + 2);
            assert!(
                changes(&mut translator, &mut core, write, PROBE),
                "{write:x?}"
            );
            assert_eq!(in_range(&core, RAM), [] as [u32; 0]);
        }
    }

    /// A byte, a halfword, and a word over a fetched halfword that change its bytes change the code, and so does each
    /// transfer of an unaligned word: its byte, its halfword, and its last byte, each over a fetched halfword alone.
    #[test]
    fn a_write_into_a_fetched_halfword_changes_the_key() {
        for (fetched, addr, width) in [
            (RAM + 2, RAM + 3, Width::W8),
            (RAM + 2, RAM + 2, Width::W16),
            (RAM + 6, RAM + 4, Width::W32),
            (RAM, RAM + 1, Width::W32),
            (RAM + 2, RAM + 1, Width::W32),
            (RAM + 4, RAM + 1, Width::W32),
        ] {
            let mut translator = Translator::new().expect("the translator builds");
            let mut core = core();
            translate(&mut translator, &mut core, fetched);
            let label = format!("{fetched:#x} {addr:#x} {width:?}");
            assert!(
                changes(&mut translator, &mut core, (addr, width, u32::MAX), PROBE),
                "{label}"
            );
        }
    }

    /// The flash ignores a write: over translated code, it keeps its bytes, the code, and the range.
    #[test]
    fn a_write_to_the_flash_over_translated_code_keeps_the_key() {
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = core();
        translate(&mut translator, &mut core, FLASH);
        translate(&mut translator, &mut core, FLASH + 2);
        assert!(!changes(
            &mut translator,
            &mut core,
            (FLASH, Width::W32, 0),
            PROBE
        ));
        // The probe's block at FLASH + 8 widened the range over the halfwords between (study codetrack).
        assert_eq!(
            in_range(&core, FLASH),
            [FLASH, FLASH + 2, FLASH + 4, FLASH + 6]
        );
    }

    /// A change empties the range of every target: a later write that changes a halfword fetched before keeps the code;
    /// the transfers after the change are written.
    #[test]
    fn a_change_empties_every_range() {
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = core();
        for pc in [FLASH, RAM, RAM + 4] {
            translate(&mut translator, &mut core, pc);
        }
        // An unaligned word over both fetched pieces of the RAM: its first byte changes the code, its other transfers are
        // written.
        assert!(changes(
            &mut translator,
            &mut core,
            (RAM + 1, Width::W32, 0),
            PROBE
        ));
        assert_eq!(
            (in_range(&core, RAM), in_range(&core, FLASH)),
            (vec![], vec![])
        );
        assert_eq!(core.bus().fetch(RAM, Width::W32), Ok(0));
        assert_eq!(core.bus().fetch(RAM + 4, Width::W16), Ok(0xBE00));
        assert!(!changes(
            &mut translator,
            &mut core,
            (RAM + 4, Width::W16, 0x1234),
            PROBE
        ));
        assert!(!changes(
            &mut translator,
            &mut core,
            (RAM + 6, Width::W8, 0),
            PROBE
        ));
    }

    /// A clone has every range and hull empty and a key of its own: its first run on a translator shared with its
    /// original flushes it once, and its first translation lowers the RAM's write limit, once more, as the original's
    /// did; `bus_mut` empties every range, keeps the hulls, and takes a fresh key, which the next run flushes once.
    #[test]
    fn a_clone_and_bus_mut_flush_a_shared_translator_once() {
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = core();
        translate(&mut translator, &mut core, RAM);
        let mut clone = core.clone();
        assert_eq!(
            (in_range(&clone, RAM), in_range(&core, RAM)),
            (vec![], vec![RAM])
        );
        assert_eq!(clone.bus(), core.bus());
        translate(&mut translator, &mut clone, RAM);
        assert_eq!(stats(&translator).flushes, 3);
        translate(&mut translator, &mut core, RAM);
        assert_eq!(stats(&translator).flushes, 4);
        // The translator holds the original's key: a change through `bus_mut` is seen by no write, and its next run
        // flushes once.
        core.bus_mut().view_mut(RAM).expect("the RAM has a view")[..2].fill(0);
        assert_eq!(in_range(&core, RAM), [] as [u32; 0]);
        translate(&mut translator, &mut core, PROBE);
        translate(&mut translator, &mut core, PROBE);
        assert_eq!(stats(&translator).flushes, 5);
        assert_ne!(clone.bus(), core.bus());
    }

    /// A ROM of 8 bytes, all held by the bus: one range over its window with a write callback, which refuses every
    /// write with a bus fault; a read, and a fetch, read the bytes.
    #[derive(Clone, Debug, PartialEq)]
    struct Refusing;

    impl MemoryView for Refusing {
        const SIZE: u32 = 8;
        const BACKED: u32 = 8;
        const RANGES: &'static [CallbackRange] = &[CallbackRange {
            start: 0,
            end: 8,
            read: false,
            write: true,
        }];

        /// Its bytes, as a read outside every callback range: the range runs no read callback.
        fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
            view.load(access.offset(), access.width())
        }

        fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
            Err(BusFault::new())
        }
    }

    /// A ROM whose writes are bus faults, of 8 bytes of BKPTs at 0.
    const ROM: &[Target<Refusing>] = &[Target {
        base: 0,
        shape: Shape::of::<Refusing>(),
        read: sim::memory::read,
        write: sim::memory::write,
    }];

    /// The chip of the ROM.
    struct Rom;

    impl Chip for Rom {
        type State = Refusing;
        const TARGETS: &'static [Target<Refusing>] = ROM;
    }

    // The route of each access around the window's ends and the 16 MB boundaries
    // (specs/architecture/route.md, "Guarantees").
    sim_test_support::test_routes!(each_access_takes_its_route_to_the_rom = ROM);

    /// The refusing model's read callback reads its bytes, as the bus's read outside a callback range does.
    #[test]
    fn the_refusing_model_s_read_reads_its_bytes() {
        let mut bytes = bkpts(8);
        let mut view = View::of(&mut bytes);
        let access = Access::new(2, Width::W16, Instant::from_ps(0));
        assert_eq!(
            MemoryView::read(&mut Refusing, &mut view, 0, access),
            Ok(u32::from(BKPT))
        );
    }

    /// A write over translated code that its target refuses is the write's bus fault, and changes no code.
    #[test]
    fn a_refused_write_over_translated_code_is_a_bus_fault_and_keeps_the_key() {
        let mut translator = Translator::new().expect("the translator builds");
        let mut bus = Bus::<Rom>::new(Refusing);
        bus.view_mut(0)
            .expect("the ROM has a view")
            .copy_from_slice(&bkpts(8));
        let mut core = core_on(bus);
        translate(&mut translator, &mut core, 0);
        let halfword = Transfer::new(0, Width::W16).expect("an aligned halfword transfer");
        assert_eq!(core.write(halfword, 0), Err(BusFault::new()));
        translate(&mut translator, &mut core, 4);
        assert_eq!((stats(&translator).flushes, marked(&core, 0)), (0, true));
    }

    /// A RAM's window of 0x200 bytes at `base`.
    const fn ram_at(base: u32) -> Target<()> {
        ram_of::<0x200>(base)
    }

    /// A RAM's window of `N` bytes at `base`.
    const fn ram_of<const N: u32>(base: u32) -> Target<()> {
        Target {
            base,
            shape: Shape::of::<Ram<N>>(),
            read: |(), view, access| sim::memory::read(&mut Ram::<N>, view, access),
            write: |(), view, access, value| sim::memory::write(&mut Ram::<N>, view, access, value),
        }
    }

    /// A RAM's window based at a multiple of 4, alone in its 16 MB.
    const ON_WORDS: &[Target<()>] = &[ram_at(0x1000_0000)];

    /// The window of [`ON_WORDS`] 0x10 bytes higher, a second window below it in its 16 MB: the higher window's range
    /// is its own, apart from the lower window's.
    const BELOW: &[Target<()>] = &[ram_of::<0x10>(0x1000_0000), ram_at(0x1000_0010)];

    /// The chip of the RAM based at a multiple of 4.
    struct OnWords;

    impl Chip for OnWords {
        type State = ();
        const TARGETS: &'static [Target<()>] = ON_WORDS;
    }

    /// The chip of the RAM with a window below it.
    struct Below;

    impl Chip for Below {
        type State = ();
        const TARGETS: &'static [Target<()>] = BELOW;
    }

    // The route of each access around the windows' ends and the 16 MB boundaries
    // (specs/architecture/route.md, "Guarantees").
    sim_test_support::test_routes!(
        each_access_takes_its_route_to_the_ram_on_words = ON_WORDS,
        each_access_takes_its_route_to_the_ram_above_another = BELOW,
    );

    /// The cases of a word at halfword 63 or 64 of a window, where the marks of feature 12 split their bits: the fetched
    /// halfword's offset in the window, the word's, its value, and whether it changes the code. The halfwords are BKPTs,
    /// 0xBE00: some values change none of their bytes, and every case changes the code.
    const BESIDE: [(u32, u32, u32, bool); 6] = [
        (128, 126, 0xFFFF_BE00, true),
        (126, 126, 0xBE00_FFFF, true),
        (128, 126, 0xBE00_FFFF, true),
        (126, 126, 0xFFFF_BE00, true),
        (126, 124, 0xFFFF_BE00, true),
        (128, 128, 0xBE00_FFFF, true),
    ];

    /// Each case of [`BESIDE`] on a core of `bus`, whose window starts at `base`; its probe a BKPT at `probe`.
    fn word_beside<C: Chip>(bus: impl Fn() -> Bus<C>, base: u32, probe: u32) {
        for (fetched, offset, value, changed) in BESIDE {
            let mut translator = Translator::new().expect("the translator builds");
            let mut core = core_on(bus());
            translate(&mut translator, &mut core, base + fetched);
            let write = (base + offset, Width::W32, value);
            let label = format!("{base:#x} {fetched} {offset} {value:#x}");
            assert_eq!(
                changes(&mut translator, &mut core, write, probe),
                changed,
                "{label}"
            );
        }
    }

    /// A word over halfword 63 or 64 of a window, where feature 12's marks split their bits, wipes the code whatever its value
    /// where a transfer of it lies in the range (study codetrack: no rule of the same bytes, so every case wipes); in a
    /// window alone, and in one with a window below it in the same 16 MB.
    #[test]
    fn a_word_at_halfword_63_or_64_into_the_range_changes_the_key_whatever_its_value() {
        word_beside(
            || bkpts_on(Bus::<OnWords>::new(())),
            0x1000_0000,
            0x1000_0100,
        );
        word_beside(|| bkpts_on(Bus::<Below>::new(())), 0x1000_0000, 0x1000_0100);
    }

    /// `bus` with every byte of each of its targets' a BKPT's.
    fn bkpts_on<C: Chip>(mut bus: Bus<C>) -> Bus<C> {
        for target in C::TARGETS {
            let bytes = bus.view_mut(target.base).expect("each target has a view");
            bytes.copy_from_slice(&bkpts(bytes.len()));
        }
        bus
    }
}

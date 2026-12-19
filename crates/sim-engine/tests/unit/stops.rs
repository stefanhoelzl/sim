//! A run stops at the first instruction boundary at or after its deadline
//! (specs/architecture/translator.md, "The budget"). The oracle is the run at block cap 1 to the same deadline, where
//! every instruction is a block: the ISA vectors check its state at every instruction. Each program runs to every
//! deadline up to its last one, on one translator, so that each stop leaves the code of the next ones as it was; the
//! end, the state, the memory, and the cycles are compared. Where a test states a value, it is worked out by hand from
//! the test's cost of each class.

mod aligned;
mod flags;
mod repeated;
mod stepping;

use crate::Timed;
use core::any::Any;
use core::cell::RefCell;
use sim::CoreState;

use crate::End;
use sim::memory::{Bus, Chip, Transfer, Width};
use sim::time::{CycleAt, Cycles1};
use sim::{AccessKind, Fault, FaultKind};
use sim_arch_armv8m::{Armv8m, Armv8mConfig, Armv8mState, CostClass, Exception, PriorityBits};
use sim_engine::__private::{blocks, stats, with_arena};
use sim_engine::Translator;
use sim_test_support::allocations;

use crate::{
    ADDS_LOOP, B_SELF, CALL_LOOP, CODE, Field, Memories, RAM, TAKEN, arch, chip_of, run, timed_on,
};

/// The flash of the stop tests' chip: room for their longest program.
const SMALL_CODE: u32 = 0x1000;
/// The RAM of the stop tests' chip: their data, and the stack in its middle.
const SMALL_RAM: u32 = 0x1000;

/// The stop tests' chip, of windows of [`SMALL_CODE`] and [`SMALL_RAM`]: a check clones and compares a core's every
/// byte at each deadline, a few thousand times a test, where the general tests' windows of 64 KiB took most of its time.
type Small = Memories<SMALL_CODE, SMALL_RAM>;

/// The checks of the general tests' chip on the stop tests' chip, built with the sizes [`memory`] gives: the flash's
/// longest program, 0x80 or 0x100 bytes of the RAM, and 0x40 of the third RAM.
#[test]
fn the_stop_chip_s_description_is_sorted_and_its_ends_are_even() {
    crate::check_sorted_and_even::<SMALL_CODE, SMALL_RAM>(&[
        (SMALL_CODE, 0x80, 0x40),
        (SMALL_CODE, 0x100, 0x40),
    ]);
}

// The route of each access of the stop tests' chip (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = <Small as Chip>::TARGETS);

/// A region beside the code and the RAM.
const EXTRA: u32 = 0x3000_0000;

/// An address outside every region, and outside the execute-never ranges, so that a branch there faults its fetch as a
/// bus fault.
const UNMAPPED: u32 = 0x1000_0000;

/// NOP (T1, §C2.4.128), which writes no code.
const NOP: u16 = 0xBF00;

/// The code, `ram` bytes of the RAM, and 0x40 bytes of the extra region at [`EXTRA`], each at its window's start, the
/// rest of the windows zero: each memory fills its window, which a check copies and compares at each deadline.
fn memory(code: &[u16], ram: usize) -> Bus<Small> {
    let bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    chip_of(bytes, vec![0; ram], vec![0x81; 0x40])
}

/// A core at the start of `code` with the small memory and the registers `regs` set.
fn core(code: &[u16], regs: &[(Field, u32)]) -> Timed<Small> {
    timed_on(memory(code, 0x80), regs)
}

/// What a run leaves: its end and the core.
type Outcome<C = Small> = (End, Ran<C>);

/// A core of the tests.
type Ran<C = Small> = Timed<C>;

thread_local! {
    /// The core each translator of the test ran last, by the translator's address: a run from a core of the same code
    /// runs on that core, its memory and its state set to the start's, so that the translator keeps its blocks; a clone
    /// of the start would take a fresh key of its code and flush them (specs/architecture/memory.md, "Code tracking").
    /// A core of another chip, of a translator dropped at the same address, counts as none.
    static RAN: RefCell<Vec<(usize, Box<dyn Any>)>> = const { RefCell::new(Vec::new()) };
}

/// The bytes [`ran_with`] compares at once, so that it looks for bytes only in the lines that differ.
const LINE: usize = 16;

/// The core `translator` ran last with the memory and the state of `start`, if it holds `start`'s code: the RAM and the
/// extra region written byte by byte through the core's write, which no mark covers, so that its key stays; else a
/// clone of `start`.
fn ran_with<C: Chip>(translator: &Translator<Armv8m, C>, start: &Ran<C>) -> Ran<C> {
    let at = core::ptr::from_ref(translator) as usize;
    let ran = RAN.with_borrow_mut(|ran| {
        ran.iter()
            .position(|&(of, _)| of == at)
            .and_then(|k| ran.swap_remove(k).1.downcast::<Ran<C>>().ok())
            .map(|ran| *ran)
    });
    let theirs = start.bus();
    let Some(mut ran) = ran.filter(|ran| {
        let ours = ran.bus();
        (
            ours.view(CODE),
            ours.view(RAM).expect("our RAM has a view").len(),
            ours.view(EXTRA).expect("our extra RAM has a view").len(),
        ) == (
            theirs.view(CODE),
            theirs.view(RAM).expect("their RAM has a view").len(),
            theirs
                .view(EXTRA)
                .expect("their extra RAM has a view")
                .len(),
        )
    }) else {
        return start.clone();
    };
    let ours = ran.bus();
    let windows = [
        (
            RAM,
            ours.view(RAM).expect("our RAM has a view"),
            theirs.view(RAM).expect("their RAM has a view"),
        ),
        (
            EXTRA,
            ours.view(EXTRA).expect("our extra RAM has a view"),
            theirs.view(EXTRA).expect("their extra RAM has a view"),
        ),
    ];
    let writes: Vec<(u32, u8)> = windows
        .into_iter()
        .filter(|(_, ours, theirs)| ours != theirs)
        .flat_map(|(base, ours, theirs)| {
            let lines = ours.chunks(LINE).zip(theirs.chunks(LINE));
            (base..).step_by(LINE).zip(lines)
        })
        .filter(|(_, (ours, theirs))| ours != theirs)
        .flat_map(|(base, (ours, theirs))| (base..).zip(ours.iter().zip(theirs)))
        .filter(|(_, (a, b))| a != b)
        .map(|(addr, (_, &byte))| (addr, byte))
        .collect();
    for (addr, byte) in writes {
        let transfer = Transfer::new(addr, Width::W8).expect("a byte transfer is aligned");
        ran.write(transfer, u32::from(byte))
            .expect("the byte of a window writes back");
    }
    ran.set_arch(start.arch().clone());
    (*ran.state_mut(), ran.clock, ran.now) = (*start.state(), start.clock, start.now);
    ran
}

/// `start` run to `deadline` on `translator`, on the core it ran last where that holds `start`'s code
/// ([`ran_with`]); the outcome's core a clone.
fn run_from<C: Chip>(
    translator: &mut Translator<Armv8m, C>,
    start: &Ran<C>,
    deadline: u64,
) -> Outcome<C> {
    let (end, core) = run_taken(translator, start, deadline);
    let outcome = core.clone();
    keep(translator, core);
    (end, outcome)
}

/// As [`run_from`], the outcome's core the run's own, not a clone: `translator` runs on it again once [`keep`] gives it
/// back.
fn run_taken<C: Chip>(
    translator: &mut Translator<Armv8m, C>,
    start: &Ran<C>,
    deadline: u64,
) -> Outcome<C> {
    let mut core = ran_with(translator, start);
    let end = run(translator, &mut core, deadline);
    (end, core)
}

/// Keeps `core` as the core `translator` ran last, for [`ran_with`].
fn keep<C: Chip>(translator: &Translator<Armv8m, C>, core: Ran<C>) {
    let at = core::ptr::from_ref(translator) as usize;
    RAN.with_borrow_mut(|cores| cores.push((at, Box::new(core))));
}

/// The first difference of `ours` from `theirs`, the run at block cap 1 to the same deadline.
fn difference<C: Chip>(
    (end, ours): &Outcome<C>,
    (expected, theirs): &Outcome<C>,
) -> Option<String> {
    let same = (end, ours.state(), ours.now(), ours.bus())
        == (expected, theirs.state(), theirs.now(), theirs.bus());
    (!same).then(|| {
        format!(
            "{:?}: {end:?} {:x?}, at cap 1 {expected:?} {:x?}",
            (ours.now(), theirs.now()),
            *ours.state(),
            *theirs.state()
        )
    })
}

/// `start`'s runs at block cap 1 to each deadline from its now on to `last`.
fn at_cap_1<C: Chip>(start: &Ran<C>, last: u64) -> Vec<Outcome<C>> {
    on_reference(
        &mut with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds"),
        start,
        last,
    )
}

/// As [`at_cap_1`], on `reference`, which runs no other code there and at no other cap.
fn on_reference<C: Chip>(
    reference: &mut Translator<Armv8m, C>,
    start: &Ran<C>,
    last: u64,
) -> Vec<Outcome<C>> {
    let mut start = start.clone();
    start.set_arch(arch(1));
    (start.now().get()..=last)
        .map(|deadline| run_from(reference, &start, deadline))
        .collect()
}

/// `start` stops at each deadline from its now on to `last` as the run at block cap 1 does: from the start, and after
/// a stop at each of the deadlines `firsts`, from which it goes on.
fn check_from(start: &Timed<Small>, last: u64, firsts: &[u64]) {
    let mut translator = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    let mut reference = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    let mut on_cap_1 = start.clone();
    on_cap_1.set_arch(arch(1));
    let now = start.now().get();
    // Each translator's runs in the order of `at_cap_1`'s and `run_from`'s, each on the core it ran last, compared
    // before its next run: no clone per run.
    for deadline in now..=last {
        let expected = run_taken(&mut reference, &on_cap_1, deadline);
        let ours = run_taken(&mut translator, start, deadline);
        assert_eq!(difference(&ours, &expected), None);
        keep(&translator, ours.1);
        for &first in firsts.iter().filter(|&&first| first < deadline) {
            let (mut end, mut stopped) = run_taken(&mut translator, start, first);
            if end == CoreState::Running {
                end = run(&mut translator, &mut stopped, deadline);
            }
            let ours = (end, stopped);
            assert_eq!(
                difference(&ours, &expected),
                None,
                "after a stop at {first}"
            );
            keep(&translator, ours.1);
        }
        keep(&reference, expected.1);
    }
}

/// As [`check_from`], with each deadline before `last` as a first one.
fn check(start: &Timed<Small>, last: u64) {
    let firsts: Vec<u64> = (start.now().get()..last).collect();
    check_from(start, last, &firsts);
}

/// `code` with r0 to r3 as `values` and each setting of the flags N, Z, C, V.
fn each_flags(code: &[u16], values: [u32; 4]) -> impl Iterator<Item = Timed<Small>> {
    let registers: [Field; 4] = [access!(r[0]), access!(r[1]), access!(r[2]), access!(r[3])];
    let flags: [Field; 4] = [access!(n), access!(z), access!(c), access!(v)];
    (0..16_u32).map(move |bits| {
        let regs: Vec<(Field, u32)> = registers.into_iter().zip(values).collect();
        let set = flags.into_iter().zip((0..4).map(|i| bits >> i & 1));
        core(code, &[regs, set.collect()].concat())
    })
}

#[test]
fn a_run_stops_at_the_boundary_where_its_deadline_falls() {
    // MOVS r0, #1; MOVS r1, #2; MOVS r2, #3 (T1, §C2.4.119), a cycle each; B ., 20 and its refill 100.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&[0x2001, 0x2102, 0x2203, B_SELF], &[]);
    for (deadline, now, pc, regs) in [
        (1, 1, CODE + 2, [1, 0, 0]),
        (2, 2, CODE + 4, [1, 2, 0]),
        (3, 3, CODE + 6, [1, 2, 3]),
        (4, 123, CODE + 6, [1, 2, 3]),
    ] {
        assert_eq!(
            run(&mut translator, &mut core, deadline),
            CoreState::Running
        );
        assert_eq!((core.now(), core.state().pc), (CycleAt::new(now), pc));
        assert_eq!(core.state().r[..3], regs);
    }
}

/// Loads of several words, each staged below the context: a stop at every boundary between them, and a resume there, at
/// the context's base, is exact against cap 1, with the stage's accesses from the flash, the RAM, and the slow path.
#[test]
fn a_stop_at_each_boundary_between_loads_of_several_words_is_exact() {
    // LDM r0!, {r1, r2} from the flash (T1, §C2.4.76); LDRD r6, r7, [r3] from EXTRA, the slow path (T1, §C2.4.85);
    // POP {r4, r5} from the RAM (T1, §C2.4.159); LDM r3!, {r1, r2} from EXTRA; B .
    let program = [0xC806, 0xE9D3, 0x6700, 0xBC30, 0xCB06, B_SELF];
    let regs = [
        (access!(r[0]), CODE),
        (access!(r[3]), EXTRA),
        (access!(sp), RAM),
    ];
    let start = core(&program, &regs);
    check(&start, 80);
    // Every load ran by 80: LDM of two words 7, LDRD 50 (the test's other class), POP 7, LDM 7, then B . of 120 (a
    // branch 20, its refill 100) to 191; the words of EXTRA (0x81 each byte), the RAM's zeros, the bases written back.
    let (end, done) = run_from(
        &mut Translator::new().expect("the translator builds"),
        &start,
        80,
    );
    let extra = 0x8181_8181;
    assert_eq!(end, CoreState::Running);
    assert_eq!(
        (done.state().pc, done.now()),
        (CODE + 10, CycleAt::new(7 + 50 + 7 + 7 + 120))
    );
    assert_eq!(
        done.state().r[..8],
        [CODE + 8, extra, extra, EXTRA + 8, 0, 0, extra, extra]
    );
    assert_eq!(done.state().sp, RAM + 8);
}

#[test]
fn a_block_of_the_cap_stops_at_each_of_its_boundaries() {
    // 24 times ADDS r0, #3 (T2); LSLS r4, r0, #1 (T2, §C2.4.101); then B .: 48 instructions before it.
    let mut program = [0x3003, 0x0044].repeat(24);
    program.push(B_SELF);
    check_from(&core(&program, &[]), 52, &[1, 2, 24, 47, 48, 49]);
}

/// An IT block stops at each of its boundaries, with r0 `r0` and each setting of the flags: CMP r0, #5; ITTE EQ
/// (§C2.4.66: mask 0110); MOVEQ r1, #1; STREQ r1, [r3]; MOVNE r1, #2; B ., or, where `compares`, ITT EQ; CMPEQ r0, #5
/// (its flags the next condition's); ADDEQ r0, #1 (T2); ADDS r1, #1; B .
fn check_it_block(r0: u32, compares: bool) {
    let starts = if compares {
        each_flags(
            &[0xBF04, 0x2805, 0x3001, 0x3101, B_SELF],
            [r0, u32::MAX, 0, 0],
        )
    } else {
        each_flags(
            &[0x2805, 0xBF06, 0x2101, 0x6019, 0x2102, B_SELF],
            [r0, 0x11, 0x22, RAM + 8],
        )
    };
    for start in starts {
        check_from(&start, 40, &[1, 31, 32, 33, 34, 36]);
    }
}

mod an_it_block_stops_at_each_of_its_boundaries {
    use super::check_it_block;

    sim_test_support::test_each!(check_it_block; [r0_5 = 5, r0_6 = 6]; [moves = false, compares = true]);
}

#[test]
fn a_block_with_accesses_beside_the_ram_and_the_flash_stops_at_each_of_its_boundaries() {
    // ADDS r0, #1; LDR r1, [r2]; ADDS r1, r1, r1 (T1, §C2.4.6); STR r1, [r3]; LDRSB r4, [r2, r5] (T1, §C2.4.94) in
    // EXTRA; LDR r6, [r7] in the flash; B .
    let program = [0x3001, 0x6811, 0x1849, 0x6019, 0x5754, 0x683E, B_SELF];
    let regs = [
        (access!(r[2]), EXTRA),
        (access!(r[3]), EXTRA + 4),
        (access!(r[7]), CODE),
    ];
    check(&core(&program, &regs), 1 + 3 + 1 + 4 + 50 + 3 + 2);
}

/// The end of a run whose deadline falls before the fault of `LDR r1, [r2]` at `pc`, r2 unmapped, is taken by `core`:
/// the run goes on to the first boundary at or after the deadline, the handler's after the entry, of 50 cycles
/// [DDI0553 rB.z §E2.1.122 p.1973-1974]; its frame's return address `pc`, PRECISERR and BFARVALID [§D1.2.7 p.1469].
fn entered(core: &Timed<Small>, pc: u32) -> End {
    let hard_fault = crate::handler(crate::vectors(SMALL_CODE), crate::HARD_FAULT);
    assert_eq!(core.state().pc, hard_fault);
    assert_eq!((core.frame()[6], core.state().cfsr), (pc, 1 << 9 | 1 << 15));
    CoreState::Running
}

/// The fault of `LDR r1, [r2]` (T1, §C2.4.78) at `pc`, r2 unmapped, taken by `core`: halted at its handler.
fn unmapped(core: &Timed<Small>, pc: u32) -> End {
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: UNMAPPED,
        access: AccessKind::Read,
    };
    core.faulted(pc, fault)
}

#[test]
fn a_block_whose_access_faults_stops_before_the_fault_and_not_after_it() {
    // ADDS r0, #1; ADDS r0, #1; LDR r1, [r2], a fault; ADDS r3, #1; ADDS r3, #1; B .
    let program = [0x3001, 0x3001, 0x6811, 0x3301, 0x3301, B_SELF];
    for start in each_flags(&program, [u32::MAX, 0, UNMAPPED, 0]) {
        check(&start, 12);
    }
}

#[test]
fn a_patched_run_that_faults_leaves_the_block_as_it_was() {
    // ADDS r0, #1; LDR r1, [r2], a fault at the first run; ADDS r3, #1; ADDS r3, #1; B .: the deadline 5 falls at the
    // boundary between the last two ADDS, past the fault.
    let program = [0x3001, 0x6811, 0x3301, 0x3301, B_SELF];
    let mut start = core(&program, &[(access!(r[2]), UNMAPPED)]);
    let mut translator = Translator::new().expect("the translator builds");
    let (end, faulted) = run_from(&mut translator, &start, 5);
    assert_eq!(
        (end, faulted.now()),
        (entered(&faulted, CODE + 2), CycleAt::new(1 + 50))
    );
    // The same block with the address in the RAM stops there, then runs on to its end.
    start.state_mut().r[2] = RAM;
    let expected = at_cap_1(&start, 7);
    for (deadline, now) in [(5, 5), (6, 6), (7, 126)] {
        let ours = run_from(&mut translator, &start, deadline);
        assert_eq!(ours.1.now(), CycleAt::new(now));
        let theirs = &expected[usize::try_from(deadline).expect("a deadline fits a usize")];
        assert_eq!(difference(&ours, theirs), None);
    }
}

#[test]
fn instructions_without_code_stop_at_each_of_their_boundaries() {
    // NOP; NOP; MOVS r0, #1; IT EQ (§C2.4.66, code-free); MOVEQ r1, #2; NOP; B .
    let program = [NOP, NOP, 0x2001, 0xBF08, 0x2102, NOP, B_SELF];
    let firsts = [1, 50, 51, 101, 102, 131, 132, 133];
    for z in [0, 1] {
        check_from(&core(&program, &[(access!(z), z)]), 190, &firsts);
    }
    // A block of NOPs that the cap cuts: the last boundaries are the exit's jump.
    let mut program = [NOP].repeat(50);
    program.push(B_SELF);
    check_from(&core(&program, &[]), 51 * 50, &[1, 2399, 2400]);
}

#[test]
fn chained_blocks_stop_at_each_of_their_boundaries() {
    // ADDS r0, #1; B back, 121 an iteration; BL f; f: ADDS r0, #1; BX LR; B back, 361 an iteration.
    check_from(&core(&ADDS_LOOP, &[]), 3 * 121, &[1, 120, 121, 122]);
    check_from(
        &core(&CALL_LOOP, &[]),
        2 * 361,
        &[1, 120, 121, 122, 240, 241],
    );
    // CMP r0, #9; BEQ to the end (T1), else ADDS r0, #1; B back: 142 an iteration, the branch not taken without its
    // refill.
    let program = [0x2809, 0xD001, 0x3001, 0xE7FB, B_SELF];
    check_from(&core(&program, &[]), 4 * 142, &[20, 21, 22, 142]);
}

/// The programs where a boundary's flags are computed by no code of the block, since a later instruction overwrites
/// them before anything reads them, for each shape of setter; each with its block's cycles before `B .`.
const STALE: [(&[u16], u64); 12] = [
    // ADDS r0, #1; ADDS r1, #1: the first one's flags.
    (&[0x3001, 0x3101, B_SELF], 2),
    // SUBS r0, #1; ADCS r1, r0 (T1), which reads C; ADDS r1, #1; ADDS r1, #1.
    (&[0x3801, 0x4141, 0x3101, 0x3101, B_SELF], 4),
    // CMP r0, #5; CMP r1, #5.
    (&[0x2805, 0x2905, B_SELF], 2),
    // CMN.W r0, #5 (T1, §C2.4.38); CMN r0, r1 (T1); CMP r0, r1 (T1); CMP r1, #0.
    (&[0xF110, 0x0F05, 0x42C8, 0x4288, 0x2900, B_SELF], 4),
    // MSR APSR_nzcvq, r2 (§C2.4.126): N, Z, C, and V dead, Q written; ADDS r0, #1.
    (&[0xF382, 0x8800, 0x3001, B_SELF], 51),
    // ADDS r0, #1, whose C and V the next two keep; MOVS r3, #0; MULS r0, r1, r0 (T1); MOVS r3, #1; LSLS r3, r0, #1,
    // which keeps V; CMP r0, #5: a span of five instructions.
    (&[0x3001, 0x2300, 0x4348, 0x2301, 0x0043, 0x2805, B_SELF], 7),
    // ADDS r0, #1; a NOP of no code; UXTB r2, r0 (T1); ADD r8, r0 (T2, no flags); CLZ r3, r0; CMP r0, #0.
    (&[0x3001, 0x4480, 0xB2C2, 0xFAB0, 0xF380, 0x2800, B_SELF], 5),
    // ADDS r0, #1; NOP; CMP r0, #0.
    (&[0x3001, NOP, 0x2800, B_SELF], 52),
    // LSLS r0, r1 (T1, a shift by register); RORS r0, r1; TST r0, r1; ADDS r0, r0, r1.
    (&[0x4088, 0x41C8, 0x4208, 0x1840, B_SELF], 4),
    // MOVS.W r0, #0x80000000 (T2: N, Z, C); MOVS r1, #0; SBCS r0, r1, which reads C; RSBS r2, r0, #0; RSBS r2, r1, #0.
    (&[0xF05F, 0x4000, 0x2100, 0x4188, 0x4242, 0x424A, B_SELF], 5),
    // IT EQ; CMPEQ r0, #5, the last of its IT block, its flags dead; ADDS r1, #1.
    (&[0xBF08, 0x2805, 0x3101, B_SELF], 32),
    // ITT CS; STRCS r1, [r3]; CMPCS r0, r1; SUBS r1, #1; SUBS r1, #1.
    (&[0xBF24, 0x6019, 0x4288, 0x3901, 0x3901, B_SELF], 37),
];

/// The two settings of the registers r0 to r3 of [`STALE`]'s programs.
const STALE_VALUES: [[u32; 4]; 2] = [
    [u32::MAX, 1, 0x5000_0000, RAM],
    [5, 0x7FFF_FFFF, 0xA800_0000, RAM],
];

/// [`STALE`]'s program `program`, from each setting of the flags and the registers `STALE_VALUES[values]`.
fn check_stale(program: usize, values: usize) {
    let (code, cycles) = STALE[program];
    for start in each_flags(code, STALE_VALUES[values]) {
        check_from(&start, cycles + 2, &[1, 2, 3, 31, 32, 51]);
    }
}

mod a_boundary_whose_flags_no_code_computed_is_exact {
    use super::check_stale;

    sim_test_support::test_each!(check_stale; [
        adds_adds = 0, subs_adcs = 1, cmp_cmp = 2, cmn_cmp = 3, msr = 4, span_of_five = 5,
        nop_and_no_flags = 6, adds_nop_cmp = 7, shifts_by_register = 8, movs_sbcs_rsbs = 9,
        it_cmp_last = 10, it_str_cmp = 11,
    ]; [r0_max = 0, r0_5 = 1]);
}

/// ADDS r0, #1; ADDS r0, #1; the stopping instruction; ADDS r0, #1; MOVS r3, #0; ADDS r0, #1; B .: LDR r1, [r2] faults,
/// UDF #0 (T1, §C2.4.259) and SVC #0 (T1, §C2.4.248) raise. The core takes the next instruction, `skipped` bytes past
/// the pc the stop leaves, as a handler that returns past it does, and the run goes on to each boundary after it.
fn check_after_stop((stopping, skipped): (u16, u32)) {
    let program = [0x3001, 0x3001, stopping, 0x3001, 0x2300, 0x3001, B_SELF];
    for start in each_flags(&program, [u32::MAX - 2, 0, UNMAPPED, 9]) {
        let mut translator =
            with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
        let (end, mut stopped) = run_from(&mut translator, &start, 1000);
        // The fault or the raise taken, its handler's BKPT halts: its return address the LDR's or the UDF's, or the next
        // instruction's for SVC [DDI0553 rB.z §B3.18 p.105].
        let (cause, at) = match stopping {
            0x6811 => (Exception::PreciseBusError, CODE + 4),
            0xDE00 => (Exception::UndefInstr, CODE + 4),
            _ => (Exception::Svc, CODE + 6),
        };
        assert_eq!(end, stopped.took(cause, at), "{end:?}");
        // The handler returns past the instruction: Thread mode, the stack and the pc as before the entry.
        let s = stopped.state_mut();
        (s.pc, s.ipsr, s.active, s.sp) = (at + skipped, 0, 0, start.state().sp);
        (s.execution_state, s.t, s.lr) = (0, 1, start.state().lr);
        assert_eq!(stopped.state().pc, CODE + 6);
        check(&stopped, stopped.now().get() + 5);
    }
}

mod a_boundary_whose_flags_nobody_computed_after_a_stop_or_a_fault_is_exact {
    use super::check_after_stop;

    sim_test_support::test_each!(check_after_stop; [ldr = (0x6811, 2), udf = (0xDE00, 2), svc = (0xDF00, 0)]);
}

#[test]
fn a_stop_leaves_the_block_and_its_version_as_they_were_and_chained() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&ADDS_LOOP, &[]);
    // A hundred iterations of 121 cycles, the back edge chained; then the stop between ADDS and B, which compiles the
    // block's stepping version.
    assert_eq!(run(&mut translator, &mut core, 12_100), CoreState::Running);
    let end = run(&mut translator, &mut core, 12_101);
    assert_eq!(
        (end, core.now()),
        (CoreState::Running, CycleAt::new(12_101))
    );
    assert_eq!((core.state().pc, core.state().r[0]), (CODE + 2, 101));
    assert_eq!(blocks(&translator).len(), 2);
    // The run goes on from the stop in the version, whose exit it chains to the block: nothing compiled or written
    // after that.
    let mut after = Vec::new();
    for (deadline, pc, r0) in [(24_200, CODE, 200), (24_201, CODE + 2, 201)] {
        let end = run(&mut translator, &mut core, deadline);
        assert_eq!(
            (end, core.state().pc, core.state().r[0]),
            (CoreState::Running, pc, r0)
        );
        let stats = stats(&translator);
        after.push((stats.blocks, stats.patches, blocks(&translator)));
    }
    assert_eq!(after[0], after[1]);
}

#[test]
fn a_stop_of_a_block_whose_exit_is_not_yet_chained_leaves_it_to_be_chained() {
    // NOPs alone before the cap's cut: the last boundary is the exit's jump itself, whose bytes the patch covers.
    let mut program = [NOP].repeat(48);
    program.push(B_SELF);
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&program, &[]);
    // 47 NOPs, 50 cycles each: the stop is at the last boundary.
    assert_eq!(run(&mut translator, &mut core, 47 * 50), CoreState::Running);
    assert_eq!(core.state().pc, CODE + 94);
    core.jump(CODE);
    core.now = 0;
    assert_eq!(run(&mut translator, &mut core, 5000), CoreState::Running);
    // 48 NOPs 2400, then B . 120 each: 2400 + 22 * 120 = 5040.
    assert_eq!(core.now(), CycleAt::new(5040));
    assert_eq!(core.state().pc, CODE + 96);
    // Both direct exits, the cut's in the version and B's, were patched to their targets once, and the checks of the
    // NOPs' block and of B's to their versions.
    assert_eq!(stats(&translator).patches, 4);
}

/// A spent budget at the exit of `program`, 120 cycles, to an unmapped address is spent before the fault.
fn check_unmapped_target(program: &[u16]) {
    let start = core(program, &[(access!(r[0]), UNMAPPED + 1)]);
    let mut translator = Translator::new().expect("the translator builds");
    let (end, mut ours) = run_from(&mut translator, &start, 1);
    let target = ours.state().pc;
    assert_eq!((end, ours.now()), (CoreState::Running, CycleAt::new(120)));
    // The fetch's fault is taken in the next run, which ends at the first boundary at or after its deadline: the
    // handler's, after the entry [DDI0553 rB.z §E2.1.122 p.1973-1974], its return address the target.
    let end = run(&mut translator, &mut ours, 121);
    let hard_fault = crate::handler(crate::vectors(SMALL_CODE), crate::HARD_FAULT);
    assert_eq!((end, ours.state().pc), (CoreState::Running, hard_fault));
    assert_eq!((ours.frame()[6], ours.state().cfsr), (target, 1 << 8));
    check(&start, 130);
}

mod a_spent_budget_at_an_exit_to_an_unmapped_target_is_spent_before_the_fault {
    use super::check_unmapped_target;

    // B.W 64 KiB past the code's start (T4: imm32 0xFFFC) and BX r0 to an unmapped address.
    sim_test_support::test_each!(check_unmapped_target; [b_w = &[0xF00F, 0xBFFE], bx = &[0x4700]]);
}

#[test]
fn a_stop_after_a_flush_is_exact() {
    // The first core's three blocks are flushed, their boundaries with them, by the filler's key (one_code.rs), whose
    // blocks a full arena flushes, and whose last block the second core's key flushes: the second core's blocks take
    // the first's places in the arena, in other sizes. ADDS r0, #1; ADDS r1, #1; B to the next; MOVS r2, #3; MOVS r3,
    // #4; B .: on the general tests' chip, whose flash holds the filler.
    let program = [0x3001, 0x3101, 0xE7FF, 0x2203, 0x2304, B_SELF];
    let mut translator =
        with_arena(512 << 10).expect("the translator with an arena of 512 KiB builds");
    let mut first = crate::timed(&CALL_LOOP, &[]);
    assert_eq!(run(&mut translator, &mut first, 1000), CoreState::Running);
    crate::one_code::fill(&mut translator);
    let second = crate::timed(&program, &[]);
    for (deadline, expected) in (0..=126).zip(at_cap_1(&second, 126)) {
        let ours = run_from(&mut translator, &second, deadline);
        assert_eq!(difference(&ours, &expected), None);
    }
    assert_eq!(stats(&translator).flushes, 3);
}

#[test]
fn stops_allocate_nothing() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&CALL_LOOP, &[]);
    assert_eq!(run(&mut translator, &mut core, 400), CoreState::Running);
    let mut ends = Vec::with_capacity(2000);
    let counted = allocations(|| {
        for deadline in 400..2400 {
            ends.push(crate::run(&mut translator, &mut core, deadline));
        }
    });
    assert!(ends.iter().all(|&e| e == CoreState::Running), "{ends:?}");
    assert!(core.now().get() >= 2399);
    assert_eq!(counted, 0);
}

/// Blocks whose code has local labels and the references to them: SMLAD r0, r1, r2, r3 (T1, §C2.4.185), QDADD r0, r1, r2
/// (T1, §C2.4.142), SSAT16 r4, #8, r0, LSLS r0, r1 (T1), SDIV r0, r1, r2 (T1), each 10 times, in a block of their own; then
/// B .
fn local_labels() -> Vec<u16> {
    let each: [&[u16]; 5] = [
        &[0xFB21, 0x3002],
        &[0xFA82, 0xF091],
        &FILLERS[2],
        &[0x4088],
        &[0xFB91, 0xF0F2],
    ];
    let mut program: Vec<u16> = each
        .into_iter()
        .flat_map(|code| [code.repeat(10), vec![0xE7FF]].concat())
        .collect();
    program.push(B_SELF);
    program
}

#[test]
fn compiling_a_block_with_local_labels_allocates_nothing() {
    // After the translator's first block, B to the next (T2), and its version: the five blocks, B ., and the version of
    // B . compiled in the counted run.
    let program = [&[0xE7FF], &local_labels()[..]].concat();
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&program, &[]);
    assert_eq!(run(&mut translator, &mut core, 1), CoreState::Running);
    let deadline = 10_000;
    let mut end = None;
    let counted = allocations(|| end = Some(crate::run(&mut translator, &mut core, deadline)));
    assert_eq!(
        (end, stats(&translator).blocks),
        (Some(CoreState::Running), 9)
    );
    assert_eq!(counted, 0);
}

#[test]
fn a_stop_past_stale_flags_allocates_nothing() {
    // The spans' programs, stopped at each boundary from the first compile on, the translator warm by another block.
    for filler in FILLERS {
        let program = [&[0xE7FF], &long_span(filler)[..]].concat();
        let mut translator = Translator::new().expect("the translator builds");
        let mut core = core(&program, &[]);
        assert_eq!(run(&mut translator, &mut core, 1), CoreState::Running);
        let mut ends = Vec::with_capacity(100);
        let counted = allocations(|| {
            for deadline in 121..170 {
                ends.push(crate::run(&mut translator, &mut core, deadline));
            }
        });
        assert!(ends.iter().all(|&e| e == CoreState::Running), "{ends:?}");
        assert_eq!(core.now(), CycleAt::new(169));
        assert_eq!(counted, 0, "{filler:x?}");
    }
}

#[test]
fn a_run_to_the_last_cycle_ends_at_its_fault() {
    // ADDS r0, #1; LDR r1, [r2], a fault: the budget is the largest there is.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&[0x3001, 0x6811], &[(access!(r[2]), UNMAPPED)]);
    let end = run(&mut translator, &mut core, u64::MAX);
    assert_eq!(
        (end, core.now()),
        (unmapped(&core, CODE + 2), CycleAt::new(1 + TAKEN))
    );
}

/// ADDS r0, #1, whose flags nobody reads; 46 times `filler`, of 32 bits and a cycle each, which writes no flag; CMP r0, #0;
/// then MOVS r1, #1 and B .
fn long_span(filler: [u16; 2]) -> Vec<u16> {
    let mut program = vec![0x3001];
    program.extend(filler.repeat(46));
    program.extend([0x2800, 0x2101, B_SELF]);
    program
}

/// SASX r4, r0, r1; SHASX r4, r0, r1 (T1, §C2.4.171, §C2.4.180); SSAT16 r4, #8, r0 (T1, §C2.4.200).
const FILLERS: [[u16; 2]; 3] = [[0xFAA0, 0xF401], [0xFAA0, 0xF421], [0xF320, 0x0407]];

/// The span of 46 times `FILLERS[filler]` is exact at each boundary.
fn check_long_span(filler: usize) {
    let start = core(
        &long_span(FILLERS[filler]),
        &[(access!(r[1]), 0x7FFF_8000), (access!(c), 1)],
    );
    check_from(&start, 50, &[1, 2, 24, 46, 47]);
}

mod a_span_of_46_instructions_is_exact_at_each_boundary {
    use super::check_long_span;

    sim_test_support::test_each!(check_long_span; [sasx = 0, shasx = 1, ssat16 = 2]);
}

#[test]
fn a_stop_inside_a_block_of_46_fillers_is_exact_and_compiles_its_version_once() {
    // ADDS r0, #1, whose flags nobody reads, and ADD.W r0, r0, #1 (T3, §C2.4.5), which writes no flag, in its place: the
    // stop at 40 equals the run at cap 1 with either; it runs the block's stepping version, compiled at the first stop
    // and not at the second.
    for filler in FILLERS {
        for first in [&[0x3001][..], &[0xF100, 0x0001]] {
            let start = core(&[first, &long_span(filler)[1..]].concat(), &[]);
            let expected = at_cap_1(&start, 40)
                .pop()
                .expect("the run at block cap 1 to 40");
            let mut translator = Translator::new().expect("the translator builds");
            for _ in 0..2 {
                let ours = run_from(&mut translator, &start, 40);
                assert_eq!(difference(&ours, &expected), None, "{filler:x?}");
                assert_eq!(stats(&translator).blocks, 2, "{filler:x?}");
            }
        }
    }
}

#[test]
fn a_stop_past_stale_flags_compiles_its_span_once() {
    // The stop after ADDS r0, #1; NOP-free ADD r8, r0 (T2); UXTB r2, r0 (T1): the instructions of the span run as a block of
    // their own, which the first stop compiles and the next ones run again.
    let start = core(&[0x3001, 0x4480, 0xB2C2, 0x2800, B_SELF], &[]);
    let mut translator = Translator::new().expect("the translator builds");
    let (end, stopped) = run_from(&mut translator, &start, 3);
    assert_eq!((end, stopped.state().pc), (CoreState::Running, CODE + 6));
    assert_eq!(stats(&translator).blocks, 2);
    for _ in 0..3 {
        let (_, again) = run_from(&mut translator, &start, 3);
        assert_eq!(*again.state(), *stopped.state());
    }
    assert_eq!(stats(&translator).blocks, 2);
}

/// `fillers` blocks of STMDB r0, {r0-r12, lr} (T1, §C2.4.223) and B to the next (T2), then the program of a long span: a
/// core at the first block and one at the span's program.
fn fillers_and_span(fillers: u32) -> (Timed<Small>, Timed<Small>) {
    let mut program = [0xE900, 0x5FFF, 0xE7FF].repeat(fillers as usize);
    let span_at = CODE + 2 * u32::try_from(program.len()).expect("the program's length fits a u32");
    program.extend(long_span(FILLERS[0]));
    let start = core(&program, &[(access!(r[0]), RAM + 0x40)]);
    let mut spanning = start.clone();
    spanning.jump(span_at);
    (start, spanning)
}

/// Runs the `k`-th of the fillers of [`fillers_and_span`] on the chip `translator` ran last.
fn run_filler(translator: &mut Translator<Armv8m, Small>, start: &Timed<Small>, k: u32) {
    let mut filling = start.clone();
    filling.jump(CODE + 6 * k);
    let (end, _) = run_from(translator, &filling, 25);
    assert_eq!(end, CoreState::Running);
}

/// The smallest arena, 512 KiB.
const SMALLEST: usize = 512 << 10;

/// The bytes a filler of [`fillers_and_span`] compiles, its block and the stepping version its stop at 25 compiles,
/// measured on an arena of 1 MiB.
fn filler_bytes() -> usize {
    let (start, _) = fillers_and_span(1);
    let mut measured = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    run_filler(&mut measured, &start, 0);
    let map = blocks(&measured);
    assert_eq!(map.len(), 2, "the filler's block and its version");
    map.iter().map(|block| block.range.len()).sum()
}

#[test]
fn a_stop_past_stale_flags_is_exact_past_the_flush_of_a_full_arena() {
    // The fillers fill the smallest arena once, on one chip of one key: the one flush is the full arena's, and the stop
    // after it compiles the long block and its version again. As many fillers as the arena holds of their blocks and
    // versions, and one more.
    let fillers =
        u32::try_from(SMALLEST / filler_bytes() + 1).expect("the fillers' count fits a u32");
    let (start, spanning) = fillers_and_span(fillers);
    let expected = at_cap_1(&spanning, 40)
        .pop()
        .expect("the run at block cap 1 to 40");
    let mut translator =
        with_arena(512 << 10).expect("the translator with an arena of 512 KiB builds");
    for k in 0..fillers {
        run_filler(&mut translator, &start, k);
        let ours = run_from(&mut translator, &spanning, 40);
        assert_eq!(difference(&ours, &expected), None, "after the filler {k}");
    }
    assert_eq!(stats(&translator).flushes, 1);
}

#[test]
fn versions_of_nops_fill_the_arena_before_their_boundaries_room() {
    // The code region full of NOPs, which take no code, 50 cycles each: 682 blocks of 48 and 1 of 32 with B .. A stop
    // after the first NOP of each block compiles its version, of a boundary per instruction: 32 768 boundaries, the
    // fewest bytes a boundary can take, about 58 with its block's share, so the arena of 1 MiB fills, one flush, before
    // its table's room of 21 845 would (boundaries.rs, `BYTES`).
    let mut program = [NOP].repeat(0x7FFF);
    program.push(B_SELF);
    let mut translator = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    let mut core = crate::timed(&program, &[]);
    // The program fills the flash: its NOPs in place of the vector table, since it takes no exception.
    let bytes: Vec<u8> = program.iter().flat_map(|h| h.to_le_bytes()).collect();
    core.bus_mut()
        .view_mut(CODE)
        .expect("the flash has a view")
        .copy_from_slice(&bytes);
    for k in 0..=682 {
        let deadline = 48 * 50 * k + 50;
        assert_eq!(
            run(&mut translator, &mut core, deadline),
            CoreState::Running
        );
        assert_eq!(
            core.state().pc,
            CODE + 2 * 48 * u32::try_from(k).expect("a block's number fits a u32") + 2
        );
    }
    assert_eq!(stats(&translator).flushes, 1);
}

/// `start` run to `first`, its state altered by `alter`, and run on to each deadline to `last`, as the runs at block cap 1.
fn check_altered(
    (translator, reference): &mut (Translator<Armv8m, Small>, Translator<Armv8m, Small>),
    start: &Timed<Small>,
    (first, last): (u64, u64),
    alter: &impl Fn(&mut Armv8mState),
) {
    let (_, mut stopped) = run_from(translator, start, first);
    // The runs of `on_reference`, in their order, each on the reference's core it ran last; only the last one cloned.
    let mut on_cap_1 = start.clone();
    on_cap_1.set_arch(arch(1));
    for deadline in on_cap_1.now().get()..first {
        let (_, core) = run_taken(reference, &on_cap_1, deadline);
        keep(reference, core);
    }
    let mut expected = run_from(reference, &on_cap_1, first).1;
    assert_eq!(*stopped.state(), *expected.state());
    alter(stopped.state_mut());
    alter(expected.state_mut());
    let now = stopped.now().get();
    for deadline in now..=last {
        let theirs = run_taken(reference, &expected, deadline);
        let ours = run_taken(translator, &stopped, deadline);
        assert_eq!(difference(&ours, &theirs), None, "stopped at {first}");
        keep(translator, ours.1);
        keep(reference, theirs.1);
    }
}

/// A translator whose arena holds the blocks of `start`'s program up to `last` from its start, and one for the runs at cap
/// 1.
fn translators(
    start: &Timed<Small>,
    last: u64,
) -> (Translator<Armv8m, Small>, Translator<Armv8m, Small>) {
    let mut translator = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    run_from(&mut translator, start, last);
    (
        translator,
        with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds"),
    )
}

/// Blocks whose boundaries have each place of a flag: in EFLAGS, C normal and inverted (ADDS r0, #1; CMP r0, #5), a
/// constant (MOVS r3, #0), in its word after an access (STR r0, [r3]), in both after a conditional one (IT EQ; STREQ); and
/// what reads them after: ADCS r1, r0 (T1), SBCS r1, r0 (T1), MULS r0, r1, r0 (T1), ITE CS around MOVCS r2, #1 and
/// MOVCC r2, #2, RRX (MOV.W r2, r1, RRX). In the last two, constants that a later instruction reads: MOVS r3, #0; ADD r8,
/// r0 (T2); ITE EQ around MOVEQ r2, #1 and MOVNE r2, #2; and MOVS.W r3, #0x80000000 (N and C set); ADD r8, r0; ADCS r1, r0;
/// with ITE MI in between.
const RESUMED: [&[u16]; 9] = [
    &[0x3001, 0x4141, 0x3001, 0x4181, B_SELF],
    &[0x2805, 0x4181, 0x2805, 0x4141, B_SELF],
    &[0x3001, 0x2300, 0x4141, B_SELF],
    &[0x2805, 0xBF2C, 0x2201, 0x2202, 0xEA4F, 0x0231, B_SELF],
    &[0x3001, 0x4348, 0x4141, B_SELF],
    &[
        0x3001, 0xBF08, 0x6018, 0x4141, 0x2300, 0xBF18, 0x6018, 0x4181, B_SELF,
    ],
    &[
        0x3001, 0x3101, 0x2805, 0x4141, 0x2300, 0x2301, 0x2805, B_SELF,
    ],
    &[0x2300, 0x4480, 0xBF0C, 0x2201, 0x2202, B_SELF],
    &[
        0xF05F, 0x4300, 0x4480, 0xBF4C, 0x2201, 0x2202, 0x4141, B_SELF,
    ],
];

/// The flags N, Z, C, V of `state`, past its first instruction, as the bits of `flags`.
fn set_flags(state: &mut Armv8mState, flags: u32) {
    if state.pc != CODE {
        let fields = [&mut state.n, &mut state.z, &mut state.c, &mut state.v];
        for (field, i) in fields.into_iter().zip(0..) {
            *field = flags >> i & 1;
        }
    }
}

/// A resume of each of [`RESUMED`]'s programs with the flags N, Z, C, V the bits of `flags` is exact.
fn check_resume_with_flags(flags: u32) {
    let starts = RESUMED.into_iter().flat_map(|program| {
        [4, 5, u32::MAX].map(|r0| {
            let regs = [
                (access!(r[0]), r0),
                (access!(r[1]), 0x8000_0000),
                (access!(r[3]), RAM),
            ];
            core(program, &regs)
        })
    });
    for start in starts {
        let mut translators = translators(&start, 40);
        for first in [1, 2, 3, 32, 33, 34] {
            let alter = |state: &mut Armv8mState| set_flags(state, flags);
            check_altered(&mut translators, &start, (first, first + 33), &alter);
        }
    }
}

mod a_resume_with_any_flags_is_exact {
    use super::check_resume_with_flags;

    // Each value of N, Z, C, V, as `nzcv_1010`.
    sim_test_support::test_each!(check_resume_with_flags; [
        nzcv_0000 = 0b0000, nzcv_1000 = 0b0001, nzcv_0100 = 0b0010, nzcv_1100 = 0b0011,
        nzcv_0010 = 0b0100, nzcv_1010 = 0b0101, nzcv_0110 = 0b0110, nzcv_1110 = 0b0111,
        nzcv_0001 = 0b1000, nzcv_1001 = 0b1001, nzcv_0101 = 0b1010, nzcv_1101 = 0b1011,
        nzcv_0011 = 0b1100, nzcv_1011 = 0b1101, nzcv_0111 = 0b1110, nzcv_1111 = 0b1111,
    ]);
}

#[test]
fn a_resume_with_another_itstate_is_exact() {
    // ITTE EQ; MOVEQ r1, #1; STREQ r1, [r3]; MOVNE r1, #2; ADDS r0, #1; B .: an exception return there with another
    // ITSTATE, or none.
    let start = core(
        &[0xBF06, 0x2101, 0x6019, 0x2102, 0x3001, B_SELF],
        &[(access!(r[3]), RAM), (access!(z), 1)],
    );
    let mut translators = translators(&start, 60);
    for itstate in [0, 0x06, 0x0C, 0x18, 0x08, 0x14] {
        for first in [30, 31, 35, 36] {
            let alter = |state: &mut Armv8mState| state.itstate = itstate;
            check_altered(&mut translators, &start, (first, first + 10), &alter);
        }
    }
}

/// ITTT EQ (mask 0010); MOVEQ r1, #1; then `stopping`, a raise (UDF #0), a fault (LDR r1, [r2]), or a MOV, at the
/// halfword `place`: as the IT block's second instruction (2) or its last (3), or after the block (4); B . Each writes
/// ITSTATE's word only where the block's code knows it to be another, which the resume makes true.
fn check_resume_inside_it_block(stopping: u16, place: usize) {
    let mut program = [0xBF02, 0x2101, 0x2202, 0x2303, B_SELF, B_SELF];
    program[place] = stopping;
    for z in [0, 1] {
        let start = core(&program, &[(access!(z), z), (access!(r[2]), UNMAPPED)]);
        check(&start, 40);
    }
}

mod a_resume_inside_an_it_block_leaves_itstate_exact {
    use super::check_resume_inside_it_block;

    sim_test_support::test_each!(check_resume_inside_it_block; [udf = 0xDE00, ldr = 0x6811, mov = 0x2205]; [
        second = 2, last = 3, after = 4,
    ]);
}

/// A boundary with EPSR.T clear, as a debugger leaves it: the run raises INVSTATE there.
#[test]
fn a_resume_with_epsr_t_clear_raises_invstate() {
    // ADD.W r0, r0, #1 (T3) four times; B .
    let mut program = [0xF100, 0x0001].repeat(4);
    program.push(B_SELF);
    let start = core(&program, &[]);
    let mut translators = translators(&start, 10);
    for first in 1..=4 {
        let alter = |state: &mut Armv8mState| state.t = 0;
        check_altered(&mut translators, &start, (first, first + 45), &alter);
    }
}

/// The diff read's run: ADDS r0, #1; ADDS r1, #1; CMP r0, #5; B to the next; 30 times ADDS r3, #1; LDR r1, [r2], a fault.
#[test]
fn a_resume_with_a_deadline_at_the_last_cycle_runs_the_rest_of_the_block() {
    let mut program = vec![0x3001, 0x3101, 0x2805, 0xE7FF];
    program.extend([0x3301].repeat(30));
    program.push(0x6811);
    let start = core(&program, &[(access!(r[2]), UNMAPPED)]);
    let mut translator = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    for first in [1, 2, 3] {
        let (_, mut stopped) = run_from(&mut translator, &start, first);
        assert_eq!(
            stopped.state().pc,
            CODE + 2 * u32::try_from(first).expect("the deadline fits a u32")
        );
        for now in [0, first] {
            stopped.now = now;
            for _ in 0..10 {
                // The rest of the first block, 3 - first and B's 120, then 30 ADDS; then the fault taken.
                let (end, ours) = run_from(&mut translator, &stopped, u64::MAX);
                assert_eq!(end, unmapped(&ours, CODE + 68), "from {first}");
                assert_eq!(ours.now().get(), now + (3 - first) + 120 + 30 + TAKEN);
                assert_eq!(
                    (ours.state().r[0], ours.state().r[1], ours.state().r[3]),
                    (1, 1, 30)
                );
            }
        }
    }
}

/// A core of another block cap breaks the rule of one value of the architecture for a translator, which nothing checks:
/// a span's block is cut short there, and its exit isn't chained, since the arena doesn't keep it.
#[test]
fn a_span_s_block_that_ends_early_writes_over_no_code() {
    // ADDS r0, #1; ADDS r1, #1; ADDS r2, #1; CMP r0, #5; B to the next; ADDS r3, #1; B .
    let program = [0x3001, 0x3101, 0x3201, 0x2805, 0xE7FF, 0x3301, B_SELF];
    let start = core(&program, &[]);
    let expected = at_cap_1(&start, 400);
    let mut translator = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    for _ in 0..3 {
        for deadline in [100, 3, 2, 130, 3, 400] {
            for cap in [48, 1] {
                let mut other = start.clone();
                other.set_arch(arch(cap));
                let ours = run_from(&mut translator, &other, deadline);
                let theirs = &expected[usize::try_from(deadline).expect("a deadline fits a usize")];
                assert_eq!(difference(&ours, theirs), None, "cap {cap}");
            }
        }
    }
}

/// The costs' saturation: a class of 2^22 cycles, so that the second boundary on are the most a block's cycles hold.
#[test]
fn a_resume_where_the_block_s_cycles_are_saturated_compiles() {
    // ADD.W r0, r0, #1 (T3) six times; B .
    let mut program = [0xF100, 0x0001].repeat(6);
    program.push(B_SELF);
    let mut start = core(&program, &[]);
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
    start.set_arch(Armv8m::new(config, cost).expect("the Armv8m configuration is valid"));
    let mut translator = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    let most = (1 << 23) - 1;
    let (end, stopped) = run_from(&mut translator, &start, most);
    assert_eq!((end, stopped.state().pc), (CoreState::Running, CODE + 8));
    assert_eq!(stopped.now().get(), most);
    let flushes = stats(&translator).flushes;
    // The next instruction takes its cycles, from a block of its own and its version, on the chip of the first run: no
    // flush. The first run compiled the block and its version.
    let (end, ran) = run_from(&mut translator, &stopped, most + 1);
    assert_eq!(end, CoreState::Running);
    assert_eq!((ran.state().pc, ran.state().r[0]), (CODE + 12, 3));
    assert_eq!(ran.now().get(), most + (1 << 22));
    assert_eq!(stats(&translator).blocks, 4);
    assert_eq!(stats(&translator).flushes, flushes);
}

#[test]
fn a_resume_compiles_nothing() {
    // Eight ADDS r0, #1; MOVS r1, #1; B .: each cycle a stop.
    let mut program = [0x3001].repeat(8);
    program.extend([0x2101, B_SELF]);
    let start = core(&program, &[]);
    let expected = at_cap_1(&start, 9);
    let mut translator = Translator::new().expect("the translator builds");
    // One chip for both passes: a clone takes a fresh code key, which flushes the cache.
    let mut core = start.clone();
    for pass in 0..2 {
        core.set_arch(start.arch().clone());
        (*core.state_mut(), core.clock, core.now) = (*start.state(), start.clock, start.now);
        for deadline in 1..=9 {
            // The boundaries after the second ADDS on are stale: the first stop there runs the span's instructions as a
            // block of their own, kept; the second pass finds every block and span kept, and compiles nothing.
            let before = stats(&translator).blocks;
            let end = run(&mut translator, &mut core, deadline);
            let theirs = &expected[usize::try_from(deadline).expect("a deadline fits a usize")];
            assert_eq!(difference(&(end, core.clone()), theirs), None, "{deadline}");
            let compiled = stats(&translator).blocks - before;
            let most = if pass == 0 {
                1 + u64::from(deadline == 1)
            } else {
                0
            };
            assert!(compiled <= most, "pass {pass}, {deadline}: {compiled}");
        }
    }
}

#[test]
fn a_resume_at_the_longest_block_s_last_boundary_compiles_nothing() {
    // ADD.W r0, r0, #1 (T3) 48 times; B .: no stale flags, the longest block, whose last boundary is 188 bytes past its
    // start, and one block and its version compiled.
    let mut program = [0xF100, 0x0001].repeat(48);
    program.push(B_SELF);
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = core(&program, &[]);
    for deadline in 1..=47 {
        assert_eq!(
            run(&mut translator, &mut core, deadline),
            CoreState::Running
        );
    }
    assert_eq!(core.state().pc, CODE + 188);
    // From that boundary on too.
    assert_eq!(run(&mut translator, &mut core, 48), CoreState::Running);
    assert_eq!((core.state().pc, core.state().r[0]), (CODE + 192, 48));
    assert_eq!(stats(&translator).blocks, 2);
}

#[test]
fn a_run_interrupted_at_each_boundary_comes_back_to_it() {
    // ADDS r0, #1; CMP r0, #5; ADCS r1, r0; MOVS r3, #0; STR r0, [r2]; B .; the handler: ADDS r4, #1; CMP r4, #9; BX lr.
    let program = [
        0x3001, 0x2805, 0x4141, 0x2300, 0x6010, B_SELF, 0x3401, 0x2C09, 0x4770,
    ];
    let start = core(&program, &[(access!(r[2]), RAM), (access!(c), 1)]);
    let interrupted =
        |core: &mut Timed<Small>, translator: &mut Translator<Armv8m, Small>, at: u64| {
            let mut ends = vec![run(translator, core, at)];
            // As an exception entry and return do: the pc, the link register, and the flags put aside.
            let aside = *core.state();
            core.jump(CODE + 12);
            core.state_mut().lr = aside.pc | 1;
            core.state_mut().itstate = 0;
            let now = core.now().get();
            // ADDS 1, CMP 1, BX 120.
            ends.push(run(translator, core, now + 122));
            let (n, z, c, v) = (aside.n, aside.z, aside.c, aside.v);
            *core.state_mut() = Armv8mState {
                n,
                z,
                c,
                v,
                ..*core.state()
            };
            ends.push(run(translator, core, now + 122 + 3));
            ends
        };
    let mut translator = with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds");
    for at in 1..=9 {
        let (mut ours, mut theirs) = (start.clone(), start.clone());
        theirs.set_arch(arch(1));
        let ends = interrupted(&mut ours, &mut translator, at);
        let expected = interrupted(
            &mut theirs,
            &mut with_arena(1 << 20).expect("the translator with an arena of 1 MiB builds"),
            at,
        );
        assert_eq!(ends, expected, "at {at}");
        assert_eq!((ours.state(), ours.now()), (theirs.state(), theirs.now()));
        assert_eq!(ours.bus(), theirs.bus());
    }
}

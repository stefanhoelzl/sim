//! The flags within a block against the translator at block cap 1: each flag setter, followed by each condition,
//! with the flags where the tracker keeps them (in EFLAGS, normal or inverted C; in the state words after an access;
//! constants) and with a flag setter before it whose flags it keeps or not, in a block and in an IT block. The runs
//! at cap 1, whose flags the ISA vectors check at every instruction, are the oracle of the flags kept across a block;
//! each program runs to its end at both caps, the state and cycles compared.

use core::ops::Range;

use sim::RunEnd;
use sim::memory::Bus;
use sim_engine::__private::{stats, with_arena};
use sim_engine::Core;
use sim_engine::Translator;
use sim_isa_armv8m::Armv8m;

use crate::{B_SELF, Field, Memories, core, isa, run};

/// The flag setters, each one instruction: CMP, CMN, ADDS (immediate and register, both operand orders), MOVS
/// (immediate, with and without a carry), MOVS (register) with each shift, and MULS (DDI0553 rB.z §C2.4).
const SETTERS: [&[u16]; 16] = [
    &[0x2805],         // CMP r0, #5
    &[0xF110, 0x0F05], // CMN.W r0, #5
    &[0x3005],         // ADDS r0, #5
    &[0x1840],         // ADDS r0, r0, r1
    &[0x1848],         // ADDS r0, r1, r0
    &[0x2000],         // MOVS r0, #0
    &[0x2005],         // MOVS r0, #5
    &[0xF05F, 0x4000], // MOVS.W r0, #0x8000_0000: C set
    &[0x0008],         // MOVS r0, r1
    &[0x0048],         // LSLS r0, r1, #1
    &[0x08C8],         // LSRS r0, r1, #3
    &[0x0808],         // LSRS r0, r1, #32
    &[0x10C8],         // ASRS r0, r1, #3
    &[0x1008],         // ASRS r0, r1, #32
    &[0xEA5F, 0x1031], // MOVS.W r0, r1, ROR #4
    &[0xEA5F, 0x0031], // MOVS.W r0, r1, RRX
];

/// MULS r0, r1, r0 (T1): N and Z, C and V kept.
const MULS: [u16; 1] = [0x4348];

/// What stands between the setter and the conditional branch: nothing; an access, which stores the flags; a reader
/// of C (MOV.W r2, r1, RRX); a setter that keeps C and V; or the branch's condition as an IT block around an access.
const BETWEEN: [&[u16]; 4] = [&[], &[0x9300], &[0xEA4F, 0x0231], &MULS];

/// The registers' starts: r0 and r1.
const VALUES: [(u32, u32); 3] = [(0, 0), (1, 0x8000_0000), (0xFFFF_FFFF, 1)];

/// `B<cond>` 2 past the pc (T1, §C2.4.19), over `MOVS r1, #1; B .` to `MOVS r2, #2; B .`.
fn tail(cond: u16) -> [u16; 5] {
    [0xD001 | cond << 8, 0x2101, B_SELF, 0x2202, B_SELF]
}

/// `IT<cond>` around `STR r3, [sp]` (§C2.4.66, §C2.4.224), then the branch.
fn it_block(cond: u16) -> [u16; 2] {
    [0xBF08 | cond << 4, 0x9300]
}

/// The programs of `setters` and the condition `cond`: a setter after the ADDS r5, #1 or not, then what stands between,
/// or the condition's IT block.
fn programs(setters: &[&[u16]], cond: u16) -> Vec<Vec<u16>> {
    let mut all = Vec::new();
    for (setter, before) in setters
        .iter()
        .flat_map(|s| [(s, &[][..]), (s, &[0x3501][..])])
    {
        for between in BETWEEN {
            all.push([before, setter, between, &tail(cond)].concat());
        }
        all.push([before, setter, &it_block(cond), &tail(cond)].concat());
    }
    all
}

/// A translator and the core it runs a program's runs on, whose chip keeps the key of its code over them.
type Side = (Translator<Armv8m, Memories>, Core<Armv8m, Bus<Memories>>);

/// The first difference of `start`'s program `code` with `values` and flags `flags` (N, Z, C, V) on the first of the
/// sides from the run at block cap 1 on the other, each side's core taking `start`'s state and budget: its ISA and
/// clock are `start`'s, and no program changes its chip.
fn difference(
    [(translator, ours), (reference, theirs)]: &mut [Side; 2],
    (start, code): (&Core<Armv8m, Bus<Memories>>, &[u16]),
    values: (u32, u32),
    flags: u32,
) -> Option<String> {
    let regs: [(Field, u32); 6] = [
        (access!(r[0]), values.0),
        (access!(r[1]), values.1),
        (access!(n), flags >> 3 & 1),
        (access!(z), flags >> 2 & 1),
        (access!(c), flags >> 1 & 1),
        (access!(v), flags & 1),
    ];
    let mut state = start.state;
    for (field, value) in regs {
        *field(&mut state) = value;
    }
    (ours.state, ours.budget) = (state, start.budget);
    (theirs.state, theirs.budget) = (state, start.budget);
    let end = run(translator, ours, 1000);
    theirs.budget.set_deadline(ours.budget.now());
    let expected = reference.run(theirs);
    let unchanged = ours.bus() == start.bus() && theirs.bus() == start.bus();
    assert!(unchanged, "{code:04x?} changes the memory");
    let same =
        (end, &ours.state, ours.budget.now()) == (expected, &theirs.state, theirs.budget.now());
    (!same || end != RunEnd::BudgetSpent).then(|| {
        format!(
            "{code:04x?} {values:x?} {flags:04b}: {end:?} {:?} {:x?}, at cap 1 {expected:?} {:?} {:x?}",
            ours.budget.now(),
            ours.state,
            theirs.budget.now(),
            theirs.state
        )
    })
}

/// The programs of the setters `class` of [`SETTERS`] and the condition `cond` give the same state and cycles at the
/// full cap as at cap 1.
fn check(class: Range<usize>, cond: u16) {
    let mut failures = Vec::new();
    for code in programs(&SETTERS[class], cond) {
        let start = core(&code, &[]);
        let mut sides = [start.isa.clone(), isa(1)].map(|isa| {
            let mut core = start.clone();
            core.isa = isa;
            (
                with_arena(1 << 20).expect("a translator with a 1 MiB arena builds"),
                core,
            )
        });
        for values in VALUES {
            for flags in [0b0010, 0b1101] {
                failures.extend(difference(&mut sides, (&start, &code), values, flags));
            }
        }
        let flushes = sides.each_ref().map(|(t, _)| stats(t).flushes);
        assert_eq!(flushes, [0; 2], "{code:04x?}");
    }
    assert!(
        failures.is_empty(),
        "{} differ; the first: {:#?}",
        failures.len(),
        &failures[..failures.len().min(3)]
    );
}

// Each class of setters (compares and adds, moves, logical shifts, arithmetic shifts and rotates: all of `SETTERS`)
// before each condition (§C1.3.1: EQ to LE, 0 to 13), a test each, as `conditions::moves::eq`.
sim_test_support::test_each!(check; [
    compares_and_adds = 0..5,
    moves = 5..9,
    logical_shifts = 9..12,
    arithmetic_shifts_and_rotates = 12..16,
]; [
    eq = 0, ne = 1, cs = 2, cc = 3, mi = 4, pl = 5, vs = 6,
    vc = 7, hi = 8, ls = 9, ge = 10, lt = 11, gt = 12, le = 13,
]);

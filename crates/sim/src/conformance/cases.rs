//! The cases of the suite: every op on constant and run-time operands with its edge cases, each transfer, `Next` on
//! a unit's last instruction and before a non-adjacent one, reads of the pc, a charge across the deadline, a sync with
//! budget left, the stop at the first boundary at or after the deadline, one pc under two translation keys, a mode set
//! that falls through, faults mid-unit, and translation faults.
//!
//! Each program's instruction word `i` names table entry `i` in both modes, unless a case says otherwise; a program
//! ends when it runs off its code, with a translation fault. Each case's expected outcome is worked out by hand from
//! the IR's definitions; the comments give the arithmetic where it isn't plain.

use core::num::NonZeroU64;

use super::isa::{Step as S, TestInstruction, TestIsa, TestSlot};
use super::{Case, DATA_BASE, Expected};
use crate::exec::RunEnd;
use crate::ir::{BinOp, Extend};
use crate::memory::{AccessKind, Align, Fault, FaultKind, Width};
use crate::time::{CycleAt, Cycles1};

/// Where the cases store their results: in the zeroed half of the data.
const OUT: u32 = DATA_BASE + 0x400;

const WIDTHS: [Width; 3] = [Width::W8, Width::W16, Width::W32];

/// Two operands and the result.
type Triple = (u32, u32, u32);

/// Each op's operands and result: the ends of both ranges, shift amounts around 32, division by zero, and
/// `i32::MIN / -1`.
const BINARY: [(BinOp, &[Triple]); 16] = [
    (
        BinOp::Add,
        &[
            (1, 2, 3),
            (0xFFFF_FFFF, 1, 0),
            (0x7FFF_FFFF, 1, 0x8000_0000),
            (0x8000_0000, 0x8000_0000, 0),
        ],
    ),
    (
        BinOp::Sub,
        &[
            (3, 1, 2),
            (0, 1, 0xFFFF_FFFF),
            (0x8000_0000, 1, 0x7FFF_FFFF),
            (5, 5, 0),
        ],
    ),
    (
        BinOp::And,
        &[(0xF0F0_F0F0, 0xFF00_FF00, 0xF000_F000), (0xFFFF_FFFF, 0, 0)],
    ),
    (
        BinOp::Or,
        &[
            (0xF0F0_F0F0, 0x0F0F_0000, 0xFFFF_F0F0),
            (0, 0, 0),
            (0xFF00_FF00, 0x0FF0_0FF0, 0xFFF0_FFF0),
        ],
    ),
    (
        BinOp::Xor,
        &[(0xFFFF_0000, 0xFF00_FF00, 0x00FF_FF00), (7, 7, 0)],
    ),
    // The amount is taken mod 32: 32 shifts by 0, 33 by 1, 0xFFFF_FFFF by 31.
    (
        BinOp::Shl,
        &[
            (1, 0, 1),
            (1, 31, 0x8000_0000),
            (1, 32, 1),
            (1, 33, 2),
            (0xFFFF_FFFF, 4, 0xFFFF_FFF0),
            (3, 0xFFFF_FFFF, 0x8000_0000),
        ],
    ),
    (
        BinOp::Lshr,
        &[
            (0x8000_0000, 31, 1),
            (0x8000_0000, 32, 0x8000_0000),
            (0x8000_0000, 33, 0x4000_0000),
            (0xFFFF_FFFF, 4, 0x0FFF_FFFF),
        ],
    ),
    (
        BinOp::Ashr,
        &[
            (0x8000_0000, 31, 0xFFFF_FFFF),
            (0x8000_0000, 32, 0x8000_0000),
            (0x8000_0000, 33, 0xC000_0000),
            (0x7FFF_FFFF, 30, 1),
            (0xFFFF_FFF0, 4, 0xFFFF_FFFF),
        ],
    ),
    (
        BinOp::Eq,
        &[(5, 5, 1), (5, 6, 0), (0, 0, 1), (0x8000_0000, 0, 0)],
    ),
    (
        BinOp::LtU,
        &[
            (1, 2, 1),
            (2, 1, 0),
            (0x7FFF_FFFF, 0x8000_0000, 1),
            (0xFFFF_FFFF, 0, 0),
            (3, 3, 0),
        ],
    ),
    (
        BinOp::LtS,
        &[
            (0x8000_0000, 0x7FFF_FFFF, 1),
            (0x7FFF_FFFF, 0x8000_0000, 0),
            (0xFFFF_FFFF, 0, 1),
            (0, 0xFFFF_FFFF, 0),
            (3, 3, 0),
        ],
    ),
    // 0x1_0001 squared is 0x1_0002_0001.
    (
        BinOp::Mul,
        &[
            (3, 5, 15),
            (0xFFFF_FFFF, 0xFFFF_FFFF, 1),
            (0x8000_0000, 2, 0),
            (0x1_0001, 0x1_0001, 0x2_0001),
        ],
    ),
    // (2^32 - 1)^2 = 2^64 - 2^33 + 1.
    (
        BinOp::MulHiU,
        &[
            (0xFFFF_FFFF, 0xFFFF_FFFF, 0xFFFF_FFFE),
            (0x8000_0000, 2, 1),
            (3, 5, 0),
            (0x1_0001, 0x1_0001, 1),
        ],
    ),
    // -1 * -1 = 1; -1 * 1 = -1; (-2^31)^2 = 2^62; -2^31 * (2^31 - 1) = -2^62 + 2^31, whose high word is -2^30.
    (
        BinOp::MulHiS,
        &[
            (0xFFFF_FFFF, 0xFFFF_FFFF, 0),
            (0xFFFF_FFFF, 1, 0xFFFF_FFFF),
            (0x8000_0000, 0x8000_0000, 0x4000_0000),
            (0x8000_0000, 0x7FFF_FFFF, 0xC000_0000),
        ],
    ),
    (
        BinOp::DivU,
        &[
            (7, 2, 3),
            (7, 0, 0),
            (0xFFFF_FFFF, 1, 0xFFFF_FFFF),
            (0, 5, 0),
            (0x8000_0000, 0xFFFF_FFFF, 0),
        ],
    ),
    // -7 / 2 = -3 and 7 / -2 = -3, truncated toward zero.
    (
        BinOp::DivS,
        &[
            (7, 2, 3),
            (0xFFFF_FFF9, 2, 0xFFFF_FFFD),
            (7, 0xFFFF_FFFE, 0xFFFF_FFFD),
            (5, 0, 0),
            (0x8000_0000, 0xFFFF_FFFF, 0x8000_0000),
            (0x8000_0000, 0, 0),
        ],
    ),
];

/// Every case of the suite and its expected outcome.
#[must_use]
pub fn cases() -> Vec<(Case, Expected)> {
    let mut all = Vec::new();
    for (op, triples) in BINARY {
        all.push(binary_on_constants(op, triples));
        all.push(binary_on_registers(op, triples));
    }
    all.extend([
        select(),
        loads(),
        stores(),
        unaligned_load(),
        unaligned_store(),
        store_to_code(),
        unmapped_load(),
    ]);
    all.extend([
        charge_before_fault(),
        loop_in_unit(),
        branch_forward(),
        branch_out_of_unit(),
        branch_next(),
    ]);
    all.extend([
        sync_with_budget_left(),
        next_on_last(),
        next_after_a_jump(),
        pc_reads(),
        charge_across_deadline(),
    ]);
    all.extend([
        jump_loop(),
        run_time_charge(),
        two_keys(),
        goto_unmapped(),
        goto_data(),
        mode_set_falls_through(),
    ]);
    all
}

fn one(steps: Vec<S>) -> TestInstruction {
    TestInstruction {
        cost: Cycles1::ONE,
        steps,
    }
}

fn costing(cost: Cycles1, steps: Vec<S>) -> TestInstruction {
    TestInstruction { cost, steps }
}

/// A cost of 1 + `extra` cycles.
fn one_plus(extra: u64) -> Cycles1 {
    NonZeroU64::MIN.saturating_add(extra).into()
}

fn index(k: usize) -> u32 {
    u32::try_from(k).unwrap_or(u32::MAX)
}

/// A case whose word `i` names entry `i` in both modes. Its data: 1 KiB with the byte `(37 i + 0x81) mod 256` at
/// offset `i`, then 1 KiB of zeros.
fn program(name: impl Into<String>, table: Vec<TestInstruction>, deadline: u64) -> Case {
    let words = index(table.len());
    let pattern = (0..0x400_u32).map(|i| (i * 37 + 0x81).to_le_bytes()[0]);
    Case {
        name: name.into(),
        isa: TestIsa { table },
        code: (0..words).map(|i| i | i << 16).collect(),
        data: pattern.chain([0; 0x400]).collect(),
        registers: Vec::new(),
        deadline: CycleAt::new(deadline),
    }
}

fn expect(
    runs: Vec<(RunEnd, u64)>,
    pc: u32,
    registers: Vec<(TestSlot, u32)>,
    words: Vec<(u32, u32)>,
) -> Expected {
    Expected {
        runs,
        pc,
        registers,
        words,
    }
}

/// A fault of `kind` of an `access` at `addr` in the instruction, or the translation, at `pc`, after `cycles`.
fn fault(
    pc: u32,
    (kind, access): (FaultKind, AccessKind),
    addr: u32,
    cycles: u64,
) -> (RunEnd, u64) {
    (
        RunEnd::Fault {
            pc,
            fault: Fault { kind, addr, access },
        },
        cycles,
    )
}

/// The translation fault of running off the code at `pc`, after `cycles`.
fn off_the_code(pc: u32, cycles: u64) -> (RunEnd, u64) {
    fault(pc, (FaultKind::Unmapped, AccessKind::Fetch), pc, cycles)
}

/// Stores value `v` at the `k`-th result word; every step so far makes a value.
fn store_result(v: usize, k: usize, steps: &mut Vec<S>) {
    let at = steps.len();
    steps.push(S::Const(OUT + 4 * index(k)));
    steps.push(S::Store(at, v, Width::W32, Align::Natural));
}

/// The result words `(OUT + 4 k, result k)`.
fn results(values: impl IntoIterator<Item = u32>) -> Vec<(u32, u32)> {
    values
        .into_iter()
        .enumerate()
        .map(|(k, v)| (OUT + 4 * index(k), v))
        .collect()
}

/// One instruction per triple: two constants, the op, and the store of its result.
fn binary_on_constants(op: BinOp, triples: &[Triple]) -> (Case, Expected) {
    let table = triples
        .iter()
        .enumerate()
        .map(|(k, &(a, b, _))| {
            let mut steps = vec![S::Const(a), S::Const(b), S::Binary(op, 0, 1)];
            store_result(2, k, &mut steps);
            one(steps)
        })
        .collect();
    let n = index(triples.len());
    let words = results(triples.iter().map(|t| t.2));
    (
        program(format!("{op:?} on constants"), table, 1000),
        expect(vec![off_the_code(4 * n, n.into())], 4 * n, vec![], words),
    )
}

/// Two instructions per triple: one sets r0 and r1, the next reads them, applies the op, and stores its result.
fn binary_on_registers(op: BinOp, triples: &[Triple]) -> (Case, Expected) {
    let table = triples
        .iter()
        .enumerate()
        .flat_map(|(k, &(a, b, _))| {
            let set = one(vec![
                S::Const(a),
                S::Set(TestSlot::R0, 0),
                S::Const(b),
                S::Set(TestSlot::R1, 1),
            ]);
            let mut steps = vec![
                S::Get(TestSlot::R0),
                S::Get(TestSlot::R1),
                S::Binary(op, 0, 1),
            ];
            store_result(2, k, &mut steps);
            [set, one(steps)]
        })
        .collect();
    let n = index(triples.len());
    let (a, b, _) = triples[triples.len() - 1];
    let registers = vec![(TestSlot::R0, a), (TestSlot::R1, b)];
    let words = results(triples.iter().map(|t| t.2));
    let runs = vec![off_the_code(8 * n, (2 * n).into())];
    (
        program(format!("{op:?} on registers"), table, 1000),
        expect(runs, 8 * n, registers, words),
    )
}

/// `Select(c, 7, 9)` on a constant and on a register condition: 9 for 0, else 7.
fn select() -> (Case, Expected) {
    let mut table = Vec::new();
    for (k, cond) in [0, 1, 0x8000_0000, 0xFFFF_FFFF].into_iter().enumerate() {
        let mut steps = vec![S::Const(cond), S::Const(7), S::Const(9), S::Select(0, 1, 2)];
        store_result(3, 2 * k, &mut steps);
        table.push(one(steps));
        table.push(one(vec![S::Const(cond), S::Set(TestSlot::R2, 0)]));
        let mut steps = vec![
            S::Get(TestSlot::R2),
            S::Const(7),
            S::Const(9),
            S::Select(0, 1, 2),
        ];
        store_result(3, 2 * k + 1, &mut steps);
        table.push(one(steps));
    }
    let words = results([9, 9, 7, 7, 7, 7, 7, 7]);
    (
        program("Select", table, 1000),
        expect(
            vec![off_the_code(48, 12)],
            48,
            vec![(TestSlot::R2, 0xFFFF_FFFF)],
            words,
        ),
    )
}

/// Loads of each width and extension at each offset of a word, unaligned ones unchecked, and one from the code. The
/// data at offset 0x40 is `C1 E6 0B 30 55 7A 9F`; the code word at 4 is `0x0001_0001`.
fn loads() -> (Case, Expected) {
    let mut table = Vec::new();
    for width in WIDTHS {
        for extend in [Extend::Zero, Extend::Sign] {
            for offset in 0..4 {
                let mut steps = vec![
                    S::Const(DATA_BASE + 0x40 + offset),
                    S::Load(0, width, extend, Align::Any),
                ];
                store_result(1, table.len(), &mut steps);
                table.push(one(steps));
            }
        }
    }
    let mut steps = vec![
        S::Const(4),
        S::Load(0, Width::W32, Extend::Zero, Align::Natural),
    ];
    store_result(1, table.len(), &mut steps);
    table.push(one(steps));
    let words = results([
        0xC1,
        0xE6,
        0x0B,
        0x30, // W8, zero
        0xFFFF_FFC1,
        0xFFFF_FFE6,
        0x0B,
        0x30, // W8, sign
        0xE6C1,
        0x0BE6,
        0x300B,
        0x5530, // W16, zero
        0xFFFF_E6C1,
        0x0BE6,
        0x300B,
        0x5530, // W16, sign
        0x300B_E6C1,
        0x5530_0BE6,
        0x7A55_300B,
        0x9F7A_5530, // W32, zero
        0x300B_E6C1,
        0x5530_0BE6,
        0x7A55_300B,
        0x9F7A_5530, // W32, sign
        0x0001_0001, // the code word
    ]);
    (
        program("loads", table, 1000),
        expect(vec![off_the_code(100, 25)], 100, vec![], words),
    )
}

/// Stores of `0x8765_4321` (bytes `21 43 65 87`) of each width at each offset into its own zeroed 8 bytes, unaligned
/// ones unchecked.
fn stores() -> (Case, Expected) {
    let mut table = Vec::new();
    for slot in 0..12 {
        let (width, offset) = (WIDTHS[slot / 4], index(slot % 4));
        let addr = OUT + 8 * index(slot) + offset;
        table.push(one(vec![
            S::Const(addr),
            S::Const(0x8765_4321),
            S::Store(0, 1, width, Align::Any),
        ]));
    }
    let pairs: [(u32, u32); 12] = [
        (0x21, 0),
        (0x2100, 0),
        (0x21_0000, 0),
        (0x2100_0000, 0),
        (0x4321, 0),
        (0x43_2100, 0),
        (0x4321_0000, 0),
        (0x2100_0000, 0x43),
        (0x8765_4321, 0),
        (0x6543_2100, 0x87),
        (0x4321_0000, 0x8765),
        (0x2100_0000, 0x87_6543),
    ];
    let words = pairs
        .iter()
        .enumerate()
        .flat_map(|(s, &(lo, hi))| [(OUT + 8 * index(s), lo), (OUT + 8 * index(s) + 4, hi)]);
    (
        program("stores", table, 1000),
        expect(vec![off_the_code(48, 12)], 48, vec![], words.collect()),
    )
}

/// A fault mid-unit: the faulting instruction's earlier slot write stays, its later one doesn't happen, its cost
/// isn't charged, and the pc is its address.
fn unaligned_load() -> (Case, Expected) {
    let table = vec![
        one(vec![S::Const(5), S::Set(TestSlot::R0, 0)]),
        one(vec![
            S::Const(0x77),
            S::Set(TestSlot::R1, 0),
            S::Const(DATA_BASE + 2),
            S::Load(1, Width::W32, Extend::Zero, Align::Natural),
            S::Set(TestSlot::R2, 2),
        ]),
        one(vec![S::Const(9), S::Set(TestSlot::R3, 0)]),
    ];
    let registers = vec![
        (TestSlot::R0, 5),
        (TestSlot::R1, 0x77),
        (TestSlot::R2, 0),
        (TestSlot::R3, 0),
    ];
    let runs = vec![fault(
        4,
        (FaultKind::Unaligned, AccessKind::Read),
        DATA_BASE + 2,
        1,
    )];
    (
        program("unaligned load", table, 100),
        expect(runs, 4, registers, vec![]),
    )
}

/// The aligned store of 0x0001 at data offset 2 stays; the unaligned one faults. Data bytes 0 and 1 are 81 A6.
fn unaligned_store() -> (Case, Expected) {
    let table = vec![
        one(vec![
            S::Const(DATA_BASE + 2),
            S::Const(1),
            S::Store(0, 1, Width::W16, Align::Natural),
        ]),
        one(vec![
            S::Const(DATA_BASE + 1),
            S::Const(1),
            S::Store(0, 1, Width::W16, Align::Natural),
        ]),
    ];
    let runs = vec![fault(
        4,
        (FaultKind::Unaligned, AccessKind::Write),
        DATA_BASE + 1,
        1,
    )];
    (
        program("unaligned store", table, 100),
        expect(runs, 4, vec![], vec![(DATA_BASE, 0x0001_A681)]),
    )
}

fn store_to_code() -> (Case, Expected) {
    let table = vec![one(vec![
        S::Const(0),
        S::Const(1),
        S::Store(0, 1, Width::W8, Align::Any),
    ])];
    (
        program("store to code", table, 100),
        expect(
            vec![fault(0, (FaultKind::ReadOnly, AccessKind::Write), 0, 0)],
            0,
            vec![],
            vec![(0, 0)],
        ),
    )
}

/// A load across the end of the code region and the gap after it.
fn unmapped_load() -> (Case, Expected) {
    let table = vec![one(vec![
        S::Const(2),
        S::Load(0, Width::W32, Extend::Zero, Align::Any),
    ])];
    (
        program("unmapped load", table, 100),
        expect(
            vec![fault(0, (FaultKind::Unmapped, AccessKind::Read), 2, 0)],
            0,
            vec![],
            vec![],
        ),
    )
}

/// A faulting instruction's charge isn't charged: 2 + 3, then the fault.
fn charge_before_fault() -> (Case, Expected) {
    let table = vec![
        costing(one_plus(1), vec![S::Const(3), S::Charge(0)]),
        costing(
            one_plus(3),
            vec![
                S::Const(50),
                S::Charge(0),
                S::Const(0x8000_0000),
                S::Load(1, Width::W8, Extend::Zero, Align::Any),
            ],
        ),
    ];
    let runs = vec![fault(
        4,
        (FaultKind::Unmapped, AccessKind::Read),
        0x8000_0000,
        5,
    )];
    (
        program("charge before a fault", table, 100),
        expect(runs, 4, vec![], vec![]),
    )
}

/// A backward branch to a label: r0 counts to 10 in 1 + 10 * 2 cycles.
fn loop_in_unit() -> (Case, Expected) {
    let table = vec![
        one(vec![S::Const(0), S::Set(TestSlot::R0, 0)]),
        one(vec![
            S::Get(TestSlot::R0),
            S::Const(1),
            S::Binary(BinOp::Add, 0, 1),
            S::Set(TestSlot::R0, 2),
        ]),
        one(vec![
            S::Get(TestSlot::R0),
            S::Const(10),
            S::Binary(BinOp::LtU, 0, 1),
            S::BranchTo(2, 4),
        ]),
    ];
    (
        program("loop in a unit", table, 1000),
        expect(
            vec![off_the_code(12, 21)],
            12,
            vec![(TestSlot::R0, 10)],
            vec![],
        ),
    )
}

/// A forward branch to a label skips two instructions; the steps after a transfer don't run.
fn branch_forward() -> (Case, Expected) {
    let table = vec![
        one(vec![
            S::Const(1),
            S::BranchTo(0, 12),
            S::Const(5),
            S::Set(TestSlot::R3, 1),
        ]),
        one(vec![S::Const(1), S::Set(TestSlot::R0, 0)]),
        one(vec![S::Const(2), S::Set(TestSlot::R1, 0)]),
        one(vec![S::Const(3), S::Set(TestSlot::R2, 0)]),
    ];
    let registers = vec![
        (TestSlot::R0, 0),
        (TestSlot::R1, 0),
        (TestSlot::R2, 3),
        (TestSlot::R3, 0),
    ];
    (
        program("branch forward", table, 100),
        expect(vec![off_the_code(16, 2)], 16, registers, vec![]),
    )
}

/// A branch to an address before the unit's start leaves the unit; from there, the same branch is a label. The run:
/// 0, then (8, 12, 4) three times, then 8, 12: 12 instructions.
fn branch_out_of_unit() -> (Case, Expected) {
    let table = vec![
        one(vec![
            S::Const(8),
            S::Goto(0),
            S::Const(5),
            S::Set(TestSlot::R3, 1),
        ]),
        one(vec![
            S::Get(TestSlot::R3),
            S::Const(1),
            S::Binary(BinOp::Add, 0, 1),
            S::Set(TestSlot::R3, 2),
        ]),
        one(vec![
            S::Get(TestSlot::R0),
            S::Const(1),
            S::Binary(BinOp::Add, 0, 1),
            S::Set(TestSlot::R0, 2),
        ]),
        one(vec![
            S::Get(TestSlot::R0),
            S::Const(4),
            S::Binary(BinOp::LtU, 0, 1),
            S::BranchTo(2, 4),
        ]),
    ];
    let registers = vec![(TestSlot::R0, 4), (TestSlot::R3, 3)];
    (
        program("branch out of a unit", table, 1000),
        expect(vec![off_the_code(16, 12)], 16, registers, vec![]),
    )
}

/// `BranchNext` mid-instruction skips the rest when its condition holds, and only then.
fn branch_next() -> (Case, Expected) {
    let table = vec![
        one(vec![
            S::Const(1),
            S::BranchNext(0),
            S::Const(9),
            S::Set(TestSlot::R1, 1),
        ]),
        one(vec![
            S::Const(0),
            S::BranchNext(0),
            S::Const(7),
            S::Set(TestSlot::R2, 1),
        ]),
    ];
    let registers = vec![(TestSlot::R1, 0), (TestSlot::R2, 7)];
    (
        program("branch to next", table, 100),
        expect(vec![off_the_code(8, 2)], 8, registers, vec![]),
    )
}

/// Syncs to 4, 12, and 0 in a loop that costs 1 + 3 + 1, each a run of its own, until the deadline at 20; the
/// instruction at 8 never runs.
fn sync_with_budget_left() -> (Case, Expected) {
    let table = vec![
        one(vec![S::Const(4), S::Sync(0)]),
        costing(
            one_plus(2),
            vec![
                S::Const(1),
                S::Set(TestSlot::R0, 0),
                S::Const(12),
                S::Sync(1),
            ],
        ),
        one(vec![S::Const(2), S::Set(TestSlot::R1, 0)]),
        one(vec![S::Const(0), S::Sync(0)]),
    ];
    let mut runs: Vec<_> = [1, 4, 5, 6, 9, 10, 11, 14, 15, 16, 19, 20]
        .map(|c| (RunEnd::Sync, c))
        .into();
    runs.push((RunEnd::BudgetSpent, 20));
    let registers = vec![(TestSlot::R0, 1), (TestSlot::R1, 0)];
    (
        program("sync with budget left", table, 20),
        expect(runs, 0, registers, vec![]),
    )
}

/// 70 instructions in a row: the unit holds 64, and the last one's `Next` leaves it.
fn next_on_last() -> (Case, Expected) {
    let add = one(vec![
        S::Get(TestSlot::R0),
        S::Const(1),
        S::Binary(BinOp::Add, 0, 1),
        S::Set(TestSlot::R0, 2),
    ]);
    let expected = expect(
        vec![off_the_code(280, 70)],
        280,
        vec![(TestSlot::R0, 70)],
        vec![],
    );
    (
        program("Next on a unit's last instruction", vec![add; 70], 1000),
        expected,
    )
}

/// The unit at 0 holds 0 and the jump target 12; with r0 set, the `Next` of 0 goes to 4, not to 12. The run: 0 to 4
/// (r1 = 0xA, r0 = 0), 8 (r2 = 0xB, jump to 0), 0 jumps to 12 (r3 = 0xC), then off the code at 16.
fn next_after_a_jump() -> (Case, Expected) {
    let table = vec![
        one(vec![S::Get(TestSlot::R0), S::BranchNext(0), S::Jump(12)]),
        one(vec![
            S::Const(0xA),
            S::Set(TestSlot::R1, 0),
            S::Const(0),
            S::Set(TestSlot::R0, 1),
        ]),
        one(vec![S::Const(0xB), S::Set(TestSlot::R2, 0), S::Jump(0)]),
        one(vec![S::Const(0xC), S::Set(TestSlot::R3, 0)]),
    ];
    let mut case = program("Next before a non-adjacent instruction", table, 100);
    case.registers = vec![(TestSlot::R0, 1)];
    let registers = vec![
        (TestSlot::R0, 0),
        (TestSlot::R1, 0xA),
        (TestSlot::R2, 0xB),
        (TestSlot::R3, 0xC),
    ];
    (
        case,
        expect(vec![off_the_code(16, 5)], 16, registers, vec![]),
    )
}

/// A jump back to the unit's entry: the unit holds it already, so it is a label. r0 counts to 3 in 3 * 2 cycles;
/// then the `Next` of the instruction at 4 leaves the unit to 8, off the code.
fn jump_loop() -> (Case, Expected) {
    let table = vec![
        one(vec![
            S::Get(TestSlot::R0),
            S::Const(1),
            S::Binary(BinOp::Add, 0, 1),
            S::Set(TestSlot::R0, 2),
        ]),
        one(vec![
            S::Get(TestSlot::R0),
            S::Const(3),
            S::Binary(BinOp::Eq, 0, 1),
            S::BranchNext(2),
            S::Jump(0),
        ]),
    ];
    (
        program("a jump loop", table, 100),
        expect(vec![off_the_code(8, 6)], 8, vec![(TestSlot::R0, 3)], vec![]),
    )
}

/// A read of the pc is the instruction's address, mid-unit too; a fault sets the pc to the faulting instruction, and
/// its store before the fault stays.
fn pc_reads() -> (Case, Expected) {
    let table = vec![
        one(vec![S::Const(1), S::Set(TestSlot::R2, 0)]),
        one(vec![S::Pc, S::Set(TestSlot::R0, 0)]),
        one(vec![
            S::Pc,
            S::Set(TestSlot::R1, 0),
            S::Const(16),
            S::Goto(1),
        ]),
        one(vec![S::Const(0x55), S::Set(TestSlot::R3, 0)]),
        one(vec![
            S::Pc,
            S::Const(DATA_BASE),
            S::Store(1, 0, Width::W32, Align::Natural),
            S::Const(0x8000_0000),
            S::Load(2, Width::W8, Extend::Zero, Align::Any),
        ]),
    ];
    let registers = vec![
        (TestSlot::R0, 4),
        (TestSlot::R1, 8),
        (TestSlot::R2, 1),
        (TestSlot::R3, 0),
    ];
    let runs = vec![fault(
        16,
        (FaultKind::Unmapped, AccessKind::Read),
        0x8000_0000,
        3,
    )];
    (
        program("reads of the pc", table, 100),
        expect(runs, 16, registers, vec![(DATA_BASE, 16)]),
    )
}

/// An instruction that starts before the deadline at 5 finishes past it: 2, then 2 + 10; the run ends at 14.
fn charge_across_deadline() -> (Case, Expected) {
    let table = vec![
        costing(one_plus(1), vec![S::Const(1), S::Set(TestSlot::R0, 0)]),
        costing(one_plus(1), vec![S::Const(10), S::Charge(0)]),
        costing(one_plus(2), vec![S::Const(1), S::Set(TestSlot::R1, 0)]),
        costing(one_plus(2), vec![S::Const(1), S::Set(TestSlot::R2, 0)]),
    ];
    let registers = vec![(TestSlot::R0, 1), (TestSlot::R1, 0), (TestSlot::R2, 0)];
    (
        program("charge across the deadline", table, 5),
        expect(vec![(RunEnd::BudgetSpent, 14)], 8, registers, vec![]),
    )
}

/// Charges of r0 and r1 = 0 while r0 counts down from 5: an iteration from r0 = r costs (1 + r) + 8 + 1 + 1, and
/// r = 5..1 sums to 55 + 15 = 70.
fn run_time_charge() -> (Case, Expected) {
    let table = vec![
        one(vec![S::Get(TestSlot::R0), S::Charge(0)]),
        costing(
            one_plus(6),
            vec![
                S::Get(TestSlot::R1),
                S::Charge(0),
                S::Const(1),
                S::Charge(1),
            ],
        ),
        one(vec![
            S::Get(TestSlot::R0),
            S::Const(1),
            S::Binary(BinOp::Sub, 0, 1),
            S::Set(TestSlot::R0, 2),
        ]),
        one(vec![S::Get(TestSlot::R0), S::BranchTo(0, 0)]),
    ];
    let mut case = program("run-time charge", table, 300);
    case.registers = vec![(TestSlot::R0, 5), (TestSlot::R1, 0)];
    (
        case,
        expect(
            vec![off_the_code(16, 70)],
            16,
            vec![(TestSlot::R0, 0)],
            vec![],
        ),
    )
}

/// The word at 0 decodes as entry 0 in mode 0 and entry 1 in mode 1; the word at 4 is past the table, a nop. The
/// run: 0 in mode 0 sets mode 1 and branches to 0; 0 in mode 1 sets r0 and goes to 4; the nop; 8 sets r1.
fn two_keys() -> (Case, Expected) {
    let table = vec![
        one(vec![
            S::Const(1),
            S::Set(TestSlot::Mode, 0),
            S::Const(1),
            S::BranchTo(1, 0),
        ]),
        one(vec![
            S::Const(0xAB),
            S::Set(TestSlot::R0, 0),
            S::Const(4),
            S::Goto(1),
        ]),
        one(vec![S::Const(0xCD), S::Set(TestSlot::R1, 0)]),
    ];
    let mut case = program("one pc under two keys", table, 100);
    case.code = vec![0x0001_0000, 0xFFFF_FFFF, 0x0002_0002];
    let registers = vec![
        (TestSlot::Mode, 1),
        (TestSlot::R0, 0xAB),
        (TestSlot::R1, 0xCD),
    ];
    (
        case,
        expect(vec![off_the_code(12, 4)], 12, registers, vec![]),
    )
}

/// The word at 0 names entry 0 in mode 0, which sets mode 1 and falls through; the word at 4 names entry 1 in mode 0
/// and entry 2 in mode 1. The unit ends after the mode is set, so 4 decodes in mode 1: entry 2 sets r0 to 0x22, then
/// the run goes off the code at 8.
fn mode_set_falls_through() -> (Case, Expected) {
    let table = vec![
        one(vec![S::Const(1), S::Set(TestSlot::Mode, 0)]),
        one(vec![S::Const(0x11), S::Set(TestSlot::R0, 0)]),
        one(vec![S::Const(0x22), S::Set(TestSlot::R0, 0)]),
    ];
    let mut case = program("a mode set that falls through", table, 100);
    case.code = vec![0x0000_0000, 0x0002_0001];
    let registers = vec![(TestSlot::Mode, 1), (TestSlot::R0, 0x22)];
    (case, expect(vec![off_the_code(8, 2)], 8, registers, vec![]))
}

fn goto_unmapped() -> (Case, Expected) {
    let table = vec![
        one(vec![S::Const(1), S::Set(TestSlot::R0, 0)]),
        one(vec![S::Const(0x8000_0000), S::Goto(0)]),
    ];
    let expected = expect(
        vec![off_the_code(0x8000_0000, 2)],
        0x8000_0000,
        vec![(TestSlot::R0, 1)],
        vec![],
    );
    (program("goto an unmapped address", table, 100), expected)
}

fn goto_data() -> (Case, Expected) {
    let table = vec![one(vec![S::Const(DATA_BASE), S::Goto(0)])];
    let runs = vec![fault(
        DATA_BASE,
        (FaultKind::NotExecutable, AccessKind::Fetch),
        DATA_BASE,
        1,
    )];
    (
        program("goto a read-write region", table, 100),
        expect(runs, DATA_BASE, vec![], vec![]),
    )
}

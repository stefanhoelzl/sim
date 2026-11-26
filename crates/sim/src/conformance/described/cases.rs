//! The IR suite's cases (`conformance/cases.rs`) on the described test ISA: each instruction does what the IR
//! suite's instruction did, so each case keeps its expected outcome, but where the description IR's ops differ from
//! the IR suite's: a shift by 32 or more gives 0, or the sign for an arithmetic shift, as the pseudocode's shifts
//! do; and the code words a case reads are the test ISA's encodings. Then the cases the test ISA adds: an
//! UNDEFINED and an UNPREDICTABLE instruction and encoding.
//!
//! A program ends when it runs off its code, with a fetch fault. Every instruction costs one cycle.

use super::isa::{OUT, TestOp, TestState, constant};
use super::{Case, End, Expected};
use crate::conformance::DATA_BASE;
use crate::desc::{Reg, Slot, Word};
use crate::memory::{AccessKind, Fault, FaultKind};
use crate::time::CycleAt;

/// Two operands and the result.
type Triple = (u32, u32, u32);

/// Each op's operands and result: the IR suite's, with the description IR's shifts by 32 or more.
pub const BINARY: [(TestOp, &[Triple]); 16] = [
    (
        TestOp::Add,
        &[
            (1, 2, 3),
            (0xFFFF_FFFF, 1, 0),
            (0x7FFF_FFFF, 1, 0x8000_0000),
            (0x8000_0000, 0x8000_0000, 0),
        ],
    ),
    (
        TestOp::Sub,
        &[
            (3, 1, 2),
            (0, 1, 0xFFFF_FFFF),
            (0x8000_0000, 1, 0x7FFF_FFFF),
            (5, 5, 0),
        ],
    ),
    (
        TestOp::And,
        &[(0xF0F0_F0F0, 0xFF00_FF00, 0xF000_F000), (0xFFFF_FFFF, 0, 0)],
    ),
    (
        TestOp::Or,
        &[
            (0xF0F0_F0F0, 0x0F0F_0000, 0xFFFF_F0F0),
            (0, 0, 0),
            (0xFF00_FF00, 0x0FF0_0FF0, 0xFFF0_FFF0),
        ],
    ),
    (
        TestOp::Xor,
        &[(0xFFFF_0000, 0xFF00_FF00, 0x00FF_FF00), (7, 7, 0)],
    ),
    // An amount of 32 or more gives 0.
    (
        TestOp::Shl,
        &[
            (1, 0, 1),
            (1, 31, 0x8000_0000),
            (1, 32, 0),
            (1, 33, 0),
            (0xFFFF_FFFF, 4, 0xFFFF_FFF0),
            (3, 0xFFFF_FFFF, 0),
        ],
    ),
    (
        TestOp::Lshr,
        &[
            (0x8000_0000, 31, 1),
            (0x8000_0000, 32, 0),
            (0x8000_0000, 33, 0),
            (0xFFFF_FFFF, 4, 0x0FFF_FFFF),
        ],
    ),
    // An amount of 32 or more gives the sign in every bit.
    (
        TestOp::Ashr,
        &[
            (0x8000_0000, 31, 0xFFFF_FFFF),
            (0x8000_0000, 32, 0xFFFF_FFFF),
            (0x8000_0000, 33, 0xFFFF_FFFF),
            (0x7FFF_FFFF, 30, 1),
            (0xFFFF_FFF0, 4, 0xFFFF_FFFF),
        ],
    ),
    (
        TestOp::Eq,
        &[(5, 5, 1), (5, 6, 0), (0, 0, 1), (0x8000_0000, 0, 0)],
    ),
    (
        TestOp::LtU,
        &[
            (1, 2, 1),
            (2, 1, 0),
            (0x7FFF_FFFF, 0x8000_0000, 1),
            (0xFFFF_FFFF, 0, 0),
            (3, 3, 0),
        ],
    ),
    (
        TestOp::LtS,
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
        TestOp::Mul,
        &[
            (3, 5, 15),
            (0xFFFF_FFFF, 0xFFFF_FFFF, 1),
            (0x8000_0000, 2, 0),
            (0x1_0001, 0x1_0001, 0x2_0001),
        ],
    ),
    // (2^32 - 1)^2 = 2^64 - 2^33 + 1.
    (
        TestOp::MulHiU,
        &[
            (0xFFFF_FFFF, 0xFFFF_FFFF, 0xFFFF_FFFE),
            (0x8000_0000, 2, 1),
            (3, 5, 0),
            (0x1_0001, 0x1_0001, 1),
        ],
    ),
    // -1 * -1 = 1; -1 * 1 = -1; (-2^31)^2 = 2^62; -2^31 * (2^31 - 1) = -2^62 + 2^31, whose high word is -2^30.
    (
        TestOp::MulHiS,
        &[
            (0xFFFF_FFFF, 0xFFFF_FFFF, 0),
            (0xFFFF_FFFF, 1, 0xFFFF_FFFF),
            (0x8000_0000, 0x8000_0000, 0x4000_0000),
            (0x8000_0000, 0x7FFF_FFFF, 0xC000_0000),
        ],
    ),
    (
        TestOp::DivU,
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
        TestOp::DivS,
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
        loop_in_unit(),
        branch_forward(),
        branch_out_of_unit(),
        branch_next(),
        next_on_last(),
        next_after_a_jump(),
        pc_reads(),
    ]);
    all.extend([
        jump_loop(),
        two_keys(),
        goto_unmapped(),
        goto_data(),
        mode_set_falls_through(),
    ]);
    all.extend([
        undefined_instruction(),
        unpredictable_instruction(),
        no_encoding(),
        unpredictable_encoding(),
    ]);
    all
}

// ---- The encodings: the opcode in the first halfword's top byte, then the fields (isa.rs). ----

/// Width fields.
const BYTE: u32 = 0;
const HALF: u32 = 1;
const WORD: u32 = 2;

fn binary(op: TestOp, a: u32, b: u32, k: u32) -> u32 {
    0xE000_0000 | (op as u32) << 20 | constant(a) << 12 | constant(b) << 4 | k
}

fn set_pair((d, a): (u32, u32), (e, b): (u32, u32)) -> u32 {
    0xE100_0000 | d << 20 | constant(a) << 12 | e << 8 | constant(b)
}

fn binary_registers(op: TestOp, n: u32, m: u32, k: u32) -> u32 {
    0xE200_0000 | (op as u32) << 20 | n << 16 | m << 12 | k
}

fn select_constant(cond: u32, k: u32) -> u32 {
    0xE300_0000 | constant(cond) << 16 | k
}

fn select_register(n: u32, k: u32) -> u32 {
    0xE400_0000 | n << 20 | k
}

fn set(d: u32, value: u32) -> u32 {
    0xE500_0000 | d << 20 | constant(value) << 12
}

/// A load of `width`, sign-extended if `signed`, its alignment checked if `natural`, stored at result `k`.
fn load(address: u32, (width, signed, natural): (u32, bool, bool), k: u32) -> u32 {
    0xE600_0000
        | constant(address) << 16
        | width << 14
        | u32::from(signed) << 13
        | u32::from(natural) << 12
        | k
}

fn store(address: u32, value: u32, width: u32, natural: bool) -> u32 {
    0xE700_0000
        | constant(address) << 16
        | constant(value) << 8
        | width << 6
        | u32::from(natural) << 5
}

fn set_then_load((d, value): (u32, u32), (t, address): (u32, u32)) -> u32 {
    0xE800_0000 | d << 20 | constant(value) << 12 | t << 8 | constant(address)
}

fn increment(d: u32) -> u32 {
    0xE900_0000 | d << 20
}

fn branch_if_less(n: u32, limit: u32, target: u32) -> u32 {
    0xEA00_0000 | n << 20 | limit << 12 | target
}

fn branch(target: u32) -> u32 {
    0xEB00_0000 | constant(target) << 16
}

fn set_unless(cond: u32, d: u32, value: u32) -> u32 {
    0xEC00_0000 | constant(cond) << 16 | d << 12 | constant(value) << 4
}

fn branch_if_zero(n: u32, target: u32) -> u32 {
    0xED00_0000 | n << 20 | target
}

fn set_and_branch(d: u32, value: u32, target: u32) -> u32 {
    0xEE00_0000 | d << 20 | constant(value) << 12 | target
}

fn branch_unless_equal(n: u32, value: u32, target: u32) -> u32 {
    0xEF00_0000 | n << 20 | value << 12 | target
}

fn read_pc(d: u32) -> u32 {
    0xF000_0000 | d << 20
}

fn read_pc_and_branch(d: u32, target: u32) -> u32 {
    0xF100_0000 | d << 20 | target
}

fn store_pc_then_load(at: u32, from: u32) -> u32 {
    0xF200_0000 | constant(at) << 16 | constant(from) << 8
}

fn mode_flip(value: u32, target: u32) -> u32 {
    0xF300_0000 | constant(value) << 16 | target
}

fn set_mode(value: u32) -> u32 {
    0xF400_0000 | constant(value) << 16
}

fn set_by_mode(d: u32, zero: u32, one: u32) -> u32 {
    0xF500_0000 | d << 20 | constant(zero) << 12 | constant(one) << 4
}

const UNDEFINED: u32 = 0xF600_0000;
const UNPREDICTABLE: u32 = 0xF700_0000;
const NOP: u32 = 0xFFFF_FFFF;

// ---- The cases ----

fn index(k: usize) -> u32 {
    u32::try_from(k).unwrap_or(u32::MAX)
}

/// The slot of register `n`.
fn r(n: u32) -> Slot<Word> {
    TestState::R.slot(Reg::new(n))
}

/// A case of `code`. Its data: 1 KiB with the byte `(37 i + 0x81) mod 256` at offset `i`, then 1 KiB of zeros.
fn program(name: impl Into<String>, code: Vec<u32>, deadline: u64) -> Case {
    let pattern = (0..0x400_u32).map(|i| (i * 37 + 0x81).to_le_bytes()[0]);
    Case {
        name: name.into(),
        code,
        data: pattern.chain([0; 0x400]).collect(),
        registers: Vec::new(),
        deadline: CycleAt::new(deadline),
    }
}

fn expect(
    runs: Vec<(End, u64)>,
    pc: u32,
    registers: Vec<(Slot<Word>, u32)>,
    words: Vec<(u32, u32)>,
) -> Expected {
    Expected {
        runs,
        pc,
        registers,
        words,
    }
}

/// A fault of `kind` of an `access` at `addr` in the instruction, or the fetch, at `pc`, after `cycles`.
fn fault(pc: u32, (kind, access): (FaultKind, AccessKind), addr: u32, cycles: u64) -> (End, u64) {
    (
        End::Fault {
            pc,
            fault: Fault { kind, addr, access },
        },
        cycles,
    )
}

/// The fetch fault of running off the code at `pc`, after `cycles`.
fn off_the_code(pc: u32, cycles: u64) -> (End, u64) {
    fault(pc, (FaultKind::Unmapped, AccessKind::Fetch), pc, cycles)
}

/// The result words `(OUT + 4 k, result k)`.
fn results(values: impl IntoIterator<Item = u32>) -> Vec<(u32, u32)> {
    values
        .into_iter()
        .enumerate()
        .map(|(k, v)| (OUT + 4 * index(k), v))
        .collect()
}

/// The word an instruction is in memory: its first halfword at the lower address.
const fn in_memory(insn: u32) -> u32 {
    insn.rotate_left(16)
}

/// One instruction per triple: the op on two constants and the store of its result.
fn binary_on_constants(op: TestOp, triples: &[Triple]) -> (Case, Expected) {
    let code = triples
        .iter()
        .enumerate()
        .map(|(k, &(a, b, _))| binary(op, a, b, index(k)))
        .collect();
    let n = index(triples.len());
    let words = results(triples.iter().map(|t| t.2));
    (
        program(format!("{op:?} on constants"), code, 1000),
        expect(vec![off_the_code(4 * n, n.into())], 4 * n, vec![], words),
    )
}

/// Two instructions per triple: one sets r0 and r1, the next applies the op to them and stores its result.
fn binary_on_registers(op: TestOp, triples: &[Triple]) -> (Case, Expected) {
    let code = triples
        .iter()
        .enumerate()
        .flat_map(|(k, &(a, b, _))| {
            [
                set_pair((0, a), (1, b)),
                binary_registers(op, 0, 1, index(k)),
            ]
        })
        .collect();
    let n = index(triples.len());
    let (a, b, _) = triples[triples.len() - 1];
    let registers = vec![(r(0), a), (r(1), b)];
    let words = results(triples.iter().map(|t| t.2));
    let runs = vec![off_the_code(8 * n, (2 * n).into())];
    (
        program(format!("{op:?} on registers"), code, 1000),
        expect(runs, 8 * n, registers, words),
    )
}

/// A select of 7 or 9 on a constant and on a register condition: 9 for 0, else 7.
fn select() -> (Case, Expected) {
    let mut code = Vec::new();
    for (k, cond) in [0, 1, 0x8000_0000, 0xFFFF_FFFF].into_iter().enumerate() {
        code.push(select_constant(cond, 2 * index(k)));
        code.push(set(2, cond));
        code.push(select_register(2, 2 * index(k) + 1));
    }
    let words = results([9, 9, 7, 7, 7, 7, 7, 7]);
    (
        program("Select", code, 1000),
        expect(
            vec![off_the_code(48, 12)],
            48,
            vec![(r(2), 0xFFFF_FFFF)],
            words,
        ),
    )
}

/// Loads of each width and extension at each offset of a word, unaligned ones unchecked, and one from the code. The
/// data at offset 0x40 is `C1 E6 0B 30 55 7A 9F`; the code word at 4 is the second instruction.
fn loads() -> (Case, Expected) {
    let mut code = Vec::new();
    for width in [BYTE, HALF, WORD] {
        for signed in [false, true] {
            for offset in 0..4 {
                let k = index(code.len());
                code.push(load(DATA_BASE + 0x40 + offset, (width, signed, false), k));
            }
        }
    }
    let k = index(code.len());
    code.push(load(4, (WORD, false, true), k));
    let words = results([
        0xC1,
        0xE6,
        0x0B,
        0x30, // byte, zero
        0xFFFF_FFC1,
        0xFFFF_FFE6,
        0x0B,
        0x30, // byte, sign
        0xE6C1,
        0x0BE6,
        0x300B,
        0x5530, // halfword, zero
        0xFFFF_E6C1,
        0x0BE6,
        0x300B,
        0x5530, // halfword, sign
        0x300B_E6C1,
        0x5530_0BE6,
        0x7A55_300B,
        0x9F7A_5530, // word, zero
        0x300B_E6C1,
        0x5530_0BE6,
        0x7A55_300B,
        0x9F7A_5530,        // word, sign
        in_memory(code[1]), // the code word
    ]);
    (
        program("loads", code, 1000),
        expect(vec![off_the_code(100, 25)], 100, vec![], words),
    )
}

/// Stores of `0x8765_4321` (bytes `21 43 65 87`) of each width at each offset into its own zeroed 8 bytes, unaligned
/// ones unchecked.
fn stores() -> (Case, Expected) {
    let mut code = Vec::new();
    for slot in 0..12 {
        let (width, offset) = ([BYTE, HALF, WORD][slot / 4], index(slot % 4));
        let addr = OUT + 8 * index(slot) + offset;
        code.push(store(addr, 0x8765_4321, width, false));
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
        program("stores", code, 1000),
        expect(vec![off_the_code(48, 12)], 48, vec![], words.collect()),
    )
}

/// A fault mid-instruction: the faulting instruction's earlier state write stays, its later one doesn't happen, its
/// cycle isn't charged, and the pc is its address.
fn unaligned_load() -> (Case, Expected) {
    let code = vec![
        set(0, 5),
        set_then_load((1, 0x77), (2, DATA_BASE + 2)),
        set(3, 9),
    ];
    let registers = vec![(r(0), 5), (r(1), 0x77), (r(2), 0), (r(3), 0)];
    let runs = vec![fault(
        4,
        (FaultKind::Unaligned, AccessKind::Read),
        DATA_BASE + 2,
        1,
    )];
    (
        program("unaligned load", code, 100),
        expect(runs, 4, registers, vec![]),
    )
}

/// The aligned store of 0x0001 at data offset 2 stays; the unaligned one faults. Data bytes 0 and 1 are 81 A6.
fn unaligned_store() -> (Case, Expected) {
    let code = vec![
        store(DATA_BASE + 2, 1, HALF, true),
        store(DATA_BASE + 1, 1, HALF, true),
    ];
    let runs = vec![fault(
        4,
        (FaultKind::Unaligned, AccessKind::Write),
        DATA_BASE + 1,
        1,
    )];
    (
        program("unaligned store", code, 100),
        expect(runs, 4, vec![], vec![(DATA_BASE, 0x0001_A681)]),
    )
}

/// A store into the code faults and leaves the code word.
fn store_to_code() -> (Case, Expected) {
    let code = vec![store(0, 1, BYTE, false)];
    let word = in_memory(code[0]);
    (
        program("store to code", code, 100),
        expect(
            vec![fault(0, (FaultKind::ReadOnly, AccessKind::Write), 0, 0)],
            0,
            vec![],
            vec![(0, word)],
        ),
    )
}

/// A load across the end of the code region and the gap after it.
fn unmapped_load() -> (Case, Expected) {
    let code = vec![load(2, (WORD, false, false), 0)];
    (
        program("unmapped load", code, 100),
        expect(
            vec![fault(0, (FaultKind::Unmapped, AccessKind::Read), 2, 0)],
            0,
            vec![],
            vec![],
        ),
    )
}

/// A backward branch: r0 counts to 10 in 1 + 10 * 2 cycles.
fn loop_in_unit() -> (Case, Expected) {
    let code = vec![set(0, 0), increment(0), branch_if_less(0, 10, 4)];
    (
        program("loop in a unit", code, 1000),
        expect(vec![off_the_code(12, 21)], 12, vec![(r(0), 10)], vec![]),
    )
}

/// A forward branch skips two instructions.
fn branch_forward() -> (Case, Expected) {
    let code = vec![branch(12), set(0, 1), set(1, 2), set(2, 3)];
    let registers = vec![(r(0), 0), (r(1), 0), (r(2), 3), (r(3), 0)];
    (
        program("branch forward", code, 100),
        expect(vec![off_the_code(16, 2)], 16, registers, vec![]),
    )
}

/// A branch forward, then backward branches. The run: 0, then (8, 12, 4) three times, then 8, 12: 12 instructions.
fn branch_out_of_unit() -> (Case, Expected) {
    let code = vec![
        branch(8),
        increment(3),
        increment(0),
        branch_if_less(0, 4, 4),
    ];
    let registers = vec![(r(0), 4), (r(3), 3)];
    (
        program("branch out of a unit", code, 1000),
        expect(vec![off_the_code(16, 12)], 16, registers, vec![]),
    )
}

/// A set that a constant condition skips when it holds, and only then.
fn branch_next() -> (Case, Expected) {
    let code = vec![set_unless(1, 1, 9), set_unless(0, 2, 7)];
    let registers = vec![(r(1), 0), (r(2), 7)];
    (
        program("branch to next", code, 100),
        expect(vec![off_the_code(8, 2)], 8, registers, vec![]),
    )
}

/// 70 instructions in a row.
fn next_on_last() -> (Case, Expected) {
    let expected = expect(vec![off_the_code(280, 70)], 280, vec![(r(0), 70)], vec![]);
    (
        program(
            "Next on a unit's last instruction",
            vec![increment(0); 70],
            1000,
        ),
        expected,
    )
}

/// With r0 set, 0 goes on to 4, not to 12. The run: 0 to 4 (r1 = 0xA, r0 = 0), 8 (r2 = 0xB, branch to 0), 0 branches
/// to 12 (r3 = 0xC), then off the code at 16.
fn next_after_a_jump() -> (Case, Expected) {
    let code = vec![
        branch_if_zero(0, 12),
        set_pair((1, 0xA), (0, 0)),
        set_and_branch(2, 0xB, 0),
        set(3, 0xC),
    ];
    let mut case = program("Next before a non-adjacent instruction", code, 100);
    case.registers = vec![(r(0), 1)];
    let registers = vec![(r(0), 0), (r(1), 0xA), (r(2), 0xB), (r(3), 0xC)];
    (
        case,
        expect(vec![off_the_code(16, 5)], 16, registers, vec![]),
    )
}

/// A branch back to the start: r0 counts to 3 in 3 * 2 cycles; then the instruction at 4 goes on to 8, off the code.
fn jump_loop() -> (Case, Expected) {
    let code = vec![increment(0), branch_unless_equal(0, 3, 0)];
    (
        program("a jump loop", code, 100),
        expect(vec![off_the_code(8, 6)], 8, vec![(r(0), 3)], vec![]),
    )
}

/// A read of the pc is the instruction's address; a fault sets the pc to the faulting instruction, and its store
/// before the fault stays.
fn pc_reads() -> (Case, Expected) {
    let code = vec![
        set(2, 1),
        read_pc(0),
        read_pc_and_branch(1, 16),
        set(3, 0x55),
        store_pc_then_load(DATA_BASE, 0x8000_0000),
    ];
    let registers = vec![(r(0), 4), (r(1), 8), (r(2), 1), (r(3), 0)];
    let runs = vec![fault(
        16,
        (FaultKind::Unmapped, AccessKind::Read),
        0x8000_0000,
        3,
    )];
    (
        program("reads of the pc", code, 100),
        expect(runs, 16, registers, vec![(DATA_BASE, 16)]),
    )
}

/// The instruction at 0 does one thing in mode 0 and another in mode 1; the word at 4 is a nop. The run: 0 in mode 0
/// sets mode 1 and branches to 0; 0 in mode 1 sets r0 and branches to 4; the nop; 8 sets r1.
fn two_keys() -> (Case, Expected) {
    let code = vec![mode_flip(0xAB, 4), NOP, set(1, 0xCD)];
    let registers = vec![(TestState::MODE, 1), (r(0), 0xAB), (r(1), 0xCD)];
    (
        program("one pc under two keys", code, 100),
        expect(vec![off_the_code(12, 4)], 12, registers, vec![]),
    )
}

/// The instruction at 0 sets mode 1 and falls through; the one at 4 sets r0 to 0x11 in mode 0 and to 0x22 in mode 1:
/// 0x22, then the run goes off the code at 8.
fn mode_set_falls_through() -> (Case, Expected) {
    let code = vec![set_mode(1), set_by_mode(0, 0x11, 0x22)];
    let registers = vec![(TestState::MODE, 1), (r(0), 0x22)];
    (
        program("a mode set that falls through", code, 100),
        expect(vec![off_the_code(8, 2)], 8, registers, vec![]),
    )
}

fn goto_unmapped() -> (Case, Expected) {
    let code = vec![set(0, 1), branch(0x8000_0000)];
    let expected = expect(
        vec![off_the_code(0x8000_0000, 2)],
        0x8000_0000,
        vec![(r(0), 1)],
        vec![],
    );
    (program("goto an unmapped address", code, 100), expected)
}

fn goto_data() -> (Case, Expected) {
    let code = vec![branch(DATA_BASE)];
    let runs = vec![fault(
        DATA_BASE,
        (FaultKind::NotExecutable, AccessKind::Fetch),
        DATA_BASE,
        1,
    )];
    (
        program("goto a read-write region", code, 100),
        expect(runs, DATA_BASE, vec![], vec![]),
    )
}

/// An UNDEFINED instruction ends the run at its address, its cycle not charged.
fn undefined_instruction() -> (Case, Expected) {
    let code = vec![set(0, 1), UNDEFINED, set(1, 1)];
    let registers = vec![(r(0), 1), (r(1), 0)];
    (
        program("an UNDEFINED instruction", code, 100),
        expect(vec![(End::Undefined { pc: 4 }, 1)], 4, registers, vec![]),
    )
}

/// An UNPREDICTABLE instruction ends the run at its address, its cycle not charged.
fn unpredictable_instruction() -> (Case, Expected) {
    let code = vec![set(0, 1), UNPREDICTABLE, set(1, 1)];
    let registers = vec![(r(0), 1), (r(1), 0)];
    (
        program("an UNPREDICTABLE instruction", code, 100),
        expect(
            vec![(End::Unpredictable { pc: 4 }, 1)],
            4,
            registers,
            vec![],
        ),
    )
}

/// A word no encoding matches decodes as UNDEFINED.
fn no_encoding() -> (Case, Expected) {
    let code = vec![set(0, 1), 0x0000_0000];
    (
        program("a word no encoding matches", code, 100),
        expect(
            vec![(End::Undefined { pc: 4 }, 1)],
            4,
            vec![(r(0), 1)],
            vec![],
        ),
    )
}

/// An encoding whose decode gives UNPREDICTABLE: a set of register 15.
fn unpredictable_encoding() -> (Case, Expected) {
    let code = vec![set(0, 1), set(15, 1)];
    (
        program("an UNPREDICTABLE encoding", code, 100),
        expect(
            vec![(End::Unpredictable { pc: 4 }, 1)],
            4,
            vec![(r(0), 1)],
            vec![],
        ),
    )
}

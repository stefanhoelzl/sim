//! Flags that no later instruction reads (specs/planned/lean-code/less-code.md): the code drops them, so a program of
//! instructions that write some flags or all of them, that read them, and whose code changes the host flags stops at each
//! of its boundaries, goes on from each, and faults as the run at block cap 1 does, where every instruction is a block and
//! every flag lives.
//!
//! The cases are the rows of a covering design over the forms of the first two instructions, the program's length, an IT
//! block before the first, a branch at the end, whether the flags change at a stop, and the local monitor; the other
//! instructions and the bits within a form come from the row's hash. A test per form of the first instruction runs the
//! rows of its form. Every class costs a cycle, so that each deadline is another boundary.

use sim::CycleBudget;
use sim::memory::{Bus, Chip, Shape, Target};
use sim::time::{Clock, CycleAt, Freq};
use sim_engine::Core;
use sim_isa_armv8m::{Armv8m, Armv8mState};
use sim_model_bench::memory::{Flash, Ram};
use sim_vectors::design::design;
use sim_vectors::rng::{Rng, hash};

use crate::cases::{CODE, CODE_SIZE, EXTRA, RAM};
use crate::programs::{
    B_SELF, FILLER, SIZE, UNMAPPED, field, isa, low, set_flags, stops_and_resumes, value,
};

/// The level counts of the columns: the form of the first instruction and of the second, the program's length, an IT
/// block before the first or not, a conditional branch at the end or not, the flags at a stop kept or changed, and the
/// local monitor open or exclusive.
const COUNTS: [usize; 7] = [7, 7, 3, 2, 2, 2, 2];

/// The program's lengths, in instructions.
const LENGTHS: [usize; 3] = [2, 6, 13];

/// The 16 operations of two low registers, all of which write flags: AND, EOR, LSL, LSR, ASR, ADC, SBC, ROR, TST, RSB, CMP,
/// CMN, ORR, MUL, BIC, and MVN (T1).
fn two_registers(bits: u32) -> Vec<u16> {
    vec![0x4000 | field(bits, 0, 4) << 6 | low(bits, 4) << 3 | low(bits, 7)]
}

/// MOVS, CMP, ADDS, and SUBS with an immediate (T1, T1, T2, T2).
fn immediate(bits: u32) -> Vec<u16> {
    vec![0x2000 | field(bits, 0, 2) << 11 | low(bits, 2) << 8 | field(bits, 5, 8)]
}

/// LSLS, LSRS, and ASRS by an immediate (T2), and ADDS and SUBS of two registers (T1).
fn shift_or_add(bits: u32) -> Vec<u16> {
    let registers = low(bits, 3) << 3 | low(bits, 6);
    vec![match field(bits, 0, 2) {
        3 => 0x1800 | field(bits, 9, 1) << 9 | low(bits, 10) << 6 | registers,
        kind => kind << 11 | field(bits, 9, 5) << 6 | registers,
    }]
}

/// The operations of the 32-bit encodings: AND, BIC, ORR, ORN, EOR, ADD, ADC, SBC, SUB, RSB.
const OPERATIONS: [u16; 10] = [0, 1, 2, 3, 4, 8, 10, 11, 13, 14];

/// The operation, S, and first register of a 32-bit data-processing instruction's first halfword, and the destination of
/// its second: pc in one of four draws where that makes TST, TEQ, CMN, or CMP; the first register pc in one of four where
/// that makes MOV or MVN.
fn operation(bits: u32) -> (u16, u16) {
    let op = OPERATIONS[usize::from(field(bits, 0, 4)) % OPERATIONS.len()];
    let s = field(bits, 4, 1);
    let pc = field(bits, 5, 2) == 0;
    let compares = pc && s == 1 && [0, 4, 8, 13].contains(&op);
    let moves = pc && [2, 3].contains(&op);
    let d = if compares { 15 } else { low(bits, 7) };
    let n = if moves { 15 } else { low(bits, 10) };
    (op << 5 | s << 4 | n, d << 8)
}

/// A data-processing instruction of a register shifted by an immediate, RRX and the shifts by 32 among them.
fn shifted_register(bits: u32) -> Vec<u16> {
    let (head, d) = operation(bits);
    let shift = field(bits, 13, 3) << 12 | field(bits, 16, 2) << 6 | field(bits, 18, 2) << 4;
    vec![0xEA00 | head, shift | d | low(bits, 20)]
}

/// A data-processing instruction of a modified immediate, those that give a carry among them.
fn modified_immediate(bits: u32) -> Vec<u16> {
    let (head, d) = operation(bits);
    let i = field(bits, 13, 1) << 10;
    vec![
        0xF000 | i | head,
        field(bits, 14, 3) << 12 | d | field(bits, 17, 8),
    ]
}

/// Instructions that write none of N, Z, C, and V, whose code may change the host flags: UDIV, CLZ, SSAT, MLA, MLS, MUL,
/// SADD8, SMLABB, ADD of SP, UXTB, MRS, CLREX, ADD of a register, and NOP; and MSR, which writes them all.
fn other(bits: u32) -> Vec<u16> {
    let (n, d, m, a) = (low(bits, 4), low(bits, 7), low(bits, 10), low(bits, 13));
    match field(bits, 0, 4) {
        0 => vec![0xFBB0 | n, 0xF0F0 | d << 8 | m],
        1 => vec![0xFAB0 | m, 0xF080 | d << 8 | m],
        2 => vec![0xF300 | n, d << 8 | field(bits, 16, 5)],
        3 => vec![0xFB00 | n, a << 12 | d << 8 | m],
        4 => vec![0xFB00 | n, a << 12 | d << 8 | 0x10 | m],
        5 => vec![0xFB00 | n, 0xF000 | d << 8 | m],
        6 => vec![0xFA80 | n, 0xF000 | d << 8 | m],
        7 => vec![0xFB10 | n, a << 12 | d << 8 | m],
        8 => vec![0xB000 | field(bits, 16, 7)],
        9 => vec![0xB2C0 | m << 3 | d],
        10 => vec![0xF3EF, 0x8000 | d << 8],
        11 => vec![0xF380 | n, 0x8800],
        12 => vec![0xF3BF, 0x8F2F],
        13 => vec![0x4480 | m << 3 | d],
        _ => vec![0xBF00],
    }
}

/// The accesses of the address in R6 or R7: the six exclusive stores, LDREX, LDR, STR, LDRB, and STRB.
fn access(bits: u32) -> Vec<u16> {
    let n = 6 + field(bits, 4, 1);
    let (d, t) = (field(bits, 5, 1), 2 + field(bits, 6, 2));
    let exclusive = |op: u16| vec![0xE8C0 | n, t << 12 | 0x0F00 | op << 4 | d];
    match field(bits, 0, 4) {
        0 | 1 => vec![0xE840 | n, t << 12 | d << 8 | field(bits, 8, 2)],
        2 => exclusive(0x4),
        3 => exclusive(0x5),
        4 => exclusive(0xC),
        5 => exclusive(0xD),
        6 => exclusive(0xE),
        7 | 8 => vec![0xE850 | n, t << 12 | 0x0F00 | field(bits, 8, 2)],
        9 | 10 => vec![0x6800 | n << 3 | t],
        11 | 12 => vec![0x6000 | n << 3 | t],
        13 => vec![0x7800 | n << 3 | t],
        _ => vec![0x7000 | n << 3 | t],
    }
}

/// The forms of an instruction, one each.
const FORMS: [fn(u32) -> Vec<u16>; 7] = [
    two_registers,
    immediate,
    shift_or_add,
    shifted_register,
    modified_immediate,
    other,
    access,
];

/// The forms of the instructions the hash draws, the flag setters the most.
const DRAWN: [usize; 10] = [0, 0, 1, 1, 2, 2, 3, 4, 5, 6];

/// An IT of any condition but AL and of any mask (§C2.4.66) from `bits` at the end of `code`; the instructions its
/// block holds.
fn it(code: &mut Vec<u16>, bits: u32) -> u32 {
    let mask = 1 + field(bits, 0, 4) % 15;
    code.push(0xBF00 | (field(bits, 4, 4) % 14) << 4 | mask);
    4 - mask.trailing_zeros()
}

/// The program of the levels `row`: its first two instructions of the row's forms, the others of forms the hash
/// draws, each outside an IT block with an IT before it in one of seven draws, the first where the row says; an IT
/// block filled up at the end; and where the row says a conditional branch to the next instruction, then `B .`.
fn program(row: &[usize], rng: &mut Rng) -> Vec<u16> {
    let mut code = Vec::new();
    let firsts = [row[0], row[1]];
    let mut left = if row[3] == 1 {
        it(&mut code, rng.next_u32())
    } else {
        0
    };
    for k in 0..LENGTHS[row[2]] {
        if left == 0 && k > 0 && rng.below(7) == 0 {
            left = it(&mut code, rng.next_u32());
        }
        left = left.saturating_sub(1);
        let form = firsts.get(k).copied().unwrap_or_else(|| rng.pick(&DRAWN));
        code.extend(FORMS[form](rng.next_u32()));
    }
    code.extend((0..left).map(|_| FILLER));
    if row[4] == 1 {
        // B of a condition (T1) to the instruction behind it: -2 from the pc of 4 past it.
        code.push(
            0xD0FF | u16::try_from(rng.below(14)).expect("a condition below 14 fits a u16") << 8,
        );
    }
    code.push(B_SELF);
    code
}

/// The addresses: in the RAM, aligned or not, in the region beside it, and outside every region, aligned or not.
const ADDRESSES: [u32; 8] = [
    RAM,
    RAM + 8,
    RAM + 1,
    RAM + 2,
    EXTRA + 4,
    EXTRA + 3,
    UNMAPPED,
    UNMAPPED + 1,
];

/// A program with its start: R0 to R5, the addresses in R6 and R7, N, Z, C, and V, whether the monitor is exclusive,
/// and the flags a stop leaves where it changes them.
#[derive(Clone, Debug)]
struct Case {
    code: Vec<u16>,
    values: [u32; 6],
    addresses: [u32; 2],
    flags: u32,
    exclusive: u32,
    altered: Option<u32>,
}

/// The case of the levels `row` and the seed `seed`.
fn case(row: &[usize], seed: u64) -> Case {
    let mut rng = Rng::new(seed);
    let code = program(row, &mut rng);
    Case {
        code,
        values: core::array::from_fn(|_| value(&mut rng)),
        addresses: [rng.pick(&ADDRESSES), rng.pick(&ADDRESSES)],
        flags: rng.below(16),
        exclusive: u32::try_from(row[6]).expect("the level of the exclusive column fits a u32"),
        altered: (row[5] == 1).then(|| rng.below(16)),
    }
}

/// The core of `case` at its program's start.
fn core(case: &Case) -> Core<Armv8m, Bus<Memories>> {
    let mut state = Armv8mState {
        t: 1,
        sp: RAM + SIZE / 2,
        pc: CODE,
        exclusive: case.exclusive,
        ..Armv8mState::default()
    };
    state.r[..6].copy_from_slice(&case.values);
    state.r[6..8].copy_from_slice(&case.addresses);
    set_flags(&mut state, case.flags);
    Core::new(
        isa(48),
        state,
        Clock::new(Freq::from_hz(160_000_000).expect("160 MHz is a frequency"))
            .expect("a clock of 160 MHz"),
        CycleBudget::new(CycleAt::ZERO),
        memory(&case.code),
    )
}

/// The memories: the code's flash, the RAM, and the region beside it.
#[derive(Clone, Debug, PartialEq)]
struct Memories {
    code: Flash<CODE_SIZE>,
    ram: Ram<SIZE>,
    extra: Ram<SIZE>,
}

/// The chip: the flash at [`CODE`], the RAM at [`RAM`], and the region beside it at [`EXTRA`].
const CHIP: &[Target<Memories>] = &[
    Target {
        base: CODE,
        shape: Shape::of::<Flash<CODE_SIZE>>(),
        read: |m, view, access| sim::memory::read(&mut m.code, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.code, view, access, value),
    },
    Target {
        base: RAM,
        shape: Shape::of::<Ram<SIZE>>(),
        read: |m, view, access| sim::memory::read(&mut m.ram, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.ram, view, access, value),
    },
    Target {
        base: EXTRA,
        shape: Shape::of::<Ram<SIZE>>(),
        read: |m, view, access| sim::memory::read(&mut m.extra, view, access),
        write: |m, view, access, value| sim::memory::write(&mut m.extra, view, access, value),
    },
];

/// The code, the RAM, and the region beside it, whose accesses take the slow path.
fn memory(code: &[u16]) -> Bus<Memories> {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CODE_SIZE as usize, 0);
    let memories = Memories {
        code: Flash,
        ram: Ram,
        extra: Ram,
    };
    let mut bus = Bus::new(memories);
    bus.view_mut(CODE).expect("the code has a view")[..bytes.len()].copy_from_slice(&bytes);
    bus.view_mut(RAM).expect("the RAM has a view").fill(0x81);
    bus.view_mut(EXTRA)
        .expect("the extra RAM has a view")
        .fill(0x7F);
    bus
}

/// The windows of the chip that a program may write: the RAM and the region beside it.
fn windows(soc: &Bus<Memories>) -> Vec<(u32, &[u8])> {
    vec![
        (RAM, soc.view(RAM).expect("the RAM has a view")),
        (EXTRA, soc.view(EXTRA).expect("the extra RAM has a view")),
    ]
}

/// Sorted and apart, checked at compile time; the bus holds bytes over each whole window of the chip.
#[test]
fn the_chip_s_description_is_sorted_and_the_bus_holds_each_window_s_bytes() {
    let sorted = CHIP
        .windows(2)
        .all(|w| u64::from(w[0].base) + u64::from(w[0].shape.size()) <= u64::from(w[1].base));
    assert!(sorted);
    let soc = memory(&[]);
    let lengths =
        [CODE, RAM, EXTRA].map(|base| soc.view(base).expect("each window has a view").len());
    let sizes: Vec<usize> = CHIP.iter().map(|t| t.shape.size() as usize).collect();
    assert_eq!(sizes, lengths);
}

impl Chip for Memories {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

/// The rows of the first instruction's form `form`: each stops, resumes, and faults as the run at block cap 1 does.
fn check_form(form: usize) {
    for (index, row) in design(&COUNTS).iter().enumerate() {
        if row[0] != form {
            continue;
        }
        let case = case(row, hash(&format!("flags {index}")));
        let verdict = stops_and_resumes(&core(&case), case.code.len(), case.altered, windows);
        assert_eq!(verdict, Ok(()), "row {index} {row:?}: {case:x?}");
    }
}

/// A test per form of the first instruction, and the list of the forms with a test.
macro_rules! forms {
    ($($test:ident: $form:literal,)*) => {
        /// The forms with a test.
        const TESTED: &[usize] = &[$($form),*];
        $(
            #[test]
            fn $test() {
                check_form($form);
            }
        )*
    };
}

forms! {
    flags_that_die_after_two_registers: 0,
    flags_that_die_after_an_immediate: 1,
    flags_that_die_after_a_shift_or_add: 2,
    flags_that_die_after_a_shifted_register: 3,
    flags_that_die_after_a_modified_immediate: 4,
    flags_that_die_after_another_instruction: 5,
    flags_that_die_after_an_access: 6,
}

#[test]
fn every_form_has_a_test() {
    assert_eq!(TESTED, (0..FORMS.len()).collect::<Vec<_>>());
}

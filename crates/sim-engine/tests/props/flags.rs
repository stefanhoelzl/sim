//! Flags that no later instruction reads (specs/planned/lean-code/less-code.md): the code drops them, so a program of
//! instructions that write some flags or all of them, that read them, and whose code changes the host flags stops at each
//! of its boundaries, goes on from each, and faults as the run at block cap 1 does, where every instruction is a block and
//! every flag lives.
//!
//! Every class costs a cycle, so that each deadline is another boundary.

use core::num::NonZeroUsize;

use proptest::prelude::*;
use sim::memory::{Access, AddressSpace, AddressSpaceBuilder};
use sim::time::{CycleAt, Cycles1};
use sim::{Core, CycleBudget, RunEnd};
use sim_engine::__private::with_arena;
use sim_engine::Translator;
use sim_isa_armv8m::__private::with_block_cap;
use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};
use sim_model_cortex_m::unpredictable::m33;

use super::{CODE, EXTRA, FILLER, RAM, difference};

/// The bytes of the RAM and of the region beside it.
const SIZE: u32 = 0x80;

/// An address outside every region.
const UNMAPPED: u32 = 0x4000_0000;

/// `B .` (T2, §C2.4.19), which ends a program.
const B_SELF: u16 = 0xE7FE;

/// The bits of a draw from `at` on, `width` of them, at most 8.
fn field(bits: u32, at: u32, width: u32) -> u16 {
    u16::from((bits >> at).to_le_bytes()[0] & (u8::MAX >> (8 - width)))
}

/// A data register, R0 to R5, from the bits at `at`.
fn low(bits: u32, at: u32) -> u16 {
    field(bits, at, 3) % 6
}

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

/// The instructions of a program, the flag setters the most.
const FORMS: [fn(u32) -> Vec<u16>; 10] = [
    two_registers,
    two_registers,
    immediate,
    immediate,
    shift_or_add,
    shift_or_add,
    shifted_register,
    modified_immediate,
    other,
    access,
];

/// The program of the draws, each a form and its bits, one of seven outside an IT block with an IT before it, whose block
/// holds what follows; a conditional branch to the next instruction in one of four, then `B .`.
fn program(draws: &[(u8, u32, u8)], branch: u8) -> Vec<u16> {
    let mut code = Vec::new();
    let mut left = 0;
    for &(pick, bits, it) in draws {
        // IT of any condition but AL and of any mask (§C2.4.66).
        if left == 0 && it.is_multiple_of(7) {
            let mask = 1 + field(bits, 24, 4) % 15;
            code.push(0xBF00 | (field(bits, 28, 4) % 14) << 4 | mask);
            left = 4 - mask.trailing_zeros();
        }
        left = left.saturating_sub(1);
        code.extend(FORMS[usize::from(pick) % FORMS.len()](bits));
    }
    code.extend((0..left).map(|_| FILLER));
    if branch.is_multiple_of(4) {
        // B of a condition (T1) to the instruction behind it: -2 from the pc of 4 past it.
        code.push(0xD0FF | u16::from(branch / 4 % 14) << 8);
    }
    code.push(B_SELF);
    code
}

/// A value that tells the cases of the flags apart, or any.
fn value() -> impl Strategy<Value = u32> {
    prop_oneof![
        prop::sample::select(&[0, 1, 2, 31, 0x7FFF_FFFF, 0x8000_0000, u32::MAX][..]),
        any::<u32>(),
    ]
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

/// The flags N, Z, C, V of `state` as the bits of `flags`.
fn set_flags(state: &mut Armv8mState, flags: u32) {
    let fields = [&mut state.n, &mut state.z, &mut state.c, &mut state.v];
    for (field, i) in fields.into_iter().zip(0..) {
        *field = flags >> i & 1;
    }
}

/// A program with its start: R0 to R5, the addresses in R6 and R7, N, Z, C, and V, and whether the monitor is exclusive.
#[derive(Clone, Debug)]
struct Case {
    code: Vec<u16>,
    values: Vec<u32>,
    addresses: [u32; 2],
    flags: u32,
    exclusive: u32,
}

fn case() -> impl Strategy<Value = Case> {
    let address = || prop::sample::select(&ADDRESSES[..]);
    (
        prop::collection::vec((any::<u8>(), any::<u32>(), any::<u8>()), 1..14),
        any::<u8>(),
        prop::collection::vec(value(), 6),
        [address(), address()],
        (0..16_u32, 0..2_u32),
    )
        .prop_map(
            |(draws, branch, values, addresses, (flags, exclusive))| Case {
                code: program(&draws, branch),
                values,
                addresses,
                flags,
                exclusive,
            },
        )
}

/// The core of `case` at its program's start.
fn core(case: &Case) -> Core<Armv8m> {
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
    Core {
        isa: isa(48),
        state,
        address_space: memory(&case.code),
        budget: CycleBudget::new(CycleAt::ZERO),
    }
}

/// The ISA with blocks of at most `cap` instructions and a cost of one cycle for every class.
fn isa(cap: usize) -> Armv8m {
    let config = Armv8mConfig {
        priority_bits: PriorityBits::Four,
        dsp: true,
    };
    let isa = Armv8m::new(config, |_| Cycles1::ONE)
        .unwrap()
        .with_unpredictable(m33);
    with_block_cap(isa, NonZeroUsize::new(cap).unwrap()).unwrap()
}

/// The code, the RAM, and the region beside it, whose accesses take the slow path.
fn memory(code: &[u16]) -> AddressSpace {
    let bytes = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(CODE, Access::ReadOnly, bytes)
        .and_then(|b| b.region(RAM, Access::ReadWrite, vec![0x81; SIZE as usize]))
        .and_then(|b| b.region(EXTRA, Access::ReadWrite, vec![0x7F; SIZE as usize]))
        .unwrap();
    builder.build()
}

/// A run of `start` to `deadline`.
fn run(
    translator: &mut Translator<Armv8m>,
    start: &Core<Armv8m>,
    deadline: u64,
) -> (Core<Armv8m>, RunEnd) {
    let mut core = start.clone();
    core.budget.set_deadline(CycleAt::new(deadline));
    let end = translator.run(&mut core);
    (core, end)
}

/// Runs `start` on the first of the translators and `reference`, the same core at cap 1, on the other to `deadline`, and
/// compares them.
fn compare(
    [ours, theirs]: &mut [Translator<Armv8m>; 2],
    [start, reference]: [&Core<Armv8m>; 2],
    deadline: u64,
) -> Result<(Core<Armv8m>, RunEnd), TestCaseError> {
    let (core, end) = run(ours, start, deadline);
    let (expected, expected_end) = run(theirs, reference, deadline);
    prop_assert_eq!(end, expected_end, "to {}", deadline);
    prop_assert_eq!(difference(&core, &expected), None, "to {}", deadline);
    Ok((core, end))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    /// Each stop, and each stop after a resume at each stop, the flags there as they were or any others.
    #[test]
    fn a_program_whose_flags_die_is_exact_at_each_stop_resume_and_fault(
        case in case(),
        altered in any::<Option<u32>>(),
    ) {
        let start = core(&case);
        // Each instruction costs a cycle, and so does each refill.
        let last = u64::try_from(case.code.len()).unwrap() + 2;
        let mut translators = [with_arena(1 << 20).unwrap(), with_arena(1 << 20).unwrap()];
        let at_cap_1 = |core: &Core<Armv8m>| Core { isa: isa(1), ..core.clone() };
        for first in 0..=last {
            let reference = at_cap_1(&start);
            let (mut stopped, end) = compare(&mut translators, [&start, &reference], first)?;
            if end != RunEnd::BudgetSpent {
                break;
            }
            if let Some(flags) = altered {
                set_flags(&mut stopped.state, flags);
            }
            let reference = at_cap_1(&stopped);
            for deadline in first + 1..=last {
                compare(&mut translators, [&stopped, &reference], deadline)?;
            }
        }
    }
}

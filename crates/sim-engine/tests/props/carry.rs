//! The carry kept across a flag-clobbering scope (specs/planned/lean-code/flags-in-registers.md): a scope that keeps C,
//! with a free scratch register or none, saves it in a register's low byte or stores it. Programs of groups, each a flag
//! setter, what lies between it and a reader of C, and the reader, stop at each boundary, go on from each, and fault as
//! the run at block cap 1 does, where every instruction is a block and no scope keeps a flag in EFLAGS.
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

use super::{CODE, FILLER, RAM, difference};

/// The bytes of the RAM.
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

/// A flag setter that writes C, normal or inverted in CF: ADDS, SUBS, CMP with an immediate (T2, T2, T1), ADCS, SBCS,
/// CMP of two registers (T1), LSLS and LSRS by an immediate (T2); MOVS with an immediate (T1), which keeps C.
fn setter(bits: u32) -> Vec<u16> {
    let (d, m, imm) = (low(bits, 3), low(bits, 6), field(bits, 9, 8));
    vec![match field(bits, 0, 3) {
        0 => 0x3000 | d << 8 | imm,
        1 => 0x3800 | d << 8 | imm,
        2 => 0x2800 | d << 8 | imm,
        3 => 0x4140 | m << 3 | d,
        4 => 0x4180 | m << 3 | d,
        5 => 0x4280 | m << 3 | d,
        6 => (field(bits, 17, 1) << 11) | (1 + field(bits, 18, 5) % 31) << 6 | m << 3 | d,
        _ => 0x2000 | d << 8 | imm,
    }]
}

/// A flag-clobbering scope, in an IT block or not, one encoding or more of each family whose code has one (T32, the
/// sections of DDI0553 rB.z §C2.4): ORR.W, AND.W, EOR.W of two registers and CLZ, MUL; ORR.W of R8 (loaded into a scratch
/// register); ADC.W and SBC.W, the scopes that take C into CF; LSL.W and ASR.W by a register; UDIV and SDIV, which hold
/// every scratch register; the DSP multiplies SMLABB (SMULBB), SMLAWB (SMULWB), SMLAD, SMMLA(R) (SMMUL), SMLALBB,
/// SMLALD, and UMAAL; PKHBT and PKHTB; SXTAB16 and UXTB16; RBIT; SSAT and SSAT16; QADD and QDADD; the lanes SADD8,
/// UQADD8, SHADD16; USAD8 and USADA8; SEL; MRS of IPSR, MSP, PSP, CONTROL, PRIMASK, BASEPRI; MSR of MSP, PSP, CONTROL,
/// `BASEPRI_MAX`, FAULTMASK, BASEPRI; STREX of the address in R6 or R7; CPSIE and CPSID; WFE.
fn scope(bits: u32) -> Vec<u16> {
    let (n, d, m, a) = (low(bits, 5), low(bits, 8), low(bits, 11), low(bits, 14));
    let (variant, other) = (field(bits, 17, 3), (d + 1) % 6);
    // Ra 15 makes the multiply-accumulates their multiplies.
    let ra = if variant & 1 == 0 { a } else { 15 };
    match field(bits, 0, 5) {
        0 => vec![0xEA40 | n, d << 8 | m],
        1 => vec![0xEA00 | n, d << 8 | m],
        2 => vec![0xEA80 | n, d << 8 | m],
        3 => vec![0xFAB0 | m, 0xF080 | d << 8 | m],
        4 => vec![0xFB00 | n, 0xF000 | d << 8 | m],
        5 => vec![0xEA40 | n, d << 8 | 8],
        6 => vec![0xEB40 | n, d << 8 | m],
        7 => vec![0xEB60 | n, d << 8 | m],
        8 => vec![0xFA00 | n, 0xF000 | d << 8 | m],
        9 => vec![0xFA40 | n, 0xF000 | d << 8 | m],
        10 => vec![0xFBB0 | n, 0xF0F0 | d << 8 | m],
        11 => vec![0xFB90 | n, 0xF0F0 | d << 8 | m],
        12 => vec![0xFB10 | n, ra << 12 | d << 8 | (variant & 6) << 3 | m],
        13 => vec![0xFB30 | n, ra << 12 | d << 8 | (variant & 2) << 3 | m],
        14 => vec![0xFB20 | n, a << 12 | d << 8 | m],
        15 => vec![0xFB50 | n, ra << 12 | d << 8 | (variant & 2) << 3 | m],
        16 => vec![
            0xFBC0 | n,
            d << 12 | other << 8 | 0x80 | (variant & 6) << 3 | m,
        ],
        17 => vec![0xFBC0 | n, d << 12 | other << 8 | 0xC0 | m],
        18 => vec![0xFBE0 | n, d << 12 | other << 8 | 0x60 | m],
        19 => vec![
            0xEAC0 | n,
            (variant & 3) << 12 | d << 8 | 0x40 | (variant & 4) << 3 | m,
        ],
        20 if variant & 1 == 0 => vec![0xFA20 | n, 0xF080 | d << 8 | (variant & 6) << 3 | m],
        20 => vec![0xFA3F, 0xF080 | d << 8 | m],
        21 => vec![0xFA90 | m, 0xF0A0 | d << 8 | m],
        22 if variant & 1 == 0 => vec![
            0xF300 | n,
            (variant & 6) << 11 | d << 8 | field(bits, 20, 5),
        ],
        22 => vec![0xF320 | n, d << 8 | field(bits, 20, 4)],
        23 => vec![0xFA80 | n, 0xF080 | d << 8 | (variant & 1) << 4 | m],
        24 => vec![
            [0xFA80, 0xFA80, 0xFA90][usize::from(variant % 3)] | n,
            [0xF000, 0xF050, 0xF020][usize::from(variant % 3)] | d << 8 | m,
        ],
        25 => vec![0xFB70 | n, ra << 12 | d << 8 | m],
        26 => vec![0xFAA0 | n, 0xF080 | d << 8 | m],
        27 => vec![
            0xF3EF,
            0x8000 | d << 8 | [5, 8, 9, 20, 16, 17][usize::from(variant % 6)],
        ],
        28 => vec![
            0xF380 | n,
            0x8800 | [8, 9, 20, 18, 19, 17][usize::from(variant % 6)],
        ],
        29 => vec![0xE840 | (6 + field(bits, 20, 1)), n << 12 | d << 8],
        30 => vec![[0xB662, 0xB672, 0xB661, 0xB671][usize::from(variant & 3)]],
        _ => vec![0xBF20],
    }
}

/// An access of the address in R6 or R7: LDR, STR, LDRB (T1).
fn access(bits: u32) -> Vec<u16> {
    let (n, t) = (6 + field(bits, 4, 1), low(bits, 5));
    match field(bits, 0, 2) {
        0 | 1 => vec![0x6800 | n << 3 | t],
        2 => vec![0x6000 | n << 3 | t],
        _ => vec![0x7800 | n << 3 | t],
    }
}

/// What may lie between a setter and the reader of its C, outside an IT block: a scope or two, an access, CBZ or CBNZ
/// over an ADD of two registers (T1, T2), which writes no flag, B to the instruction behind the next, which ends the
/// block, or an IT block of one or two scopes, accesses, or readers of any condition.
fn between(bits: u32) -> Vec<u16> {
    let r = low(bits, 8);
    match field(bits, 0, 3) {
        0..=2 => scope(bits >> 4),
        3 => [scope(bits >> 4), scope(bits >> 18)].concat(),
        4 => access(bits >> 4),
        5 => vec![
            0xB100 | field(bits, 11, 1) << 11 | r,
            0x4400 | low(bits, 12) << 3 | low(bits, 15),
        ],
        6 => vec![0xE000, FILLER],
        _ => {
            let two = field(bits, 3, 1);
            let first = field(bits, 4, 4) % 14;
            // IT of `first` (T1, §C2.4.66): one instruction, or two, the second of either sense.
            let mask = if two == 1 {
                (field(bits, 8, 1) << 3) | 0b0100
            } else {
                0b1000
            };
            let mut code = vec![0xBF00 | first << 4 | mask];
            for k in 0..=u32::from(two) {
                let draw = bits >> (9 + 11 * k);
                code.extend(match draw & 3 {
                    0 | 1 => scope(draw >> 2),
                    2 => access(draw >> 2),
                    _ => reader(draw >> 2),
                });
            }
            code
        }
    }
}

/// A reader of C: ADCS and SBCS (T1, in an IT block ADC and SBC), ADC.W, SBC.W, and ADCS.W (T2), MOV.W with RRX (T3),
/// and MRS of the APSR.
fn reader(bits: u32) -> Vec<u16> {
    let (d, m) = (low(bits, 3), low(bits, 6));
    match field(bits, 0, 3) {
        0 => vec![0x4140 | m << 3 | d],
        1 => vec![0x4180 | m << 3 | d],
        2 => vec![0xEB40 | d, d << 8 | m],
        3 => vec![0xEB60 | d, d << 8 | m],
        4 => vec![0xEA4F, 0x0030 | d << 8 | m],
        5 => vec![0xF3EF, 0x8000 | d << 8],
        _ => vec![0xEB50 | d, d << 8 | m],
    }
}

/// A conditional branch on C to the instruction behind it: B of CS, CC, HI, or LS (T1, §C2.4.19), -2 from the pc of 4
/// past it.
fn branch(bits: u32) -> u16 {
    0xD0FF | [2, 3, 8, 9][usize::from(field(bits, 0, 2))] << 8
}

/// The program of the groups, each a setter, up to three of what lies between, and a reader or a branch on C; then `B .`.
fn program(groups: &[(u32, [u32; 3], u8, u32)]) -> Vec<u16> {
    let mut code = Vec::new();
    for &(set, ref betweens, count, read) in groups {
        code.extend(setter(set));
        for &b in &betweens[..usize::from(count % 4)] {
            code.extend(between(b));
        }
        if read & 7 == 7 {
            code.push(branch(read >> 3));
        } else {
            code.extend(reader(read));
        }
    }
    code.push(B_SELF);
    code
}

/// A value that tells the cases of the carry apart, or any.
fn value() -> impl Strategy<Value = u32> {
    prop_oneof![
        prop::sample::select(&[0, 1, 2, 31, 0x7FFF_FFFF, 0x8000_0000, u32::MAX][..]),
        any::<u32>(),
    ]
}

/// The addresses: in the RAM, aligned or not, and outside every region.
const ADDRESSES: [u32; 4] = [RAM, RAM + 8, RAM + 1, UNMAPPED];

/// The flags N, Z, C, V of `state` as the bits of `flags`.
fn set_flags(state: &mut Armv8mState, flags: u32) {
    let fields = [&mut state.n, &mut state.z, &mut state.c, &mut state.v];
    for (field, i) in fields.into_iter().zip(0..) {
        *field = flags >> i & 1;
    }
}

/// A program with its start: R0 to R5, R8, the addresses in R6 and R7, and N, Z, C, and V.
#[derive(Clone, Debug)]
struct Case {
    code: Vec<u16>,
    values: Vec<u32>,
    addresses: [u32; 2],
    flags: u32,
}

fn case() -> impl Strategy<Value = Case> {
    let address = || prop::sample::select(&ADDRESSES[..]);
    (
        prop::collection::vec(
            (any::<u32>(), any::<[u32; 3]>(), any::<u8>(), any::<u32>()),
            1..5,
        ),
        prop::collection::vec(value(), 7),
        [address(), address()],
        0..16_u32,
    )
        .prop_map(|(groups, values, addresses, flags)| Case {
            code: program(&groups),
            values,
            addresses,
            flags,
        })
}

/// The core of `case` at its program's start.
fn core(case: &Case) -> Core<Armv8m> {
    let mut state = Armv8mState {
        t: 1,
        sp: RAM + SIZE / 2,
        pc: CODE,
        ..Armv8mState::default()
    };
    state.r[..6].copy_from_slice(&case.values[..6]);
    state.r[6..8].copy_from_slice(&case.addresses);
    state.r[8] = case.values[6];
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

/// The code and the RAM.
fn memory(code: &[u16]) -> AddressSpace {
    let bytes = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(CODE, Access::ReadOnly, bytes)
        .and_then(|b| b.region(RAM, Access::ReadWrite, vec![0x81; SIZE as usize]))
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
    fn a_carry_kept_across_a_clobbering_scope_is_exact_at_each_stop_resume_and_fault(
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

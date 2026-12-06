//! The carry kept across a flag-clobbering scope (specs/planned/lean-code/flags-in-registers.md): a scope that keeps C,
//! with a free scratch register or none, saves it in a register's low byte or stores it. Programs of groups, each a flag
//! setter, what lies between it and a reader of C, and the reader, stop at each boundary, go on from each, and fault as
//! the run at block cap 1 does, where every instruction is a block and no scope keeps a flag in EFLAGS.
//!
//! The cases are the rows of a covering design over the kinds of scope, setter, what lies between, reader, and access,
//! the count of what lies between, the groups, and whether the flags change at a stop; the bits within a kind come from
//! the row's hash. A test per scope runs the rows of its scope. Every class costs a cycle, so that each deadline is
//! another boundary.

use sim::CycleBudget;
use sim::memory::{Bus, Chip, Shape, Target};
use sim::time::{Clock, CycleAt, Freq};
use sim_engine::Core;
use sim_isa_armv8m::{Armv8m, Armv8mState};
use sim_model_bench::memory::{Flash, Ram};
use sim_vectors::design::design;
use sim_vectors::rng::{Rng, hash};

use crate::cases::{CODE, CODE_SIZE, RAM};
use crate::programs::{
    B_SELF, FILLER, SIZE, UNMAPPED, field, isa, low, set_flags, stops_and_resumes, value,
};

/// The level counts of the columns: scope, setter, what lies first between the setter and the reader, the count of what
/// lies between, the reader (the eighth a branch on C), the access, the groups, and the flags at a stop kept or changed.
const COUNTS: [usize; 8] = [32, 8, 8, 4, 8, 4, 4, 2];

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

/// The draws of a program: the row's kinds of scope, access, and reader, the rest from the row's hash.
struct Draws {
    rng: Rng,
    scope: u32,
    access: u32,
}

impl Draws {
    fn scope(&mut self) -> Vec<u16> {
        scope(self.rng.next_u32() << 5 | self.scope)
    }

    fn access(&mut self) -> Vec<u16> {
        access(self.rng.next_u32() << 2 | self.access)
    }

    /// What lies between a setter and the reader of its C, of the kind `kind`, outside an IT block: a scope (three
    /// kinds of eight) or two, an access, CBZ or CBNZ over an ADD of two registers (T1, T2), which writes no flag, B to
    /// the instruction behind the next, which ends the block, or an IT block of one or two scopes, accesses, or readers
    /// of any condition.
    fn between(&mut self, kind: u32) -> Vec<u16> {
        let bits = self.rng.next_u32();
        match kind {
            0..=2 => self.scope(),
            3 => [self.scope(), self.scope()].concat(),
            4 => self.access(),
            5 => vec![
                0xB100 | field(bits, 0, 1) << 11 | low(bits, 1),
                0x4400 | low(bits, 4) << 3 | low(bits, 7),
            ],
            6 => vec![0xE000, FILLER],
            _ => self.it_block(bits),
        }
    }

    /// An IT block of the bits `bits` (T1, §C2.4.66): one instruction or two, the second of either sense.
    fn it_block(&mut self, bits: u32) -> Vec<u16> {
        let two = field(bits, 0, 1);
        let first = field(bits, 1, 4) % 14;
        let mask = if two == 1 {
            (field(bits, 5, 1) << 3) | 0b0100
        } else {
            0b1000
        };
        let mut code = vec![0xBF00 | first << 4 | mask];
        for _ in 0..=two {
            let inner = match self.rng.below(4) {
                0 | 1 => self.scope(),
                2 => self.access(),
                _ => reader(self.rng.next_u32()),
            };
            code.extend(inner);
        }
        code
    }

    /// A group: the setter of the kind `setter`, the first of `count` between it and the reader of the kind
    /// `between`, the others drawn, and the reader of the kind `read`, the eighth a branch on C.
    fn group(&mut self, code: &mut Vec<u16>, [setter_kind, between, count, read]: [u32; 4]) {
        code.extend(setter(self.rng.next_u32() << 3 | setter_kind));
        for k in 0..count {
            let kind = if k == 0 { between } else { self.rng.below(8) };
            code.extend(self.between(kind));
        }
        let bits = self.rng.next_u32();
        if read == 7 {
            code.push(branch(bits));
        } else {
            code.extend(reader(bits << 3 | read));
        }
    }
}

/// The addresses: in the RAM, aligned or not, and outside every region.
const ADDRESSES: [u32; 4] = [RAM, RAM + 8, RAM + 1, UNMAPPED];

/// A program with its start: R0 to R5, R8, the addresses in R6 and R7, N, Z, C, and V, and the flags a stop leaves
/// where it changes them.
#[derive(Clone, Debug)]
struct Case {
    code: Vec<u16>,
    values: [u32; 7],
    addresses: [u32; 2],
    flags: u32,
    altered: Option<u32>,
}

/// The case of the levels `row` and the seed `seed`: the first group of the row's kinds, the others drawn.
fn case(row: &[usize], seed: u64) -> Case {
    let level = |c: usize| u32::try_from(row[c]).expect("a level fits a u32");
    let mut draws = Draws {
        rng: Rng::new(seed),
        scope: level(0),
        access: level(5),
    };
    let mut code = Vec::new();
    draws.group(&mut code, [level(1), level(2), level(3), level(4)]);
    for _ in 0..level(6) {
        let rng = &mut draws.rng;
        let kinds = [rng.below(8), rng.below(8), rng.below(4), rng.below(8)];
        draws.group(&mut code, kinds);
    }
    code.push(B_SELF);
    let rng = &mut draws.rng;
    Case {
        code,
        values: core::array::from_fn(|_| value(rng)),
        addresses: [rng.pick(&ADDRESSES), rng.pick(&ADDRESSES)],
        flags: rng.below(16),
        altered: (row[7] == 1).then(|| rng.below(16)),
    }
}

/// The core of `case` at its program's start.
fn core(case: &Case) -> Core<Armv8m, Bus<Memories>> {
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
    Core::new(
        isa(48),
        state,
        Clock::new(Freq::from_hz(160_000_000).expect("160 MHz is a frequency"))
            .expect("a clock of 160 MHz"),
        CycleBudget::new(CycleAt::ZERO),
        memory(&case.code),
    )
}

/// The memories: the code's flash and the RAM.
#[derive(Clone, Debug, PartialEq)]
struct Memories {
    code: Flash<CODE_SIZE>,
    ram: Ram<SIZE>,
}

/// The chip: the flash at [`CODE`] and the RAM at [`RAM`].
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
];

/// The code and the RAM.
fn memory(code: &[u16]) -> Bus<Memories> {
    let mut bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CODE_SIZE as usize, 0);
    let memories = Memories {
        code: Flash,
        ram: Ram,
    };
    let mut bus = Bus::new(memories);
    bus.view_mut(CODE).expect("the code has a view")[..bytes.len()].copy_from_slice(&bytes);
    bus.view_mut(RAM).expect("the RAM has a view").fill(0x81);
    bus
}

/// The windows of the chip that a program may write: the RAM.
fn windows(soc: &Bus<Memories>) -> Vec<(u32, &[u8])> {
    vec![(RAM, soc.view(RAM).expect("the RAM has a view"))]
}

/// Sorted and apart, checked at compile time; the bus holds bytes over each whole window of the chip.
#[test]
fn the_chip_s_description_is_sorted_and_the_bus_holds_each_window_s_bytes() {
    let sorted = CHIP
        .windows(2)
        .all(|w| u64::from(w[0].base) + u64::from(w[0].shape.size()) <= u64::from(w[1].base));
    assert!(sorted);
    let soc = memory(&[]);
    let lengths = [CODE, RAM].map(|base| soc.view(base).expect("each window has a view").len());
    let sizes: Vec<usize> = CHIP.iter().map(|t| t.shape.size() as usize).collect();
    assert_eq!(sizes, lengths);
}

impl Chip for Memories {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

/// The rows of the scope `scope`: each stops, resumes, and faults as the run at block cap 1 does.
fn check_scope(scope: usize) {
    for (index, row) in design(&COUNTS).iter().enumerate() {
        if row[0] != scope {
            continue;
        }
        let case = case(row, hash(&format!("carry {index}")));
        let verdict = stops_and_resumes(&core(&case), case.code.len(), case.altered, windows);
        assert_eq!(verdict, Ok(()), "row {index} {row:?}: {case:x?}");
    }
}

/// A test per scope, and the list of the scopes with a test.
macro_rules! scopes {
    ($($test:ident: $scope:literal,)*) => {
        /// The scopes with a test.
        const SCOPES: &[usize] = &[$($scope),*];
        $(
            #[test]
            fn $test() {
                check_scope($scope);
            }
        )*
    };
}

scopes! {
    a_carry_kept_across_orr_w: 0,
    a_carry_kept_across_and_w: 1,
    a_carry_kept_across_eor_w: 2,
    a_carry_kept_across_clz: 3,
    a_carry_kept_across_mul: 4,
    a_carry_kept_across_orr_w_of_r8: 5,
    a_carry_kept_across_adc_w: 6,
    a_carry_kept_across_sbc_w: 7,
    a_carry_kept_across_lsl_w: 8,
    a_carry_kept_across_asr_w: 9,
    a_carry_kept_across_udiv: 10,
    a_carry_kept_across_sdiv: 11,
    a_carry_kept_across_smlabb: 12,
    a_carry_kept_across_smlawb: 13,
    a_carry_kept_across_smlad: 14,
    a_carry_kept_across_smmla: 15,
    a_carry_kept_across_smlalbb: 16,
    a_carry_kept_across_smlald: 17,
    a_carry_kept_across_umaal: 18,
    a_carry_kept_across_pkhbt_and_pkhtb: 19,
    a_carry_kept_across_sxtab16_and_uxtb16: 20,
    a_carry_kept_across_rbit: 21,
    a_carry_kept_across_ssat_and_ssat16: 22,
    a_carry_kept_across_qadd_and_qdadd: 23,
    a_carry_kept_across_the_lanes: 24,
    a_carry_kept_across_usad8_and_usada8: 25,
    a_carry_kept_across_sel: 26,
    a_carry_kept_across_mrs: 27,
    a_carry_kept_across_msr: 28,
    a_carry_kept_across_strex: 29,
    a_carry_kept_across_cps: 30,
    a_carry_kept_across_wfe: 31,
}

#[test]
fn every_scope_has_a_test() {
    assert_eq!(SCOPES, (0..COUNTS[0]).collect::<Vec<_>>());
}

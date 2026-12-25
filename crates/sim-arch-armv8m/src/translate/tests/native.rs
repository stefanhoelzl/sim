//! The native paths of the FP operations (`translate::native`) against the soft float, bit for bit in the result and in
//! FPSCR (specs/architecture/floating-point.md): a loop of the core runs an instruction over the cases of a table in
//! its RAM, on an engine with the paths and on one whose code calls the soft float alone. And that a path is taken, or
//! refused: by the calls of the soft float, which it counts ([`CALLS`]).

use sim::time::{Clock, CoreClock, CycleAt, CycleCount, Freq, Instant};
use sim::{Budget, CoreState};
use sim_engine::__private::{fp_form, with_arena, with_fp_form};
use sim_engine::{Core, TrackedBus, Translator};

use super::*;
use crate::fpu::FPCA;
use crate::softfloat::{AHP, CALLS, FZ, IXC};
use crate::{Fpu, Stop};

/// The bytes of the RAM, whose first half holds the cases and whose second the outcomes.
const BYTES: u32 = 0x4_0000;
const RAM: u32 = 0x2000_0000;
const OUTCOMES: u32 = RAM + BYTES / 2;

/// The chip of the cases: the code's flash, and the RAM.
struct Table;

impl Chip for Table {
    type State = Memories<0x100, BYTES>;
    const TARGETS: &'static [Target<Self::State>] =
        &[flash::<0x100, BYTES>(), ram_at::<0x100, BYTES, 1>(RAM)];
}

/// A case: S0 to S2, and FPSCR.
pub(crate) type Case = ([u32; 3], u32);

/// What an instruction leaves: S0 to S3, and FPSCR.
pub(crate) type Outcome = [u32; 5];

/// The bytes of an outcome, more than a case's 16.
const OUTCOME: usize = 20;

/// The state at the start of the loop, for `count` cases.
fn state(count: usize) -> crate::Armv8mState {
    let mut state = crate::Armv8mState {
        t: 1,
        pc: CODE,
        sp: RAM + BYTES,
        halting_debug: 1,
        control: FPCA,
        ..Default::default()
    };
    state.fp = crate::fpu::FpState::new(Fpu::FPV5_SINGLE);
    state.fp.set_cpacr(0xF << 20);
    let count = u32::try_from(count).expect("a table of the RAM");
    state.r[..3].copy_from_slice(&[RAM, OUTCOMES, count]);
    state
}

/// VCVT with a negative count of fraction bits executes, as on the M33; no other case does.
const fn resolved(case: crate::Unpredictable) -> crate::Resolution {
    match case {
        crate::Unpredictable::NegativeFractionBits => crate::Resolution::Execute,
        _ => crate::Resolution::UndefinedAfterCondition,
    }
}

/// The outcomes of the instruction `word` on `cases`, its FP operation in the form `form`.
pub(crate) fn outcomes(form: FpForm, word: [u16; 2], cases: &[Case]) -> Vec<Outcome> {
    let translator = with_arena(512 << 10).expect("a translator of the least arena");
    let mut translator: Translator<Armv8m, Table> = with_fp_form(translator, form);
    // LDR r3, [r0], #4; VMSR FPSCR, r3; VLDMIA r0!, {s0-s2}; the instruction; VSTMIA r1!, {s0-s3}; VMRS r3, FPSCR;
    // STR r3, [r1], #4; SUBS r2, #1; BNE to the start; BKPT.
    let program = [
        &[0xF850, 0x3B04, 0xEEE1, 0x3A10, 0xECB0, 0x0A03][..],
        &word,
        &[0xECA1, 0x0A04, 0xEEF1, 0x3A10, 0xF841, 0x3B04],
        &[0x3A01, 0xD1EF, 0xBE00],
    ]
    .concat();
    let program: Vec<u8> = program.iter().flat_map(|h: &u16| h.to_le_bytes()).collect();
    let at_most = BYTES as usize / 2 / OUTCOME;
    let mut outcomes = Vec::with_capacity(cases.len());
    for cases in cases.chunks(at_most) {
        let table: Vec<u8> = cases
            .iter()
            .flat_map(|&([a, b, c], fpscr)| [fpscr, a, b, c])
            .flat_map(u32::to_le_bytes)
            .collect();
        let mut bus = Bus::<Table>::new(Memories {
            code: Flash,
            ram: Ram,
            second: Ram,
        });
        for (base, bytes) in [(CODE, &program), (RAM, &table)] {
            let view = bus.view_mut(base).expect("each window has a view");
            view[..bytes.len()].copy_from_slice(bytes);
        }
        let mut arch = arch()
            .with_fpu(Fpu::FPV5_SINGLE)
            .with_unpredictable(resolved);
        arch.state = state(cases.len());
        let mut core = Core::new(arch);
        let mut bus = TrackedBus::new(bus);
        let budget = Budget {
            clock: CoreClock::new(Clock::new(
                Freq::from_hz(1_000_000).expect("a frequency"),
                Instant::from_ps(0),
            )),
            first: CycleAt::ZERO,
            cycles: CycleCount::new(100 * cases.len() as u64),
        };
        let end = translator.run(&mut core, &mut bus, budget).core;
        let halted = matches!(
            end,
            CoreState::Stopped {
                stop: Stop::Halted,
                ..
            }
        );
        assert!(
            halted && core.arch().state.ipsr == 0,
            "{word:04x?}: {end:?}"
        );
        let ram = bus.bus().view(RAM).expect("the RAM has a view");
        let left = &ram[(OUTCOMES - RAM) as usize..];
        let words = left[..OUTCOME * cases.len()].as_chunks::<4>().0;
        let words: Vec<u32> = words.iter().map(|&word| u32::from_le_bytes(word)).collect();
        outcomes.extend_from_slice(words.as_chunks::<5>().0);
    }
    outcomes
}

/// How many of `cases` the path of `word` in the form `form` refuses: the calls of the soft float.
fn refused(form: FpForm, word: [u16; 2], cases: &[Case]) -> usize {
    let before = CALLS.get();
    outcomes(form, word, cases);
    CALLS.get() - before
}

// ---- the operations ----

/// What the operands of an operation are, and which cases beside the grid aim at its borders.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operands {
    /// S0 and S1, near a sum of a border or none of it.
    Sum,
    /// S0 and S1, near a product of a border.
    Product,
    /// S0 and S1, near a quotient of a border.
    Quotient,
    /// S0 and S1, near each other.
    Order,
    /// S0, S1, and S2: a sum that cancels, a product near a border.
    Accumulate,
    /// S0.
    One,
    /// S0, an integer or a fixed-point number.
    Integer,
    /// The halves of S0.
    Halves,
    /// S1, a half of S0 the result.
    Narrow,
}

/// The instructions of an operation that take their operands alike.
#[derive(Clone, Copy, Debug)]
struct Operation {
    words: &'static [[u16; 2]],
    operands: Operands,
}

const fn operation(words: &'static [[u16; 2]], operands: Operands) -> Operation {
    Operation { words, operands }
}

/// The operations: `S3` of S0 and S1, or of S0; the accumulates, the conversions of fixed point, and those to half
/// precision, S0's.
const VADD: Operation = operation(&[[0xEE70, 0x1A20]], Operands::Sum);
const VSUB: Operation = operation(&[[0xEE70, 0x1A60]], Operands::Sum);
const VMUL: Operation = operation(&[[0xEE60, 0x1A20]], Operands::Product);
const VNMUL: Operation = operation(&[[0xEE60, 0x1A60]], Operands::Product);
const VDIV: Operation = operation(&[[0xEEC0, 0x1A20]], Operands::Quotient);
const VMAXNM: Operation = operation(&[[0xFEC0, 0x1A20]], Operands::Order);
const VMINNM: Operation = operation(&[[0xFEC0, 0x1A60]], Operands::Order);
const VMLA: Operation = operation(&[[0xEE00, 0x0A81]], Operands::Accumulate);
const VMLS: Operation = operation(&[[0xEE00, 0x0AC1]], Operands::Accumulate);
const VNMLA: Operation = operation(&[[0xEE10, 0x0AC1]], Operands::Accumulate);
const VNMLS: Operation = operation(&[[0xEE10, 0x0A81]], Operands::Accumulate);
const VFMA: Operation = operation(&[[0xEEA0, 0x0A81]], Operands::Accumulate);
const VFMS: Operation = operation(&[[0xEEA0, 0x0AC1]], Operands::Accumulate);
const VFNMA: Operation = operation(&[[0xEE90, 0x0AC1]], Operands::Accumulate);
const VFNMS: Operation = operation(&[[0xEE90, 0x0A81]], Operands::Accumulate);
/// With S1.
const VCMP: Operation = operation(&[[0xEEB4, 0x0A60]], Operands::Order);
const VCMPE: Operation = operation(&[[0xEEB4, 0x0AE0]], Operands::Order);
/// VCMP and VCMPE with zero.
const VCMP_ZERO: Operation = operation(&[[0xEEB5, 0x0A40], [0xEEB5, 0x0AC0]], Operands::One);
const VSQRT: Operation = operation(&[[0xEEF1, 0x1AC0]], Operands::One);
const VRINTR: Operation = operation(&[[0xEEF6, 0x1A40]], Operands::One);
const VRINTX: Operation = operation(&[[0xEEF7, 0x1A40]], Operands::One);
const VRINTZ: Operation = operation(&[[0xEEF6, 0x1AC0]], Operands::One);
const VRINTA: Operation = operation(&[[0xFEF8, 0x1A40]], Operands::One);
/// VRINTN, VRINTP, and VRINTM.
const VRINTN: Operation = operation(&[[0xFEF9, 0x1A40]], Operands::One);
const VRINTP: Operation = operation(&[[0xFEFA, 0x1A40]], Operands::One);
const VRINTM: Operation = operation(&[[0xFEFB, 0x1A40]], Operands::One);
/// To S32, then to U32: VCVT, VCVTR, VCVTA, VCVTN, VCVTP, and VCVTM.
const VCVT: Operation = operation(&[[0xEEFD, 0x1AC0], [0xEEFC, 0x1AC0]], Operands::One);
const VCVTR: Operation = operation(&[[0xEEFD, 0x1A40], [0xEEFC, 0x1A40]], Operands::One);
const VCVTA: Operation = operation(&[[0xFEFC, 0x1AC0], [0xFEFC, 0x1A40]], Operands::One);
const VCVTN: Operation = operation(&[[0xFEFD, 0x1AC0], [0xFEFD, 0x1A40]], Operands::One);
const VCVTP: Operation = operation(&[[0xFEFE, 0x1AC0], [0xFEFE, 0x1A40]], Operands::One);
const VCVTM: Operation = operation(&[[0xFEFF, 0x1AC0], [0xFEFF, 0x1A40]], Operands::One);
/// From S32 and U32.
const FROM_INTEGER: Operation = operation(&[[0xEEF8, 0x1AC0], [0xEEF8, 0x1A40]], Operands::Integer);
/// To S16 and U16 with 16, 15, and 0 fraction bits, and to S32 and U32 with 32, 15, and 1.
const TO_S16: Operation = operation(
    &[[0xEEBE, 0x0A40], [0xEEBE, 0x0A60], [0xEEBE, 0x0A48]],
    Operands::One,
);
const TO_U16: Operation = operation(
    &[[0xEEBF, 0x0A40], [0xEEBF, 0x0A60], [0xEEBF, 0x0A48]],
    Operands::One,
);
const TO_S32: Operation = operation(
    &[[0xEEBE, 0x0AC0], [0xEEBE, 0x0AE8], [0xEEBE, 0x0AEF]],
    Operands::One,
);
const TO_U32: Operation = operation(
    &[[0xEEBF, 0x0AC0], [0xEEBF, 0x0AE8], [0xEEBF, 0x0AEF]],
    Operands::One,
);
/// From them, likewise.
const FROM_S16: Operation = operation(
    &[[0xEEBA, 0x0A40], [0xEEBA, 0x0A60], [0xEEBA, 0x0A48]],
    Operands::Integer,
);
const FROM_U16: Operation = operation(
    &[[0xEEBB, 0x0A40], [0xEEBB, 0x0A60], [0xEEBB, 0x0A48]],
    Operands::Integer,
);
const FROM_S32: Operation = operation(
    &[[0xEEBA, 0x0AC0], [0xEEBA, 0x0AE8], [0xEEBA, 0x0AEF]],
    Operands::Integer,
);
const FROM_U32: Operation = operation(
    &[[0xEEBB, 0x0AC0], [0xEEBB, 0x0AE8], [0xEEBB, 0x0AEF]],
    Operands::Integer,
);
/// VCVTB and VCVTT, from half precision and to it.
const WIDEN: Operation = operation(&[[0xEEF2, 0x1A40], [0xEEF2, 0x1AC0]], Operands::Halves);
const NARROW: Operation = operation(&[[0xEEB3, 0x0A60], [0xEEB3, 0x0AE0]], Operands::Narrow);

/// A module with a test of `check` for each operation and each of the second domain.
macro_rules! each_operation {
    ($check:ident; $second:tt) => {
        sim_test_support::test_each!($check; [
            vadd = super::VADD, vsub = super::VSUB, vmul = super::VMUL, vnmul = super::VNMUL, vdiv = super::VDIV,
            vmaxnm = super::VMAXNM, vminnm = super::VMINNM,
            vmla = super::VMLA, vmls = super::VMLS, vnmla = super::VNMLA, vnmls = super::VNMLS,
            vfma = super::VFMA, vfms = super::VFMS, vfnma = super::VFNMA, vfnms = super::VFNMS,
            vcmp = super::VCMP, vcmpe = super::VCMPE, vcmp_zero = super::VCMP_ZERO, vsqrt = super::VSQRT,
            vrintr = super::VRINTR, vrintx = super::VRINTX, vrintz = super::VRINTZ, vrinta = super::VRINTA,
            vrintn = super::VRINTN, vrintp = super::VRINTP, vrintm = super::VRINTM,
            vcvt = super::VCVT, vcvtr = super::VCVTR, vcvta = super::VCVTA, vcvtn = super::VCVTN,
            vcvtp = super::VCVTP, vcvtm = super::VCVTM, from_integer = super::FROM_INTEGER,
            to_s16 = super::TO_S16, to_u16 = super::TO_U16, to_s32 = super::TO_S32, to_u32 = super::TO_U32,
            from_s16 = super::FROM_S16, from_u16 = super::FROM_U16, from_s32 = super::FROM_S32,
            from_u32 = super::FROM_U32, widen = super::WIDEN, narrow = super::NARROW,
        ]; $second);
    };
}

// ---- the cases ----

/// Magnitudes of each class, and those next to each border of the guard: zero, the subnormal numbers, `FLT_MIN`, halves
/// of the exponents whose products reach a border, 1, the integers' limits, `FLT_MAX`, infinity, and both NaNs.
const MAGNITUDES: [u32; 24] = [
    0,
    1,
    0x0040_0000,
    0x007F_FFFF,
    0x0080_0000,
    0x0080_0001,
    0x0100_0000,
    0x1FFF_FFFF,
    0x2000_0000,
    0x3380_0000,
    0x3EFF_FFFF,
    0x3F00_0000,
    0x3F7F_FFFF,
    0x3F80_0000,
    0x3F80_0001,
    0x4049_0FDB,
    0x4B00_0001,
    0x5F7F_FFFF,
    0x5F80_0000,
    0x7F00_0000,
    0x7F7F_FFFF,
    0x7F80_0000,
    0x7F80_0001,
    0x7FC0_1234,
];

/// Those of three operands.
const FEW: [u32; 12] = [
    0,
    1,
    0x007F_FFFF,
    0x0080_0000,
    0x2000_0001,
    0x3F7F_FFFF,
    0x3F80_0000,
    0x4049_0FDB,
    0x5F80_0000,
    0x7F7F_FFFF,
    0x7F80_0000,
    0x7F80_0001,
];

/// The fractions of the sweep of one operand: next to a power of 2 on both sides, a tie of a half's rounding, 1.25 and
/// 1.5, whose multiples are the ties of an integer's, and the least that a half rounds up past its largest value.
const FRACTIONS: [u32; 8] = [
    0, 1, 0x1000, 0x20_0000, 0x40_0000, 0x40_0001, 0x7F_F000, 0x7F_FFFF,
];

/// Both signs of `magnitudes`.
fn signed(magnitudes: &[u32]) -> impl Iterator<Item = u32> + Clone + '_ {
    let signs = [0, 1 << 31].into_iter();
    signs.flat_map(|sign| magnitudes.iter().map(move |m| m | sign))
}

/// Every exponent of both signs, with each of [`FRACTIONS`].
fn sweep() -> impl Iterator<Item = u32> {
    (0..512_u32).flat_map(|top| FRACTIONS.map(|fraction| top << 23 | fraction))
}

/// The numbers of a fixed seed, `SplitMix64`'s: the same cases in every run.
pub(super) struct Numbers(pub(super) u64);

impl Numbers {
    /// The next 32 bits.
    pub(super) fn word(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let z = (self.0 ^ self.0 >> 30).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        let z = (z ^ z >> 27).wrapping_mul(0x94D0_49BB_1331_11EB);
        u32::try_from((z ^ z >> 31) >> 32).expect("32 bits")
    }

    /// A value whose exponent lies within 28 of 1's, or within 60 for a border's factor, any fraction and sign.
    fn ordinary(&mut self, wide: bool) -> f32 {
        let (least, count) = if wide { (67, 120) } else { (99, 56) };
        let exponent = least + self.word() % count;
        f32::from_bits(self.word() & 0x807F_FFFF | exponent << 23)
    }

    /// `value` or one of the values next to it, 3 to each side.
    fn near(&mut self, value: f32) -> u32 {
        value
            .to_bits()
            .wrapping_add(self.word() % 7)
            .wrapping_sub(3)
    }

    /// A border of the guard: `FLT_MIN`, a value below it or a little above, or `FLT_MAX`.
    fn border(&mut self) -> f32 {
        f32::from_bits(match self.word() % 4 {
            0 | 1 => 0x0080_0000,
            2 => self.word() % 0x0180_0000,
            _ => 0x7F7F_FFFF,
        })
    }

    /// Operands near a border of an operation of `operands`: a result there, a sum that cancels, or equal ones.
    fn aimed(&mut self, operands: Operands) -> [u32; 3] {
        let (b, border) = (self.ordinary(true), self.border());
        match operands {
            Operands::Sum => [self.near(border - b), b.to_bits(), 0],
            Operands::Product => [self.near(border / b), b.to_bits(), 0],
            Operands::Quotient => [self.near(border * b), b.to_bits(), 0],
            // An odd addend and a product just below half its last place, by 2 to the -46 of itself: in double precision
            // a tie, which the rounding to single takes up.
            Operands::Accumulate if self.word().is_multiple_of(4) => {
                let a = self.ordinary(false).to_bits() | 1;
                let factor = 99 + self.word() % 56;
                let other = (a >> 23 & 0xFF) + 127 - 24 - factor;
                let sign = self.word() & 1 << 31;
                [
                    a,
                    sign | factor << 23 | 1,
                    ((other - 1) << 23) | 0x007F_FFFE,
                ]
            }
            Operands::Accumulate if self.word().is_multiple_of(2) => {
                let (b, c) = (self.ordinary(false), self.ordinary(false));
                let sign = self.word() & 1 << 31;
                [self.near(b * c) ^ sign, b.to_bits(), c.to_bits()]
            }
            Operands::Accumulate => {
                let a = self.word() & 0x81FF_FFFF & 0_u32.wrapping_sub(self.word() & 1);
                [a, b.to_bits(), self.near(border / b)]
            }
            _ => [self.near(b), b.to_bits(), 0],
        }
    }
}

/// The operands of the cases of an operation: a grid, and 2 048 that aim at its borders.
fn cases(operands: Operands) -> Vec<[u32; 3]> {
    let mut numbers = Numbers(0);
    let single = |x: &mut Numbers| [x.word(), 0, 0];
    let mut cases: Vec<[u32; 3]> = match operands {
        Operands::One => return sweep().map(|m| [m, 0, 0]).collect(),
        Operands::Narrow => return sweep().map(|m| [0xA5A5_5A5A, m, 0]).collect(),
        Operands::Integer => (0..32)
            .flat_map(|n| [(1_u32 << n).wrapping_sub(1), 1 << n, (1 << n) + 1])
            .flat_map(|x| [[x, 0, 0], [!x, 0, 0]])
            .collect(),
        // Each exponent of a half, both signs, in the lower half and, another one, in the upper.
        Operands::Halves => (0..64_u32)
            .flat_map(|top| [0, 1, 0x155, 0x200, 0x3FF].map(|fraction| top << 10 | fraction))
            .map(|half| [half | (half ^ 0x8155) << 16, 0, 0])
            .collect(),
        Operands::Accumulate => signed(&FEW)
            .flat_map(|a| signed(&FEW).flat_map(move |b| signed(&FEW).map(move |c| [a, b, c])))
            .collect(),
        _ => signed(&MAGNITUDES)
            .flat_map(|a| signed(&MAGNITUDES).map(move |b| [a, b, 0]))
            .collect(),
    };
    let more = (0..2048).map(|_| match operands {
        Operands::Integer | Operands::Halves => single(&mut numbers),
        _ => numbers.aimed(operands),
    });
    cases.extend(more);
    cases
}

/// Whether the sign of a zero that the instruction `word` leaves in S0 says nothing: of VFMS and VFNMA under valgrind
/// (`./x memcheck`), which computes `vfnmadd` and `vfnmsub` by negating the result of the other operation (valgrind 3.22,
/// `VEX/priv/guest_amd64_toIR.c`, `dis_FMA`), and so gives an exact zero the other sign than the CPU does.
pub(crate) fn any_zero(word: [u16; 2]) -> bool {
    [VFMS.words[0], VFNMA.words[0]].contains(&word)
        && std::env::var_os("SIM_WATCHDOG_MEMCHECK").is_some()
}

/// Each instruction of `operation` leaves in the form `form` what it leaves by the soft float, on `cases`.
fn agree(operation: Operation, form: FpForm, cases: &[Case]) {
    for &word in operation.words {
        let any_zero = any_zero(word);
        let comparable = |mut outcomes: Vec<Outcome>| {
            for [s0, ..] in &mut outcomes {
                *s0 &= !(u32::from(*s0 << 1 == 0 && any_zero) << 31);
            }
            outcomes
        };
        let ours = comparable(outcomes(form, word, cases));
        let soft = comparable(outcomes(FpForm::Soft, word, cases));
        let differ = || {
            cases
                .iter()
                .zip(ours.iter().zip(&soft))
                .filter(|(_, (a, b))| a != b)
        };
        let first: Vec<_> = differ().take(3).collect();
        let count = differ().count();
        assert_eq!(ours.len(), cases.len());
        assert!(
            count == 0,
            "{word:04x?} {form:?}: {count} of {} differ, (operands, FPSCR), (path, soft float): {first:08x?}",
            cases.len()
        );
    }
}

/// Each path on the grid and the aimed cases, with the FPSCR that it serves, IXC and nothing else, or FZ too.
mod equal {
    use super::*;

    fn check(operation: Operation, (form, fpscr): (FpForm, u32)) {
        let cases: Vec<Case> = cases(operation.operands)
            .into_iter()
            .map(|operands| (operands, fpscr))
            .collect();
        agree(operation, form, &cases);
    }

    each_operation!(check; [
        fma = (sim::FpForm::Fma, crate::softfloat::IXC),
        fma_flushing = (sim::FpForm::Fma, crate::softfloat::IXC | crate::softfloat::FZ),
        no_fma = (sim::FpForm::NoFma, crate::softfloat::IXC),
        no_fma_flushing = (sim::FpForm::NoFma, crate::softfloat::IXC | crate::softfloat::FZ),
    ]);
}

/// Each path with every other FPSCR, a few cases each: each `RMode`, IXC 0, DN, AHP, and every flag set.
mod any_fpscr {
    use super::*;

    fn check(operation: Operation, form: FpForm) {
        let modes = (0..64_u32).map(|bits| {
            let (rmode, ixc, high) = (bits & 0b11, bits >> 2 & 1, bits >> 3);
            let flags = if bits % 5 == 0 { 0xF000_008F } else { 0 };
            rmode << 22 | ixc << 4 | high << 24 | flags
        });
        let operands = cases(operation.operands);
        // A step that lines up with no row of a grid.
        let few = operands.iter().step_by((operands.len() / 40) | 1);
        let cases: Vec<Case> = modes
            .flat_map(|fpscr| few.clone().map(move |&operands| (operands, fpscr)))
            .collect();
        agree(operation, form, &cases);
    }

    each_operation!(check; [fma = sim::FpForm::Fma, no_fma = sim::FpForm::NoFma]);
}

// ---- that a path is taken, or refused ----

/// 1.1, -1.7, 3.1, 0.1, 1 000 000.5, and -123.456: no two of one magnitude.
const ORDINARY: [u32; 6] = [
    0x3F8C_CCCD,
    0xBFD9_999A,
    0x4046_6666,
    0x3DCC_CCCD,
    0x4974_2408,
    0xC2F6_E979,
];
/// 0.1, 1/3, and the largest value below 0.5, whose conversion to each fixed-point number is in range.
const FRACTION: [u32; 3] = [0x3DCC_CCCD, 0x3EAA_AAAB, 0x3EFF_FFFF];

/// Ordinary operands of an operation, whose result is no zero, since the guard can't tell an accumulate that cancels
/// from an underflow, and no tie of single precision, which the form without FMA leaves to the soft float.
fn ordinary(operands: Operands) -> Vec<[u32; 3]> {
    let values = || ORDINARY.into_iter();
    match operands {
        Operands::One => FRACTION.map(|m| [m, 0, 0]).to_vec(),
        Operands::Narrow => FRACTION.map(|m| [0, m, 0]).to_vec(),
        Operands::Integer => [1, 0x7FFF, 0x1234_5678].map(|m| [m, 0, 0]).to_vec(),
        // 1.0 and -5.33; a subnormal half and infinity.
        Operands::Halves => vec![[0xC555_3C00, 0, 0], [0x7C00_0001, 0, 0]],
        Operands::Accumulate => values()
            .flat_map(|a| values().flat_map(move |b| values().map(move |c| [a, b, c])))
            .filter(|s| {
                let [a, b, c] = s.map(|bits| f32::from_bits(bits).abs());
                a.to_bits() != (b * c).to_bits()
            })
            .collect(),
        _ => values()
            .flat_map(|a| values().map(move |b| [a, b, 0]))
            .filter(|[a, b, _]| a != b)
            .collect(),
    }
}

/// Whether the code of an engine asked for `form` has a path for `operation`: the conversions of half precision have one
/// in the form with FMA and F16C alone, which the engine takes only on a host with both (`with_fp_form`).
fn has_path(operation: Operation, form: FpForm) -> bool {
    let host = fp_form(
        is_x86_feature_detected!("fma"),
        is_x86_feature_detected!("f16c"),
    );
    let half = matches!(operation.operands, Operands::Halves | Operands::Narrow);
    !half || form.max(host) == FpForm::Fma
}

/// Ordinary operands never reach the soft float with IXC set, with FZ 0 and 1: without this a guard that always refuses
/// would pass every other test.
mod taken {
    use super::*;

    fn check(operation: Operation, form: FpForm) {
        let operands = ordinary(operation.operands);
        for fpscr in [IXC, IXC | FZ] {
            let cases: Vec<Case> = operands.iter().map(|&s| (s, fpscr)).collect();
            for &word in operation.words {
                let expected = usize::from(!has_path(operation, form)) * cases.len();
                let refused = refused(form, word, &cases);
                assert_eq!(
                    refused, expected,
                    "{word:04x?} {fpscr:08x}: {operands:08x?}"
                );
            }
        }
    }

    each_operation!(check; [fma = sim::FpForm::Fma, no_fma = sim::FpForm::NoFma]);
}

/// The zero of a zero operand is right: a product's with either factor zero, a quotient's, a fused operation's with a
/// zero addend, a chained one's with a zero product; and equal operands of VMAXNM and VMINNM, zeros of both signs among
/// them.
#[test]
fn the_zero_of_a_zero_operand_and_equal_operands_keep_their_path() {
    let (zero, minus, one) = (0, 1 << 31, 0x3F80_0000);
    let pairs = |operation: Operation, operands: &[[u32; 3]]| (operation, operands.to_vec());
    let factors = [[zero, one, 0], [one, minus, 0], [minus, zero, 0]];
    let summed = [[minus, zero, one], [zero, one, minus], [zero, zero, zero]];
    let products = [[one, zero, one], [one, one, minus], [zero, minus, one]];
    let equal = [[zero, minus, 0], [minus, zero, 0], [one, one, 0]];
    let quotients = [[zero, one, 0], [minus, one, 0]];
    let mut table = vec![
        pairs(VDIV, &quotients),
        pairs(NARROW, &[[0, zero, 0], [0, minus, 0]]),
    ];
    table.extend([VMUL, VNMUL].map(|operation| pairs(operation, &factors)));
    table.extend([VFMA, VFMS, VFNMA, VFNMS].map(|operation| pairs(operation, &summed)));
    table.extend([VMLA, VMLS, VNMLA, VNMLS].map(|operation| pairs(operation, &products)));
    table.extend([VMAXNM, VMINNM].map(|operation| pairs(operation, &equal)));
    for (operation, operands) in table {
        for (form, fpscr) in [FpForm::Fma, FpForm::NoFma]
            .into_iter()
            .filter(|&form| has_path(operation, form))
            .flat_map(|form| [(form, IXC), (form, IXC | FZ)])
        {
            let cases: Vec<Case> = operands.iter().map(|&s| (s, fpscr)).collect();
            for &word in operation.words {
                let refused = refused(form, word, &cases);
                assert_eq!(
                    refused, 0,
                    "{word:04x?} {form:?} {fpscr:08x}: {operands:08x?}"
                );
            }
        }
    }
}

/// FPSCR's `RMode` towards plus infinity.
const UP: u32 = 1 << 22;

/// A condition of the guard, with an instruction, its operands, and FPSCR, a case that this condition alone refuses and
/// that a path without it gets wrong, in the result or in FPSCR.
type Refusal = (&'static str, [u16; 2], [u32; 3], u32);

/// 1.0 and the value below it; 0.5; 2^-24, half the last place of 1.0; `FLT_MIN` and `FLT_MAX`; and a signaling NaN.
const ONE: u32 = 0x3F80_0000;
const BELOW_ONE: u32 = 0x3F7F_FFFF;
const HALF: u32 = 0x3F00_0000;
const HALF_PLACE: u32 = 0x3380_0000;
const LEAST: u32 = 0x0080_0000;
const MOST: u32 = 0x7F7F_FFFF;
const SIGNALING: u32 = 0x7F80_0001;

const REFUSED_SINGLES: &[Refusal] = &[
    // Each operation that rounds by RMode has a result that is up to be rounded up.
    (
        "RMode of a sum",
        VADD.words[0],
        [ONE, HALF_PLACE, 0],
        IXC | UP,
    ),
    (
        "RMode of a difference",
        VSUB.words[0],
        [ONE, 0x3300_0000, 0],
        IXC | 2 << 22,
    ),
    (
        "RMode of a product",
        VMUL.words[0],
        [0x3F80_0001, 0x3F80_0001, 0],
        IXC | UP,
    ),
    (
        "RMode of a negated product",
        VNMUL.words[0],
        [0x3F80_0001, 0x3F80_0001, 0],
        IXC | UP,
    ),
    (
        "RMode of a quotient",
        VDIV.words[0],
        [ONE, 0x4040_0000, 0],
        IXC | 3 << 22,
    ),
    (
        "RMode of a root",
        VSQRT.words[0],
        [0x4000_0000, 0, 0],
        IXC | UP,
    ),
    (
        "RMode of a fused sum",
        VFMA.words[0],
        [ONE, HALF_PLACE, ONE],
        IXC | UP,
    ),
    (
        "RMode of a chained sum",
        VMLA.words[0],
        [ONE, HALF_PLACE, ONE],
        IXC | UP,
    ),
    (
        "RMode of an integral value",
        VRINTR.words[0],
        [HALF, 0, 0],
        UP,
    ),
    (
        "RMode of an exact one",
        VRINTX.words[0],
        [HALF, 0, 0],
        IXC | UP,
    ),
    (
        "RMode of a conversion",
        VCVTR.words[0],
        [HALF, 0, 0],
        IXC | UP,
    ),
    (
        "RMode of one from an integer",
        FROM_INTEGER.words[0],
        [0x0100_0001, 0, 0],
        IXC | UP,
    ),
    // Inexact results, which set IXC.
    ("IXC of a sum", VADD.words[0], [ONE, HALF_PLACE, 0], 0),
    (
        "IXC of a difference",
        VSUB.words[0],
        [ONE, 0x3300_0000, 0],
        0,
    ),
    (
        "IXC of a product",
        VMUL.words[0],
        [0x3F80_0001, 0x3F80_0001, 0],
        0,
    ),
    ("IXC of a quotient", VDIV.words[0], [ONE, 0x4040_0000, 0], 0),
    ("IXC of a root", VSQRT.words[0], [0x4000_0000, 0, 0], 0),
    (
        "IXC of a fused sum",
        VFMA.words[0],
        [ONE, HALF_PLACE, ONE],
        0,
    ),
    (
        "IXC of a chained sum",
        VMLA.words[0],
        [ONE, HALF_PLACE, ONE],
        0,
    ),
    (
        "IXC of an exact integral value",
        VRINTX.words[0],
        [HALF, 0, 0],
        0,
    ),
    ("IXC of a conversion", VCVT.words[0], [HALF, 0, 0], 0),
    ("IXC of a directed one", VCVTP.words[0], [HALF, 0, 0], 0),
    (
        "IXC of one from an integer",
        FROM_INTEGER.words[0],
        [0x0100_0001, 0, 0],
        0,
    ),
    (
        "IXC of one to fixed point",
        TO_S16.words[0],
        [0x3400_0000, 0, 0],
        0,
    ),
    (
        "IXC of one from fixed point",
        FROM_S32.words[0],
        [0x0100_0001, 0, 0],
        0,
    ),
    // Subnormal operands, which FZ flushes with IDC.
    ("FZ of a sum", VADD.words[0], [1, ONE, 0], IXC | FZ),
    (
        "FZ of a second operand",
        VSUB.words[0],
        [ONE, 1, 0],
        IXC | FZ,
    ),
    (
        "FZ of a product",
        VMUL.words[0],
        [1, 0x7E80_0000, 0],
        IXC | FZ,
    ),
    (
        "FZ of a quotient",
        VDIV.words[0],
        [0x7F_FFFF, LEAST, 0],
        IXC | FZ,
    ),
    ("FZ of a root", VSQRT.words[0], [0x7F_FFFF, 0, 0], IXC | FZ),
    ("FZ of an addend", VFMA.words[0], [1, ONE, ONE], IXC | FZ),
    ("FZ of a factor", VFMA.words[0], [ONE, ONE, 1], IXC | FZ),
    (
        "FZ of a chained factor",
        VMLA.words[0],
        [ONE, 0x7F_FFFF, 0x4080_0000],
        IXC | FZ,
    ),
    ("FZ of a comparison", VCMP.words[0], [1, 0, 0], FZ),
    (
        "FZ of a comparison with zero",
        VCMP_ZERO.words[0],
        [1, 0, 0],
        FZ,
    ),
    ("FZ of a maximum", VMAXNM.words[0], [1, 0, 0], FZ),
    ("FZ of a minimum", VMINNM.words[0], [ONE, 1, 0], FZ),
    ("FZ of an integral value", VRINTP.words[0], [1, 0, 0], FZ),
    ("FZ of a conversion", VCVTP.words[0], [1, 0, 0], IXC | FZ),
    // Results that FZ flushes, with UFC.
    (
        "a flushed difference",
        VSUB.words[0],
        [0x0080_0001, LEAST, 0],
        IXC | FZ,
    ),
    (
        "a flushed chained sum",
        VMLS.words[0],
        [0x0100_0001, 0x0100_0000, ONE],
        IXC | FZ,
    ),
    // Results below the least normal value, or that round up to it, which set UFC.
    ("a tiny product", VMUL.words[0], [0x0080_0001, HALF, 0], IXC),
    (
        "a tiny quotient",
        VDIV.words[0],
        [0x0080_0001, 0x4000_0000, 0],
        IXC,
    ),
    (
        "a tiny fused sum",
        VFMA.words[0],
        [0, 0x0080_0001, HALF],
        IXC,
    ),
    (
        "a tiny chained product",
        VMLA.words[0],
        [ONE, 0x0080_0001, HALF],
        IXC,
    ),
    (
        "a product that rounds up to FLT_MIN",
        VMUL.words[0],
        [LEAST, BELOW_ONE, 0],
        IXC,
    ),
    ("a zero product", VMUL.words[0], [1, 1, 0], IXC),
    ("a zero quotient", VDIV.words[0], [1, MOST, 0], IXC),
    ("a zero fused product", VFMA.words[0], [0, 1, 1], IXC),
    ("a zero chained product", VMLA.words[0], [ONE, 1, 1], IXC),
    // Results that aren't finite: OFC, DZC, IOC, and the NaN that Arm picks.
    ("an overflow", VADD.words[0], [MOST, MOST, 0], IXC),
    ("a product's overflow", VMUL.words[0], [MOST, MOST, 0], IXC),
    ("a division by zero", VDIV.words[0], [ONE, 0, 0], IXC),
    (
        "a root's default NaN",
        VSQRT.words[0],
        [ONE | 1 << 31, 0, 0],
        IXC,
    ),
    (
        "a signaling NaN of a sum",
        VADD.words[0],
        [SIGNALING, ONE, 0],
        IXC,
    ),
    (
        "a NaN among a comparison's operands",
        VCMP.words[0],
        [ONE, SIGNALING, 0],
        IXC,
    ),
    (
        "a NaN compared with zero",
        VCMP_ZERO.words[0],
        [SIGNALING, 0, 0],
        IXC,
    ),
    (
        "a NaN among a maximum's operands",
        VMAXNM.words[0],
        [0x7FC0_0000, ONE, 0],
        IXC,
    ),
    (
        "a NaN among a minimum's operands",
        VMINNM.words[0],
        [ONE, 0x7FC0_0000, 0],
        IXC,
    ),
    (
        "a NaN rounded to an integral value",
        VRINTZ.words[0],
        [SIGNALING, 0, 0],
        IXC,
    ),
    // Conversions that saturate, with IOC.
    ("2^31 to S32", VCVT.words[0], [0x4F00_0000, 0, 0], IXC),
    ("2^32 to U32", VCVT.words[1], [0x4F80_0000, 0, 0], IXC),
    ("-1 to U32", VCVT.words[1], [ONE | 1 << 31, 0, 0], IXC),
    ("0.5 to S16", TO_S16.words[0], [HALF, 0, 0], IXC),
    ("1 to U16", TO_U16.words[0], [ONE, 0, 0], IXC),
];

/// Those of half precision: AHP, with which a half's largest exponent is no infinity; a NaN; results below the least normal half or
/// that round up to it; the overflow; and a zero of a value that isn't.
const REFUSED_HALVES: &[Refusal] = &[
    ("AHP from a half", WIDEN.words[0], [0x7C00, 0, 0], IXC | AHP),
    ("a NaN from a half", WIDEN.words[0], [0x7C01, 0, 0], IXC),
    (
        "RMode to a half",
        NARROW.words[0],
        [0, 0x3F80_0001, 0],
        IXC | UP,
    ),
    ("IXC to a half", NARROW.words[0], [0, 0x3F80_0001, 0], 0),
    ("a tiny half", NARROW.words[0], [0, 0x3800_0001, 0], IXC),
    (
        "a half that rounds up to the least",
        NARROW.words[0],
        [0, 0x387F_FFFF, 0],
        IXC,
    ),
    (
        "a half that overflows",
        NARROW.words[0],
        [0, 0x477F_F000, 0],
        IXC,
    ),
    ("a zero half", NARROW.words[0], [0, 1, 0], IXC),
];

/// 1.0000001 plus nearly half its last place, 2^-24 - 2^-70: in double precision the sum is the tie, which rounds up.
const TIE: Case = ([0x3F80_0001, 0x3980_0001, 0x397F_FFFE], IXC);

#[test]
fn each_condition_of_the_guard_refuses_a_case_that_it_alone_does() {
    let tie = refused(FpForm::NoFma, VFMA.words[0], &[TIE]);
    assert_eq!(tie, 1, "a tie in double precision");
    for &(condition, word, operands, fpscr) in REFUSED_SINGLES.iter().chain(REFUSED_HALVES) {
        for form in [FpForm::Fma, FpForm::NoFma] {
            let refused = refused(form, word, &[(operands, fpscr)]);
            assert_eq!(refused, 1, "{condition}, {form:?}");
        }
    }
}

// ---- a negative count of fraction bits ----

/// VCVT with fixed point of 16 bits whose `imm4:i` is 17 to 31: 32 less it are the fraction bits that the M33 takes.
mod negative_fraction_bits {
    use super::*;

    /// The word of the first halfword `hw1` with `taken` as `imm4:i`.
    const fn word(hw1: u16, taken: u16) -> [u16; 2] {
        [hw1, 0x0A40 | (taken & 1) << 5 | taken >> 1]
    }

    /// The words of `hw1` with five counts from `first` on.
    const fn five(hw1: u16, first: u16) -> [[u16; 2]; 5] {
        [
            word(hw1, first),
            word(hw1, first + 1),
            word(hw1, first + 2),
            word(hw1, first + 3),
            word(hw1, first + 4),
        ]
    }

    /// The 15 counts of a conversion, in three.
    const fn counts(hw1: u16) -> [[[u16; 2]; 5]; 3] {
        [five(hw1, 17), five(hw1, 22), five(hw1, 27)]
    }

    static TO_S16: [[[u16; 2]; 5]; 3] = counts(0xEEBE);
    static TO_U16: [[[u16; 2]; 5]; 3] = counts(0xEEBF);
    static FROM_S16: [[[u16; 2]; 5]; 3] = counts(0xEEBA);
    static FROM_U16: [[[u16; 2]; 5]; 3] = counts(0xEEBB);

    /// The path of each word leaves what the soft float leaves, with the FPSCR that it serves and with any other, and
    /// takes ordinary operands.
    fn check(
        (words, operands): (&'static [[[u16; 2]; 5]; 3], Operands),
        (part, form): (usize, FpForm),
    ) {
        let operation = operation(&words[part], operands);
        let operands = cases(operands);
        let every = |fpscr| operands.iter().map(move |&s| (s, fpscr));
        let few = operands.iter().step_by((operands.len() / 40) | 1);
        let modes =
            (0..16_u32).map(|bits| (bits & 0b11) << 22 | (bits >> 2 & 1) << 4 | (bits >> 3) << 24);
        let cases: Vec<Case> = every(IXC)
            .chain(modes.flat_map(|fpscr| few.clone().map(move |&s| (s, fpscr))))
            .collect();
        agree(operation, form, &cases);
        let cases: Vec<Case> = ordinary(operation.operands)
            .into_iter()
            .map(|s| (s, IXC))
            .collect();
        for &word in operation.words {
            assert_eq!(refused(form, word, &cases), 0, "{word:04x?}");
        }
    }

    sim_test_support::test_each!(check; [
        to_s16 = (&super::TO_S16, crate::translate::tests::native::Operands::One),
        to_u16 = (&super::TO_U16, crate::translate::tests::native::Operands::One),
        from_s16 = (&super::FROM_S16, crate::translate::tests::native::Operands::Integer),
        from_u16 = (&super::FROM_U16, crate::translate::tests::native::Operands::Integer),
    ]; [
        fma_first = (0, sim::FpForm::Fma), fma_second = (1, sim::FpForm::Fma), fma_third = (2, sim::FpForm::Fma),
        no_fma_first = (0, sim::FpForm::NoFma), no_fma_second = (1, sim::FpForm::NoFma),
        no_fma_third = (2, sim::FpForm::NoFma),
    ]);

    /// The words are those of the 15 counts, each once.
    #[test]
    fn the_words_are_the_fifteen_counts() {
        let taken = TO_S16
            .concat()
            .into_iter()
            .map(|[_, hw2]| (hw2 & 0xF) << 1 | hw2 >> 5 & 1);
        assert!(taken.eq(17..32));
    }
}

// ---- the largest block ----

/// 48 of any FP operation, the most that a block holds, fit the room that a `BlockOut` reserves, and its bound of cold
/// paths, in each form, as a block and in its stepping version.
mod largest_block {
    use super::*;
    use crate::translate::tests::fp::{By, compiled};

    fn check(operation: Operation, form: FpForm) {
        let mut out = BlockOut::new(Layout {
            fp: form,
            ..layout()
        });
        for word in operation.words {
            for stepping in [false, true] {
                let by: By = (|_| 1, undefined);
                let counted = compiled(&word.repeat(48), (1 << 8, stepping), by, &mut out);
                assert_eq!(counted, 0, "{word:04x?} stepping {stepping}");
            }
        }
    }

    each_operation!(check; [fma = sim::FpForm::Fma, no_fma = sim::FpForm::NoFma, soft = sim::FpForm::Soft]);
}

//! The native paths of the FP operations (specs/planned/floating-point/native-paths.md, "How"): an SSE operation behind
//! a guard, which keeps a result only where it and FPSCR equal the soft float's bit for bit, and the soft float behind
//! the guard.
//!
//! ```text
//!  hot    FPSCR & bits == IXC ? ──no──► fpscr
//!         SSE operation ; result in its range ? ──no──► edge, or soft
//!         store the result
//!  done:
//!  cold
//!  edge:  a zero of a zero operand, or equal operands ? ──no──► soft
//!         store the result ──► done
//!  fpscr: only FZ is 1, and no operand is subnormal ? ──no──► soft
//!         the operation again, the range without the subnormal sums ──► done
//!  soft:  the soft float's call ──► done
//! ```
//!
//! A row of the table below names an operation's SSE instruction and the bits of FPSCR its path needs: IXC 1, since the
//! path sets no flag, and the others 0. What the guard refuses, and why:
//! - **`RMode`:** MXCSR rounds to nearest ([`Translate`](sim::Translate)'s contract).
//! - **a result that isn't finite:** x86 has another default NaN and picks another NaN operand, and OFC, DZC, or IOC may
//!   be due. So no operand needs a test for an infinity or a NaN, which shows in the result, but for the operations whose
//!   result hides a NaN: they test for an unordered pair.
//! - **a result up to `FLT_MIN`:** Arm finds an underflow before the rounding, so one that rounds up to `FLT_MIN` sets
//!   UFC. A sum below it is exact, so with FZ 0 a sum only has to be finite.
//! - **a zero result,** unless a zero operand makes it: a product or a quotient that underflows to 0 sets UFC.
//! - **FZ 1:** Arm flushes a subnormal operand, with IDC, and a subnormal result, with UFC. With FZ 0 a subnormal operand
//!   gives the IEEE result on both sides.
//!
//! A fused operation without FMA is computed in double precision: the product of two singles is exact there, and the
//! sum, rounded once to double and once to single, is wrong only where the double is a tie of single precision, which its
//! low 29 bits show. Rounding is monotonic and each such tie is a double, so no other sum crosses one.

use dynasmrt::{DynamicLabel, DynasmApi, DynasmLabelApi};
use sim::{Arg, ColdLabel, FpForm};

use super::emitter::{Emitter, asm};
use super::fp::{FPSCR, s_arg, s_field, s_number};
use super::memory::{Cold, Path};
use crate::Unpredictable;
use crate::facts::{Facts, State};
use crate::softfloat::{self, AHP, FZ, IXC, SIGN, TOWARDS_ZERO};

/// FPSCR.RMode, 0 to nearest.
const RMODE: u32 = 0b11 << softfloat::RMODE;
/// What an operation needs that rounds by `RMode`.
const ROUNDED: u32 = RMODE | IXC | FZ;

/// The bits of FPSCR that an operation reads: one that rounds by `RMode` a number that may be subnormal or a NaN, one
/// that takes such a number and gives one, and one that only takes it.
pub(crate) const ROUNDS: State = State::RMODE.or(NUMBERS);
const NUMBERS: State = State::FZ.or(State::DN);
const TAKES: State = State::FZ;

/// Infinity's bits, shifted left by one, the sign out.
const INFINITY: u32 = 0xFF00_0000;
/// The least magnitude above `FLT_MIN`, likewise.
const NORMAL: u32 = 0x0100_0002;

/// The numbers of the roundings to an integer beside [`TOWARDS_ZERO`] (`softfloat`).
const TIES_AWAY: u32 = 0;
const TIES_EVEN: u32 = 1;
const PLUS: u32 = 2;
const MINUS: u32 = 3;

/// An operation of two operands.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Binary {
    /// `addss`.
    Add,
    /// `subss`.
    Subtract,
    /// `mulss`.
    Multiply,
    /// `mulss`, the sign inverted.
    NegatedMultiply,
    /// `divss`.
    Divide,
    /// `maxss`; of equal operands, two zeros or one value, the AND.
    Maximum,
    /// `minss`; of equal operands the OR.
    Minimum,
}

/// `a` plus the product of `n` and `m`, with their signs, rounded once if `fused`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Accumulate {
    fused: bool,
    negated_product: bool,
    negated_addend: bool,
}

/// An integer that a conversion has as its operand or its result.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Integer {
    S16,
    U16,
    S32,
    U32,
}

/// An operation of one operand.
#[derive(Clone, Copy, Debug)]
enum Unary {
    /// `sqrtss`.
    SquareRoot,
    /// `roundss`, by the rounding's number.
    Round(u32),
    /// `cvtss2si` or `cvttss2si`, of the operand times 2 to the fraction bits, by the rounding's number.
    ToInteger(Integer, u32, u32),
    /// `cvtsi2ss`, over 2 to the fraction bits.
    FromInteger(Integer, u32),
    /// `vcvtph2ps`, of the half that the number means, 0 the lower.
    Widen(u32),
    /// `vcvtps2ph` into the half at the result's displacement.
    Narrow,
}

/// [`Unary`] with the constant arguments of its soft float.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Fixed(Unary, [u32; 2]);

/// A row of the table: the soft float's operation, the native one, the bits of FPSCR that its path needs, IXC 1 and the
/// others 0, and those that the operation reads.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Row<K> {
    soft: softfloat::Operation,
    native: K,
    fpscr: u32,
    reads: State,
}

const fn row<K>(soft: softfloat::Operation, native: K, fpscr: u32, reads: State) -> Row<K> {
    Row {
        soft,
        native,
        fpscr,
        reads,
    }
}

// ---- the table ----

pub(crate) const ADD: Row<Binary> = row(softfloat::fp_add, Binary::Add, ROUNDED, ROUNDS);
pub(crate) const SUBTRACT: Row<Binary> = row(softfloat::fp_sub, Binary::Subtract, ROUNDED, ROUNDS);
pub(crate) const MULTIPLY: Row<Binary> = row(softfloat::fp_mul, Binary::Multiply, ROUNDED, ROUNDS);
pub(crate) const NEGATED_MULTIPLY: Row<Binary> = row(
    softfloat::fp_neg_mul,
    Binary::NegatedMultiply,
    ROUNDED,
    ROUNDS,
);
pub(crate) const DIVIDE: Row<Binary> = row(softfloat::fp_div, Binary::Divide, ROUNDED, ROUNDS);
pub(crate) const MAXIMUM: Row<Binary> = row(softfloat::fp_max_num, Binary::Maximum, FZ, NUMBERS);
pub(crate) const MINIMUM: Row<Binary> = row(softfloat::fp_min_num, Binary::Minimum, FZ, NUMBERS);

/// VFMA, VFMS, VFNMA, and VFNMS, by the signs of the product and the addend.
pub(crate) const fn fused<const PRODUCT: bool, const ADDEND: bool>() -> Row<Accumulate> {
    let native = Accumulate {
        fused: true,
        negated_product: PRODUCT,
        negated_addend: ADDEND,
    };
    row(
        softfloat::fp_mul_add::<PRODUCT, ADDEND>,
        native,
        ROUNDED,
        ROUNDS,
    )
}

/// VMLA, VMLS, VNMLA, and VNMLS, likewise.
pub(crate) const fn chained<const PRODUCT: bool, const ADDEND: bool>() -> Row<Accumulate> {
    let native = Accumulate {
        fused: false,
        negated_product: PRODUCT,
        negated_addend: ADDEND,
    };
    row(
        softfloat::fp_mul_then_add::<PRODUCT, ADDEND>,
        native,
        ROUNDED,
        ROUNDS,
    )
}

pub(crate) const SQUARE_ROOT: Row<Fixed> = row(
    softfloat::fp_sqrt,
    Fixed(Unary::SquareRoot, [0, 0]),
    ROUNDED,
    ROUNDS,
);

/// VRINTR.
pub(crate) const ROUND: Row<Fixed> = row(
    softfloat::fp_round_int,
    Fixed(Unary::Round(TIES_EVEN), [0, 0]),
    RMODE | FZ,
    ROUNDS,
);
/// VRINTX, which sets IXC.
pub(crate) const ROUND_EXACT: Row<Fixed> = row(
    softfloat::fp_round_int,
    Fixed(Unary::Round(TIES_EVEN), [1, 0]),
    ROUNDED,
    ROUNDS,
);

/// VRINTZ, VRINTA, VRINTN, VRINTP, and VRINTM, by the rounding's number.
pub(crate) const fn round_directed(rounding: u32) -> Row<Fixed> {
    let native = Fixed(Unary::Round(rounding), [rounding, 0]);
    row(softfloat::fp_round_int_directed, native, FZ, NUMBERS)
}

/// VCVTR.
pub(crate) const fn to_integer(signed: bool) -> Row<Fixed> {
    let (soft, to): (softfloat::Operation, Integer) = if signed {
        (softfloat::fp_to_int::<false>, Integer::S32)
    } else {
        (softfloat::fp_to_int::<true>, Integer::U32)
    };
    let native = Fixed(Unary::ToInteger(to, 0, TIES_EVEN), [0, 0]);
    row(soft, native, ROUNDED, State::RMODE.or(TAKES))
}

/// VCVT to an integer or to fixed point, VCVTA, VCVTN, VCVTP, and VCVTM, by the rounding's number.
pub(crate) const fn to_fixed(to: Integer, fraction: u32, rounding: u32) -> Row<Fixed> {
    let soft: softfloat::Operation = match to {
        Integer::S16 => softfloat::fp_to_fixed_directed::<16, false>,
        Integer::U16 => softfloat::fp_to_fixed_directed::<16, true>,
        Integer::S32 => softfloat::fp_to_fixed_directed::<32, false>,
        Integer::U32 => softfloat::fp_to_fixed_directed::<32, true>,
    };
    let native = Fixed(
        Unary::ToInteger(to, fraction, rounding),
        [fraction, rounding],
    );
    row(soft, native, IXC | FZ, TAKES)
}

/// VCVT from an integer.
pub(crate) const fn from_integer(signed: bool) -> Row<Fixed> {
    let (soft, from): (softfloat::Operation, Integer) = if signed {
        (softfloat::int_to_fp::<false>, Integer::S32)
    } else {
        (softfloat::int_to_fp::<true>, Integer::U32)
    };
    let native = Fixed(Unary::FromInteger(from, 0), [0, 0]);
    row(soft, native, RMODE | IXC, State::RMODE)
}

/// VCVT from fixed point, to nearest whatever `RMode` says.
pub(crate) const fn from_fixed(from: Integer, fraction: u32) -> Row<Fixed> {
    let soft: softfloat::Operation = match from {
        Integer::S16 => softfloat::fixed_to_fp::<16, false>,
        Integer::U16 => softfloat::fixed_to_fp::<16, true>,
        Integer::S32 => softfloat::fixed_to_fp::<32, false>,
        Integer::U32 => softfloat::fixed_to_fp::<32, true>,
    };
    let native = Fixed(Unary::FromInteger(from, fraction), [fraction, 0]);
    row(soft, native, IXC, State::NONE)
}

/// VCVTB from half precision, VCVTT with `top` 1.
pub(crate) const fn widen(top: u32) -> Row<Fixed> {
    let native = Fixed(Unary::Widen(top), [top, 0]);
    row(
        softfloat::fp_half_to_single,
        native,
        AHP,
        State::DN.or(State::AHP),
    )
}

// ---- an operation with its registers ----

/// The native operation of an instruction with the displacements of its S registers, the result's first.
#[derive(Clone, Copy, Debug)]
enum Native {
    Binary(Binary, [i32; 3]),
    /// The addend is the result's register.
    Accumulate(Accumulate, [i32; 3]),
    Unary(Unary, [i32; 2]),
    /// `ucomiss`, of a register with another, or with zero.
    Compare(i32, Option<i32>),
}

impl Native {
    /// Whether the form `form` has a path for it.
    const fn has_path(self, form: FpForm) -> bool {
        match form {
            FpForm::Fma => true,
            FpForm::NoFma => !matches!(self, Self::Unary(Unary::Widen(_) | Unary::Narrow, _)),
            FpForm::Soft => false,
        }
    }

    /// The displacements of its operands, of which FZ 1 flushes a subnormal one, the same one next to each other.
    const fn operands(self) -> [i32; 3] {
        match self {
            Self::Accumulate(_, operands) => operands,
            Self::Binary(_, [_, n, m]) | Self::Compare(n, Some(m)) => [n, m, m],
            Self::Unary(_, [_, m]) | Self::Compare(m, None) => [m, m, m],
        }
    }
}

/// An FP operation of an instruction: what calls the soft float, its arguments before FPSCR and the S register of its
/// result, none for a comparison, which writes FPSCR alone; and its native path.
#[derive(Clone, Copy, Debug)]
pub(crate) struct FpOperation {
    soft: softfloat::Operation,
    args: [Arg; 3],
    d: Option<u32>,
    native: Native,
    fpscr: u32,
    /// The UNPREDICTABLE case it is.
    case: Option<Unpredictable>,
    /// The bits of FPSCR it reads.
    reads: State,
}

impl FpOperation {
    /// The operation, `case` the UNPREDICTABLE case it is.
    pub(crate) const fn with_case(self, case: Option<Unpredictable>) -> Self {
        Self { case, ..self }
    }

    /// The UNPREDICTABLE case it is.
    pub(crate) const fn case(&self) -> Option<Unpredictable> {
        self.case
    }

    /// The bits of FPSCR it reads, and the S registers, which are its arguments that are fields of the state.
    pub(crate) fn facts(&self) -> Facts {
        let singles = self.args.into_iter().filter_map(|arg| match arg {
            Arg::Field(at) => Some(s_number(at)),
            Arg::Imm(_) => None,
        });
        singles.fold(Facts::reading(self.reads), |facts, s| {
            facts.with_singles(s, 1)
        })
    }
}

impl Row<Binary> {
    /// `S[d]` of `S[n]` and `S[m]`.
    pub(crate) const fn of(self, [d, n, m]: [u32; 3]) -> FpOperation {
        FpOperation {
            soft: self.soft,
            args: [s_arg(n), s_arg(m), Arg::Imm(0)],
            d: Some(d),
            native: Native::Binary(self.native, [s_field(d), s_field(n), s_field(m)]),
            fpscr: self.fpscr,
            case: None,
            reads: self.reads,
        }
    }
}

impl Row<Accumulate> {
    /// `S[d]` of itself, `S[n]`, and `S[m]`.
    pub(crate) const fn of(self, [d, n, m]: [u32; 3]) -> FpOperation {
        FpOperation {
            soft: self.soft,
            args: [s_arg(d), s_arg(n), s_arg(m)],
            d: Some(d),
            native: Native::Accumulate(self.native, [s_field(d), s_field(n), s_field(m)]),
            fpscr: self.fpscr,
            case: None,
            reads: self.reads,
        }
    }
}

impl Row<Fixed> {
    /// `S[d]` of `S[m]` and what the instruction fixes.
    pub(crate) const fn of(self, [d, m]: [u32; 2]) -> FpOperation {
        let Fixed(native, fixed) = self.native;
        FpOperation {
            soft: self.soft,
            args: [s_arg(m), Arg::Imm(fixed[0]), Arg::Imm(fixed[1])],
            d: Some(d),
            native: Native::Unary(native, [s_field(d), s_field(m)]),
            fpscr: self.fpscr,
            case: None,
            reads: self.reads,
        }
    }
}

/// The comparison of `S[d]` with `S[m]`, or with zero, VCMPE's if `quiet_nan_exc`.
pub(crate) const fn compare(d: u32, m: Option<u32>, quiet_nan_exc: bool) -> FpOperation {
    let (arg, field) = match m {
        Some(m) => (s_arg(m), Some(s_field(m))),
        None => (Arg::Imm(0), None),
    };
    FpOperation {
        soft: softfloat::fp_compare,
        args: [s_arg(d), arg, Arg::Imm(quiet_nan_exc as u32)],
        d: None,
        native: Native::Compare(s_field(d), field),
        fpscr: FZ,
        case: None,
        reads: TAKES,
    }
}

/// VCVTB's conversion of `S[m]` to half precision, or VCVTT's with `top` 1, which keeps the other half of `S[d]`.
///
/// It needs neither AHP 0 nor FZ 0: the alternative format differs from infinity on alone, and a subnormal operand gives
/// a zero, both of which the guard refuses; FZ flushes no half.
pub(crate) const fn narrow([d, m]: [u32; 2], top: u32) -> FpOperation {
    FpOperation {
        soft: softfloat::fp_single_to_half,
        args: [s_arg(d), s_arg(m), Arg::Imm(top)],
        d: Some(d),
        native: Native::Unary(
            Unary::Narrow,
            [s_field(d) + 2 * top.cast_signed(), s_field(m)],
        ),
        fpscr: RMODE | IXC,
        case: None,
        reads: ROUNDS.or(State::AHP),
    }
}

// ---- the code ----

/// The range that a path accepts a result in.
#[derive(Clone, Copy, Debug)]
enum Range {
    /// Every finite value.
    Finite,
    /// A finite value above `FLT_MIN`.
    Normal,
}

/// Where the code of an operation leaves for its cold path.
#[derive(Clone, Copy, Debug)]
struct Refused {
    /// A result, or a chained operation's product, out of its range, in ecx and in xmm0, or equal operands in xmm0 and
    /// xmm1: right where the operands say so.
    edge: DynamicLabel,
    /// The soft float.
    soft: DynamicLabel,
    /// Where a chained operation goes on whose product, in xmm0, is accepted.
    accepted: DynamicLabel,
}

/// The cold path of an operation, by the labels of the module's picture.
#[derive(Clone, Copy, Debug)]
pub(super) struct Guarded {
    operation: FpOperation,
    edge: ColdLabel,
    fpscr: DynamicLabel,
    soft: DynamicLabel,
    accepted: DynamicLabel,
    done: DynamicLabel,
}

impl Emitter<'_> {
    /// Writes `operation`: its native path, where the layout's form has one, else the soft float's call. No scratch
    /// register is held: the code clobbers them all, and xmm0 to xmm2.
    pub(crate) fn fp_operation(&mut self, operation: &FpOperation) {
        self.clobber();
        if !operation.native.has_path(self.out.fp()) {
            self.soft_float(operation);
            return;
        }
        let edge = self.out.cold_label();
        let guarded = Guarded {
            operation: *operation,
            edge,
            fpscr: self.label(),
            soft: self.label(),
            accepted: self.label(),
            done: self.label(),
        };
        let refused = Refused {
            edge: edge.label(),
            soft: guarded.soft,
            accepted: guarded.accepted,
        };
        let bits = operation.fpscr;
        self.require_fpscr(bits, bits & IXC, guarded.fpscr);
        self.compute(operation.native, Range::Finite, refused);
        asm!(self; =>guarded.done);
        self.push_cold(Cold::of(Path::Native(guarded)));
    }

    /// Writes the cold path of `guarded`.
    pub(super) fn write_guarded(&mut self, guarded: &Guarded) {
        let Guarded {
            operation,
            edge,
            fpscr,
            soft,
            accepted,
            done,
        } = *guarded;
        self.out.bind_cold(edge);
        self.edge(operation.native, (soft, accepted, done));
        asm!(self; =>fpscr);
        let bits = operation.fpscr;
        // #[gamma::skip(bitwise.and_to_or, reason = "of an operation that doesn't read FZ the path isn't taken: the test asks for a bit that its mask drops, and goes to the soft float")]
        // #[gamma::skip(literal.int_increment, reason = "of an operation that doesn't read FZ the path isn't taken: the test asks for a bit that its mask drops, and goes to the soft float")]
        let reads_fz = bits & FZ != 0;
        // #[gamma::skip(cond.always_true, reason = "of an operation that doesn't read FZ the path isn't taken: the test asks for a bit that its mask drops, and goes to the soft float")]
        if reads_fz {
            self.require_fpscr(bits, bits & IXC | FZ, soft);
            self.refuse_subnormal(operation.native.operands(), soft);
            // What `edge` accepts is right with FZ 1 too: its operands are zeros or equal, and none is subnormal.
            let refused = Refused {
                edge: edge.label(),
                soft,
                accepted: self.label(),
            };
            self.compute(operation.native, Range::Normal, refused);
            asm!(self; jmp =>done);
        }
        asm!(self; =>soft);
        self.soft_float(&operation);
        asm!(self; jmp =>done);
    }

    /// Calls the soft float of `operation`; its result into `S[d]`, where there is one, and the new FPSCR.
    fn soft_float(&mut self, operation: &FpOperation) {
        let [a, b, c] = operation.args;
        self.out
            .call_value(operation.soft, [a, b, c, Arg::Field(FPSCR)]);
        if let Some(d) = operation.d {
            asm!(self; mov DWORD [r14 + s_field(d)], eax);
        }
        asm!(self; shr rax, 32 ; mov DWORD [r14 + FPSCR], eax);
    }

    /// To `refused` unless the bits `bits` of FPSCR are `value`.
    fn require_fpscr(&mut self, bits: u32, value: u32, refused: DynamicLabel) {
        let (bits, value) = (bits.cast_signed(), value.cast_signed());
        if value == 0 {
            asm!(self; test DWORD [r14 + FPSCR], bits ; jnz =>refused);
        } else {
            asm!(self
                ; mov eax, DWORD [r14 + FPSCR]
                ; and eax, bits
                ; cmp eax, value
                ; jne =>refused
            );
        }
    }

    /// To `refused` where one of `operands` is subnormal: twice its bits, less 1, lie below twice `FLT_MIN`'s, less 1,
    /// where a zero gives the most there is.
    fn refuse_subnormal(&mut self, operands: [i32; 3], refused: DynamicLabel) {
        let mut tested = None;
        for operand in operands {
            // #[gamma::skip(cond.always_true, reason = "a shortcut: an operand tested twice gives the same")]
            if tested != Some(operand) {
                asm!(self
                    ; mov eax, DWORD [r14 + operand]
                    ; lea eax, [rax + rax - 1]
                    ; cmp eax, 0x00FF_FFFF
                    ; jb =>refused
                );
            }
            // #[gamma::skip(stmt.delete_assign, reason = "a shortcut: an operand tested twice gives the same")]
            // #[gamma::skip(option.some_to_none, reason = "a shortcut: an operand tested twice gives the same")]
            tested = Some(operand);
        }
    }

    /// The operation and the store of its result, a sum's range `sum`.
    fn compute(&mut self, native: Native, sum: Range, refused: Refused) {
        match native {
            Native::Binary(binary, registers) => self.binary(binary, registers, (sum, refused)),
            Native::Accumulate(accumulate, registers) if accumulate.fused => {
                self.fused(accumulate, registers, refused);
            }
            Native::Accumulate(accumulate, registers) => {
                self.chained(accumulate, registers, (sum, refused));
            }
            Native::Unary(unary, registers) => self.unary(unary, registers, refused),
            Native::Compare(n, m) => self.compare(n, m, refused.soft),
        }
    }

    /// To `refused` unless xmm0 lies in `range`; its bits into ecx.
    fn within(&mut self, range: Range, refused: DynamicLabel) {
        let least = match range {
            Range::Finite => 0,
            Range::Normal => NORMAL,
        };
        let (offset, span) = (least.wrapping_neg(), INFINITY - least);
        let (offset, span) = (offset.cast_signed(), span.cast_signed());
        asm!(self
            ; movd ecx, xmm0
            ; lea eax, [rcx + rcx + offset]
            ; cmp eax, span
            ; jae =>refused
        );
    }

    fn binary(
        &mut self,
        binary: Binary,
        registers @ [_, n, m]: [i32; 3],
        (sum, refused): (Range, Refused),
    ) {
        asm!(self; movss xmm0, [r14 + n]);
        match binary {
            Binary::Add => asm!(self; addss xmm0, [r14 + m]),
            Binary::Subtract => asm!(self; subss xmm0, [r14 + m]),
            Binary::Multiply | Binary::NegatedMultiply => asm!(self; mulss xmm0, [r14 + m]),
            Binary::Divide => asm!(self; divss xmm0, [r14 + m]),
            Binary::Maximum | Binary::Minimum => asm!(self
                ; movss xmm1, [r14 + m]
                ; ucomiss xmm0, xmm1
                ; jp =>refused.soft
                ; je =>refused.edge
            ),
        }
        match binary {
            Binary::Add | Binary::Subtract => self.within(sum, refused.soft),
            Binary::Multiply | Binary::NegatedMultiply | Binary::Divide => {
                self.within(Range::Normal, refused.edge);
            }
            Binary::Maximum => asm!(self; maxss xmm0, xmm1),
            Binary::Minimum => asm!(self; minss xmm0, xmm1),
        }
        self.store_binary(binary, registers);
    }

    /// Stores the result of `binary` in xmm0, a product's in ecx too.
    fn store_binary(&mut self, binary: Binary, [d, ..]: [i32; 3]) {
        if matches!(binary, Binary::NegatedMultiply) {
            asm!(self; xor ecx, SIGN.cast_signed() ; mov DWORD [r14 + d], ecx);
        } else {
            asm!(self; movss [r14 + d], xmm0);
        }
    }

    /// The fused multiply-add, by the layout's form.
    fn fused(&mut self, accumulate: Accumulate, registers @ [a, n, m]: [i32; 3], refused: Refused) {
        // #[gamma::skip(cond.always_false, reason = "the double-precision way gives the same on every host, only slower")]
        if self.out.fp() == FpForm::Fma {
            asm!(self; movss xmm0, [r14 + a] ; movss xmm1, [r14 + n]);
            match (accumulate.negated_product, accumulate.negated_addend) {
                (false, false) => asm!(self; vfmadd231ss xmm0, xmm1, [r14 + m]),
                (true, false) => asm!(self; vfnmadd231ss xmm0, xmm1, [r14 + m]),
                (false, true) => asm!(self; vfmsub231ss xmm0, xmm1, [r14 + m]),
                (true, true) => asm!(self; vfnmsub231ss xmm0, xmm1, [r14 + m]),
            }
        } else {
            self.fused_in_double(accumulate, registers, refused.soft);
        }
        self.within(Range::Normal, refused.edge);
        asm!(self; movss [r14 + a], xmm0);
    }

    /// The fused multiply-add in double precision into xmm0, to `soft` where the sum is a tie of single precision: the
    /// low 29 bits, which the rounding to single drops, are its half.
    fn fused_in_double(&mut self, accumulate: Accumulate, [a, n, m]: [i32; 3], soft: DynamicLabel) {
        asm!(self
            ; movss xmm0, [r14 + a]
            ; movss xmm1, [r14 + n]
            ; movss xmm2, [r14 + m]
            ; cvtss2sd xmm0, xmm0
            ; cvtss2sd xmm1, xmm1
            ; cvtss2sd xmm2, xmm2
            ; mulsd xmm1, xmm2
        );
        if accumulate.negated_addend {
            asm!(self; movq rax, xmm0 ; btc rax, 63 ; movq xmm0, rax);
        }
        if accumulate.negated_product {
            asm!(self; subsd xmm0, xmm1);
        } else {
            asm!(self; addsd xmm0, xmm1);
        }
        asm!(self
            ; movq rax, xmm0
            ; and eax, 0x1FFF_FFFF
            ; cmp eax, 0x1000_0000
            ; je =>soft
            ; cvtsd2ss xmm0, xmm0
        );
    }

    /// The product, rounded, then the sum. The label `accepted` is behind the product's guard.
    fn chained(
        &mut self,
        accumulate: Accumulate,
        [a, n, m]: [i32; 3],
        (sum, refused): (Range, Refused),
    ) {
        asm!(self; movss xmm0, [r14 + n] ; mulss xmm0, [r14 + m]);
        self.within(Range::Normal, refused.edge);
        asm!(self; =>refused.accepted);
        if accumulate.negated_addend {
            asm!(self; mov eax, DWORD [r14 + a] ; xor eax, SIGN.cast_signed() ; movd xmm1, eax);
        } else {
            asm!(self; movss xmm1, [r14 + a]);
        }
        if accumulate.negated_product {
            asm!(self; subss xmm1, xmm0 ; movaps xmm0, xmm1);
        } else {
            asm!(self; addss xmm0, xmm1);
        }
        self.within(sum, refused.soft);
        asm!(self; movss [r14 + a], xmm0);
    }

    fn unary(&mut self, unary: Unary, [d, m]: [i32; 2], refused: Refused) {
        let soft = refused.soft;
        match unary {
            Unary::SquareRoot => {
                asm!(self; movss xmm0, [r14 + m] ; sqrtss xmm0, xmm0);
                self.within(Range::Finite, soft);
            }
            Unary::Round(rounding) => {
                asm!(self; movss xmm0, [r14 + m]);
                self.round(rounding);
                asm!(self; ucomiss xmm0, xmm0 ; jp =>soft);
            }
            Unary::Widen(top) => {
                let half = m + 2 * top.cast_signed();
                asm!(self
                    ; movzx eax, WORD [r14 + half]
                    ; movd xmm0, eax
                    ; vcvtph2ps xmm0, xmm0
                    ; ucomiss xmm0, xmm0
                    ; jp =>soft
                );
            }
            Unary::FromInteger(from, fraction) => {
                self.convert_from(from, m);
                self.scale(-fraction.cast_signed());
            }
            Unary::ToInteger(to, fraction, rounding) => {
                asm!(self; movss xmm0, [r14 + m]);
                self.scale(fraction.cast_signed());
                self.convert_to(to, rounding, soft);
                asm!(self; mov DWORD [r14 + d], eax);
                return;
            }
            Unary::Narrow => {
                self.narrow([d, m], refused.edge);
                return;
            }
        }
        asm!(self; movss [r14 + d], xmm0);
    }

    /// The value at the displacement `m` as a half at `d`, or to `edge` unless it lies in a half's range: as
    /// [`Self::within`], above its least normal value and below its infinity.
    fn narrow(&mut self, [d, m]: [i32; 2], edge: DynamicLabel) {
        asm!(self
            ; movss xmm0, [r14 + m]
            ; vcvtps2ph xmm0, xmm0, 0
            ; movd ecx, xmm0
            ; lea eax, [rcx + rcx]
            ; movzx eax, ax
            ; sub eax, 0x0802
            ; cmp eax, 0xF800 - 0x0802
            ; jae =>edge
            ; mov WORD [r14 + d], cx
        );
    }

    /// Multiplies xmm0 by 2 to the power `by`, -32 to 32, exactly.
    fn scale(&mut self, by: i32) {
        // #[gamma::skip(cond.always_true, reason = "a shortcut: a product by 1")]
        if by != 0 {
            let factor = (127 + by) << 23;
            asm!(self; mov eax, factor ; movd xmm1, eax ; mulss xmm0, xmm1);
        }
    }

    /// Rounds xmm0 to an integral value by the rounding of the number `rounding`.
    fn round(&mut self, rounding: u32) {
        if rounding == TIES_AWAY {
            self.away();
        }
        // The immediate's bit 3 leaves MXCSR's inexact flag alone.
        match rounding {
            TIES_EVEN => asm!(self; roundss xmm0, xmm0, 0b1000),
            MINUS => asm!(self; roundss xmm0, xmm0, 0b1001),
            PLUS => asm!(self; roundss xmm0, xmm0, 0b1010),
            _ => asm!(self; roundss xmm0, xmm0, 0b1011),
        }
    }

    /// Adds the largest value below 0.5 to xmm0, with its sign: towards zero, the sum then rounds as xmm0 does to
    /// nearest with ties away, for which SSE has no mode.
    fn away(&mut self) {
        asm!(self
            ; movd eax, xmm0
            ; and eax, SIGN.cast_signed()
            ; or eax, 0x3EFF_FFFF
            ; movd xmm1, eax
            ; addss xmm0, xmm1
        );
    }

    /// The integer at the displacement `m` into xmm0, rounded to nearest.
    fn convert_from(&mut self, from: Integer, m: i32) {
        asm!(self; xorps xmm0, xmm0);
        match from {
            Integer::S16 => asm!(self; movsx eax, WORD [r14 + m] ; cvtsi2ss xmm0, eax),
            Integer::U16 => asm!(self; movzx eax, WORD [r14 + m] ; cvtsi2ss xmm0, eax),
            Integer::S32 => asm!(self; cvtsi2ss xmm0, DWORD [r14 + m]),
            Integer::U32 => asm!(self; mov eax, DWORD [r14 + m] ; cvtsi2ss xmm0, rax),
        }
    }

    /// The integer of xmm0 into eax, extended to 32 bits by its sign, or to `soft` where it saturates, or may: the
    /// conversions of x86 give the least integer for a value out of range and a NaN.
    fn convert_to(&mut self, to: Integer, rounding: u32, soft: DynamicLabel) {
        // #[gamma::skip(match_arm.never_matches, reason = "a shortcut: rounded to an integral value first, the conversion gives the same")]
        match rounding {
            TIES_AWAY => self.away(),
            TIES_EVEN | TOWARDS_ZERO => {}
            _ => self.round(rounding),
        }
        match (to, rounding) {
            (Integer::U32, TIES_EVEN) => asm!(self; cvtss2si rax, xmm0),
            (Integer::U32, _) => asm!(self; cvttss2si rax, xmm0),
            (_, TIES_EVEN) => asm!(self; cvtss2si eax, xmm0),
            _ => asm!(self; cvttss2si eax, xmm0),
        }
        match to {
            Integer::S16 => asm!(self; movsx ecx, ax ; cmp ecx, eax ; jne =>soft),
            Integer::U16 => asm!(self; movzx ecx, ax ; cmp ecx, eax ; jne =>soft),
            Integer::S32 => asm!(self; cmp eax, i32::MIN ; je =>soft),
            Integer::U32 => asm!(self; mov ecx, eax ; cmp rcx, rax ; jne =>soft),
        }
    }

    /// N, Z, C, and V of FPSCR: 0110 equal, 1000 less, 0010 greater; unordered to `soft`.
    fn compare(&mut self, n: i32, m: Option<i32>, soft: DynamicLabel) {
        asm!(self; movss xmm0, [r14 + n]);
        if let Some(m) = m {
            asm!(self; ucomiss xmm0, [r14 + m]);
        } else {
            asm!(self; xorps xmm1, xmm1 ; ucomiss xmm0, xmm1);
        }
        asm!(self
            ; jp =>soft
            ; mov ecx, 0x2000_0000
            ; mov eax, 0x6000_0000
            ; cmove ecx, eax
            ; mov eax, i32::MIN
            ; cmovb ecx, eax
            ; mov eax, DWORD [r14 + FPSCR]
            ; and eax, 0x0FFF_FFFF
            ; or eax, ecx
            ; mov DWORD [r14 + FPSCR], eax
        );
    }

    /// What of a refused result is right, stored, then to `done`; the rest to `soft`, or on to the code behind.
    fn edge(
        &mut self,
        native: Native,
        (soft, accepted, done): (DynamicLabel, DynamicLabel, DynamicLabel),
    ) {
        match native {
            Native::Binary(
                binary @ (Binary::Multiply | Binary::NegatedMultiply),
                registers @ [_, n, m],
            ) => {
                // #[gamma::skip(collection.reverse_array, reason = "either factor may be the zero")]
                self.zero_product([n, m], soft);
                self.store_binary(binary, registers);
            }
            Native::Binary(binary @ Binary::Divide, registers @ [_, n, _]) => {
                self.zero_result(soft);
                self.zero_operand(n, soft);
                self.store_binary(binary, registers);
            }
            Native::Binary(binary @ (Binary::Maximum | Binary::Minimum), registers) => {
                if matches!(binary, Binary::Maximum) {
                    asm!(self; andps xmm0, xmm1);
                } else {
                    asm!(self; orps xmm0, xmm1);
                }
                self.store_binary(binary, registers);
            }
            // With a zero product the result is the addend, so it is a zero too.
            Native::Accumulate(Accumulate { fused: true, .. }, [a, n, m]) => {
                // #[gamma::skip(collection.reverse_array, reason = "either factor may be the zero")]
                self.zero_product([n, m], soft);
                asm!(self; movss [r14 + a], xmm0);
            }
            // The sum of a zero product is the addend, or a zero: right with FZ 1 too, whose addend isn't subnormal.
            Native::Accumulate(_, [_, n, m]) => {
                // #[gamma::skip(collection.reverse_array, reason = "either factor may be the zero")]
                self.zero_product([n, m], soft);
                asm!(self; jmp =>accepted);
                return;
            }
            Native::Unary(Unary::Narrow, [d, m]) => {
                self.zero_operand(m, soft);
                asm!(self; mov WORD [r14 + d], cx);
            }
            Native::Binary(Binary::Add | Binary::Subtract, _)
            | Native::Unary(..)
            | Native::Compare(..) => return,
        }
        asm!(self; jmp =>done);
    }

    /// To `soft` unless the result in ecx is a zero, of a factor that is one.
    fn zero_product(&mut self, [n, m]: [i32; 2], soft: DynamicLabel) {
        let zero = self.label();
        self.zero_result(soft);
        asm!(self; test DWORD [r14 + n], i32::MAX ; jz =>zero);
        self.zero_operand(m, soft);
        asm!(self; =>zero);
    }

    /// To `soft` unless ecx is a zero of either sign.
    fn zero_result(&mut self, soft: DynamicLabel) {
        asm!(self; test ecx, i32::MAX ; jnz =>soft);
    }

    /// To `soft` unless the operand is a zero of either sign.
    fn zero_operand(&mut self, operand: i32, soft: DynamicLabel) {
        asm!(self; test DWORD [r14 + operand], i32::MAX ; jnz =>soft);
    }
}

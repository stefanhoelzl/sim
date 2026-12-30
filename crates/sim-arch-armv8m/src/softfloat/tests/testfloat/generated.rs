//! `TestFloat`'s cases through the code of the instructions (specs/planned/floating-point/native-paths.md, "Tests that
//! decide done"): on the core, in the native paths' forms, IXC set, without which a path that can be inexact leaves
//! every case to the soft float; and FMA's four signs, of which the soft float's own tests run one. A test is one
//! instruction in one rounding mode, form, and FZ.

use sim::FpForm;

use super::*;
use crate::translate::tests::native;

/// An instruction with the generator's function of its operation: S3 of S0 and S1, or of S0; of `f32_mulAdd`, S0 of
/// itself, S1, and S2, the signs of the product and the addend given; of `f32_to_f16`, S0 of S1.
#[derive(Clone, Copy, Debug)]
struct Instruction {
    word: [u16; 2],
    check: Check,
    negated: (bool, bool),
}

/// The register of the result and FPSCR in [`native::Outcome`].
const S0: usize = 0;
const S3: usize = 3;
const FPSCR: usize = 4;

/// Runs the cases of `instruction` in the mode `mode`, or with a rounding of its own in any `RMode`, in the form `form`
/// with FZ `fz`.
fn run(
    instruction: Instruction,
    (rounding, rmode): (&str, Option<u32>),
    (form, fz): (FpForm, u32),
) {
    let Instruction {
        word,
        check,
        negated: (product, addend),
    } = instruction;
    let d = match check.kind {
        Kind::Sum | Kind::Half => S0,
        _ => S3,
    };
    // Under valgrind, whose zero of two instructions has the wrong sign.
    let any_zero = native::any_zero(word);
    let (mut operands, mut cases) = (Vec::new(), Vec::new());
    check.each(fz, rounding, rmode, |case, start| {
        let start = start | IXC;
        let [a, b, c] = case.operands;
        // The generator's a times b plus c, with the signs moved into the operands: a NaN keeps none of them, so a case
        // of one stays out.
        let registers = match check.kind {
            Kind::Sum => [c ^ u32::from(addend) << 31, a ^ u32::from(product) << 31, b],
            Kind::Half => [0, a, 0],
            _ => case.operands,
        };
        let skipped = (product || addend) && case.operands.into_iter().any(is_nan)
            || case.result & !SIGN == 0 && any_zero;
        if !skipped {
            operands.push((registers, start));
            cases.push((case, start));
        }
    });
    let outcomes = native::outcomes(form, word, &operands);
    let mismatches: Vec<String> = (cases.iter().zip(&outcomes))
        .filter_map(|((case, start), outcome)| {
            let packed = u64::from(outcome[d]) | u64::from(outcome[FPSCR]) << 32;
            check.mismatch(|_, _| packed, case, *start)
        })
        .collect();
    check.assert_none((rounding, fz), cases.len(), &mismatches);
}

const fn instruction(word: [u16; 2], check: Check) -> Instruction {
    Instruction {
        word,
        check,
        negated: (false, false),
    }
}

/// The multiply-add `word`, with its signs.
const fn multiply_add(word: [u16; 2], negated: (bool, bool)) -> Instruction {
    let check = Check {
        cases: Cases::Sparse,
        ..check("f32_mulAdd", Kind::Sum)
    };
    Instruction {
        word,
        check,
        negated,
    }
}

/// The forms with their FZ.
type Served = (FpForm, u32);

/// A module with a test of each instruction in each of the forms, by a function of the instruction and the form.
macro_rules! in_each_form {
    ($by:ident; $instructions:tt) => {
        sim_test_support::test_each!($by; $instructions; [
            fma = (sim::FpForm::Fma, 0),
            fma_flushing = (sim::FpForm::Fma, crate::softfloat::FZ),
            no_fma = (sim::FpForm::NoFma, 0),
            no_fma_flushing = (sim::FpForm::NoFma, crate::softfloat::FZ),
        ]);
    };
}

/// To nearest, by `RMode`: the mode that the paths serve.
mod nearest {
    use super::*;

    fn by(instruction: Instruction, served: Served) {
        run(instruction, (RN.0, Some(RN.1)), served);
    }

    const ADD: Instruction = instruction([0xEE70, 0x1A20], check("f32_add", Kind::Single));
    const SUBTRACT: Instruction = instruction([0xEE70, 0x1A60], check("f32_sub", Kind::Single));
    const MULTIPLY: Instruction = instruction([0xEE60, 0x1A20], check("f32_mul", Kind::Single));
    const DIVIDE: Instruction = instruction([0xEEC0, 0x1A20], check("f32_div", Kind::Single));
    const ROOT: Instruction = instruction([0xEEF1, 0x1AC0], sampled("f32_sqrt", &[], Kind::Single));
    const TO_SIGNED: Instruction = instruction(
        [0xEEFD, 0x1A40],
        sampled("f32_to_i32", &["-exact"], Kind::Integer),
    );
    const TO_UNSIGNED: Instruction = instruction(
        [0xEEFC, 0x1A40],
        sampled("f32_to_ui32", &["-exact"], Kind::Integer),
    );
    const FROM_SIGNED: Instruction =
        instruction([0xEEF8, 0x1AC0], sampled("i32_to_f32", &[], Kind::Single));
    const FROM_UNSIGNED: Instruction =
        instruction([0xEEF8, 0x1A40], sampled("ui32_to_f32", &[], Kind::Single));
    const TO_INTEGRAL: Instruction = instruction(
        [0xEEF6, 0x1A40],
        sampled("f32_roundToInt", &["-notexact"], Kind::Single),
    );
    const TO_INTEGRAL_EXACT: Instruction = instruction(
        [0xEEF7, 0x1A40],
        sampled("f32_roundToInt", &["-exact"], Kind::Single),
    );
    const VFMA: Instruction = multiply_add([0xEEA0, 0x0A81], (false, false));
    const VFMS: Instruction = multiply_add([0xEEA0, 0x0AC1], (true, false));
    const VFNMA: Instruction = multiply_add([0xEE90, 0x0AC1], (true, true));
    const VFNMS: Instruction = multiply_add([0xEE90, 0x0A81], (false, true));

    /// VCVTB to half precision.
    const NARROW: Instruction =
        instruction([0xEEB3, 0x0A60], sampled("f32_to_f16", &[], Kind::Half));
    /// VCMP, and VCMPE by the signaling functions: equal, and less.
    const EQUAL: Instruction =
        instruction([0xEEB4, 0x0A60], check("f32_eq", Kind::Compare(0b0100)));
    const LESS: Instruction = instruction(
        [0xEEB4, 0x0A60],
        check("f32_lt_quiet", Kind::Compare(0b1000)),
    );
    const EQUAL_SIGNALING: Instruction = instruction(
        [0xEEB4, 0x0AE0],
        check("f32_eq_signaling", Kind::Compare(0b0100)),
    );
    const LESS_SIGNALING: Instruction =
        instruction([0xEEB4, 0x0AE0], check("f32_lt", Kind::Compare(0b1000)));

    in_each_form!(by; [
        narrow = super::NARROW, equal = super::EQUAL, less = super::LESS,
        equal_signaling = super::EQUAL_SIGNALING, less_signaling = super::LESS_SIGNALING,
        add = super::ADD, subtract = super::SUBTRACT, multiply = super::MULTIPLY, divide = super::DIVIDE,
        square_root = super::ROOT, to_signed = super::TO_SIGNED, to_unsigned = super::TO_UNSIGNED,
        from_signed = super::FROM_SIGNED, from_unsigned = super::FROM_UNSIGNED, to_integral = super::TO_INTEGRAL,
        to_integral_exact = super::TO_INTEGRAL_EXACT,
        vfma = super::VFMA, vfms = super::VFMS, vfnma = super::VFNMA, vfnms = super::VFNMS,
    ]);
}

/// The roundings that the instruction names, and the conversion from a half, which is exact, in every `RMode`.
mod named {
    use super::*;

    fn by((instruction, mode): (Instruction, Mode), served: Served) {
        run(instruction, (mode.0, None), served);
    }

    const fn to_signed(word: [u16; 2], mode: Mode) -> (Instruction, Mode) {
        let check = sampled("f32_to_i32", &["-exact"], Kind::Integer);
        (instruction(word, check), mode)
    }

    const fn to_unsigned(word: [u16; 2], mode: Mode) -> (Instruction, Mode) {
        let check = sampled("f32_to_ui32", &["-exact"], Kind::Integer);
        (instruction(word, check), mode)
    }

    const fn to_integral(word: [u16; 2], mode: Mode) -> (Instruction, Mode) {
        let check = sampled("f32_roundToInt", &["-notexact"], Kind::Single);
        (instruction(word, check), mode)
    }

    const VCVT_S32: (Instruction, Mode) = to_signed([0xEEFD, 0x1AC0], ZERO);
    const VCVTA_S32: (Instruction, Mode) = to_signed([0xFEFC, 0x1AC0], AWAY);
    const VCVTN_S32: (Instruction, Mode) = to_signed([0xFEFD, 0x1AC0], EVEN);
    const VCVTP_S32: (Instruction, Mode) = to_signed([0xFEFE, 0x1AC0], PLUS);
    const VCVTM_S32: (Instruction, Mode) = to_signed([0xFEFF, 0x1AC0], MINUS);
    const VCVT_U32: (Instruction, Mode) = to_unsigned([0xEEFC, 0x1AC0], ZERO);
    const VCVTA_U32: (Instruction, Mode) = to_unsigned([0xFEFC, 0x1A40], AWAY);
    const VCVTN_U32: (Instruction, Mode) = to_unsigned([0xFEFD, 0x1A40], EVEN);
    const VCVTP_U32: (Instruction, Mode) = to_unsigned([0xFEFE, 0x1A40], PLUS);
    const VCVTM_U32: (Instruction, Mode) = to_unsigned([0xFEFF, 0x1A40], MINUS);
    const VRINTZ: (Instruction, Mode) = to_integral([0xEEF6, 0x1AC0], ZERO);
    const VRINTA: (Instruction, Mode) = to_integral([0xFEF8, 0x1A40], AWAY);
    const VRINTN: (Instruction, Mode) = to_integral([0xFEF9, 0x1A40], EVEN);
    const VRINTP: (Instruction, Mode) = to_integral([0xFEFA, 0x1A40], PLUS);
    const VRINTM: (Instruction, Mode) = to_integral([0xFEFB, 0x1A40], MINUS);
    /// VCVTB from half precision, exact.
    const WIDEN: (Instruction, Mode) = (
        instruction([0xEEF2, 0x1A40], sampled("f16_to_f32", &[], Kind::Single)),
        EVEN,
    );

    in_each_form!(by; [
        vcvt_s32 = super::VCVT_S32, vcvta_s32 = super::VCVTA_S32, vcvtn_s32 = super::VCVTN_S32,
        vcvtp_s32 = super::VCVTP_S32, vcvtm_s32 = super::VCVTM_S32, vcvt_u32 = super::VCVT_U32,
        vcvta_u32 = super::VCVTA_U32, vcvtn_u32 = super::VCVTN_U32, vcvtp_u32 = super::VCVTP_U32,
        vcvtm_u32 = super::VCVTM_U32, vrintz = super::VRINTZ, vrinta = super::VRINTA, vrintn = super::VRINTN,
        vrintp = super::VRINTP, vrintm = super::VRINTM, widen = super::WIDEN,
    ]);
}

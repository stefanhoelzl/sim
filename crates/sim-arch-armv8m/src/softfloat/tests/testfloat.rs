//! The soft float against Berkeley `TestFloat` 3e (specs/planned/floating-point/soft-float.md, "Tests that decide done"):
//! its generator, `testfloat_gen`, built by `tools/tool/testfloat.py` on `SoftFloat` with the Arm VFP's NaNs, writes the
//! operands, the result, and the exceptions of each case, with tininess detected before rounding, as Arm does. A test is
//! one operation in one rounding mode, with FZ 0 and with FZ 1, and a run always has the same cases. The soft float
//! isn't derived from `SoftFloat`, so a mismatch is an error of the soft float.
//!
//! A case's FPSCR follows from its index ([`fpscr`]): N, Z, C, V, DN, and the cumulative flags, which an operation
//! keeps; AHP but for the half precision; and `RMode`, the generator's for an operation that reads it, else any. With DN
//! a NaN result is the default NaN. The generator has no FZ, so the runs with FZ 1 take the cases without a subnormal
//! operand of single precision, the only one that FZ flushes [DDI0553 rB.z §E2.1.180 p.1999-2000, §E2.1.181 p.2000], and
//! expect a zero with UFC alone where a single-precision result is subnormal or an underflow [§E2.1.169 p.1993].

use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};

use super::super::*;

mod generated;

/// The generator's exceptions, inexact, underflow, overflow, infinite, and invalid, and FPSCR's flag of each.
const FLAGS: [(u32, u32); 5] = [(1, IXC), (2, UFC), (4, OFC), (8, DZC), (16, IOC)];
/// FPSCR's N, Z, C, and V.
const NZCV: u32 = 0xF000_0000;

/// The generator's option and the number of each `RMode`.
type Mode = (&'static str, u32);
const RN: Mode = ("-rnear_even", 0);
const RP: Mode = ("-rmax", 1);
const RM: Mode = ("-rmin", 2);
const RZ: Mode = ("-rminMag", 3);

/// The generator's option and the number of each directed rounding.
const AWAY: Mode = ("-rnear_maxMag", 0);
const EVEN: Mode = ("-rnear_even", 1);
const PLUS: Mode = ("-rmax", 2);
const MINUS: Mode = ("-rmin", 3);
const ZERO: Mode = ("-rminMag", TOWARDS_ZERO);

/// What a result is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Single,
    /// Of `f32_mulAdd`, `a * b + c`.
    Sum,
    Half,
    Integer,
    /// A comparison, true where one of these bits of N, Z, C, and V is 1.
    Compare(u32),
}

/// Which of the generator's cases run.
#[derive(Clone, Copy, Debug)]
enum Cases {
    /// Every one of level 1.
    All,
    /// 100 000 of level 2, for an operation of one operand, of which level 1 has a few hundred.
    Sample,
    /// Every 13th, which lines up with no loop of the generator, of the first million of level 1's 6 million.
    Sparse,
}

/// The cases of the generator's `function` for one operation.
#[derive(Clone, Copy, Debug)]
struct Check {
    function: &'static str,
    options: &'static [&'static str],
    kind: Kind,
    cases: Cases,
}

/// The check of the generator's `function` with the result `kind`.
const fn check(function: &'static str, kind: Kind) -> Check {
    Check {
        function,
        options: &[],
        kind,
        cases: Cases::All,
    }
}

const fn sampled(function: &'static str, options: &'static [&'static str], kind: Kind) -> Check {
    Check {
        options,
        cases: Cases::Sample,
        ..check(function, kind)
    }
}

/// A line of the generator: the operands, 0 past the last one, the result, and the exceptions as FPSCR's flags.
struct Case {
    operands: [u32; 3],
    result: u32,
    flags: u32,
}

impl Case {
    fn parse(line: &str) -> Self {
        let mut words = [0; 5];
        let mut count = 0;
        for word in line.split_ascii_whitespace() {
            words[count] = u32::from_str_radix(word, 16).expect("the generator writes hex words");
            count += 1;
        }
        let mut operands = [0; 3];
        operands[..count - 2].copy_from_slice(&words[..count - 2]);
        let exceptions = words[count - 1];
        Self {
            operands,
            result: words[count - 2],
            flags: FLAGS
                .iter()
                .filter(|(exception, _)| exceptions & exception != 0)
                .fold(0, |flags, (_, flag)| flags | flag),
        }
    }
}

/// The FPSCR of case `index`, `RMode` and FZ 0.
fn fpscr(index: u32, half: bool) -> u32 {
    let mixed = index.wrapping_mul(0x9E37_79B9) ^ 0x5A5A_1234;
    let bits = NZCV | DN | if half { 0 } else { AHP } | IDC | IXC | UFC | OFC | DZC | IOC;
    (mixed ^ mixed >> 15) & bits
}

/// Whether a single-precision word is subnormal, and whether it is a NaN.
const fn is_subnormal(word: u32) -> bool {
    word & 0x7F80_0000 == 0 && word & 0x007F_FFFF != 0
}
const fn is_nan(word: u32) -> bool {
    word & !SIGN > 0x7F80_0000
}

/// The NaN that `FPProcessNaNs3` picks of the operands of `a * b + c` where two or more are NaNs, quiet: the first
/// signaling one in the order `c`, `a`, `b`, else the first quiet one [DDI0553 rB.z §E2.1.167 p.1992]. `SoftFloat` has
/// another order.
fn first_nan([a, b, c]: [u32; 3]) -> Option<u32> {
    let nans = || [c, a, b].into_iter().filter(|&word| is_nan(word));
    let first = nans().find(|nan| nan & QUIET == 0).or(nans().next());
    first.filter(|_| nans().count() > 1).map(|nan| nan | QUIET)
}

impl Check {
    /// The result and the flags of `case` with FPSCR `start`.
    fn expected(&self, case: &Case, start: u32) -> (u32, u32) {
        let result = match self.kind {
            Kind::Sum => first_nan(case.operands).unwrap_or(case.result),
            _ => case.result,
        };
        let tiny = is_subnormal(result) || case.flags & UFC != 0;
        match self.kind {
            Kind::Single | Kind::Sum if start & FZ != 0 && tiny => (result & SIGN, UFC),
            Kind::Single | Kind::Sum if is_nan(result) && start & DN != 0 => {
                (DEFAULT_NAN, case.flags)
            }
            Kind::Half if result & 0x7FFF > 0x7C00 && start & DN != 0 => (0x7E00, case.flags),
            _ => (result, case.flags),
        }
    }

    /// Whether FZ flushes an operand of `case`: a subnormal one of single precision, no half and no integer.
    fn flushes(&self, case: &Case) -> bool {
        self.function.starts_with("f32_") && case.operands.into_iter().any(is_subnormal)
    }

    /// The mismatch of `op` with `case` and FPSCR `start`, if there is one.
    fn mismatch(
        &self,
        op: impl Fn(&[u32; 3], u32) -> u64,
        case: &Case,
        start: u32,
    ) -> Option<String> {
        let packed = op(&case.operands, start);
        let [result, end] = [packed, packed >> 32].map(|word| low_word(word.into()));
        let (want, flags) = self.expected(case, start);
        let (result, kept) = match self.kind {
            Kind::Compare(mask) => (u32::from(end >> 28 & mask != 0), !NZCV),
            _ => (result, !0),
        };
        let operands = case.operands;
        ((result, end & kept) != (want, (start | flags) & kept)).then(|| {
            format!(
                "{operands:08x?} FPSCR {start:08x}: {result:08x} {end:08x}, expected {want:08x} {:08x}",
                start | flags
            )
        })
    }

    /// The running generator of the cases, `rounding` its option.
    fn generator(&self, rounding: &str) -> Child {
        let level: &[&str] = match self.cases {
            Cases::All | Cases::Sparse => &["-level", "1"],
            Cases::Sample => &["-level", "2", "-n", "100000"],
        };
        Command::new("testfloat_gen")
            .args(["-tininessbefore", rounding])
            .args(level)
            .args(self.options)
            .arg(self.function)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .expect("testfloat_gen is on PATH: ./x check and ./x cargo put it there")
    }

    /// Runs the cases with FZ 0, then with FZ 1, through `op`, which gets the operands in the generator's order and
    /// FPSCR, `RMode` `rmode`, or any; `rounding` is the generator's option.
    fn run(&self, rounding: &str, rmode: Option<u32>, op: impl Fn(&[u32; 3], u32) -> u64) {
        for fz in [0, FZ] {
            self.run_with(fz, rounding, rmode, &op);
        }
    }

    /// Runs the cases with FZ `fz` alone, as [`Check::run`].
    fn run_with(
        &self,
        fz: u32,
        rounding: &str,
        rmode: Option<u32>,
        op: impl Fn(&[u32; 3], u32) -> u64,
    ) {
        let mut ran = 0;
        let mut mismatches = Vec::new();
        self.each(fz, rounding, rmode, |case, start| {
            ran += 1;
            mismatches.extend(self.mismatch(&op, &case, start));
        });
        self.assert_none((rounding, fz), ran, &mismatches);
    }

    /// Hands each of the cases with FZ `fz` to `run`, with its FPSCR.
    fn each(&self, fz: u32, rounding: &str, rmode: Option<u32>, mut run: impl FnMut(Case, u32)) {
        let (stride, lines) = match self.cases {
            Cases::All | Cases::Sample => (1, usize::MAX),
            Cases::Sparse => (13, 1_000_000),
        };
        let mut generator = self.generator(rounding);
        let output = generator.stdout.take().expect("the output is a pipe");
        let mut output = BufReader::with_capacity(1 << 16, output);
        let half = self.kind == Kind::Half || self.function == "f16_to_f32";
        let (mut line, mut read_lines) = (String::new(), 0);
        for index in 0..lines {
            line.clear();
            let read = if index % stride == 0 {
                output.read_line(&mut line)
            } else {
                output.skip_until(b'\n')
            };
            if read.expect("the generator writes") == 0 {
                break;
            }
            read_lines += 1;
            if line.is_empty() {
                continue;
            }
            let case = Case::parse(&line);
            if fz != 0 && self.flushes(&case) {
                continue;
            }
            let index = u32::try_from(index).expect("a million cases at most");
            let start = fpscr(index, half) | rmode.unwrap_or(index % 4) << RMODE | fz;
            run(case, start);
        }
        // The rest of a sparse check's cases isn't read: the generator ends by the closed pipe, so its status says
        // nothing, but the lines read do.
        drop(output);
        let status = generator.wait().expect("the generator ends");
        assert!(
            read_lines == lines || status.success() && lines == usize::MAX,
            "{self:?}: {read_lines} lines, {status}"
        );
    }

    /// Fails with the first of `mismatches`, of the `ran` cases with the generator's option `rounding` and FZ `fz`.
    fn assert_none(&self, (rounding, fz): (&str, u32), ran: usize, mismatches: &[String]) {
        assert!(ran > 10_000, "{self:?}: {ran} cases");
        let first = &mismatches[..mismatches.len().min(5)];
        assert!(
            mismatches.is_empty(),
            "{self:?} {rounding} FZ {}: {} of {ran} differ: {first:#?}",
            u32::from(fz != 0),
            mismatches.len()
        );
    }

    /// Runs the cases through `op` with `RMode` `mode`, the generator's too.
    fn by_rmode(&self, op: Operation, (option, rmode): Mode) {
        self.run(option, Some(rmode), |&[a, b, _], fpscr| op(a, b, 0, fpscr));
    }

    /// Runs the cases of one operand through `op` with the directed rounding `mode` as argument `at`, and any `RMode`.
    fn directed(&self, op: Operation, at: usize, (option, number): Mode) {
        self.run(option, None, |&[a, ..], fpscr| {
            let mut args = [a, 0, 0];
            args[at] = number;
            op(args[0], args[1], args[2], fpscr)
        });
    }
}

/// A module with a test per `RMode`.
macro_rules! by_rmode {
    ($($name:ident: $check:expr, $op:expr;)*) => {$(
        mod $name {
            use super::*;

            fn by(mode: Mode) {
                $check.by_rmode($op, mode);
            }

            sim_test_support::test_each!(by; [nearest = RN, plus = RP, minus = RM, zero = RZ]);
        }
    )*};
}

by_rmode!(
    add: check("f32_add", Kind::Single), fp_add;
    subtract: check("f32_sub", Kind::Single), fp_sub;
    multiply: check("f32_mul", Kind::Single), fp_mul;
    divide: check("f32_div", Kind::Single), fp_div;
    square_root: sampled("f32_sqrt", &[], Kind::Single), fp_sqrt;
    to_signed: sampled("f32_to_i32", &["-exact"], Kind::Integer), fp_to_int::<false>;
    to_unsigned: sampled("f32_to_ui32", &["-exact"], Kind::Integer), fp_to_int::<true>;
    from_signed: sampled("i32_to_f32", &[], Kind::Single), int_to_fp::<false>;
    from_unsigned: sampled("ui32_to_f32", &[], Kind::Single), int_to_fp::<true>;
    to_integral: sampled("f32_roundToInt", &["-notexact"], Kind::Single), fp_round_int;
);

/// The addend is the generator's last operand.
mod multiply_add {
    use super::*;

    /// A value of FZ alone, since the two together would near a unit test's limit of CPU.
    fn by((option, rmode): Mode, fz: u32) {
        let check = Check {
            cases: Cases::Sparse,
            ..check("f32_mulAdd", Kind::Sum)
        };
        check.run_with(fz, option, Some(rmode), |&[a, b, c], fpscr| {
            fp_mul_add::<false, false>(c, a, b, fpscr)
        });
    }

    fn gradual(mode: Mode) {
        by(mode, 0);
    }

    fn flushing(mode: Mode) {
        by(mode, FZ);
    }

    sim_test_support::test_each!(gradual; [nearest = RN, plus = RP, minus = RM, zero = RZ]);

    mod flushed {
        use super::*;

        sim_test_support::test_each!(flushing; [nearest = RN, plus = RP, minus = RM, zero = RZ]);
    }
}

/// VRINTX, inexact where the value changed, with the second argument 1.
mod to_integral_exact {
    use super::*;

    fn by((option, rmode): Mode) {
        sampled("f32_roundToInt", &["-exact"], Kind::Single).run(
            option,
            Some(rmode),
            |&[a, ..], fpscr| fp_round_int(a, 1, 0, fpscr),
        );
    }

    sim_test_support::test_each!(by; [nearest = RN, plus = RP, minus = RM, zero = RZ]);
}

/// The roundings that the instruction names, whatever `RMode` is.
mod directed {
    use super::*;

    fn to_signed(mode: Mode) {
        sampled("f32_to_i32", &["-exact"], Kind::Integer).directed(
            fp_to_fixed_directed::<32, false>,
            2,
            mode,
        );
    }

    fn to_unsigned(mode: Mode) {
        sampled("f32_to_ui32", &["-exact"], Kind::Integer).directed(
            fp_to_fixed_directed::<32, true>,
            2,
            mode,
        );
    }

    fn to_integral(mode: Mode) {
        sampled("f32_roundToInt", &["-notexact"], Kind::Single).directed(
            fp_round_int_directed,
            1,
            mode,
        );
    }

    mod signed {
        use super::*;

        sim_test_support::test_each!(to_signed; [away = AWAY, even = EVEN, plus = PLUS, minus = MINUS, zero = ZERO]);
    }

    mod unsigned {
        use super::*;

        sim_test_support::test_each!(to_unsigned; [away = AWAY, even = EVEN, plus = PLUS, minus = MINUS, zero = ZERO]);
    }

    mod integral {
        use super::*;

        sim_test_support::test_each!(to_integral; [away = AWAY, even = EVEN, plus = PLUS, minus = MINUS, zero = ZERO]);
    }

    /// VCVT from fixed point rounds to nearest whatever `RMode` says, where Unicorn follows it [DDI0553 rB.z §C2.4.324
    /// p.1075].
    #[test]
    fn from_signed_fixed_point() {
        sampled("i32_to_f32", &[], Kind::Single).directed(fixed_to_fp::<32, false>, 2, EVEN);
    }

    #[test]
    fn from_unsigned_fixed_point() {
        sampled("ui32_to_f32", &[], Kind::Single).directed(fixed_to_fp::<32, true>, 2, EVEN);
    }
}

mod half {
    use super::*;

    /// To half precision, whose results FZ doesn't flush.
    fn narrow((option, rmode): Mode) {
        sampled("f32_to_f16", &[], Kind::Half).run(option, Some(rmode), |&[a, ..], fpscr| {
            fp_single_to_half(0, a, 0, fpscr)
        });
    }

    sim_test_support::test_each!(narrow; [nearest = RN, plus = RP, minus = RM, zero = RZ]);

    /// Exact, so in any mode.
    #[test]
    fn widen() {
        sampled("f16_to_f32", &[], Kind::Single).directed(fp_half_to_single, 2, EVEN);
    }
}

/// VCMP by the generator's quiet functions, VCMPE by the signaling ones: equal is Z, less N, and less or equal either.
mod compare {
    use super::*;

    fn by((function, bits, quiet_nan_exc): (&'static str, u32, u32)) {
        let check = check(function, Kind::Compare(bits));
        check.run(RN.0, None, |&[a, b, _], fpscr| {
            fp_compare(a, b, quiet_nan_exc, fpscr)
        });
    }

    sim_test_support::test_each!(by; [
        equal = ("f32_eq", 0b0100, 0),
        less = ("f32_lt_quiet", 0b1000, 0),
        less_or_equal = ("f32_le_quiet", 0b1100, 0),
        equal_signaling = ("f32_eq_signaling", 0b0100, 1),
        less_signaling = ("f32_lt", 0b1000, 1),
        less_or_equal_signaling = ("f32_le", 0b1100, 1)
    ]);
}

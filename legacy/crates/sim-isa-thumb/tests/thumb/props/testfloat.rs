//! The soft float against Berkeley `TestFloat` 3e (fp-and-stack-limit.md "Guarantees", "Decisions"): IEEE results and exception
//! flags for single precision in all rounding modes, from `testfloat_gen` on `SoftFloat`'s Arm VFP specialization
//! (the generator is built into the pinned environment image, env/Containerfile). `TestFloat` runs level 1 (about
//! 46 000 operand pairs per operation and rounding mode) with tininess detected before rounding, as Arm does.
//!
//! `FPSCR` is random apart from `FZ` and `AHP` (`TestFloat` has neither): `RMode` (the generator's mode when the
//! operation reads it from `FPSCR`, else any), `DN`, NZCV and the cumulative flags (they must be OR'ed). With `DN`
//! set a NaN result is the default NaN. The model is not derived from `SoftFloat`, so a mismatch is a model bug.

use std::fmt::Write as _;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

use sim_isa_thumb::fp::{FpOp, Rounding};

/// `SoftFloat`'s exception flags and the `FPSCR` cumulative bits they map to: inexact, underflow, overflow,
/// infinite (divide by zero), invalid.
const FLAGS: [(u32, u32); 5] = [(1, 1 << 4), (2, 1 << 3), (4, 1 << 2), (8, 1 << 1), (16, 1)];
/// `FPSCR` N, Z, C, V.
const NZCV: u32 = 0xF000_0000;
/// `FPSCR.DN` and `RMode`.
const DN: u32 = 1 << 25;
const RMODE_SHIFT: u32 = 22;
/// The `FPSCR` bits a case may start with: NZCV, DN and the cumulative flags (no FZ, AHP, IDC).
const FPSCR_RANDOM: u32 = NZCV | DN | 0x1F;

/// The generator's rounding option and `FPSCR.RMode` of each mode an operation can read from `FPSCR`.
const FPSCR_MODES: [(&str, u32); 4] = [
    ("-rnear_even", 0),
    ("-rmax", 1),
    ("-rmin", 2),
    ("-rminMag", 3),
];

fn is_nan_f32(word: u32) -> bool {
    word & 0x7FFF_FFFF > 0x7F80_0000
}

/// Bit 22, set in a quiet single-precision NaN.
const QUIET_BIT: u32 = 0x0040_0000;

/// `FPProcessNaNs3(addend, op1, op2)` for operands with at least one NaN and `FPSCR.DN` clear: the first
/// signaling NaN, else the first quiet NaN, in that order, quieted [DDI0553 rB.z §E2.1.167 p.1992].
fn process_nans3(addend: u32, op1: u32, op2: u32) -> u32 {
    let nans: Vec<u32> = [addend, op1, op2]
        .into_iter()
        .filter(|&w| is_nan_f32(w))
        .collect();
    let first = nans
        .iter()
        .find(|&&w| w & QUIET_BIT == 0)
        .or(nans.first())
        .copied()
        .expect("at least one NaN operand");
    first | QUIET_BIT
}

/// How the generator's operands become the helper's arguments.
#[derive(Clone, Copy)]
enum Args {
    /// As generated.
    Plain,
    /// `a * b + c` is `[acc = c, n = a, m = b]`.
    MulAdd,
    /// A fixed-point conversion with no fraction bits.
    NoFractionBits,
}

/// What the result is, for the NaN rule of `DN` and for the comparison.
#[derive(Clone, Copy)]
enum Out {
    Single,
    Half,
    Integer,
    /// A comparison: the generator's boolean against these NZCV bits (N 8, Z 4).
    Compare(u32),
}

/// One generator invocation checked against one helper.
#[derive(Clone)]
struct Check {
    function: &'static str,
    options: Vec<&'static str>,
    op: FpOp,
    /// `FPSCR.RMode` of every case; `None`: it cycles through the four modes.
    rmode: Option<u32>,
    args: Args,
    out: Out,
    /// Every `stride`-th case is checked (a prime, so that it does not line up with the generator's loops).
    stride: usize,
    /// Level 2 with [`SAMPLE`] cases instead of all of level 1.
    sample: bool,
}

/// The number of cases of a sampled check.
const SAMPLE: usize = 100_000;

impl Check {
    fn new(function: &'static str, options: &[&'static str], op: FpOp, out: Out) -> Self {
        Self {
            function,
            options: options.to_vec(),
            op,
            rmode: None,
            args: Args::Plain,
            out,
            stride: 1,
            sample: false,
        }
    }

    fn args(self, args: Args) -> Self {
        Self { args, ..self }
    }

    fn stride(self, stride: usize) -> Self {
        Self { stride, ..self }
    }

    /// Level 2 limited to `SAMPLE` cases, for the functions whose level 1 has only a few hundred (past the
    /// level's own 9 000 or so cases the generator goes on with random ones).
    fn sampled(self) -> Self {
        Self {
            sample: true,
            ..self
        }
    }

    /// The same check for each `FPSCR` rounding mode, with the generator in that mode.
    fn per_fpscr_mode(self) -> Vec<Self> {
        FPSCR_MODES
            .iter()
            .map(|&(option, rmode)| Self {
                options: [self.options.as_slice(), &[option]].concat(),
                rmode: Some(rmode),
                ..self.clone()
            })
            .collect()
    }

    /// One case: the new `FPSCR` and result word, or a description of the mismatch.
    fn case(&self, index: usize, line: &str) -> Result<(), String> {
        let words: Vec<u32> = line
            .split_whitespace()
            .map(|w| u32::from_str_radix(w, 16).expect("hex in the generator's output"))
            .collect();
        let (operands, [expected, tf_flags]) = words.split_at(words.len() - 2) else {
            return Err("short line".into());
        };
        let rmode = self.rmode.unwrap_or(index as u32 % 4) << RMODE_SHIFT;
        let mixed = (index as u32).wrapping_mul(0x9E37_79B9) ^ 0x5A5A_1234;
        let start = (mixed ^ mixed >> 15) & FPSCR_RANDOM | rmode;
        let helper_args = self.helper_args(operands, start);
        let packed = self.op.eval(&helper_args);
        let (got, new_fpscr) = (packed as u32, (packed >> 32) as u32);
        let flags = FLAGS
            .iter()
            .filter(|(tf, _)| tf_flags & tf != 0)
            .fold(0, |acc, (_, bit)| acc | bit);
        // A comparison replaces NZCV: its predicate is the result, and the other bits are compared.
        let (got_word, kept) = match self.out {
            Out::Compare(mask) => (u32::from((new_fpscr >> 28) & mask != 0), !NZCV),
            Out::Half => (got & 0xFFFF, !0),
            _ => (got, !0),
        };
        let mut want_word = self.expected_word(*expected, start);
        // With several NaN operands SoftFloat's multiply-add picks in the order a, b, c; the Arm ARM's
        // FPProcessNaNs3 picks the first signaling NaN, else the first quiet NaN, in the order addend c, a, b,
        // and quiets it [DDI0553 rB.z §E2.1.167 p.1992]. The expected word is the Arm one, compared exactly.
        let nans = operands.iter().filter(|&&w| is_nan_f32(w)).count();
        if matches!(self.args, Args::MulAdd) && nans > 1 && start & DN == 0 {
            want_word = process_nans3(operands[2], operands[0], operands[1]);
        }
        let want_fpscr = (start | flags) & kept;
        let new_fpscr = new_fpscr & kept;
        if (got_word, new_fpscr) == (want_word, want_fpscr) {
            Ok(())
        } else {
            Err(format!(
                "{line}: FPSCR {start:#010x}: result {got_word:#x} FPSCR {new_fpscr:#010x}, \
                 expected {want_word:#x} FPSCR {want_fpscr:#010x}"
            ))
        }
    }

    fn helper_args(&self, operands: &[u32], fpscr: u32) -> Vec<u64> {
        let mut args: Vec<u32> = match self.args {
            Args::Plain => operands.to_vec(),
            Args::MulAdd => vec![operands[2], operands[0], operands[1]],
            Args::NoFractionBits => vec![operands[0], 0],
        };
        args.push(fpscr);
        args.into_iter().map(u64::from).collect()
    }

    /// `TestFloat`'s result, or the default NaN in its place when `DN` is set.
    fn expected_word(&self, expected: u32, fpscr: u32) -> u32 {
        let default_nan = match self.out {
            Out::Single if expected & 0x7FFF_FFFF > 0x7F80_0000 => 0x7FC0_0000,
            Out::Half if expected & 0x7FFF > 0x7C00 => 0x7E00,
            _ => return expected,
        };
        if fpscr & DN != 0 {
            default_nan
        } else {
            expected
        }
    }

    fn run(&self) -> Vec<String> {
        let mut command = Command::new("testfloat_gen");
        command.arg("-tininessbefore").args(&self.options);
        if self.sample {
            command.args(["-level", "2", "-n", &SAMPLE.to_string()]);
        }
        let mut child = command
            .arg(self.function)
            .stdout(Stdio::piped())
            .spawn()
            .expect(
                "testfloat_gen runs (it is part of the pinned environment: run through ./x env)",
            );
        // A local run may lower the case count (PROPTEST_CASES): a thousand lines of the generator per case, then
        // it is stopped. The gate checks all of them.
        let wanted = crate::cases::cases(u32::MAX) as usize;
        let lines = BufReader::new(child.stdout.take().expect("piped"));
        let mismatches: Vec<String> = lines
            .lines()
            .map(|l| l.expect("generator output"))
            .take(wanted.saturating_mul(1000))
            .enumerate()
            .filter(|(i, _)| i % self.stride == 0)
            .filter_map(|(i, l)| self.case(i, &l).err())
            .collect();
        if wanted == u32::MAX as usize {
            assert!(child.wait().expect("generator exit").success());
        } else {
            child.kill().expect("the generator stops");
            child.wait().expect("generator reaped");
        }
        mismatches
    }

    fn name(&self) -> String {
        format!("{} {:?} {:?}", self.function, self.options, self.op)
    }
}

/// Runs the checks; the report lists the first mismatches of each check that has any.
fn run_all(checks: &[Check]) {
    let results: Vec<Vec<String>> = std::thread::scope(|scope| {
        let running: Vec<_> = checks.iter().map(|c| scope.spawn(|| c.run())).collect();
        running
            .into_iter()
            .map(|h| h.join().expect("a check thread"))
            .collect()
    });
    let mut report = String::new();
    for (check, mismatches) in checks.iter().zip(results) {
        if !mismatches.is_empty() {
            writeln!(
                report,
                "{}: {} mismatches, first:\n  {}",
                check.name(),
                mismatches.len(),
                mismatches[..mismatches.len().min(3)].join("\n  ")
            )
            .expect("writing to a String");
        }
    }
    assert!(report.is_empty(), "\n{report}");
}

/// The checks of the functions with one operand, whose level 1 has a few hundred cases, run sampled.
fn sampled(checks: Vec<Check>) -> Vec<Check> {
    checks.into_iter().map(Check::sampled).collect()
}

/// The explicit rounding modes of `VRINTZ/A/N/P/M` and `VCVTA/N/P/M`, with their generator options.
const EXPLICIT_MODES: [(Rounding, &str); 5] = [
    (Rounding::Zero, "-rminMag"),
    (Rounding::PosInf, "-rmax"),
    (Rounding::NegInf, "-rmin"),
    (Rounding::TieEven, "-rnear_even"),
    (Rounding::TieAway, "-rnear_maxMag"),
];

#[test]
fn add_sub_mul_div_and_sqrt_match_testfloat_in_every_rounding_mode() {
    let mut checks: Vec<Check> = [
        ("f32_add", FpOp::Add),
        ("f32_sub", FpOp::Sub),
        ("f32_mul", FpOp::Mul),
        ("f32_div", FpOp::Div),
    ]
    .into_iter()
    .flat_map(|(function, op)| Check::new(function, &[], op, Out::Single).per_fpscr_mode())
    .collect();
    let sqrt = Check::new("f32_sqrt", &[], FpOp::Sqrt, Out::Single).per_fpscr_mode();
    checks.extend(sampled(sqrt));
    run_all(&checks);
}

#[test]
fn the_fused_multiply_add_matches_testfloat_in_every_rounding_mode() {
    let fused = FpOp::MulAdd {
        fused: true,
        negate_product: false,
        negate_addend: false,
    };
    // 6.1 million cases per mode at level 1: every 13th is enough.
    let check = Check::new("f32_mulAdd", &[], fused, Out::Single)
        .args(Args::MulAdd)
        .stride(13);
    run_all(&check.per_fpscr_mode());
}

#[test]
fn conversions_to_integer_match_testfloat_with_the_fpscr_and_the_explicit_modes() {
    let mut checks = Vec::new();
    for (function, signed) in [("f32_to_i32", true), ("f32_to_ui32", false)] {
        let from_fpscr = FpOp::to_int(signed, None);
        checks.extend(Check::new(function, &["-exact"], from_fpscr, Out::Integer).per_fpscr_mode());
        for (mode, option) in EXPLICIT_MODES {
            let op = FpOp::to_int(signed, Some(mode));
            checks.push(Check::new(function, &["-exact", option], op, Out::Integer));
        }
        // The fixed-point conversion without fraction bits is the integer one toward zero.
        let fixed = FpOp::to_fixed(signed, false);
        let fixed = Check::new(function, &["-exact", "-rminMag"], fixed, Out::Integer);
        checks.push(fixed.args(Args::NoFractionBits));
    }
    run_all(&sampled(checks));
}

#[test]
fn conversions_from_integer_match_testfloat_and_from_fixed_point_ignores_rmode() {
    let mut checks = Vec::new();
    for (function, signed) in [("i32_to_f32", true), ("ui32_to_f32", false)] {
        let from_int = FpOp::FromInt { signed };
        checks.extend(Check::new(function, &[], from_int, Out::Single).per_fpscr_mode());
        // `VCVT` from fixed point rounds to nearest even whatever RMode says (the L1 vectors disagree between
        // Unicorn, which follows RMode, and QEMU 11, which does not): TestFloat's nearest-even results in all
        // four modes.
        let fixed = FpOp::from_fixed(signed, false);
        let fixed = Check::new(function, &["-rnear_even"], fixed, Out::Single);
        checks.push(fixed.args(Args::NoFractionBits));
    }
    run_all(&sampled(checks));
}

#[test]
fn half_precision_conversions_match_testfloat() {
    let mut checks = Check::new("f32_to_f16", &[], FpOp::SingleToHalf, Out::Half).per_fpscr_mode();
    checks.push(Check::new(
        "f16_to_f32",
        &[],
        FpOp::HalfToSingle,
        Out::Single,
    ));
    run_all(&sampled(checks));
}

#[test]
fn rounding_to_an_integral_value_matches_testfloat() {
    let mut checks = Vec::new();
    for (exact, option) in [(false, "-notexact"), (true, "-exact")] {
        let from_fpscr = FpOp::round_int(None, exact);
        checks.extend(
            Check::new("f32_roundToInt", &[option], from_fpscr, Out::Single).per_fpscr_mode(),
        );
        for (mode, rounding) in EXPLICIT_MODES {
            let op = FpOp::round_int(Some(mode), exact);
            checks.push(Check::new(
                "f32_roundToInt",
                &[option, rounding],
                op,
                Out::Single,
            ));
        }
    }
    run_all(&sampled(checks));
}

#[test]
fn compares_match_testfloat() {
    // N 8, Z 4: `eq` is Z, `lt` is N, `le` is N or Z; the quiet functions are `VCMP`, the others `VCMPE`.
    let compares = [
        ("f32_eq", false, 4),
        ("f32_lt_quiet", false, 8),
        ("f32_le_quiet", false, 12),
        ("f32_eq_signaling", true, 4),
        ("f32_lt", true, 8),
        ("f32_le", true, 12),
    ];
    let checks: Vec<Check> = compares
        .into_iter()
        .map(|(function, signal_nans, mask)| {
            let op = FpOp::Compare { signal_nans };
            Check::new(function, &[], op, Out::Compare(mask))
        })
        .collect();
    run_all(&checks);
}

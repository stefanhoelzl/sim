//! `l1 probe`: questions about the oracles that the FP and stack-limit design depends on.
//!
//! The design is in specs/architecture/fp-and-stack-limit.md, phase P0. Each case is one instruction from one state, run on every
//! oracle; the report shows the outcomes side by side, so a disagreement or a surprise is visible before
//! vectors are generated from it.

use std::fmt::Write as _;

use super::oracle::{InstrOracle, layout};
use super::state::{CpuSnapshot, FixedContext, FpState, Outcome, XPSR_T};
use super::vector::insn_bytes;

/// What the table showed for Unicorn 2.1.3 and QEMU 11.1.2 (written by hand: check against the table when
/// either oracle changes).
const FINDINGS: &str = "\
## Findings (Unicorn 2.1.3, QEMU 11.1.2)

1. **FP availability.** Both oracles execute the Cortex-M33 single-precision FPU (F32 data processing, VLDR,
   VMOV, VMRS, F16 conversions VCVTB/T). S0-S31 and FPSCR round-trip in both (GDB registers d0-d15 and fpscr in
   QEMU, S0-S31 and FPSCR in Unicorn). F64 data processing is UNDEFINSTR in both when CPACR is full.
2. **Unicorn cannot produce NOCP.** It has no system control space: CPACR cannot be written and FP is always
   enabled, so every `CPACR = 0` row (and the format 1 context, whose CPACR is 0) completes. FP vectors with
   CPACR = 0 therefore come from QEMU alone; the generator would record them as disagreements until it lets an
   oracle abstain. Unicorn cannot set FPDSCR either (a new FP context gets FPSCR = 0).
3. **NOCP and UNDEFINSTR.** QEMU raises NOCP for F32, VLDR, VMOV, F16 conversions and F64 with CPACR = 0: NOCP
   comes before UNDEFINSTR (design section 4.1). CP0-CP7, CP8, CP14, CP15 and the CDP2/MCR2 (CDE) space give NOCP
   in both oracles, with CPACR = 0 and with full access: the design default holds (both derive from QEMU, so this is
   evidence, not proof).
4. **Active FP context.** In Secure state QEMU (and Unicorn) create a new FP context before an FP instruction
   unless CONTROL.FPCA and CONTROL.SFPA are both set (`CONTROL = 0xc`); the new context loads FPSCR from FPDSCR
   and leaves S0-S31 as they are. FPCA alone is not enough. `control_fpca` therefore means FPCA and SFPA.
5. **Debugger writes do not refresh cached translation flags.** In QEMU a GDB write of `control`, `msplim` or
   `psplim` changes the register but not the flags that FP context creation and stack-limit checks use; the
   adapters set them with `MSR` instructions. CPACR, FPDSCR and CCR writes through the system control space work.
6. **CCR.STKOFHFNMIGN** is RAZ/WI in QEMU 11 (and unreachable in Unicorn): format 2 has no field for it
   (design FP-2). It only matters at negative execution priority, which the L1 format cannot express.
7. **Stack-limit check value** (both oracles agree on all rows): a decrementing write to SP is checked against the
   new SP (`SUB SP`, `PUSH`, pre-indexed STR); a post-indexed decrementing store faults although it accesses the
   old SP, which is above the limit; POP and a post-indexed LDR `+4` fault when the old SP is below the limit and
   the new SP is at it (the lower of old and new is checked); `ADD SP` from below the limit up to it completes (the
   new SP is checked). This is design section 7.2.

";

/// One probe: a question, what the design assumes, and the instruction with its start state.
#[derive(Debug)]
pub struct Case {
    /// Topic the case belongs to.
    pub group: &'static str,
    /// What the case asks.
    pub question: String,
    /// What the design document expects.
    pub expect: &'static str,
    /// The instruction halfwords in hex (`"ee31 0a02"`).
    pub insn: &'static str,
    /// The state before the instruction.
    pub init: CpuSnapshot,
}

/// A stack-limit probe: where SP starts relative to the limit, and what the design expects.
struct LimitCase {
    question: &'static str,
    insn: &'static str,
    sp: u32,
    expect: &'static str,
}

/// The limit of the stack-limit probes (8-byte aligned: MSPLIM[2:0] are RES0).
const LIMIT: u32 = layout::STACK + 0x800;

const FP_CASES: [(&str, &str, &str, &str); 5] = [
    (
        "VADD.F32 s0, s2, s4 (s2 = 1.0, s4 = 2.0), CPACR full, FPCA = 1",
        "ee31 0a02",
        "completes, s0 = 0x40400000",
        "FP available",
    ),
    (
        "VMOV r0, s31: S31 reaches the instruction and r0 receives it",
        "ee1f 0a90",
        "r0 = s31 = 0x1000001f",
        "S register mapping",
    ),
    (
        "VMRS r0, FPSCR: the FPSCR set by the oracle is read back",
        "eef1 0a10",
        "r0 = fpscr = 0x03000000",
        "FPSCR mapping",
    ),
    (
        "VMOV r0, s0 with FPCA = 0, FPDSCR = 0x04000000, FPSCR = 0x03000000",
        "ee10 0a10",
        "new FP context: FPSCR = FPDSCR (design section 5)",
        "ExecuteFPCheck",
    ),
    (
        "MRS r0, CONTROL: an active FP context (FPCA and SFPA) as established by the oracle",
        "f3ef 8014",
        "r0 = 0xc",
        "context readback",
    ),
];

/// FP-encoding probes run with CPACR = 0 and with full access: (question, insn, expect with CPACR = 0,
/// expect with full access).
const NOCP_CASES: [(&str, &str, &str, &str); 5] = [
    ("VADD.F32 s0, s2, s4", "ee31 0a02", "no_cp", "completes"),
    ("VLDR s0, [r0]", "ed90 0a00", "no_cp", "completes"),
    (
        "VADD.F64 d0, d1, d2 (no double precision on the M33)",
        "ee31 0b02",
        "no_cp (NOCP before UNDEFINED, section 4.1)",
        "undef_instr",
    ),
    (
        "VCVTB.F32.F16 s0, s0 (half-precision conversion)",
        "eeb2 0a40",
        "no_cp",
        "completes",
    ),
    ("VMOV r0, s0", "ee10 0a10", "no_cp", "completes"),
];

/// Coprocessor-space probes, each with CPACR = 0 and with full access: (what, insn).
const COPROCESSOR_CASES: [(&str, &str); 11] = [
    ("MCR p0", "ee00 0010"),
    ("MRC p0", "ee10 0010"),
    ("CDP p0", "ee00 0000"),
    ("LDC p0, c0, [r0]", "ed90 0000"),
    ("MCR p7", "ee00 0710"),
    ("CDP p7", "ee00 0700"),
    ("MCR2 p0", "fe00 0010"),
    ("CDP2 p0 (CDE CX1 encoding space)", "fe00 0000"),
    ("MCR p8", "ee00 0810"),
    ("MCR p14", "ee00 0e10"),
    ("MCR p15", "ee00 0f10"),
];

const LIMIT_CASES: [LimitCase; 8] = [
    LimitCase {
        question: "SUB SP, SP, #8 from above the limit to below it",
        insn: "b082",
        sp: LIMIT + 4,
        expect: "stack_overflow",
    },
    LimitCase {
        question: "SUB SP, SP, #8 ending exactly at the limit",
        insn: "b082",
        sp: LIMIT + 8,
        expect: "completes",
    },
    LimitCase {
        question: "ADD SP, SP, #8 from below the limit up to it",
        insn: "b002",
        sp: LIMIT - 8,
        expect: "completes (the new SP is checked)",
    },
    LimitCase {
        question: "PUSH {r0} from the limit to below it",
        insn: "b401",
        sp: LIMIT,
        expect: "stack_overflow",
    },
    LimitCase {
        question: "STR r0, [sp, #-4]! (pre-indexed) from the limit to below it",
        insn: "f84d 0d04",
        sp: LIMIT,
        expect: "stack_overflow",
    },
    LimitCase {
        question: "STR r0, [sp], #-4 (post-indexed): accesses the old SP, new SP below the limit",
        insn: "f84d 0904",
        sp: LIMIT,
        expect: "stack_overflow (checked against the lower of old and new, section 7.2)",
    },
    LimitCase {
        question: "POP {r0}: old SP below the limit, new SP at it",
        insn: "bc01",
        sp: LIMIT - 4,
        expect: "stack_overflow (checked against the lower of old and new, section 7.2)",
    },
    LimitCase {
        question: "LDR r0, [sp], #4 (post-indexed): old SP below the limit, new SP at it",
        insn: "f85d 0b04",
        sp: LIMIT - 4,
        expect: "stack_overflow (checked against the lower of old and new, section 7.2)",
    },
];

/// The state every probe starts from: Thread mode, MSP in the stack window, r0 pointing into the data window.
fn base() -> CpuSnapshot {
    let mut regs = [0; 16];
    regs[0] = layout::DATA;
    regs[13] = layout::STACK_TOP - 0x100;
    regs[15] = layout::CODE;
    CpuSnapshot {
        regs,
        xpsr: XPSR_T,
        mem: Vec::new(),
        exclusive: None,
        fp: None,
        fixed: None,
    }
}

/// FP registers `s<n>` = `0x1000_0000 | n`, except s2 = 1.0 and s4 = 2.0.
fn fp_state() -> FpState {
    let mut s = [0; 32];
    for (n, word) in (0..).zip(&mut s) {
        *word = 0x1000_0000 | n;
    }
    s[2] = 0x3F80_0000;
    s[4] = 0x4000_0000;
    FpState {
        s,
        fpscr: 0x0300_0000,
    }
}

/// FP state, with CPACR = 0 if `cpacr_zero` (else the format 2 default, full access).
fn fp_snapshot(cpacr_zero: bool) -> CpuSnapshot {
    CpuSnapshot {
        fp: Some(fp_state()),
        fixed: cpacr_zero.then(|| FixedContext {
            cpacr: Some(0),
            ..FixedContext::default()
        }),
        ..base()
    }
}

/// All probes.
#[must_use]
pub fn cases() -> Vec<Case> {
    let mut out = fp_cases();
    out.extend(nocp_cases());
    out.extend(coprocessor_cases());
    out.extend(limit_cases());
    out.extend(context_readback_cases());
    out
}

/// The `FP_CASES` table as probes (case 3 runs with `CONTROL.FPCA` clear and a non-zero FPDSCR).
fn fp_cases() -> Vec<Case> {
    let mut out = Vec::new();
    for (n, (question, insn, expect, group)) in FP_CASES.into_iter().enumerate() {
        let mut init = fp_snapshot(false);
        if n == 3 {
            init.fixed = Some(FixedContext {
                control_fpca: Some(false),
                fpdscr: Some(0x0400_0000),
                ..FixedContext::default()
            });
        }
        out.push(Case {
            group,
            question: question.to_string(),
            expect,
            insn,
            init,
        });
    }
    out
}

/// FP instructions without access (`NOCP`), with and without CPACR access.
fn nocp_cases() -> Vec<Case> {
    let mut out = Vec::new();
    out.push(Case {
        group: "NOCP",
        question: "VADD.F32 s0, s2, s4 in the format 1 context (no fp, no fixed: CPACR at reset)"
            .into(),
        expect: "no_cp",
        insn: "ee31 0a02",
        init: base(),
    });
    for (question, insn, expect_zero, expect_full) in NOCP_CASES {
        for (cpacr_zero, expect) in [(true, expect_zero), (false, expect_full)] {
            let cpacr = if cpacr_zero {
                "CPACR = 0"
            } else {
                "CPACR full"
            };
            out.push(Case {
                group: "NOCP",
                question: format!("{question}, {cpacr}"),
                expect,
                insn,
                init: fp_snapshot(cpacr_zero),
            });
        }
    }
    out
}

/// Coprocessor 0-7 and CDE instructions, with and without CPACR access.
fn coprocessor_cases() -> Vec<Case> {
    let mut out = Vec::new();
    for (what, insn) in COPROCESSOR_CASES {
        for cpacr_zero in [true, false] {
            let cpacr = if cpacr_zero {
                "CPACR = 0"
            } else {
                "CPACR full"
            };
            out.push(Case {
                group: "CP0-7 and CDE",
                question: format!("{what}, {cpacr}"),
                expect: "no_cp (design default, section 4.1)",
                insn,
                init: fp_snapshot(cpacr_zero),
            });
        }
    }
    out
}

/// Stack-limit probes.
fn limit_cases() -> Vec<Case> {
    let mut out = Vec::new();
    for c in LIMIT_CASES {
        let mut init = base();
        init.regs[13] = c.sp;
        init.fixed = Some(FixedContext {
            msplim: Some(LIMIT),
            ..FixedContext::default()
        });
        out.push(Case {
            group: "stack limit",
            question: format!("{} (MSPLIM = {LIMIT:#x}, SP = {:#x})", c.question, c.sp),
            expect: c.expect,
            insn: c.insn,
            init,
        });
    }
    out
}

/// The fixed context read back through the system control space and `MRS`.
fn context_readback_cases() -> Vec<Case> {
    let mut out = Vec::new();
    let scs = [
        (
            "CPACR (full access by default)",
            0xE000_ED88,
            FixedContext::default(),
            "r0 = 0x00f00000",
        ),
        (
            "FPDSCR = 0x04000000",
            0xE000_EF3C,
            FixedContext {
                fpdscr: Some(0x0400_0000),
                ..FixedContext::default()
            },
            "r0 = 0x04000000",
        ),
    ];
    for (what, addr, fixed, expect) in scs {
        let mut init = fp_snapshot(false);
        init.regs[1] = addr;
        init.fixed = Some(fixed);
        out.push(Case {
            group: "context readback",
            question: format!("LDR r0, [r1] from {what} in the system control space ({addr:#x})"),
            expect,
            insn: "6808",
            init,
        });
    }
    let mut readback = base();
    readback.fixed = Some(FixedContext {
        msplim: Some(LIMIT),
        psplim: Some(LIMIT - 8),
        ..FixedContext::default()
    });
    for (name, insn) in [("MSPLIM", "f3ef 800a"), ("PSPLIM", "f3ef 800b")] {
        out.push(Case {
            group: "context readback",
            question: format!(
                "MRS r0, {name} with MSPLIM = {LIMIT:#x}, PSPLIM = {:#x}",
                LIMIT - 8
            ),
            expect: "r0 = the limit just read",
            insn,
            init: readback.clone(),
        });
    }
    out
}

/// What the instruction did, relative to the start state: the exception kind, or "completed" with every
/// changed register (SP included, PC excluded), S register and FPSCR.
#[must_use]
pub fn describe(init: &CpuSnapshot, outcome: &Outcome) -> String {
    let fin = match outcome {
        Outcome::Exception(e) => return e.kind().to_string(),
        Outcome::Final(fin) => fin,
    };
    let mut text = String::from("completed");
    let changed = fin.regs.iter().zip(init.regs).enumerate().take(15);
    for (n, (after, _)) in changed.filter(|&(_, (after, before))| *after != before) {
        let _ = write!(text, " r{n}={after:#x}");
    }
    if let (Some(after), Some(before)) = (&fin.fp, &init.fp) {
        for (n, (after, before)) in after.s.iter().zip(before.s).enumerate() {
            if *after != before {
                let _ = write!(text, " s{n}={after:#x}");
            }
        }
        if after.fpscr != before.fpscr {
            let _ = write!(text, " fpscr={:#x}", after.fpscr);
        }
    }
    text
}

/// The outcome of every case on every oracle, as [`describe`] text; a host-side oracle failure is the text.
#[must_use]
pub fn run(oracles: &mut [Box<dyn InstrOracle>], cases: &[Case]) -> Vec<Vec<String>> {
    cases
        .iter()
        .map(|case| {
            let bytes = insn_bytes(case.insn);
            oracles
                .iter_mut()
                .map(|oracle| {
                    let stepped = bytes
                        .clone()
                        .and_then(|b| oracle.step(&case.init, &b).map_err(|e| e.to_string()));
                    match stepped {
                        Ok(outcome) => describe(&case.init, &outcome),
                        Err(e) => format!("error: {e}"),
                    }
                })
                .collect()
        })
        .collect()
}

/// True if all oracles gave the same answer.
#[must_use]
pub fn agree(answers: &[String]) -> bool {
    answers.windows(2).all(|w| w[0] == w[1])
}

/// The report as markdown: one row per case with the answer of each oracle and the verdict.
#[must_use]
pub fn render(names: &[String], cases: &[Case], answers: &[Vec<String>]) -> String {
    let mut text = String::from(
        "# FP P0 probes\n\nGenerated by `./x vectors probe` (crates/sim-harness/src/l1/probe.rs); regenerate, do not edit.\n\
         This report predates FP-2 (spec commit fb01a813, 2026-10-30): `ccr_stkofhfnmign` was removed from format 2; its CCR row stays as the evidence, and finding 6's \"the QEMU adapter refuses a vector that sets it\" no longer applies.\n\
         Each row of the table is one instruction from one start state, run on every oracle. `Expects` is the\n\
         assumption of specs/architecture/fp-and-stack-limit.md.\n\n",
    );
    text.push_str(FINDINGS);
    text.push_str("| Group | Question | Insn | Expects |");
    for name in names {
        let _ = write!(text, " {name} |");
    }
    text.push_str(" Verdict |\n|---|---|---|---|");
    text.push_str(&"---|".repeat(names.len() + 1));
    text.push('\n');
    for (case, answer) in cases.iter().zip(answers) {
        let verdict = if agree(answer) { "agree" } else { "DISAGREE" };
        let _ = write!(
            text,
            "| {} | {} | `{}` | {} |",
            case.group, case.question, case.insn, case.expect
        );
        for a in answer {
            let _ = write!(text, " {a} |");
        }
        let _ = writeln!(text, " {verdict} |");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::super::oracle::OracleError;
    use super::super::state::{Exception, FinalState};
    use super::*;

    /// Completes every instruction, changing r1 (and S1 and FPSCR if the state has FP).
    struct Bump;

    impl InstrOracle for Bump {
        fn name(&self) -> &'static str {
            "bump"
        }
        fn step(&mut self, init: &CpuSnapshot, insn: &[u8]) -> Result<Outcome, OracleError> {
            if insn == [0x82, 0xb0] {
                return Err(OracleError::Engine("sub sp".into()));
            }
            let mut regs = init.regs;
            regs[1] += 1;
            regs[15] += 2;
            let fp = init.fp.clone().map(|mut fp| {
                fp.s[1] += 1;
                fp.fpscr += 1;
                fp
            });
            Ok(Outcome::Final(Box::new(FinalState {
                regs,
                xpsr: init.xpsr,
                writes: vec![],
                fp,
            })))
        }
    }

    struct Faults;

    impl InstrOracle for Faults {
        fn name(&self) -> &'static str {
            "faults"
        }
        fn step(&mut self, _: &CpuSnapshot, _: &[u8]) -> Result<Outcome, OracleError> {
            Ok(Outcome::Exception(Exception::NoCp))
        }
    }

    #[test]
    fn every_case_decodes_and_has_the_context_it_describes() {
        let all = cases();
        assert_eq!(all.len(), 50);
        for c in &all {
            assert!(insn_bytes(c.insn).is_ok(), "{}", c.insn);
        }
        let limit = all.iter().find(|c| c.group == "stack limit").unwrap();
        assert_eq!(limit.init.context().msplim, LIMIT);
        let fpca0 = all.iter().find(|c| c.group == "ExecuteFPCheck").unwrap();
        let ctx = fpca0.init.context();
        assert_eq!(
            (ctx.control_fpca, ctx.fpdscr, ctx.cpacr),
            (false, 0x0400_0000, 0x00F0_0000)
        );
        let zero = all
            .iter()
            .find(|c| c.question.ends_with("CPACR = 0"))
            .unwrap();
        assert_eq!(zero.init.context().cpacr, 0);
        assert_eq!(all[0].init.fp.as_ref().unwrap().s[2], 0x3F80_0000);
        assert!(all.iter().any(|c| c.init.fp.is_none()));
    }

    #[test]
    fn answers_name_what_changed() {
        let init = fp_snapshot(false);
        let mut regs = init.regs;
        regs[0] = 5;
        regs[13] -= 4;
        regs[15] += 2;
        let mut fp = fp_state();
        fp.s[0] = 0x4040_0000;
        fp.fpscr = 0;
        let done = Outcome::Final(Box::new(FinalState {
            regs,
            xpsr: XPSR_T,
            writes: vec![],
            fp: Some(fp),
        }));
        assert_eq!(
            describe(&init, &done),
            format!(
                "completed r0=0x5 r13={:#x} s0=0x40400000 fpscr=0x0",
                regs[13]
            )
        );
        let plain = Outcome::Final(Box::new(FinalState {
            regs: base().regs,
            xpsr: XPSR_T,
            writes: vec![],
            fp: None,
        }));
        assert_eq!(describe(&base(), &plain), "completed");
        assert_eq!(
            describe(&base(), &Outcome::Exception(Exception::StackOverflow)),
            "stack_overflow"
        );
    }

    #[test]
    fn run_and_render_show_agreement_disagreement_and_oracle_errors() {
        let mut oracles: Vec<Box<dyn InstrOracle>> = vec![Box::new(Bump), Box::new(Faults)];
        let all = cases();
        let answers = run(&mut oracles, &all);
        assert_eq!(answers.len(), all.len());
        let first = &answers[0];
        assert_eq!(first[0], "completed r1=0x1 s1=0x10000002 fpscr=0x3000001");
        assert_eq!(first[1], "no_cp");
        let sub = all.iter().position(|c| c.insn == "b082").unwrap();
        assert_eq!(answers[sub][0], "error: oracle engine: sub sp");
    }

    #[test]
    fn render_shows_findings_and_verdicts() {
        let mut oracles: Vec<Box<dyn InstrOracle>> = vec![Box::new(Bump), Box::new(Faults)];
        let all = cases();
        let answers = run(&mut oracles, &all);
        let names: Vec<String> = oracles.iter().map(|o| o.name().to_string()).collect();
        assert_eq!(names, ["bump", "faults"]);
        let text = render(&names, &all, &answers);
        assert!(text.contains("## Findings (Unicorn 2.1.3, QEMU 11.1.2)\n"));
        assert!(text.contains("| Group | Question | Insn | Expects | bump | faults | Verdict |"));
        assert!(text.contains("| FP available | VADD.F32 s0, s2, s4"));
        assert!(text.contains("no_cp | DISAGREE |"));
        let same = render(&names[..1], &all[..1], &[vec!["x".into()]]);
        assert!(same.ends_with("| x | agree |\n"));
        assert!(agree(&[]) && agree(&["a".into()]));
    }

    #[test]
    fn a_malformed_instruction_is_an_error_answer() {
        let case = Case {
            group: "g",
            question: "q".into(),
            expect: "e",
            insn: "zz",
            init: base(),
        };
        let mut oracles: Vec<Box<dyn InstrOracle>> = vec![Box::new(Faults)];
        let answers = run(&mut oracles, &[case]);
        assert!(answers[0][0].starts_with("error: "), "{answers:?}");
    }
}

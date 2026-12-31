//! The FPU's programs by hand: their claims against outcomes that hold them and that don't, what each group has, and the
//! rules of their lines and of `fp.inc`.

use super::super::case::{Case, Claimed, of};
use super::super::claim::{Word, fp_state};
use super::super::rules::check;
use super::{Context, FORCED, GROUPS, MAIN_WORDS, NOTHING, OF_THREAD, ON, RESERVED, held, record};
use crate::format::programs::{End, Need, Outcome, start};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The text of the file `name` of the programs.
fn text(name: &str) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/programs");
    std::fs::read_to_string(root.join(name)).expect(name)
}

/// The outcome of its text, of a program with a table alone.
fn outcome(text: &str) -> Outcome {
    let table = [0x2001_D000_u32, 0x2000_0239];
    let image: Vec<u8> = table.iter().flat_map(|w| w.to_le_bytes()).collect();
    let start = start(&image).expect("the image has a table");
    Outcome::parse(text, &start).expect("the fields parse")
}

/// Each program by hand of the FPU, with its group.
fn programs() -> Vec<(&'static str, Case)> {
    let of_group = |g| of(g).into_iter().map(move |c| (g, c));
    GROUPS.into_iter().flat_map(of_group).collect()
}

/// What the FPU holds of an outcome: its registers, CONTROL, HFSR, and its system registers, and no other word.
#[test]
fn the_fpus_part_of_an_outcome_is_its_words() {
    let system = "HFSR=40000000 CPACR=f00000 FPCCR=c0000019 FPCAR=2001cfb8 FPDSCR=2000000";
    let regs = "r1=5 control=4 psplim=8 w=20018000:01 s0=1 s31=2 fpscr=10";
    let left = outcome(&format!("bkpt 0|{regs}|SHPR3=10 CFSR=80000 {system}"));
    let expected = format!("control=4 s0=1 s31=2 fpscr=10 {system}");
    assert_eq!(fp_state(&left), expected);
    assert_eq!(fp_state(&outcome("sleep||")), "");
}

/// A claim of the FPU's state holds where the claim before it does and the state is the outcome's, and else says which
/// isn't.
#[test]
fn a_claim_of_the_fpus_state_says_what_differs() {
    let claim = |state: &str| Claimed::Fp(Box::new(Claimed::End(End::Lockup)), state.into());
    let left = outcome("lockup|r1=1 s2=5|CPACR=f00000");
    assert_eq!(claim("s2=5 CPACR=f00000").check(&left), Ok(()));
    let wrong = claim("s2=6 CPACR=f00000").check(&left);
    let why = "the FPU holds \"s2=5 CPACR=f00000\", not \"s2=6 CPACR=f00000\"";
    assert_eq!(wrong, Err(why.into()));
    let ended = claim("").check(&outcome("sleep||"));
    assert_eq!(ended, Err("the end sleep, not lockup".into()));
}

/// The state that a claim is made of is in an outcome's words and order: a register that is 0 and a record at its start
/// have none.
#[test]
fn a_claimed_state_is_written_as_an_outcomes() {
    let small = Context {
        base: 0x10,
        status: 0,
    };
    let system = format!("{FORCED}{ON}{}", record(RESERVED, MAIN_WORDS));
    let state = held(4, (NOTHING, small), 0x1F, &system);
    assert!(state.starts_with("control=4 s16=20 s17=21 "), "{state}");
    let end = " s31=2f fpscr=1f HFSR=40000000 CPACR=f00000 FPCCR=c0000019 FPCAR=2001cfb8";
    assert!(state.ends_with(end), "{state}");
    assert_eq!(held(0, (NOTHING, NOTHING), 0, ""), "");
    assert_eq!(record(0xC000_0000, 0), "");
    assert_eq!(OF_THREAD.frame().len(), 17);
    let last = [0x4000_001F, 0x8140_0010].map(Word::Is);
    assert_eq!(OF_THREAD.all()[31..], last);
}

/// Each program names a statement, needs the FPU, and claims its log and the FPU's state, but those of `fp-choices`,
/// which claim their end alone.
#[test]
fn every_program_has_its_claim_and_names_a_statement() {
    let programs = programs();
    assert_eq!(programs.len(), 96);
    for (group, case) in &programs {
        let id = format!("{group}/{}", case.name);
        assert!(!case.shows.is_empty(), "{id}");
        assert!(case.needs().contains(&Need::Fp), "{id}");
        let whole = match &case.claim {
            Claimed::Fp(claim, _) => matches!(**claim, Claimed::Log(..)),
            _ => false,
        };
        let end = matches!(case.claim, Claimed::End(_));
        let open = *group == "fp-choices";
        assert_eq!((whole, end), (!open, open), "{id}");
    }
}

/// The groups hold what the design names: each kind of exception before a tail chain, each fault of the save escalated,
/// locked up, and pended, and each of the simulator's choices.
#[test]
fn the_groups_hold_the_designs_programs() {
    let names: BTreeSet<String> = programs()
        .into_iter()
        .map(|(group, case)| format!("{group}/{}", case.name))
        .collect();
    let chains = ["svcall", "pendsv", "systick", "interrupt", "hardfault"];
    let chains = chains.map(|from| format!("fp-chain/from-{from}"));
    let faults = ["fault", "nocp"].iter().flat_map(|cause| {
        ["escalated", "locked", "pended-return"].map(|how| format!("fp-lazy/{cause}-{how}"))
    });
    let choices = [
        "clronret-off",
        "clronret-held",
        "limit-inside",
        "bfrdy-alone",
        "ufrdy-alone",
        "entry-over-lazy",
        "entry-over-at-once",
        "behind-lazy",
        "behind-at-once",
        "undefined",
        "empty-list",
    ];
    let choices = choices.map(|name| format!("fp-choices/{name}"));
    for name in chains.into_iter().chain(faults).chain(choices) {
        assert!(names.contains(&name), "{name}");
    }
}

// ---- the rules ----

/// A program of the lines `body` in `fp.inc`'s macros.
fn program(body: &str) -> String {
    format!(".include \"fp.inc\"\nPROGRAM\n{body}\nEND 0\n")
}

/// The lines of an FP program alone: the macros, the instructions, and what names the FPU's registers or CONTROL's FPCA.
const LINES: [&str; 42] = [
    "SINGLES 0, 31, 0x40000000",
    "LOGSINGLES 0, 15",
    "LOGSINGLE s31",
    "STATUS 0x81400010",
    "LOGSTATUS",
    "LOGCONTROL",
    "LOGFPFRAME",
    "LOGBEHIND",
    "STACK_WORD 0x1FFC, 0xFFFFFFFF",
    "FPCAR_PAGE 0x100",
    "LOGPAGE 0xEFC, 1",
    "LOGSTACK 0x1F98, 26",
    "LIMIT psplim, 0x1000",
    "RETURN 0xA8",
    "FRAME 0x1800, 1f, 1 << 24, 0x100\n1: MARK 1",
    "FPFRAME 0x1800, 0x42000000, 0xFFFFFF70",
    "VLDR_PAGE s0, 0",
    "VSTR_PAGE s0, 4",
    "VLDM_PAGE 0x20, 0, 3",
    "VSTM_PAGE 0x20, 0, 3",
    "VPUSH_PAGE 0x20, 0, 3",
    "VPOP_PAGE 0x20, 0, 3",
    "VMOV_IF ne, s0, r4",
    "FP_WORD 0xEE300B00",
    "THREAD 0x800, 1f\n1: MARK 1",
    "SWITCH",
    "vmov s0, r12",
    "vmov.f32 s0, s16",
    "vadd.f32 s0, s1, s2",
    "vdiv.f32 s0, s1, s2",
    "vcmp.f32 s0, s1",
    "vcvt.s32.f32 s0, s1",
    "vseleq.f32 s0, s1, s2",
    "vrintz.f32 s0, s1",
    "vmrs r0, fpscr",
    "vmsr fpscr, r0",
    "SPECIAL control, 4",
    "SPECIAL control, 7",
    "STORE CPACR, 0xF << 20",
    "STORE CPACR, 0x5 << 20",
    "LOGREG MVFR2",
    "WRITE strh.w, CPACR, 2, 0xF0",
];

/// Each of them gives the need of the FPU, and stands in a program of `fp.inc` alone.
#[test]
fn the_rules_know_an_fp_programs_lines() {
    for line in LINES {
        let facts = check(&program(line)).expect(line);
        assert_eq!(facts.needs, BTreeSet::from([Need::Fp]), "{line}");
        let other = program(line).replace("fp.inc", "accesses.inc");
        assert!(check(&other).is_err(), "{line} without fp.inc");
    }
    let facts = check(&program("FPCAR_AT NVIC_IPR8")).expect("the macro is listed");
    assert_eq!(facts.needs, BTreeSet::from([Need::Nvic, Need::Fp]));
}

/// A line that no FP program may hold, with the reason.
#[test]
fn a_line_that_no_fp_program_may_hold_is_refused() {
    for (line, why) in [
        ("vldr s0, [r2]", "not a line"),
        ("vstm r10!, {s0}", "not a line"),
        ("vpush {s0}", "not a line"),
        ("mov sp, r2", "not a line"),
        ("vmov s32, r0", "isn't Single"),
        ("vmov s00, r0", "isn't Single"),
        ("vmov s0, r10", "isn't Register"),
        ("vmov r0, s0", "isn't Single"),
        ("SINGLES 0, 32, 1", "isn't SingleNumber"),
        ("VLDR_PAGE s0, 0xF00", "isn't PageOffset"),
        ("VLDR_PAGE s0, 2", "isn't PageOffset"),
        ("FPCAR_PAGE 0xE000E420", "isn't PageOffset"),
        ("FPCAR_AT CFSR", "isn't Built"),
        ("LIMIT msp, 0x1000", "isn't One"),
        ("RETURN 0xFD", "isn't One"),
        ("FP_WORD 0xEC200A00", "isn't One"),
        ("STACK_WORD 0x2004, 1", "isn't StackOffset"),
        ("SPECIAL control, 8", "a CONTROL above 7"),
        ("STORE CPACR, 0x3 << 20", "a CP11 other than CP10"),
        ("STORE CPACR, 0xA << 20", "a CP11 other than CP10, or 2"),
        ("WRITE strb.w, CPACR, 2, 0x30", "a CP11 other than CP10"),
        ("STATUS 0x01", "the FPU's interrupt"),
        ("STATUS 0x80", "the FPU's interrupt"),
        ("STATUS 1 << 24 | 1 << 1", "the FPU's interrupt"),
        ("FPFRAME 0x1800, 0, 0xFFFFFF78", "the FPU's interrupt"),
        ("MARK 1", "fp.inc without a line of an FP program"),
    ] {
        let e = check(&program(line)).expect_err(line);
        assert!(e.contains(why), "{line}: {e}");
    }
}

/// `fp.inc` includes `accesses.inc`, has no literal pool, and ends its store to FPCAR in the barriers; the words of a frame
/// are read by the core's loads, since an FP instruction would start a save.
#[test]
fn the_fp_macros_hold_the_barriers() {
    let text = text("fp.inc");
    let body = |name: &str| -> Vec<&str> {
        let head = |l: &&str| l.split_whitespace().take(2).eq([".macro", name]);
        let lines = text.lines().map(str::trim);
        let lines = lines.skip_while(|l| !head(l)).skip(1);
        lines.take_while(|l| *l != ".endm").collect()
    };
    assert!(text.contains("\n    .include \"accesses.inc\"\n"));
    assert!(text.lines().all(|l| !l.contains(", =")), "a literal");
    let at = body("FPCAR_AT");
    assert_eq!(at[at.len() - 2..], ["dsb", "isb"]);
    assert_eq!(body("FPCAR_PAGE"), ["STORE FPCAR, FP_PAGE + \\offset"]);
    for name in [
        "LOGFPFRAME",
        "LOGBEHIND",
        "LOGPAGE",
        "LOGSTACK",
        "FRAME_IN_R3",
    ] {
        let body = body(name);
        let of_core = body.iter().all(|l| !l.starts_with('v'));
        assert!(!body.is_empty() && of_core, "{name}");
    }
}

//! Edges of the plan that the committed programs don't reach: a claim's, a command's error, the rules' bounds, the model
//! of the due decision, and which statements a program names. Each expected value is the manual's rule, or the text of the
//! rule at its place in the module.

use super::case::{Case, Claimed, of};
use super::claim::{Claim, Word};
use super::cli::{expect, inputs};
use super::family::{MASKS, MODES, SECONDS, due_rows};
use super::model::{Exception, Mask, PENDSV, Run, SYSTICK, Step};
use super::rules::check;
use super::sweep::{Place, Target};
use crate::format::layout::{CODE, CODE_SIZE};
use crate::format::programs::{End, Outcome, ResultFile, start};
use std::path::{Path, PathBuf};

// ---- a claim ----

/// The address of an instruction lies in the code window, whose last halfword is one and whose end isn't.
#[test]
fn an_instruction_s_address_ends_with_the_code_window() {
    assert!(Word::Code.holds(CODE + CODE_SIZE - 2));
    assert!(!Word::Code.holds(CODE + CODE_SIZE));
}

/// Of a program that ends elsewhere by a fault, the error is the end.
#[test]
fn another_end_is_named_before_its_fault() {
    let image: Vec<u8> = [0x2001_D000_u32, CODE | 0x239]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    let start = start(&image).expect("the image has a table");
    let outcome = Outcome::parse("lockup||CFSR=10000", &start).expect("the fields parse");
    let claim = Claim {
        end: End::Bkpt(0),
        log: &[],
    };
    let e = claim.check(&outcome).expect_err("another end");
    assert_eq!(e, "the end lockup, not bkpt 0");
}

// ---- the commands ----

/// A new, empty root under target/ for the test `name`.
fn scratch(name: &str) -> PathBuf {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/sim-vectors-tests")
        .join(format!("{}-edge-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("inputs/wfi")).expect("the directory is created");
    std::fs::create_dir_all(root.join("results")).expect("the directory is created");
    root
}

/// The committed file `name` of the programs.
fn committed(name: &str) -> String {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/programs");
    std::fs::read_to_string(root.join(name)).expect(name)
}

/// Of several files that the plan doesn't name the error names the first.
#[test]
fn the_first_foreign_file_is_named() {
    let root = scratch("foreign");
    for name in ["b.s", "a.s", "c.s"] {
        std::fs::write(root.join("inputs/wfi").join(name), "").expect("the file is written");
    }
    let e = inputs(&root, "wfi").expect_err("foreign files");
    assert_eq!(e, "wfi/a.s: no program of the plan");
}

/// A result of a program's hash under another name isn't its result.
#[test]
fn a_result_of_another_name_isnt_the_program_s() {
    let root = scratch("renamed");
    for file in ["common.inc", "link.ld", "inputs/wfi/asleep.s"] {
        std::fs::write(root.join(file), committed(file)).expect("the file is written");
    }
    let mut file = ResultFile::parse(&committed("results/wfi.txt")).expect("the results parse");
    file.results.retain(|r| r.run.name == "asleep");
    file.results[0].run.name = "other".into();
    let text = file.to_text().expect("the results render");
    std::fs::write(root.join("results/wfi.txt"), text).expect("the results are written");
    let e = expect(&root, "wfi").expect_err("no result of the name");
    assert_eq!(e, "wfi/asleep: no current result");
}

// ---- the rules' bounds ----

/// A program of the lines `body` between its head and its end.
fn program(body: &str) -> String {
    format!(".include \"common.inc\"\nPROGRAM\n{body}\nEND 0\n")
}

/// The bounds of a stack pointer and of a number are in the rule, a reserved bit of `ICSR` is no NMI's, and a CONTROL of
/// 3 has nPRIV and SPSEL alone.
#[test]
fn the_bounds_of_the_rules_are_kept() {
    for body in [
        "STACK psp, 0x400",
        "STACK psp, 0x2000",
        "MARK 0xDFFFFFFF",
        "MARK 0xC0000000 | 0x1FFFFFFF",
        "movw r4, #0xDFFFFFFF",
        "WRITE str.w, ICSR, 0, 0x20000000",
        "SPECIAL control, 3",
    ] {
        assert!(check(&program(body)).is_ok(), "{body}");
    }
    for (body, why) in [
        ("MARK 0xE0000000", "isn't Value"),
        ("MARK 0xC0000000 | 0x20000000", "isn't Value"),
        ("movw r4, #0xE0000000", "isn't Immediate"),
        ("WRITE str.w, ICSR, 0, 0x40000000", "an NMI bit"),
        ("SPECIAL control, 4", "a CONTROL above 3"),
    ] {
        let e = check(&program(body)).expect_err(body);
        assert!(e.contains(why), "{body}: {e}");
    }
}

/// The shared file comes before PROGRAM, and the error of a timer that runs at an end names the END's line.
#[test]
fn a_program_s_head_has_its_order_and_an_error_its_line() {
    let e = check("PROGRAM\n.include \"common.inc\"\nEND 0\n").expect_err("the order");
    assert!(e.starts_with("not the shared file, then PROGRAM"), "{e}");
    let e = check(&program("WRAP")).expect_err("the timer runs");
    assert!(e.starts_with("line 4: END"), "{e}");
}

// ---- the model ----

/// The enabled exception `number` at `priority`.
const fn at(number: u32, priority: u8) -> Exception {
    Exception {
        number,
        priority,
        enabled: true,
    }
}

/// The log of `steps` with `exceptions`, and the end.
fn log(exceptions: Vec<Exception>, steps: Vec<Step>) -> (End, Vec<Word>) {
    let run = Run {
        exceptions,
        handler: None,
        steps,
        nested: Vec::new(),
        frames: false,
    };
    match run.claim() {
        Claimed::Log(end, log, None) => (end, log),
        claim => panic!("{claim:?}"),
    }
}

/// The marks of the entries, 0x100 with the exception's number, and of the steps, in their order.
fn marks(log: &[Word]) -> Vec<u32> {
    let of = |w: &Word| match w {
        Word::Is(v) if (2..0x200).contains(v) && *v != 0xF => Some(*v),
        _ => None,
    };
    log.iter().filter_map(of).collect()
}

/// PRIMASK boosts to 0 and FAULTMASK to -1, so that neither lets an exception of priority 0 preempt, and with no mask one
/// of the lowest priority, 0xFF, does [DDI0553 rB.z §E2.1.128 p.1978-1979, §B3.13 p.93].
#[test]
fn a_mask_holds_priority_0_and_no_mask_holds_none() {
    let pendsv = 0x100 + PENDSV;
    for (mask, priority, order) in [
        (Mask::Primask, 0, [2, pendsv, 3]),
        (Mask::Faultmask, 0, [2, pendsv, 3]),
        (Mask::None, 0xFF, [pendsv, 2, 3]),
    ] {
        let e = at(PENDSV, priority);
        let steps = vec![
            Step::Set(mask),
            Step::Pend(vec![e]),
            Step::Mark(2),
            Step::Lift(mask),
            Step::Mark(3),
        ];
        assert_eq!(marks(&log(vec![e], steps).1), order, "{mask:?}");
    }
}

/// A priority that changes while its exception pends decides the order [§B3.13 p.95].
#[test]
fn a_pending_exception_is_taken_by_its_new_priority() {
    let (first, second) = (at(PENDSV, 0x40), at(SYSTICK, 0x80));
    let steps = vec![
        Step::Set(Mask::Primask),
        Step::Pend(vec![first, second]),
        Step::Priorities(vec![at(PENDSV, 0xC0)]),
        Step::Lift(Mask::Primask),
    ];
    let order = marks(&log(vec![first, second], steps).1);
    assert_eq!(order, [0x100 + SYSTICK, 0x100 + PENDSV]);
}

/// Interrupt 0 is exception 16 [§B3.9 p.80]: pending, it shows as ISRPENDING, bit 22 of ICSR, with its number in
/// VECTPENDING [§D1.2.126 p.1678-1679].
#[test]
fn interrupt_0_pends_as_an_interrupt() {
    let first = at(16, 0x40);
    let steps = vec![
        Step::Set(Mask::Primask),
        Step::Pend(vec![first]),
        Step::Icsr,
    ];
    let (_, log) = log(vec![first], steps);
    assert_eq!(log[1], Word::InThread(1 << 22 | 16 << 12));
}

/// The event register is clear after a reset, so the first WFE sleeps [§B2.1 RCXMT p.63].
#[test]
fn a_wfe_first_in_a_program_sleeps() {
    assert_eq!(log(Vec::new(), vec![Step::Wfe]).0, End::Sleep);
}

// ---- the sweep ----

/// The programs of the three blocks' sweep.
fn swept() -> Vec<Case> {
    ["sweep-scb", "sweep-nvic", "sweep-systick"]
        .into_iter()
        .flat_map(of)
        .collect()
}

/// A set and a clear bit of `ICSR` in one store toggle the pending state, as the board does
/// (specs/planned/interrupts/spikes/board-programs.md at f1260dc14, "The options and the accesses").
#[test]
fn a_set_and_a_clear_bit_together_toggle() {
    let mut targets = Target::all().into_iter();
    let icsr = targets.find(|t| t.name() == "ICSR").expect("ICSR is built");
    let word = Place {
        bytes: 4,
        offset: 0,
    };
    let (set, clear) = (1 << 28, 1 << 27);
    assert_eq!(icsr.stored(0, word, set | clear), set);
    assert_eq!(icsr.stored(set, word, set | clear), 0);
}

/// A load of `ICSR` is claimed but for the bits that are UNKNOWN in its mode [DDI0553 rB.z §D1.2.126 p.1678-1679]: none
/// is claimed whole.
#[test]
fn no_load_of_icsr_is_claimed_whole() {
    let programs = swept();
    for name in ["icsr-fields", "icsr-thread", "icsr-handler"] {
        let case = programs.iter().find(|c| c.name == name).expect(name);
        let Claimed::Log(_, log, None) = &case.claim else {
            panic!("{name}: {:?}", case.claim);
        };
        let whole = log.iter().filter(|w| matches!(w, Word::Is(_)));
        assert_eq!(whole.count(), 0, "{name}: {log:?}");
    }
}

// ---- the statements that a program names ----

/// Whether `case` names `label`.
fn names(case: &Case, label: &str) -> bool {
    case.shows.contains(&label)
}

/// The barriers' statements show where nothing masks the exception, in Thread mode; those of two pending exceptions,
/// with two.
#[test]
fn a_program_of_the_due_decision_names_what_it_shows() {
    for (row, case) in due_rows().iter().zip(of("due")) {
        let open = MASKS[row[2]].1 == Mask::None && MODES[row[3]].1.is_none();
        for label in ["RQXWD", "RBMLS", "RWQQB"] {
            assert_eq!(names(&case, label), open, "{}: {label}", case.name);
        }
        let two = SECONDS[row[1]].1.is_some();
        let shown = names(&case, "RCQRV") || names(&case, "RCJDM");
        assert_eq!(shown, two, "{}", case.name);
    }
}

/// The example of INCDS [§B3.13 p.95]: the second preempts the first, and the third waits for it.
#[test]
fn a_sequence_names_the_manual_s_example_where_it_is_one() {
    let cases = of("deep");
    assert_eq!(cases.len(), 54);
    for case in cases {
        let mut parts = case.name.split('-');
        let nested = parts.next() == Some("nested");
        let of = |hex| u8::from_str_radix(hex, 16).expect("a priority");
        let [a, b, c] = parts.map(of).collect::<Vec<u8>>()[..] else {
            panic!("{}: not three priorities", case.name);
        };
        let example = nested && b < a && a < c;
        assert_eq!(names(&case, "INCDS"), example, "{}", case.name);
    }
}

/// The unprivileged accesses, each a bus fault, name its statements, and the fields' programs those of the fields.
#[test]
fn a_program_of_the_sweep_names_what_it_shows() {
    for case in swept() {
        let faults = match &case.claim {
            Claimed::Log(_, _, faults) => faults.map_or(0, |f| f.cfsr),
            claim => panic!("{claim:?}"),
        };
        for label in ["RRTKK", "RNSWG"] {
            assert_eq!(names(&case, label), faults == 0x8200, "{}", case.name);
        }
        let priorities = ["shpr", "nvic_ipr"]
            .iter()
            .any(|p| case.name.starts_with(p));
        let fields = priorities && case.name.ends_with("-fields");
        assert_eq!(names(&case, "RGGCP"), fields, "{}", case.name);
    }
}

/// An interrupt that its handler disables shows that it can't be active anew, that it stays active, and that it runs
/// once.
#[test]
fn a_disabled_interrupt_names_its_statements() {
    let disabled = of("active").into_iter();
    let disabled: Vec<Case> = disabled
        .filter(|c| c.name.starts_with("disabled-"))
        .collect();
    assert_eq!(disabled.len(), 3);
    for case in disabled {
        for label in ["IBLWR", "ICTFJ", "RRKCQ"] {
            assert!(names(&case, label), "{}: {label}", case.name);
        }
    }
}

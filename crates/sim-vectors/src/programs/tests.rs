//! The committed programs against the plan, the rules, the shared files, and the board's results; and the commands.

use super::case::Claimed;
use super::cli::{dispatch, entries, expect, inputs};
use super::plan::{PROGRAMS, groups};
use super::registers::{REGISTERS, block, built};
use super::rules::{HANDLERS, INTERRUPTS, check};
use crate::format::programs::{
    Bank, End, Expected, ExpectedFile, LINE, LeftOut, Need, Outcome, Recorded, ResultFile, Run,
    SCS, SYSTEM, hash, start,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// The committed programs.
fn committed() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/programs")
}

/// The text of the committed file `name`.
fn text(name: &str) -> String {
    std::fs::read_to_string(committed().join(name)).expect(name)
}

/// The output of `./x vectors programs ARGS`, or its error.
fn run(args: &str) -> Result<String, String> {
    let args: Vec<String> = args.split_whitespace().map(String::from).collect();
    let mut out = Vec::new();
    let code = dispatch(&args, &mut out)?;
    assert_eq!(code, 0);
    Ok(String::from_utf8(out).expect("the output is utf-8"))
}

/// The groups' directories are the plan's, and each holds the plan's programs, which keep the rules and need what the
/// plan says.
#[test]
fn every_input_is_a_program_of_the_plan() {
    let dirs: BTreeSet<String> = entries(&committed().join("inputs"))
        .expect("the directory is read")
        .into_iter()
        .collect();
    let plan: BTreeSet<String> = groups().into_iter().map(String::from).collect();
    assert_eq!(dirs, plan);
    for group in groups() {
        inputs(&committed(), group).expect(group);
    }
}

/// The self-test's programs keep the rules too.
#[test]
fn the_selftests_programs_keep_the_rules() {
    let names = entries(&committed().join("selftest")).expect("the directory is read");
    let expected = ["fp.s", "lockup.s", "pendsv.s", "sleep.s", "unexpected.s"];
    assert_eq!(names, expected);
    for name in names {
        check(&text(&format!("selftest/{name}"))).expect(&name);
    }
}

/// Every program names a statement of the manual, a label of a rule or of information; one alone has no claim, and that
/// one alone leaves the stack window.
#[test]
fn every_program_names_a_statement_and_has_its_claim() {
    let mut open = Vec::new();
    for p in &PROGRAMS {
        let id = format!("{}/{}", p.group, p.name);
        let label = |l: &&str| {
            l.len() == 5 && l.starts_with(['R', 'I']) && l.bytes().all(|b| b.is_ascii_uppercase())
        };
        assert!(!p.shows.is_empty() && p.shows.iter().all(label), "{id}");
        let facts = check(&text(&format!("inputs/{id}.s"))).expect(&id);
        assert_eq!(facts.leaves_stack, p.leaves_stack, "{id}");
        if p.claim == Claimed::Open {
            open.push(id);
        }
    }
    assert_eq!(open, ["frame/svc"]);
}

/// The names and values that a shared file gives by `.equ`.
fn equates(common: &str) -> BTreeMap<&str, u32> {
    let lines = common
        .lines()
        .filter_map(|l| l.trim().strip_prefix(".equ "));
    lines
        .map(|l| {
            let (name, value) = l.split_once(", 0x").expect(l);
            (name, u32::from_str_radix(value, 16).expect(l))
        })
        .collect()
}

/// The shared files' names of registers are the table's, each its offset from the System Control Space's base, the FPU's
/// in `fp.inc`; the line is the format's; and `fp.inc`'s page lies in the data window, behind the log and before the
/// counter.
#[test]
fn the_shared_files_registers_are_the_tables() {
    let common = text("common.inc");
    let mut names = equates(&common);
    assert_eq!(names.remove("LINE_REGISTER"), Some(LINE));
    assert_eq!(
        names.remove("STACK_WINDOW"),
        Some(crate::format::layout::STACK)
    );
    assert_eq!(names.remove("COUNTER"), Some(0x2001_A000));
    let fp = text("fp.inc");
    let mut of_fpu = equates(&fp);
    assert_eq!(of_fpu.remove("FP_PAGE"), Some(0x2001_9000));
    assert_eq!(of_fpu.remove("THREADS"), Some(0x2001_9F00));
    assert_eq!(of_fpu.len(), 7);
    names.append(&mut of_fpu);
    let table: BTreeMap<String, u32> = REGISTERS
        .iter()
        .flat_map(|r| r.bank.registers())
        .map(|(name, addr)| (name, addr - SCS))
        .collect();
    let names: BTreeMap<String, u32> = names.iter().map(|(n, a)| ((*n).into(), *a)).collect();
    assert_eq!(names, table);
}

/// A built register that an outcome holds is the same there: its address, its count, and its start.
#[test]
fn the_tables_registers_are_the_outcomes() {
    let find = |name: &str| SYSTEM.iter().find(|b| b.name == name);
    let shared: Vec<&Bank> = REGISTERS
        .iter()
        .filter_map(|r| find(r.bank.name).inspect(|b| assert_eq!(**b, r.bank)))
        .collect();
    assert_eq!(shared.len(), 13);
    assert_eq!(block("NVIC_ICPR3"), block("NVIC_IPR31"));
    assert_eq!(block("NVIC_IPR32"), None);
    let made = built("ICSR", 0xE000_ED04, 1, Need::Scb);
    assert_eq!(Some(&made.bank), find("ICSR"));
    assert_eq!(block("ICSR"), Some(made.block));
}

/// `link.ld` gives each handler's name its default, and no other name.
#[test]
fn the_linkers_names_are_the_handlers() {
    let link = text("link.ld");
    let provided: Vec<&str> = link
        .lines()
        .filter_map(|l| {
            l.strip_prefix("PROVIDE(")?
                .strip_suffix(" = unexpected | 1);")
        })
        .collect();
    let interrupts = (0..INTERRUPTS).map(|n| format!("h_irq{n}"));
    let all: Vec<String> = HANDLERS
        .map(String::from)
        .into_iter()
        .chain(interrupts)
        .collect();
    assert_eq!(provided, all);
    assert_eq!(link.matches("PROVIDE").count(), all.len());
}

/// The instructions of the macro `name` of `common`, its calls of other macros among them.
fn body<'t>(common: &'t str, name: &str) -> Vec<&'t str> {
    let head = |l: &&str| l.split_whitespace().take(2).eq([".macro", name]);
    let lines = common
        .lines()
        .map(str::trim)
        .skip_while(|l| !head(l))
        .skip(1);
    lines.take_while(|l| *l != ".endm").collect()
}

/// Each macro whose effect needs a barrier holds it, the line's with its read back, and none has a literal pool.
#[test]
fn the_macros_hold_the_barriers() {
    let common = text("common.inc");
    assert_eq!(
        body(&common, "STORE"),
        ["VALUE r2, \\value", "str r2, [r11, #\\name]", "dsb", "isb"]
    );
    let line = body(&common, "LINE");
    assert_eq!(line[2..], ["str r2, [r3]", "ldr r2, [r3]", "dsb", "isb"]);
    for name in ["UNMASK", "SPECIAL"] {
        assert_eq!(body(&common, name).last(), Some(&"isb"), "{name}");
    }
    assert_eq!(body(&common, "LOG"), ["str \\reg, [r10], #4"]);
    assert_eq!(body(&common, "CLEAR_EVENT"), ["sev", "wfe"]);
    // CLKSOURCE kept, COUNTFLAG cleared with the count, and PENDSTCLR.
    let stop = [
        "STORE SYST_CSR, 1 << 2",
        "STORE SYST_CVR, 0",
        "STORE ICSR, 1 << 25",
    ];
    assert_eq!(body(&common, "STOP_TIMER"), stop);
    assert!(common.lines().all(|l| !l.contains(", =")), "a literal");
}

/// No file of the results or the expected outcomes is another's than a group's.
#[test]
fn the_results_and_the_expected_outcomes_are_the_groups() {
    let mut files: Vec<String> = groups().iter().map(|g| format!("{g}.txt")).collect();
    files.sort();
    for dir in ["results", "expected"] {
        assert_eq!(entries(&committed().join(dir)), Ok(files.clone()), "{dir}");
    }
}

/// Each expected line of `group` is what `expect` gives from the results: the program's hash is its input's, its outcome
/// holds its claim, and it has the plan's needs.
fn check_expected(group: &str) {
    let expected = expect(&committed(), group).expect(group);
    let committed = text(&format!("expected/{group}.txt"));
    assert_eq!(ExpectedFile::parse(&committed), Ok(expected), "{group}");
}

/// A test per group: `the_expected_outcomes_are_current_and_hold_their_claims::due`.
mod the_expected_outcomes_are_current_and_hold_their_claims {
    use super::check_expected;

    sim_test_support::test_each!(check_expected; [
        pend = "pend",
        preempt = "preempt",
        order = "order",
        enable = "enable",
        line = "line",
        wfi = "wfi",
        wfe = "wfe",
        event = "event",
        wraps = "wraps",
        reload0 = "reload0",
        cvr_write = "cvr-write",
        faultmask = "faultmask",
        frame = "frame",
        unframe = "unframe",
        sweep_scb = "sweep-scb",
        sweep_nvic = "sweep-nvic",
        sweep_systick = "sweep-systick",
        unprivileged = "unprivileged",
        due = "due",
        wake = "wake",
        interrupts = "interrupts",
        levels = "levels",
        deep = "deep",
        ticks = "ticks",
        active = "active",
        sweep_fp = "sweep-fp",
        fp_access = "fp-access",
        fp_entry = "fp-entry",
        fp_lazy = "fp-lazy",
        fp_return = "fp-return",
        fp_chain = "fp-chain",
        fp_switch = "fp-switch",
        fp_choices = "fp-choices",
    ]);
}

/// A new, empty root under target/ for the calling test, with the shared files and the group `wfi`.
fn scratch() -> PathBuf {
    let test = std::thread::current();
    let name = test
        .name()
        .expect("the test thread has a name")
        .replace("::", "-");
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/sim-vectors-tests")
        .join(format!("{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("inputs/wfi")).expect("the directory is created");
    for file in [
        "common.inc",
        "link.ld",
        "inputs/wfi/asleep.s",
        "inputs/wfi/masked.s",
        "inputs/wfi/systick.s",
    ] {
        std::fs::write(root.join(file), text(file)).expect("the file is written");
    }
    root
}

/// The result of the program `name` of `wfi` under `root`: the end `end`, and `marks`, a byte each, as its log.
fn result(root: &Path, name: &str, end: End, marks: &[u8]) -> Run {
    let table = [0x2001_D000_u32, 0x2000_0239];
    let image: Vec<u8> = table.iter().flat_map(|w| w.to_le_bytes()).collect();
    let start = start(&image).expect("the image has a table");
    let bytes = |f: &str| std::fs::read(root.join(f)).expect(f);
    let words = marks.iter().map(|m| format!("{m:02x}000000"));
    let data: Vec<u8> = words
        .flat_map(|w| crate::format::from_hex(&w).expect("a word's bytes"))
        .collect();
    let zero = Outcome::parse("sleep||", &start).expect("the fields parse");
    let mut state = zero.state().clone();
    state.regs[10] += u32::try_from(data.len()).expect("a short log");
    Run {
        name: name.into(),
        hash: hash(
            &bytes(&format!("inputs/wfi/{name}.s")),
            &bytes("common.inc"),
            &bytes("link.ld"),
        ),
        image,
        outcome: Outcome::new(end, &state, &data, &|a| zero.system()[&a]),
    }
}

/// Writes the results `results` of `wfi` under `root`.
fn write_results(root: &Path, results: Vec<Run>) {
    let file = ResultFile {
        group: "wfi".into(),
        idcode: 1,
        results: results
            .into_iter()
            .map(|run| Recorded {
                run,
                left_out: LeftOut::new(&[], 0),
            })
            .collect(),
    };
    std::fs::create_dir_all(root.join("results")).expect("the directory is created");
    let text = file.to_text().expect("the results render");
    std::fs::write(root.join("results/wfi.txt"), text).expect("the results are written");
}

/// The results of `wfi` that hold the claims.
fn right(root: &Path) -> Vec<Run> {
    vec![
        result(root, "asleep", End::Sleep, &[1]),
        result(root, "masked", End::Bkpt(0), &[1, 2, 0x14, 3]),
        result(root, "systick", End::Bkpt(0), &[1, 0x15, 2]),
    ]
}

/// `expect` writes the expected file of a group from its results, with the plan's needs.
#[test]
fn expect_writes_the_expected_outcomes() {
    let root = scratch();
    write_results(&root, right(&root));
    let out = run(&format!("expect --group wfi --root {}", root.display())).expect("it writes");
    assert!(out.starts_with("expect wfi: 3 programs -> "), "{out}");
    let text = std::fs::read_to_string(root.join("expected/wfi.txt")).expect("the file is there");
    let lines = ExpectedFile::parse(&text).expect("the file parses").lines;
    let runs: Vec<Run> = lines.iter().map(|e: &Expected| e.run.clone()).collect();
    assert_eq!(runs, right(&root));
    assert_eq!(lines[1].needs.len(), 2);
}

/// `expect` fails for results that are missing, that aren't results, that are another input's, or that don't hold their
/// claim, and names the program; and for a shared file or an input that is missing.
#[test]
fn expect_fails_without_a_current_result_that_holds() {
    let root = scratch();
    let fails = |why: &str| {
        let e = run(&format!("expect --group wfi --root {}", root.display()));
        let e = e.expect_err(why);
        assert!(e.contains(why), "{e}");
    };
    fails("results/wfi.txt: ");
    std::fs::create_dir_all(root.join("results")).expect("the directory is created");
    std::fs::write(root.join("results/wfi.txt"), "x\n").expect("the file is written");
    fails("not a header of results");
    let mut stale = right(&root);
    stale[1].hash ^= 1;
    write_results(&root, stale);
    fails("wfi/masked: no current result");
    write_results(&root, right(&root).split_off(1));
    fails("wfi/asleep: no current result");
    let mut wrong = right(&root);
    wrong[2] = result(&root, "systick", End::Bkpt(0), &[1, 2, 0x15]);
    write_results(&root, wrong);
    fails("wfi/systick: not its claim: word 1 of the log 2, not Is(15)");
    write_results(&root, right(&root));
    for file in ["inputs/wfi/masked.s", "link.ld", "common.inc"] {
        std::fs::remove_file(root.join(file)).expect("the file is removed");
        fails(file);
    }
}

/// `expect` fails where it can't write.
#[test]
fn expect_fails_where_it_cant_write() {
    let root = scratch();
    write_results(&root, right(&root));
    std::fs::write(root.join("expected"), "").expect("the file is written");
    let e = run(&format!("expect --group wfi --root {}", root.display()));
    assert!(
        e.expect_err("a file is in the way")
            .contains("expected/wfi.txt")
    );
}

/// `inputs` fails for a program that the plan doesn't name, one that is missing, one that breaks a rule, and one that
/// needs another block than the plan says.
#[test]
fn inputs_fails_for_a_program_that_isnt_the_plans() {
    let root = scratch();
    let command = format!("inputs --group wfi --root {}", root.display());
    assert_eq!(run(&command), Ok("inputs wfi: 3 programs\n".into()));
    let path = root.join("inputs/wfi/masked.s");
    let kept = std::fs::read_to_string(&path).expect("the program is read");
    let fails = |text: &str, why: &str| {
        std::fs::write(&path, text).expect("the program is written");
        let e = run(&command).expect_err(why);
        assert!(e.contains(why), "{e}");
    };
    fails(
        &kept.replace("wfi", "nop"),
        "wfi/masked: line 7: nop : not a line",
    );
    let moved = kept.replace("cpsid i", "PSP_AT ICSR");
    fails(&moved, "wfi/masked: a stack out of its window");
    let needs = "wfi/masked: the plan has the needs scb,sleep, its text scb";
    fails(&kept.replace("    wfi\n", ""), needs);
    std::fs::remove_file(&path).expect("the program is removed");
    assert!(run(&command).is_err_and(|e| e.contains("masked.s: ")));
    std::fs::write(root.join("inputs/wfi/more.s"), &kept).expect("the program is written");
    let more = run(&command).expect_err("a program that the plan doesn't name");
    assert_eq!(more, "wfi/more.s: no program of the plan");
    std::fs::remove_dir_all(root.join("inputs")).expect("the inputs are removed");
    assert!(run(&command).is_err_and(|e| e.contains("inputs/wfi: ")));
}

/// `list` names each program with its needs and its statements; a group is a name, several, or all.
#[test]
fn list_names_the_programs() {
    let all = run("list").expect("the list");
    assert_eq!(
        all.lines().count(),
        groups()
            .into_iter()
            .map(|g| super::case::of(g).len())
            .sum::<usize>()
    );
    assert_eq!(run("list --group all"), Ok(all));
    let some = run("list --group order,enable").expect("the list");
    let first = "order/priority-number: needs scb,nvic, shows RCQRV, RFKXX";
    assert_eq!(some.lines().next(), Some(first));
    assert_eq!(some.lines().count(), 3);
}

/// An output that takes no line.
struct Closed;

impl std::io::Write for Closed {
    fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
        Err(std::io::Error::other("closed"))
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Each command fails where its output does.
#[test]
fn a_closed_output_fails_each_command() {
    let root = scratch();
    write_results(&root, right(&root));
    for cmd in ["list", "inputs", "expect"] {
        let args = format!("{cmd} --group wfi --root {}", root.display());
        let args: Vec<String> = args.split_whitespace().map(String::from).collect();
        assert_eq!(dispatch(&args, &mut Closed), Err("closed".into()), "{cmd}");
    }
}

/// Another command, option, or group is an error, through the binary's command line too.
#[test]
fn another_command_is_an_error() {
    for (args, why) in [
        ("", "usage: "),
        ("record", "usage: "),
        ("list --group", "not an option and its value: --group"),
        (
            "list --class all",
            "not an option and its value: --class all",
        ),
        ("list --group order,none", "unknown group none"),
    ] {
        let mut out = Vec::new();
        let args = format!("programs {args}");
        let args: Vec<String> = args.split_whitespace().map(String::from).collect();
        assert_eq!(crate::cli::run(&args, &mut out), 2, "{args:?}");
        let out = String::from_utf8(out).expect("the output is utf-8");
        assert!(out.contains(why), "{args:?}: {out}");
    }
}

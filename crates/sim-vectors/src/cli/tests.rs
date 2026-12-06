use super::*;
use crate::oracle::{Oracle, OracleError};
use crate::toy::Toy;

/// A new, empty directory under target/ for the scratch `name` of the calling test: one per test, also where tests share
/// a process.
fn scratch(name: &str) -> PathBuf {
    let test = std::thread::current().name().unwrap().to_owned();
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/sim-vectors-tests")
        .join(format!("{}-{test}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cli(args: &str, oracle: &mut MakeOracle<'_>) -> (i32, String) {
    let args: Vec<String> = args.split_whitespace().map(String::from).collect();
    let mut out = Vec::new();
    let code = run(&args, oracle, &mut out);
    (code, String::from_utf8(out).unwrap())
}

/// Toys named after the oracles, agreeing.
#[expect(clippy::unnecessary_wraps, reason = "an oracle maker, which may fail")]
fn toys(name: &str) -> Result<Box<dyn Oracle>, OracleError> {
    let name = ORACLES.into_iter().find(|n| *n == name).unwrap();
    Ok(Box::new(Toy::new(name)))
}

/// A maker that fails: no oracle may be needed.
fn none(name: &str) -> Result<Box<dyn Oracle>, OracleError> {
    Err(OracleError::Io(format!("no {name}")))
}

/// The files under `root`, each with its text, sorted by path.
fn files(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let rel = path.strip_prefix(root).unwrap().display().to_string();
                out.push((rel, std::fs::read_to_string(&path).unwrap()));
            }
        }
    }
    out.sort();
    out
}

/// `inputs` makes no oracle, and gives the same files twice.
#[test]
fn inputs_needs_no_oracle_and_writes_the_same_files_twice() {
    let root = scratch("inputs");
    let r = root.display();
    let (code, out) = cli(&format!("inputs --class adr,clrex --root {r}"), &mut none);
    assert_eq!(code, 0, "{out}");
    assert!(out.starts_with("inputs adr: "), "{out}");
    let first = files(&root);
    let names: Vec<&str> = first.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(names, ["inputs/adr.txt", "inputs/clrex.txt"]);
    assert_eq!(
        cli(&format!("inputs --class adr,clrex --root {r}"), &mut none).0,
        0
    );
    assert_eq!(files(&root), first);
    let file = InputFile::parse(&first[0].1).unwrap();
    assert_eq!(file.class, "ADR");
}

/// Writes the inputs of ADR under `root`, and records them on both oracles' toys.
fn record_both(root: &Path) {
    let r = root.display();
    assert_eq!(
        cli(&format!("inputs --class adr --root {r}"), &mut none).0,
        0
    );
    let recorded: Vec<(i32, String)> = ORACLES
        .iter()
        .map(|oracle| {
            cli(
                &format!("record --oracle {oracle} --class adr --root {r}"),
                &mut toys,
            )
        })
        .collect();
    assert_eq!(recorded[0].0 + recorded[1].0, 0, "{recorded:?}");
    assert!(recorded[0].1.starts_with("record adr [unicorn]: "));
    assert!(recorded[1].1.starts_with("record adr [qemu]: "));
}

/// `record` runs the inputs on the oracle it names and writes its results; `expect` merges them, the same files twice.
#[test]
fn record_and_expect_write_their_files() {
    let root = scratch("steps");
    let r = root.display();
    record_both(&root);
    let (code, out) = cli(&format!("expect --class adr --root {r}"), &mut none);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.starts_with("expect adr: ") && out.ends_with("-unexpected 0\n"),
        "{out}"
    );
    let first = files(&root);
    let names: Vec<&str> = first.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(
        names,
        [
            "disagreements/adr.txt",
            "expected/adr.txt",
            "inputs/adr.txt",
            "results/qemu/adr.txt",
            "results/unicorn/adr.txt"
        ]
    );
    assert_eq!(
        cli(&format!("expect --class adr --root {r}"), &mut none).0,
        0
    );
    assert_eq!(files(&root), first);
    assert!(first[1].1.starts_with("E|ADR|unicorn qemu\n"));
}

/// `expect` fails on a results file that is missing, or whose ids or order aren't the inputs'.
#[test]
fn expect_fails_on_a_missing_or_stale_results_file() {
    let root = scratch("stale");
    let r = root.display();
    assert_eq!(
        cli(&format!("gen --class clrex --root {r}"), &mut toys).0,
        0
    );
    let qemu = root.join("results/qemu/clrex.txt");
    let text = std::fs::read_to_string(&qemu).unwrap();
    let mut lines: Vec<&str> = text.lines().collect();
    lines.swap(1, 2);
    std::fs::write(&qemu, lines.join("\n")).unwrap();
    let (code, out) = cli(&format!("expect --class clrex --root {r}"), &mut none);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("results/qemu/clrex.txt: line 2: "), "{out}");
    std::fs::remove_file(&qemu).unwrap();
    let (code, out) = cli(&format!("expect --class clrex --root {r}"), &mut none);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("results/qemu/clrex.txt: "), "{out}");
    let inputs = root.join("inputs/clrex.txt");
    std::fs::write(&inputs, "I|CLREX|other\n").unwrap();
    let (code, out) = cli(&format!("expect --class clrex --root {r}"), &mut none);
    assert!(
        code == 2 && out.contains("inputs/clrex.txt: not a header"),
        "{out}"
    );
}

/// `expect` fails where the inputs aren't the plan's rows.
#[test]
fn expect_fails_on_inputs_that_arent_the_plans() {
    let root = scratch("plan");
    let r = root.display();
    assert_eq!(
        cli(&format!("gen --class clrex --root {r}"), &mut toys).0,
        0
    );
    let renamed = |path: PathBuf| {
        let text = std::fs::read_to_string(&path).unwrap();
        let first = text
            .lines()
            .nth(1)
            .unwrap()
            .split('|')
            .next()
            .unwrap()
            .to_owned();
        std::fs::write(&path, text.replacen(&first, "T1 renamed", 1)).unwrap();
    };
    renamed(root.join("inputs/clrex.txt"));
    for oracle in ORACLES {
        renamed(root.join(format!("results/{oracle}/clrex.txt")));
    }
    let (code, out) = cli(&format!("expect --class clrex --root {r}"), &mut none);
    assert!(
        code == 2 && out.contains("clrex: T1 renamed: not the plan's row"),
        "{out}"
    );
}

/// `gen` runs the three steps with both oracles, and gives the same files on any number of threads.
#[test]
fn gen_writes_every_file_the_same_on_one_thread_and_four() {
    let (one, four) = (scratch("one"), scratch("four"));
    let classes = "adr,clrex,nop,undefined";
    let (code, out) = cli(
        &format!("gen --class {classes} --root {} --jobs 1", one.display()),
        &mut toys,
    );
    assert_eq!(code, 0, "{out}");
    assert!(
        out.lines().any(|l| l.starts_with("unexpected T16 ")),
        "{out}"
    );
    assert!(out.lines().last().unwrap().starts_with("expect: "), "{out}");
    let (code, _) = cli(
        &format!("gen --class {classes} --root {} --jobs 4", four.display()),
        &mut toys,
    );
    assert_eq!(code, 0);
    let files_one = files(&one);
    assert_eq!(files_one.len(), 4 * 5);
    assert_eq!(files(&four), files_one);
}

/// `record` and `gen` fail with an oracle that fails, naming the case; `record` needs an oracle of [`ORACLES`] and its
/// inputs.
#[test]
fn record_needs_its_oracle_and_its_inputs() {
    let root = scratch("record");
    let r = root.display();
    let (code, out) = cli(&format!("record --class adr --root {r}"), &mut toys);
    assert!(code == 2 && out.contains("record needs --oracle"), "{out}");
    let (code, out) = cli(
        &format!("record --oracle hw --class adr --root {r}"),
        &mut toys,
    );
    assert!(
        code == 2 && out.contains("unknown oracle hw (one of unicorn, qemu)"),
        "{out}"
    );
    let (code, out) = cli(
        &format!("record --oracle qemu --class adr --root {r}"),
        &mut toys,
    );
    assert!(code == 2 && out.contains("inputs/adr.txt: "), "{out}");
    assert_eq!(
        cli(&format!("inputs --class adr --root {r}"), &mut none).0,
        0
    );
    let (code, out) = cli(
        &format!("record --oracle qemu --class adr --root {r}"),
        &mut none,
    );
    assert!(
        code == 2 && out.contains("adr: oracle I/O: no qemu"),
        "{out}"
    );
    let mut failing = |name: &str| -> Result<Box<dyn Oracle>, OracleError> {
        let mut toy = Toy::new(if name == "qemu" { "qemu" } else { "unicorn" });
        toy.fail_at = 2;
        Ok(Box::new(toy))
    };
    let (code, out) = cli(&format!("gen --class adr --root {r}/gen"), &mut failing);
    assert!(
        code == 2 && out.contains("adr: oracle engine: T1 "),
        "{out}"
    );
    assert!(!root.join("gen").exists(), "no file after a failure");
}

/// Toys named after the oracles, QEMU's with a quirk: a disagreement where R1 is odd and N set.
#[expect(clippy::unnecessary_wraps, reason = "an oracle maker, which may fail")]
fn quirky(name: &str) -> Result<Box<dyn Oracle>, OracleError> {
    let mut toy = Toy::new(if name == "qemu" { "qemu" } else { "unicorn" });
    toy.quirk = name == "qemu";
    Ok(Box::new(toy))
}

/// `gen` prints a class's disagreements by encoding, the pairs left with their reasons, and those no row can show.
#[test]
fn gen_prints_the_disagreements_and_the_pairs_left() {
    let root = scratch("quirk");
    let (code, out) = cli(
        &format!("gen --class udiv --root {}", root.display()),
        &mut quirky,
    );
    assert_eq!(code, 0, "{out}");
    assert!(out.contains(", disagreements [T1:"), "{out}");
    assert!(out.lines().any(|l| l.starts_with("left udiv T1 ")), "{out}");
    assert!(
        out.lines().any(|l| l.starts_with("never udiv T1: ")),
        "{out}"
    );
}

/// The six counts of an `expect` line: the cases, the expected outcomes, and each reason's, in their order.
fn counts(line: &str) -> Vec<usize> {
    let (_, rest) = line.split_once(": ").unwrap();
    let parts = rest.split(", ").take(6);
    let number = |part: &str| -> usize {
        let digits = part
            .split(' ')
            .find(|w| w.bytes().all(|b| b.is_ascii_digit()));
        digits.unwrap().parse().unwrap()
    };
    parts.map(number).collect()
}

/// `expect`'s last line holds the sums of its classes' lines: the cases, the expected outcomes, and each reason's.
#[test]
fn expects_totals_are_the_sums_of_its_classes() {
    let root = scratch("totals");
    let r = root.display();
    let (code, out) = cli(&format!("gen --class udiv,clz --root {r}"), &mut quirky);
    assert_eq!(code, 0, "{out}");
    let classes: Vec<Vec<usize>> = out
        .lines()
        .filter(|l| l.starts_with("expect udiv: ") || l.starts_with("expect clz: "))
        .map(counts)
        .collect();
    assert_eq!(classes.len(), 2, "{out}");
    let sums: Vec<usize> = (0..6).map(|k| classes[0][k] + classes[1][k]).collect();
    let last = counts(out.lines().last().unwrap());
    assert_eq!(last, sums, "{out}");
    assert!(
        classes.iter().all(|c| c[0] > 0 && c[1] > 0) && sums[2] > 0,
        "{out}"
    );
}

/// `gen` writes nothing it can't: a directory of the root that is a file is a host error, at each kind of file.
#[test]
fn gen_fails_where_a_file_cant_be_written() {
    for blocked in ["inputs", "results", "expected", "disagreements"] {
        let root = scratch(blocked);
        std::fs::write(root.join(blocked), "a file, not a directory").unwrap();
        let (code, out) = cli(
            &format!("gen --class adr --root {}", root.display()),
            &mut toys,
        );
        assert!(
            code == 2 && out.contains(&format!("{blocked}/")),
            "{blocked}: {out}"
        );
    }
}

#[test]
fn list_names_every_class_with_its_encodings() {
    let (code, out) = cli("list", &mut none);
    assert_eq!(code, 0);
    assert!(out.contains("adr: ADR, 3 encodings\n"), "{out}");
    assert!(out.contains("undefined: undefined, 2 encodings\n"), "{out}");
    assert_eq!(out.lines().count(), Class::all().len());
}

/// An oracle that gives each conformance case its outcome, but from the case `wrong` on.
struct Conforming {
    wrong: usize,
    steps: usize,
}

impl Oracle for Conforming {
    fn name(&self) -> &'static str {
        "conforming"
    }

    fn step(
        &mut self,
        initial: &crate::format::State,
        insn: crate::format::Insn,
    ) -> Result<crate::format::Outcome, OracleError> {
        let case = crate::conformance::cases().swap_remove(self.steps);
        assert_eq!((initial, insn), (&case.initial, case.insn), "{}", case.name);
        self.steps += 1;
        if self.steps > self.wrong {
            return Err(OracleError::Engine("wrong".into()));
        }
        Ok(case.expect)
    }
}

/// Every oracle's cases, the failures named with their oracle: none is OK, one fails, an oracle that doesn't start and a
/// failed write are host errors.
#[test]
fn conformance_runs_the_cases_on_every_oracle() {
    let cases = crate::conformance::cases().len();
    let oracles = |wrong| {
        move |name: &str| -> Result<Box<dyn Oracle>, OracleError> {
            let wrong = if name == "qemu" { wrong } else { cases };
            Ok(Box::new(Conforming { wrong, steps: 0 }))
        }
    };
    let (code, out) = cli("conformance", &mut oracles(cases));
    assert_eq!((code, out.as_str()), (0, "OK conformance: 0 failures\n"));
    let (code, out) = cli("conformance", &mut oracles(cases - 1));
    assert_eq!(code, 1, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    assert!(lines[0].starts_with("FAIL conformance [qemu]: "), "{out}");
    assert_eq!(lines[1], "FAIL conformance: 1 failures");
    let (code, out) = cli("conformance", &mut none);
    assert_eq!((code, out.contains("no unicorn")), (2, true), "{out}");
    let failed = with_failed_writes(&|_| "conformance".into(), &mut oracles(cases - 1), 2);
    assert_eq!(failed, [2; 2]);
    // No failure: the verdict's line alone.
    let verdict = with_failed_writes(&|_| "conformance".into(), &mut oracles(cases), 1);
    assert_eq!(verdict, [2]);
}

#[test]
fn usage_and_host_errors_exit_2() {
    for (args, message) in [
        ("", "usage: "),
        ("frobnicate", "usage: "),
        ("gen --class", "--class needs a value"),
        ("gen --frob 1", "unknown option --frob"),
        ("gen --jobs 0 --class adr", "--jobs: not a number: 0"),
        ("gen", "gen needs --class"),
        ("inputs", "inputs needs --class"),
        ("expect", "expect needs --class"),
        ("record --oracle qemu", "record needs --class"),
        ("inputs --class nosuch", "unknown class nosuch (see `list`)"),
    ] {
        let (code, out) = cli(args, &mut none);
        assert_eq!(code, 2, "{args}: {out}");
        assert!(
            out.starts_with(&format!("error: {message}")),
            "{args}: {out}"
        );
    }
    let root = scratch("blocked");
    std::fs::write(root.join("inputs"), "a file, not a directory").unwrap();
    let (code, out) = cli(
        &format!("inputs --class adr --root {}", root.display()),
        &mut none,
    );
    assert!(code == 2 && out.contains("inputs/adr.txt: "), "{out}");
}

#[test]
fn all_is_every_class_but_wfi_and_a_list_its_slugs() {
    let all = classes("all").unwrap();
    assert_eq!(all.len(), Class::all().len() - 1);
    assert!(all.iter().all(|c| c.slug() != "wfi"));
    let two = classes("adr,nop").unwrap();
    assert_eq!(
        two,
        [Class::find("adr").unwrap(), Class::find("nop").unwrap()]
    );
}

/// A writer whose write number `at` fails.
struct Failing {
    at: usize,
    writes: usize,
}

impl Write for Failing {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.writes += 1;
        if self.writes == self.at {
            return Err(std::io::Error::other("full"));
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The exit code of `args(at)` where the output's write `at` fails, for each `at` from 1 to `n`.
fn with_failed_writes(
    args: &dyn Fn(usize) -> String,
    oracle: &mut MakeOracle<'_>,
    n: usize,
) -> Vec<i32> {
    (1..=n)
        .map(|at| {
            let args: Vec<String> = args(at).split_whitespace().map(String::from).collect();
            run(&args, oracle, &mut Failing { at, writes: 0 })
        })
        .collect()
}

/// A failed write of the output is a host error: of `list`, `inputs`, `record`, and of each line of `expect`'s.
#[test]
fn a_failed_write_of_the_output_is_a_host_error() {
    assert_eq!(with_failed_writes(&|_| "list".into(), &mut none, 1), [2]);
    let root = scratch("writes");
    let r = root.display();
    let inputs = |at| format!("inputs --class adr --root {r}/{at}");
    assert_eq!(with_failed_writes(&inputs, &mut none, 1), [2]);
    assert_eq!(
        cli(&format!("gen --class undefined --root {r}"), &mut toys).0,
        0
    );
    let record = |_| format!("record --oracle unicorn --class undefined --root {r}");
    assert_eq!(with_failed_writes(&record, &mut toys, 1), [2]);
    // The summary, then the first unexpected undefined word's line.
    let expect = |_| format!("expect --class undefined --root {r}");
    assert_eq!(with_failed_writes(&expect, &mut none, 2), [2, 2]);
    // The totals' line, the last: a class without a line of its own.
    let totals = |_| format!("expect --class adr --root {r}");
    assert_eq!(cli(&format!("gen --class adr --root {r}"), &mut toys).0, 0);
    let (_, out) = cli(&totals(0), &mut none);
    let lines = out.lines().count();
    assert_eq!(
        with_failed_writes(&totals, &mut none, lines * 2)[lines * 2 - 1],
        2
    );
}

#[test]
fn the_threads_are_jobs_else_cargos_else_one() {
    for (variable, jobs) in [
        (None, 1),
        (Some("8"), 8),
        (Some("0"), 1),
        (Some(""), 1),
        (Some("many"), 1),
    ] {
        assert_eq!(default_jobs(variable).get(), jobs, "{variable:?}");
    }
    let parse = |args: &[&str]| {
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        Opts::parse(&args).map(|o| o.jobs.get())
    };
    assert_eq!(parse(&["--jobs", "3"]), Ok(3));
    let cargo = std::env::var("CARGO_BUILD_JOBS").ok();
    assert_eq!(parse(&[]), Ok(default_jobs(cargo.as_deref()).get()));
    for bad in ["0", "x"] {
        let error = parse(&["--jobs", bad]).unwrap_err();
        assert!(error.starts_with("--jobs: not a number: "), "{error}");
    }
}

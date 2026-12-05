use super::*;
use crate::format::Exception;
use crate::oracle::{Access, Oracle, TracingOracle};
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

fn cli(args: &str, oracles: &mut MakeOracles<'_>) -> (i32, String) {
    let args: Vec<String> = args.split_whitespace().map(String::from).collect();
    let mut out = Vec::new();
    let code = run(&args, oracles, &mut out);
    (code, String::from_utf8(out).unwrap())
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "an `Oracles` factory, which may fail"
)]
fn agree() -> Result<Oracles, OracleError> {
    Ok(Oracles::new(Toy::new("a"), Toy::new("b")))
}

/// The toys disagree where R1 is odd and N set.
#[expect(
    clippy::unnecessary_wraps,
    reason = "an `Oracles` factory, which may fail"
)]
fn disagree() -> Result<Oracles, OracleError> {
    let mut quirky = Toy::new("b");
    quirky.quirk = true;
    Ok(Oracles::new(Toy::new("a"), quirky))
}

#[test]
fn check_reports_the_first_vector_an_oracle_no_longer_gives() {
    let root = scratch("drift");
    let r = root.display();
    assert_eq!(cli(&format!("gen --class adr --root {r}"), &mut agree).0, 0);
    let mut drifted = || {
        let mut b = Toy::new("b");
        b.r0 = Some(0xDEAD);
        Ok(Oracles::new(Toy::new("a"), b))
    };
    let (code, out) = cli(&format!("check --root {r}"), &mut drifted);
    assert_eq!(code, 1, "{out}");
    assert_eq!(
        out.lines().filter(|l| l.starts_with("FAIL adr/")).count(),
        1,
        "{out}"
    );
    assert!(out.contains("[b]"), "{out}");
    assert!(
        out.lines().last().unwrap().starts_with("FAIL check: "),
        "{out}"
    );
}

#[test]
fn disagreements_are_recorded_once_and_queued_for_a_capture() {
    let root = scratch("records");
    let r = root.display();
    let (code, out) = cli(
        &format!("gen --class cmp-register --root {r} --records 1"),
        &mut disagree,
    );
    assert_eq!(code, 0, "{out}");
    let records: Vec<_> = std::fs::read_dir(root.join("disagreements"))
        .unwrap()
        .collect();
    assert_ne!(records.len(), 0);
    let queue = std::fs::read_to_string(root.join("hw-capture-queue/cmp-register.jsonl")).unwrap();
    assert_eq!(queue.lines().count(), records.len());
    assert!(
        queue.contains("\"reason\":\"oracles disagree: a vs b\""),
        "{queue}"
    );
    // A second run with another file keeps the records it finds and writes no queue without new ones.
    let again = format!("gen --class cmp-register --root {r} --records 1 --out {r}/other.json");
    std::fs::remove_file(root.join("hw-capture-queue/cmp-register.jsonl")).unwrap();
    let (code, out) = cli(&again, &mut disagree);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("0 new records"), "{out}");
    assert!(!root.join("hw-capture-queue/cmp-register.jsonl").exists());
}

/// Toys that raise `a` and `b` for every instruction, `a` tracing.
fn raising(a: Exception, b: Exception) -> impl FnMut() -> Result<Oracles, OracleError> {
    move || {
        let mut first = Toy::new("a");
        first.raises = Some(a.clone());
        let mut second = Toy::new("b");
        second.raises = Some(b.clone());
        Ok(Oracles::new(first, second))
    }
}

#[test]
fn check_passes_a_rule_set_outcome_and_fails_it_where_the_agreeing_oracle_differs() {
    let root = scratch("ruled");
    let r = root.display();
    let forced = || Exception::Other("forced".into());
    let (code, out) = cli(
        &format!("gen --class bkpt --root {r}"),
        &mut raising(Exception::Bkpt, forced()),
    );
    assert_eq!(code, 0, "{out}");
    let text = std::fs::read_to_string(root.join("thumb/bkpt.txt")).unwrap();
    assert!(text.contains("|!bkpt|BKPT T1: "), "{text}");
    // Once per case: the default 2 records, a queue line each.
    let queue = std::fs::read_to_string(root.join("hw-capture-queue/bkpt.jsonl")).unwrap();
    assert_eq!(queue.lines().count(), 2, "{queue}");
    let (code, out) = cli(
        &format!("check --root {r}"),
        &mut raising(Exception::Bkpt, forced()),
    );
    assert_eq!(code, 0, "{out}");
    for (a, b, failing) in [
        (Exception::UndefInstr, forced(), "[a]"),
        (Exception::Bkpt, Exception::Bkpt, "[b]"),
    ] {
        let (code, out) = cli(&format!("check --root {r}"), &mut raising(a, b));
        assert_eq!(code, 1, "{out}");
        let fails: Vec<&str> = out
            .lines()
            .filter(|l| l.starts_with("FAIL bkpt/"))
            .collect();
        assert_eq!(fails.len(), 1, "{out}");
        assert!(fails[0].contains(failing), "{out}");
    }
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

impl TracingOracle for Conforming {
    fn accesses(&self) -> &[Access] {
        &[]
    }
}

/// Every oracle's cases, the failures named with their oracle: none is OK, one fails, oracles that don't start and a
/// failed write are host errors.
#[test]
fn conformance_runs_the_cases_on_every_oracle() {
    let cases = crate::conformance::cases().len();
    let oracles = |wrong| {
        move || {
            let conforming = |wrong| Conforming { wrong, steps: 0 };
            Ok(Oracles::new(conforming(cases), conforming(wrong)))
        }
    };
    let (code, out) = cli("conformance", &mut oracles(cases));
    assert_eq!((code, out.as_str()), (0, "OK conformance: 0 failures\n"));
    let (code, out) = cli("conformance", &mut oracles(cases - 1));
    assert_eq!(code, 1, "{out}");
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.len(), 2, "{out}");
    let case = "FAIL conformance [conforming]: BX to an even address clears T: Err(";
    assert!(lines[0].starts_with(case), "{out}");
    assert_eq!(lines[1], "FAIL conformance: 1 failures");
    let (code, out) = cli("conformance", &mut || {
        Err(OracleError::Io("no qemu".into()))
    });
    assert_eq!((code, out.contains("no qemu")), (2, true), "{out}");
    // The failure's line, then the verdict's.
    let failed = with_failed_writes(&|_| "conformance".into(), &mut oracles(cases - 1), 4);
    assert_eq!(failed, [2; 4]);
}

#[test]
fn gen_never_overwrites_a_file() {
    let root = scratch("add-only");
    let r = root.display();
    assert_eq!(cli(&format!("gen --class adr --root {r}"), &mut agree).0, 0);
    let (code, out) = cli(&format!("gen --class adr --root {r}"), &mut agree);
    assert_eq!(code, 2);
    assert!(out.contains("exists"), "{out}");
}

#[test]
fn list_names_every_class_with_its_encodings() {
    let (code, out) = cli("list", &mut agree);
    assert_eq!(code, 0);
    assert!(
        out.lines()
            .any(|l| l == "add-immediate: ADD (immediate), 4 encodings"),
        "{out}"
    );
    assert!(
        out.lines()
            .any(|l| l == "undefined: undefined, 2 encodings"),
        "{out}"
    );
    assert_eq!(out.lines().count(), crate::cases::Class::all().len());
}

#[test]
fn usage_and_host_errors_exit_2() {
    let failing = &mut || Err(OracleError::Io("no qemu".into()));
    for (args, says) in [
        ("", "usage"),
        ("frobnicate", "usage"),
        ("gen", "--class"),
        ("gen --class", "needs a value"),
        ("gen --class nope", "unknown class nope"),
        ("gen --class adr --records x", "--records: not a number"),
        ("gen --class adr --bogus 1", "unknown option"),
        ("gen --class adr,sdiv --out f.json", "one class"),
        (
            "gen --class adr --root target/sim-vectors-tests/none",
            "no qemu",
        ),
        (
            "check --root target/sim-vectors-tests/no-such-root",
            "no-such-root",
        ),
    ] {
        let (code, out) = cli(args, failing);
        assert_eq!(code, 2, "{args}: {out}");
        assert!(out.contains(says), "{args}: {out}");
    }
    let root = scratch("host");
    let (code, out) = cli(&format!("check --root {}", root.display()), failing);
    assert_eq!((code, out.contains("thumb")), (2, true), "{out}");
    // With the directory: the oracles that don't start.
    std::fs::create_dir_all(root.join("thumb")).unwrap();
    let (code, out) = cli(&format!("check --root {}", root.display()), failing);
    assert_eq!((code, out.contains("no qemu")), (2, true), "{out}");
}

/// Toys whose first oracle fails at its step `at`.
fn failing_at(at: usize) -> impl FnMut() -> Result<Oracles, OracleError> {
    move || {
        let mut a = Toy::new("a");
        a.fail_at = at;
        Ok(Oracles::new(a, Toy::new("b")))
    }
}

#[test]
fn an_oracle_that_fails_or_a_file_that_cant_be_read_or_written_is_a_host_error() {
    let root = scratch("files");
    let r = root.display();
    let (code, out) = cli(&format!("gen --class adr --root {r}"), &mut failing_at(1));
    assert_eq!((code, out.contains("injected")), (2, true), "{out}");
    // The file's directory is a file.
    std::fs::write(root.join("blocker"), "").unwrap();
    let (code, out) = cli(
        &format!("gen --class adr --root {r} --out {r}/blocker/adr.json"),
        &mut agree,
    );
    assert_eq!((code, out.contains("blocker")), (2, true), "{out}");
    // The records' directory, then the queue's, is a file.
    for blocked in ["disagreements", "hw-capture-queue"] {
        let sub = scratch(&format!("files-{blocked}"));
        std::fs::write(sub.join(blocked), "").unwrap();
        let args = format!("gen --class adr --root {}", sub.display());
        let (code, out) = cli(&args, &mut disagree);
        assert_eq!((code, out.contains(blocked)), (2, true), "{blocked}: {out}");
    }
    // A vector file that is a directory, and an oracle that fails while checking.
    assert_eq!(cli(&format!("gen --class adr --root {r}"), &mut agree).0, 0);
    let (code, out) = cli(&format!("check --root {r}"), &mut failing_at(1));
    assert_eq!((code, out.contains("injected")), (2, true), "{out}");
    std::fs::create_dir_all(root.join("thumb/dir.txt")).unwrap();
    let (code, out) = cli(&format!("check --root {r}"), &mut agree);
    assert_eq!((code, out.contains("dir.txt")), (2, true), "{out}");
}

#[test]
fn all_is_every_class_and_a_list_its_slugs() {
    let all = classes("all").unwrap();
    assert_eq!(all.len(), Class::all().len() - LEFT_OUT.len());
    assert!(all.iter().all(|c| c.slug() != "wfi"));
    assert!(LEFT_OUT.iter().all(|(slug, _)| Class::find(slug).is_some()));
    assert_eq!(
        classes("wfi").unwrap().len(),
        1,
        "a class left out of all is still one's to ask for"
    );
    assert_eq!(classes("adr,sdiv").unwrap().len(), 2);
    assert!(classes("adr,nope").is_err());
}

#[test]
fn gen_lists_the_undefined_words_whose_outcome_isnt_their_own() {
    let root = scratch("unexpected");
    let (code, out) = cli(
        &format!("gen --class undefined --root {}", root.display()),
        &mut agree,
    );
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("unexpected T16 "), "{out}");
}

/// An output whose write number `at` fails.
struct Failing {
    at: usize,
    writes: usize,
}

impl Write for Failing {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.writes += 1;
        if self.writes == self.at {
            Err(std::io::Error::other("full"))
        } else {
            Ok(data.len())
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The exit codes of `args` run with each of the writes 1 to `last` failing; a line is two writes, its text and its
/// end.
fn with_failed_writes(
    args: &dyn Fn(usize) -> String,
    oracles: &mut MakeOracles<'_>,
    last: usize,
) -> Vec<i32> {
    (1..=last)
        .map(|at| {
            let args: Vec<String> = args(at).split_whitespace().map(String::from).collect();
            run(&args, oracles, &mut Failing { at, writes: 0 })
        })
        .collect()
}

#[test]
fn a_failed_write_of_the_output_is_a_host_error() {
    assert_eq!(with_failed_writes(&|_| "list".into(), &mut agree, 1), [2]);
    let root = scratch("writes");
    // The gen line, then the first unexpected undefined word's.
    let generate = |at| format!("gen --class undefined --root {}/{at}", root.display());
    assert_eq!(with_failed_writes(&generate, &mut agree, 3), [2, 2, 2]);
    let r = root.display();
    assert_eq!(cli(&format!("gen --class adr --root {r}"), &mut agree).0, 0);
    let old =
        "{\"format\":2,\"class\":\"x\",\"isa\":\"x\",\"seed\":1,\"oracles\":[],\"tests\":[\n]}\n";
    std::fs::write(root.join("thumb/old.txt"), old).unwrap();
    let mut drifted = || {
        let mut b = Toy::new("b");
        b.r0 = Some(0xDEAD);
        Ok(Oracles::new(Toy::new("a"), b))
    };
    // adr.json's FAIL line and its line, old.json's skip, and the verdict.
    let check = |_| format!("check --root {r}");
    assert_eq!(with_failed_writes(&check, &mut drifted, 7), [2; 7]);
}

#[test]
fn check_counts_the_vectors_of_every_file() {
    let root = scratch("count");
    let r = root.display();
    let (code, out) = cli(&format!("gen --class adr,sdiv --root {r}"), &mut agree);
    assert_eq!(code, 0, "{out}");
    let vectors = |slug: &str| {
        let text = std::fs::read_to_string(root.join(format!("thumb/{slug}.txt"))).unwrap();
        VectorFile::parse(&text).unwrap().tests.len()
    };
    let total = vectors("adr") + vectors("sdiv");
    assert_ne!(total, 0);
    let (_, out) = cli(&format!("check --root {r}"), &mut agree);
    let last = format!("OK check: {total} vectors, 0 failures");
    assert_eq!(out.lines().last(), Some(last.as_str()), "{out}");
}

/// The files below `root`, by path, with their text.
fn files(root: &Path) -> Vec<(String, String)> {
    let mut all = Vec::new();
    for dir in ["thumb", "disagreements", "hw-capture-queue"] {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else {
            continue;
        };
        for path in entries.map(|e| e.unwrap().path()) {
            let name = path.strip_prefix(root).unwrap().display().to_string();
            all.push((name, std::fs::read_to_string(&path).unwrap()));
        }
    }
    all.sort();
    all
}

/// The second class fails in its first step, after the first is done: neither is written, though the first is whole.
#[test]
fn gen_writes_nothing_after_a_failure() {
    let root = scratch("failure");
    let r = root.display();
    let steps = |at| {
        let args = format!("gen --class clrex,adr --root {r} --jobs 1");
        cli(&args, &mut failing_at(at))
    };
    let failed = (1..1000)
        .map(steps)
        .find(|(code, out)| *code != 2 || out.contains("adr: "));
    let (code, out) = failed.unwrap();
    assert_eq!(code, 2);
    assert_eq!(out, "error: adr: oracle engine: injected\n");
    assert_eq!(files(&root), []);
}

/// Not even a file of the classes before the one whose file is there.
#[test]
fn gen_writes_nothing_where_one_classes_file_exists() {
    for (class, existing) in [
        ("adr", "thumb/adr.txt"),
        ("sdiv", "hw-capture-queue/sdiv.jsonl"),
    ] {
        let root = scratch(&format!("exists-{class}"));
        std::fs::create_dir_all(root.join(existing).parent().unwrap()).unwrap();
        std::fs::write(root.join(existing), "old").unwrap();
        let args = format!("gen --class nop,{class} --root {}", root.display());
        let (code, out) = cli(&args, &mut agree);
        assert_eq!((code, out.contains(existing)), (2, true), "{out}");
        assert_eq!(files(&root), [(existing.to_owned(), "old".to_owned())]);
    }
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

/// Toys that raise `a` and `b` for every instruction, or complete it.
fn ruled_toys(a: Option<Exception>, b: Option<Exception>) -> Oracles {
    let mut first = Toy::new("a");
    first.raises = a;
    let mut second = Toy::new("b");
    second.raises = b;
    Oracles::new(first, second)
}

#[test]
fn check_fails_where_either_outcome_of_a_ruled_vector_changes() {
    let cases = [
        (
            "strt",
            Exception::UndefInstr,
            "STRT T1: DDI0553 rB.z §C2.4.224-236",
        ),
        ("stl", Exception::Unaligned, "STL T1: DDI0553 rB.z §B7.6"),
    ];
    for (slug, exception, rule) in cases {
        let root = scratch(&format!("ruled-{slug}"));
        let r = root.display().to_string();
        let config = Config {
            records: 0,
            stop: &AtomicBool::new(false),
        };
        let mut oracles = ruled_toys(None, Some(exception.clone()));
        let class = Class::find(slug).unwrap();
        let g = crate::generate::generate(class, &config, &mut oracles).unwrap();
        let text = g.file.to_text().unwrap();
        write_file(&root.join(format!("thumb/{slug}.txt")), &text).unwrap();
        assert!(text.contains(&format!("|{rule}")), "{text}");
        let check = |a: Option<Exception>, b: Option<Exception>| {
            let mut toys = || Ok(ruled_toys(a.clone(), b.clone()));
            cli(&format!("check --root {r}"), &mut toys)
        };
        let (code, out) = check(None, Some(exception.clone()));
        assert_eq!(code, 0, "{out}");
        for (a, b, failing) in [
            (Some(exception.clone()), Some(exception.clone()), "[a]"),
            (None, Some(Exception::Svc), "[b]"),
            (None, None, "[b]"),
        ] {
            let (code, out) = check(a, b);
            assert_eq!(code, 1, "{out}");
            let fails = out
                .lines()
                .filter(|l| l.starts_with("FAIL ") && l.contains(failing));
            assert_eq!(fails.count(), 1, "{out}");
        }
    }
}

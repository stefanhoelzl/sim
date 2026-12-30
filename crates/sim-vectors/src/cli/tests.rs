use super::*;
use crate::format::{Exception, Final, Outcome, Recorded};

/// A new, empty directory under target/ for the scratch `name` of the calling test: one per test, also where tests share
/// a process.
fn scratch(name: &str) -> PathBuf {
    let test = std::thread::current()
        .name()
        .expect("the test thread has a name")
        .to_owned();
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/sim-vectors-tests")
        .join(format!("{}-{test}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).expect("the directory is created");
    d
}

fn cli(args: &str) -> (i32, String) {
    let args: Vec<String> = args.split_whitespace().map(String::from).collect();
    let mut out = Vec::new();
    let code = run(&args, &mut out);
    (code, String::from_utf8(out).expect("the output is utf-8"))
}

/// The files under `root`, each with its text, sorted by path.
fn files(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(dir).expect("the directory is read") {
            let path = entry.expect("the directory entry is readable").path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let rel = path
                    .strip_prefix(root)
                    .expect("the path is under the root")
                    .display()
                    .to_string();
                out.push((
                    rel,
                    std::fs::read_to_string(&path).expect("the word fits the buffer"),
                ));
            }
        }
    }
    out.sort();
    out
}

/// `inputs` gives the same files twice.
#[test]
fn inputs_writes_the_same_files_twice() {
    let root = scratch("inputs");
    let r = root.display();
    let (code, out) = cli(&format!("inputs --class adr,clrex --root {r}"));
    assert_eq!(code, 0, "{out}");
    assert!(out.starts_with("inputs adr: "), "{out}");
    let first = files(&root);
    let names: Vec<&str> = first.iter().map(|(p, _)| p.as_str()).collect();
    assert_eq!(names, ["inputs/adr.txt", "inputs/clrex.txt"]);
    assert_eq!(cli(&format!("inputs --class adr,clrex --root {r}")).0, 0);
    assert_eq!(files(&root), first);
    let file = InputFile::parse(&first[0].1).expect("the inputs parse");
    assert_eq!(file.class, "ADR");
}

/// The board's results of every input of `slug` under `root`: an exception for each, the first `skip` left out.
fn write_results(root: &Path, slug: &str, skip: usize) {
    let inputs = InputFile::parse(
        &std::fs::read_to_string(root.join(format!("inputs/{slug}.txt")))
            .expect("the file is read"),
    )
    .expect("the inputs parse");
    let results = inputs
        .inputs
        .iter()
        .skip(skip)
        .map(|i| Recorded {
            id: i.id(),
            hash: i.hash().expect("the input hashes"),
            plain: Outcome::Exception(Exception::Bkpt),
            masked: (i.masks() != (0, 0)).then(|| {
                let s = i.state.clone();
                Outcome::Final(Box::new(Final {
                    regs: s.regs.map(|r| r ^ 1),
                    xpsr: s.xpsr,
                    msp: s.msp,
                    psp: s.psp,
                    primask: s.primask,
                    faultmask: s.faultmask,
                    basepri: s.basepri,
                    control: s.control,
                    msplim: s.msplim,
                    psplim: s.psplim,
                    writes: Vec::new(),
                    fp: None,
                }))
            }),
        })
        .collect();
    let file = ResultFile {
        class: inputs.class.clone(),
        results,
    };
    std::fs::create_dir_all(root.join("results")).expect("the directory is created");
    std::fs::write(
        root.join(format!("results/{slug}.txt")),
        file.to_text(&inputs).expect("the file renders"),
    )
    .expect("the results file is written");
}

/// `expect` writes the expected file of each class from the inputs and the board's results, and its lines and totals.
#[test]
fn expect_writes_the_expected_files_from_the_results() {
    let root = scratch("expect");
    let r = root.display();
    assert_eq!(cli(&format!("inputs --class adr,nop --root {r}")).0, 0);
    write_results(&root, "adr", 0);
    write_results(&root, "nop", 0);
    let (code, out) = cli(&format!("expect --class adr,nop --root {r}"));
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("expect adr: ") && out.contains("expect nop: 87 cases, pairs "),
        "{out}"
    );
    assert!(
        out.lines()
            .last()
            .expect("the output has a last line")
            .starts_with("expect: "),
        "{out}"
    );
    let text = std::fs::read_to_string(root.join("expected/nop.txt")).expect("the file is read");
    assert!(text.starts_with("E|NOP|stm32u575\n"), "{text}");
    assert_eq!(text.lines().count(), 88);
}

/// `expect` fails on a missing results file and on an input without a result, which it names.
#[test]
fn expect_fails_on_a_missing_results_file_or_result() {
    let root = scratch("missing");
    let r = root.display();
    assert_eq!(cli(&format!("inputs --class nop --root {r}")).0, 0);
    let (code, out) = cli(&format!("expect --class nop --root {r}"));
    assert!(code == 2 && out.contains("results/nop.txt: "), "{out}");
    write_results(&root, "nop", 1);
    let (code, out) = cli(&format!("expect --class nop --root {r}"));
    assert!(
        code == 2 && out.contains("nop: 1 inputs without a result: T"),
        "{out}"
    );
}

#[test]
fn list_names_every_class_with_its_encodings() {
    let (code, out) = cli("list");
    assert_eq!(code, 0);
    assert!(out.contains("adr: ADR, 3 encodings\n"), "{out}");
    assert!(out.contains("undefined: undefined, 2 encodings\n"), "{out}");
    assert_eq!(out.lines().count(), Class::all().len());
}

/// `--class fp` is every class of the FPU, and an unknown class an error of `list` too.
#[test]
fn list_names_the_fp_classes() {
    let (code, out) = cli("list --class fp");
    assert_eq!(code, 0);
    assert!(out.contains("vadd: VADD, 1 encodings\n"), "{out}");
    let classes = Class::of(crate::tables::Set::Fpu);
    assert_eq!(out.lines().count(), classes.len());
    assert_eq!(cli("list --class fp,nope").0, 2);
}

#[test]
fn usage_and_host_errors_exit_2() {
    for (args, message) in [
        ("", "usage: "),
        ("frobnicate", "usage: "),
        ("record --class adr", "usage: "),
        ("inputs --class", "--class needs a value"),
        ("inputs --frob 1", "unknown option --frob"),
        ("inputs --jobs 0 --class adr", "--jobs: not a number: 0"),
        ("inputs", "inputs needs --class"),
        ("expect", "expect needs --class"),
        ("inputs --class nosuch", "unknown class nosuch (see `list`)"),
    ] {
        let (code, out) = cli(args);
        assert_eq!(code, 2, "{args}: {out}");
        assert!(
            out.starts_with(&format!("error: {message}")),
            "{args}: {out}"
        );
    }
    let root = scratch("blocked");
    std::fs::write(root.join("inputs"), "a file, not a directory").expect("the file is written");
    let (code, out) = cli(&format!("inputs --class adr --root {}", root.display()));
    assert!(code == 2 && out.contains("inputs/adr.txt: "), "{out}");
}

/// `all` is every class, none left out; a list is its slugs.
#[test]
fn all_is_every_class_and_a_list_its_slugs() {
    let all = classes("all").expect("the class list parses");
    assert_eq!(all.len(), Class::all().len());
    assert!(all.iter().any(|c| c.slug() == "wfi"));
    let two = classes("adr,nop").expect("the class list parses");
    assert_eq!(
        two,
        [
            Class::find("adr").expect("the slug names a class"),
            Class::find("nop").expect("the slug names a class")
        ]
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
fn with_failed_writes(args: &dyn Fn(usize) -> String, n: usize) -> Vec<i32> {
    (1..=n)
        .map(|at| {
            let args: Vec<String> = args(at).split_whitespace().map(String::from).collect();
            run(&args, &mut Failing { at, writes: 0 })
        })
        .collect()
}

/// A failed write of the output is a host error: of `list`, `inputs`, and each line of `expect`'s.
#[test]
fn a_failed_write_of_the_output_is_a_host_error() {
    assert_eq!(with_failed_writes(&|_| "list".into(), 1), [2]);
    let root = scratch("writes");
    let r = root.display();
    let inputs = |at| format!("inputs --class adr --root {r}/{at}");
    assert_eq!(with_failed_writes(&inputs, 1), [2]);
    assert_eq!(cli(&format!("inputs --class nop --root {r}")).0, 0);
    write_results(&root, "nop", 0);
    let expect = |_| format!("expect --class nop --root {r}");
    let (_, out) = cli(&expect(0));
    let lines = out.lines().count();
    assert!(
        with_failed_writes(&expect, lines * 2)
            .iter()
            .all(|c| *c == 2)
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
        let error = parse(&["--jobs", bad]).expect_err("a bad jobs value is an error");
        assert!(error.starts_with("--jobs: not a number: "), "{error}");
    }
}

/// `expect` names the pairs no row can show, of a class of one column and of one with pairs left.
#[test]
fn expect_names_the_pairs_no_row_can_show() {
    let root = scratch("never");
    let r = root.display();
    assert_eq!(cli(&format!("inputs --class csdb,lda --root {r}")).0, 0);
    write_results(&root, "csdb", 0);
    write_results(&root, "lda", 0);
    let (code, out) = cli(&format!("expect --class csdb,lda --root {r}"));
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("expect csdb: 41 cases, pairs 2 of 2"), "{out}");
    assert!(out.contains("never lda T1: 2 pairs: "), "{out}");
}

/// `expect` fails on an inputs or a results file that doesn't parse, and on an inputs file without a row of the plan,
/// naming it.
#[test]
fn expect_fails_on_a_file_that_isnt_one_or_a_row_without_its_input() {
    let root = scratch("broken");
    let r = root.display();
    assert_eq!(cli(&format!("inputs --class nop --root {r}")).0, 0);
    let path = root.join("inputs/nop.txt");
    let text = std::fs::read_to_string(&path).expect("the file is read");
    std::fs::create_dir_all(root.join("results")).expect("the directory is created");
    std::fs::write(root.join("results/nop.txt"), "nope\n").expect("the file is written");
    let (code, out) = cli(&format!("expect --class nop --root {r}"));
    assert!(code == 2 && out.contains("results/nop.txt: "), "{out}");
    std::fs::write(&path, "nope\n").expect("the file is written");
    let (code, out) = cli(&format!("expect --class nop --root {r}"));
    assert!(code == 2 && out.contains("inputs/nop.txt: "), "{out}");
    // The last line gone.
    let short = &text[..=text.trim_end().rfind('\n').expect("the text has a newline")];
    std::fs::write(&path, short).expect("the file is written");
    write_results(&root, "nop", 0);
    let (code, out) = cli(&format!("expect --class nop --root {r}"));
    assert!(
        code == 2 && out.contains("no input of the plan's row"),
        "{out}"
    );
}

/// A text the format can't make isn't written: the write fails with the path and why.
#[test]
fn a_text_the_format_cant_make_isnt_written() {
    let path = scratch("text").join("x.txt");
    let e = write_file(&path, Err(FormatError::Text("a|b".into())))
        .expect_err("a text error is an error");
    assert!(
        e.ends_with("x.txt: \"a|b\" has a separator or a line break"),
        "{e}"
    );
    assert!(!path.exists());
}

/// `expect` fails on a missing inputs file and on an expected file it can't write, naming the path.
#[test]
fn expect_fails_on_a_missing_inputs_file_or_an_expected_file_it_cant_write() {
    let root = scratch("unwritable");
    let r = root.display();
    let (code, out) = cli(&format!("expect --class nop --root {r}"));
    assert!(code == 2 && out.contains("inputs/nop.txt: "), "{out}");
    assert_eq!(cli(&format!("inputs --class nop --root {r}")).0, 0);
    write_results(&root, "nop", 0);
    std::fs::create_dir_all(root.join("expected/nop.txt")).expect("the directory is created");
    let (code, out) = cli(&format!("expect --class nop --root {r}"));
    assert!(code == 2 && out.contains("expected/nop.txt: "), "{out}");
}

/// `expect`'s last line holds the sums of its classes: the cases, and the expected lines with the case's own masks.
#[test]
fn expects_totals_are_the_sums_of_its_classes() {
    let root = scratch("totals");
    let r = root.display();
    assert_eq!(cli(&format!("inputs --class adr,nop --root {r}")).0, 0);
    write_results(&root, "adr", 0);
    write_results(&root, "nop", 0);
    let (code, out) = cli(&format!("expect --class adr,nop --root {r}"));
    assert_eq!(code, 0, "{out}");
    let masked: usize = ["adr", "nop"]
        .iter()
        .map(|slug| {
            let text = std::fs::read_to_string(root.join(format!("expected/{slug}.txt")))
                .expect("the file is read");
            text.lines()
                .skip(1)
                .filter(|l| !l.contains("|0 0|"))
                .count()
        })
        .sum();
    assert!(masked > 0, "{out}");
    let total = format!(
        "expect: {} cases, {masked} with the case's own masks",
        272 + 87
    );
    assert_eq!(out.lines().last(), Some(total.as_str()), "{out}");
}

use super::*;
use crate::format::Exception;
use crate::toy::Toy;

/// A new, empty directory under target/ for the test `name`.
fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/sim-vectors-tests")
        .join(format!("{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn cli(args: &str, oracles: &mut Oracles<'_>) -> (i32, String) {
    let args: Vec<String> = args.split_whitespace().map(String::from).collect();
    let mut out = Vec::new();
    let code = run(&args, oracles, &mut out);
    (code, String::from_utf8(out).unwrap())
}

#[expect(
    clippy::unnecessary_wraps,
    reason = "an `Oracles` factory, which may fail"
)]
fn agree() -> Result<Vec<Box<dyn Oracle>>, OracleError> {
    Ok(vec![
        Toy::new("a", true).boxed(),
        Toy::new("b", false).boxed(),
    ])
}

/// The toys disagree where R1 is odd and N set.
#[expect(
    clippy::unnecessary_wraps,
    reason = "an `Oracles` factory, which may fail"
)]
fn disagree() -> Result<Vec<Box<dyn Oracle>>, OracleError> {
    let mut quirky = Toy::new("b", false);
    quirky.quirk = true;
    Ok(vec![Toy::new("a", true).boxed(), quirky.boxed()])
}

#[test]
fn gen_writes_a_file_per_class_that_check_finds_the_oracles_still_give() {
    let root = scratch("round");
    let r = root.display();
    let (code, out) = cli(
        &format!("gen --class adr,sdiv --random 1 --seed 3 --root {r}"),
        &mut agree,
    );
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("gen adr: "), "{out}");
    let text = std::fs::read_to_string(root.join("thumb/adr.json")).unwrap();
    let file = VectorFile::parse(&text).unwrap();
    assert_eq!(
        (file.format, file.class.as_str(), file.seed),
        (FORMAT, "ADR", 3)
    );
    assert!(root.join("thumb/sdiv.json").exists());
    let (code, out) = cli(&format!("check --root {r}"), &mut agree);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.lines().last().unwrap().starts_with("OK check: "),
        "{out}"
    );
}

#[test]
fn check_reports_the_first_vector_an_oracle_no_longer_gives() {
    let root = scratch("drift");
    let r = root.display();
    assert_eq!(
        cli(
            &format!("gen --class adr --random 1 --root {r}"),
            &mut agree
        )
        .0,
        0
    );
    let mut drifted = || {
        let mut b = Toy::new("b", false);
        b.r0 = Some(0xDEAD);
        Ok(vec![Toy::new("a", true).boxed(), b.boxed()])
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
fn check_leaves_the_files_of_other_formats_to_their_generators() {
    let root = scratch("formats");
    std::fs::create_dir_all(root.join("thumb")).unwrap();
    std::fs::write(
        root.join("thumb/fp_old.json"),
        "{\"format\":2,\"class\":\"fp\",\"isa\":\"x\",\"seed\":1,\"oracles\":[],\"tests\":[\n]}\n",
    )
    .unwrap();
    let (code, out) = cli(&format!("check --root {}", root.display()), &mut agree);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("skip"), "{out}");
    std::fs::write(root.join("thumb/broken.json"), "{").unwrap();
    let (code, out) = cli(&format!("check --root {}", root.display()), &mut agree);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("broken.json"), "{out}");
}

#[test]
fn disagreements_are_recorded_once_and_queued_for_a_capture() {
    let root = scratch("records");
    let r = root.display();
    let (code, out) = cli(
        &format!("gen --class add-register --random 4 --seed 2 --root {r} --records 1"),
        &mut disagree,
    );
    assert_eq!(code, 0, "{out}");
    let records: Vec<_> = std::fs::read_dir(root.join("disagreements"))
        .unwrap()
        .collect();
    assert_ne!(records.len(), 0);
    let queue =
        std::fs::read_to_string(root.join("hw-capture-queue/add-register-seed2.jsonl")).unwrap();
    assert_eq!(queue.lines().count(), records.len());
    assert!(
        queue.contains("\"reason\":\"oracles disagree: a vs b\""),
        "{queue}"
    );
    // A second run with another file keeps the records it finds and writes no queue without new ones.
    let again = format!(
        "gen --class add-register --random 4 --seed 2 --root {r} --records 1 --out {r}/other.json"
    );
    std::fs::remove_file(root.join("hw-capture-queue/add-register-seed2.jsonl")).unwrap();
    let (code, out) = cli(&again, &mut disagree);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("0 new records"), "{out}");
    assert!(
        !root
            .join("hw-capture-queue/add-register-seed2.jsonl")
            .exists()
    );
}

/// Toys that raise `a` and `b` for every instruction, `a` tracing.
fn raising(
    a: Exception,
    b: Exception,
) -> impl FnMut() -> Result<Vec<Box<dyn Oracle>>, OracleError> {
    move || {
        let mut first = Toy::new("a", true);
        first.raises = Some(a.clone());
        let mut second = Toy::new("b", false);
        second.raises = Some(b.clone());
        Ok(vec![first.boxed(), second.boxed()])
    }
}

#[test]
fn check_passes_a_rule_set_outcome_and_fails_it_where_the_agreeing_oracle_differs() {
    let root = scratch("ruled");
    let r = root.display();
    let forced = || Exception::Other("forced".into());
    let (code, out) = cli(
        &format!("gen --class bkpt --random 1 --root {r}"),
        &mut raising(Exception::Bkpt, forced()),
    );
    assert_eq!(code, 0, "{out}");
    let text = std::fs::read_to_string(root.join("thumb/bkpt.json")).unwrap();
    assert!(text.contains("\"ruled\":{\"rule\":\"BKPT T1: "), "{text}");
    // Once per case: the default 2 records, a queue line each.
    let queue = std::fs::read_to_string(root.join("hw-capture-queue/bkpt-seed1.jsonl")).unwrap();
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

#[test]
fn gen_never_overwrites_a_file() {
    let root = scratch("add-only");
    let r = root.display();
    assert_eq!(
        cli(
            &format!("gen --class adr --random 1 --root {r}"),
            &mut agree
        )
        .0,
        0
    );
    let (code, out) = cli(
        &format!("gen --class adr --random 1 --root {r}"),
        &mut agree,
    );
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
        ("gen --class adr --random x", "not a number"),
        ("gen --class adr --seed x", "--seed: not a number"),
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
fn failing_at(at: usize) -> impl FnMut() -> Result<Vec<Box<dyn Oracle>>, OracleError> {
    move || {
        let mut a = Toy::new("a", true);
        a.fail_at = at;
        Ok(vec![a.boxed(), Toy::new("b", false).boxed()])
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
        let args = format!(
            "gen --class add-register --random 4 --seed 2 --root {}",
            sub.display()
        );
        let (code, out) = cli(&args, &mut disagree);
        assert_eq!((code, out.contains(blocked)), (2, true), "{blocked}: {out}");
    }
    // A vector file that is a directory, and an oracle that fails while checking.
    assert_eq!(
        cli(
            &format!("gen --class adr --random 1 --root {r}"),
            &mut agree
        )
        .0,
        0
    );
    let (code, out) = cli(&format!("check --root {r}"), &mut failing_at(1));
    assert_eq!((code, out.contains("injected")), (2, true), "{out}");
    std::fs::create_dir_all(root.join("thumb/dir.json")).unwrap();
    let (code, out) = cli(&format!("check --root {r}"), &mut agree);
    assert_eq!((code, out.contains("dir.json")), (2, true), "{out}");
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
        &format!("gen --class undefined --random 1 --root {}", root.display()),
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
    oracles: &mut Oracles<'_>,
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
    let generate = |at| {
        format!(
            "gen --class undefined --random 1 --root {}/{at}",
            root.display()
        )
    };
    assert_eq!(with_failed_writes(&generate, &mut agree, 3), [2, 2, 2]);
    let r = root.display();
    assert_eq!(
        cli(
            &format!("gen --class adr --random 1 --root {r}"),
            &mut agree
        )
        .0,
        0
    );
    let old =
        "{\"format\":2,\"class\":\"x\",\"isa\":\"x\",\"seed\":1,\"oracles\":[],\"tests\":[\n]}\n";
    std::fs::write(root.join("thumb/old.json"), old).unwrap();
    let mut drifted = || {
        let mut b = Toy::new("b", false);
        b.r0 = Some(0xDEAD);
        Ok(vec![Toy::new("a", true).boxed(), b.boxed()])
    };
    // adr.json's FAIL line and its line, old.json's skip, and the verdict.
    let check = |_| format!("check --root {r}");
    assert_eq!(with_failed_writes(&check, &mut drifted, 7), [2; 7]);
}

#[test]
fn check_counts_the_vectors_of_every_file() {
    let root = scratch("count");
    let r = root.display();
    let (code, out) = cli(
        &format!("gen --class adr,sdiv --random 1 --root {r}"),
        &mut agree,
    );
    assert_eq!(code, 0, "{out}");
    let vectors = |slug: &str| {
        let text = std::fs::read_to_string(root.join(format!("thumb/{slug}.json"))).unwrap();
        VectorFile::parse(&text).unwrap().tests.len()
    };
    let total = vectors("adr") + vectors("sdiv");
    assert_ne!(total, 0);
    let (_, out) = cli(&format!("check --root {r}"), &mut agree);
    let last = format!("OK check: {total} vectors, 0 failures");
    assert_eq!(out.lines().last(), Some(last.as_str()), "{out}");
}

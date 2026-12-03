//! The tests of the commands with format A: the files `gen` writes, what `check` finds in them, the threads, and
//! the records.

use super::*;
use crate::toy::Toy;

/// A new, empty directory under target/ for the test `name`.
fn scratch(name: &str) -> PathBuf {
    let d = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/sim-vectors-tests")
        .join(format!("{}-a-{name}", std::process::id()));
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

/// Every file under `root`, with its text, sorted.
fn files(root: &Path) -> Vec<(PathBuf, String)> {
    let mut out = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
            } else {
                let text = std::fs::read_to_string(&path).unwrap();
                out.push((path.strip_prefix(root).unwrap().to_path_buf(), text));
            }
        }
    }
    out.sort();
    out
}

#[test]
fn gen_writes_format_a_that_check_finds_the_oracles_still_give() {
    let root = scratch("round");
    let r = root.display();
    let (code, out) = cli(&format!("gen --class adr,udiv --root {r}"), &mut agree);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("gen adr: "), "{out}");
    let text = std::fs::read_to_string(root.join("thumb/adr.txt")).unwrap();
    assert!(text.starts_with("A|ADR|armv8m.main+dsp|a b\n"), "{text}");
    let file = VectorFile::parse(&text).unwrap();
    assert_eq!(file.to_text().unwrap(), text);
    let (code, out) = cli(&format!("check --root {r}"), &mut agree);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.lines().last().unwrap().starts_with("OK check: "),
        "{out}"
    );
}

/// A value the outcome names, changed in the file, and a value it doesn't name, changed by an oracle: both fail.
#[test]
fn check_fails_where_a_named_or_an_unnamed_value_changes() {
    let root = scratch("values");
    let r = root.display();
    assert_eq!(
        cli(&format!("gen --class udiv --root {r}"), &mut agree).0,
        0
    );
    let path = root.join("thumb/udiv.txt");
    let text = std::fs::read_to_string(&path).unwrap();
    // The toys move the pc on: name a pc it doesn't reach in the first vector.
    let mut lines: Vec<String> = text.lines().map(String::from).collect();
    let fields: Vec<&str> = lines[1].split('|').collect();
    let pc = u32::from_str_radix(fields[2].split(' ').nth(15).unwrap(), 16).unwrap();
    let mut named = fields.clone();
    let wrong = format!("pc={:x}", pc + 8);
    named[6] = &wrong;
    lines[1] = named.join("|");
    std::fs::write(&path, format!("{}\n", lines.join("\n"))).unwrap();
    let (code, out) = cli(&format!("check --root {r}"), &mut agree);
    assert_eq!(code, 1, "{out}");
    assert_eq!(
        out.lines().filter(|l| l.starts_with("FAIL udiv/")).count(),
        2,
        "{out}"
    );
    std::fs::write(&path, &text).unwrap();
    let mut drifted = || {
        let mut b = Toy::new("b", false);
        b.r0 = Some(0xDEAD);
        Ok(vec![Toy::new("a", true).boxed(), b.boxed()])
    };
    let (code, out) = cli(&format!("check --root {r}"), &mut drifted);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("[b]"), "{out}");
}

/// The JSON files of formats 1 and 2 are the legacy generator's: `check` skips them with a line each.
#[test]
fn check_skips_the_json_files() {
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
    std::fs::write(root.join("thumb/broken.txt"), "A|x\n").unwrap();
    let (code, out) = cli(&format!("check --root {}", root.display()), &mut agree);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("broken.txt"), "{out}");
}

/// One thread, eight threads, and the same again: the same bytes, the records and queue files included.
#[test]
fn gen_gives_the_same_bytes_on_one_and_eight_threads_and_twice() {
    let runs: Vec<Vec<(PathBuf, String)>> = [1, 8, 1, 8]
        .iter()
        .enumerate()
        .map(|(i, jobs)| {
            let root = scratch(&format!("threads{i}"));
            let args = format!(
                "gen --class clz,udiv,adr,strt,b --jobs {jobs} --root {}",
                root.display()
            );
            assert_eq!(cli(&args, &mut disagree).0, 0);
            files(&root)
        })
        .collect();
    assert!(runs[0].iter().any(|(p, _)| p.starts_with("disagreements")));
    for run in &runs[1..] {
        assert_eq!(run, &runs[0]);
    }
}

/// Records are named without a seed, the queue file after the class; neither is overwritten.
#[test]
fn disagreements_are_recorded_and_queued_under_the_classs_name() {
    let root = scratch("records");
    let r = root.display();
    let (code, out) = cli(&format!("gen --class clz --root {r}"), &mut disagree);
    assert_eq!(code, 0, "{out}");
    assert!(root.join("disagreements/clz-T1-1.json").exists());
    let queue = std::fs::read_to_string(root.join("hw-capture-queue/clz.jsonl")).unwrap();
    assert!(queue.contains("\"id\":\"clz-T1-1\""), "{queue}");
    std::fs::remove_file(root.join("thumb/clz.txt")).unwrap();
    let (code, out) = cli(&format!("gen --class clz --root {r}"), &mut disagree);
    assert_eq!(code, 2, "{out}");
    assert!(out.contains("clz.jsonl exists"), "{out}");
}

#[test]
fn the_seed_and_the_random_cases_are_gone() {
    for option in ["--seed 1", "--random 2", "--salt 5"] {
        let (code, out) = cli(&format!("gen --class mla {option}"), &mut agree);
        assert_eq!(code, 2, "{option}");
        assert!(out.contains("unknown option"), "{out}");
    }
    assert!(!USAGE.contains("--seed") && !USAGE.contains("--random") && !USAGE.contains("--salt"));
}

/// The summary: the vectors, the rows, the pairs and triples shown of those claimed, and each left with its reason.
#[test]
fn gen_prints_the_pairs_shown_and_those_left() {
    let root = scratch("summary");
    let (code, out) = cli(
        &format!("gen --class udiv --root {}", root.display()),
        &mut disagree,
    );
    assert_eq!(code, 0, "{out}");
    let line = out.lines().find(|l| l.starts_with("gen udiv: ")).unwrap();
    for word in ["vectors", "rows", "pairs", "triples", "disagreements"] {
        assert!(line.contains(word), "{line}");
    }
    assert!(
        out.lines().any(|l| l.starts_with("never udiv T1: ")),
        "{out}"
    );
    // Oracles that disagree on every case: each pair is left, with its reason.
    let mut drifted = || {
        let mut b = Toy::new("b", false);
        b.r0 = Some(0xDEAD);
        Ok(vec![Toy::new("a", true).boxed(), b.boxed()])
    };
    let root = scratch("summary-left");
    let (code, out) = cli(
        &format!("gen --class udiv --root {}", root.display()),
        &mut drifted,
    );
    assert_eq!(code, 0, "{out}");
    let left: Vec<&str> = out.lines().filter(|l| l.starts_with("left ")).collect();
    assert!(left.len() > 10, "{out}");
    for l in left {
        assert!(l.starts_with("left udiv T1 ") && l.contains(": "), "{l}");
    }
}

/// `check` skips a JSON file, the legacy generator's, and a failed write of its line or of the verdict is a host
/// error.
#[test]
fn check_skips_json_and_a_failed_write_is_a_host_error() {
    let root = scratch("check-json");
    let r = root.display();
    assert_eq!(cli(&format!("gen --class adr --root {r}"), &mut agree).0, 0);
    std::fs::write(root.join("thumb/fp_old.json"), "{}").unwrap();
    let (code, out) = cli(&format!("check --root {r}"), &mut agree);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("skip "), "{out}");
    assert!(out.contains("OK check: "), "{out}");
    let lines = out.lines().count();
    let args: Vec<String> = format!("check --root {r}")
        .split_whitespace()
        .map(String::from)
        .collect();
    // A line is two writes, its text and its end.
    for at in 1..=2 * lines {
        let mut output = Broken { at, writes: 0 };
        assert_eq!(run(&args, &mut agree, &mut output), 2, "{at}");
        output.flush().unwrap();
    }
}

/// An output whose write number `at` fails.
struct Broken {
    at: usize,
    writes: usize,
}

impl Write for Broken {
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

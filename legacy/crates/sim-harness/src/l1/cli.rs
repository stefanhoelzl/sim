//! `l1` command line.
//!
//! Commands: `gen` (generate + run all oracles + store agreeing vectors), `check` (re-run stored
//! vectors on all oracles), `list` (classes), `probe` (oracle capability report for the FP design). The oracle
//! set is injected so that this crate stays free of
//! the GPL Unicorn dependency.

use std::io::Write;
use std::path::{Path, PathBuf};

use super::classes::{CLASSES, Class, find};
use super::generator::{GenConfig, generate};
use super::oracle::{InstrOracle, OracleError};
use super::probe;
use super::replay::{io_err, vector_files};
use super::vector::{Disagreement, VectorFile, insn_bytes, json_pretty};

/// Creates the oracles to compare (the first one must trace memory accesses).
pub(crate) type OracleFactory<'a> =
    dyn FnMut() -> Result<Vec<Box<dyn InstrOracle>>, OracleError> + 'a;

const USAGE: &str = "usage: l1 gen --class <name|a,b|all> [--count N] [--seed S] [--root DIR] [--out FILE] [--records N]
       l1 check [--root DIR]
       l1 list
       l1 probe [--out FILE]  (default target/l1-probe-report.md)";

#[derive(Debug)]
struct Opts {
    class: Option<String>,
    count: usize,
    seed: u64,
    root: PathBuf,
    out: Option<PathBuf>,
    records: usize,
}

impl Opts {
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Self {
            class: None,
            count: 200,
            seed: 1,
            root: PathBuf::from("tests/vectors"),
            out: None,
            records: 2,
        };
        let mut it = args.iter();
        while let Some(flag) = it.next() {
            let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
            match flag.as_str() {
                "--class" => o.class = Some(value.clone()),
                "--count" => o.count = number(flag, value)?,
                "--seed" => o.seed = number(flag, value)?,
                "--root" => o.root = PathBuf::from(value),
                "--out" => o.out = Some(PathBuf::from(value)),
                "--records" => o.records = number(flag, value)?,
                _ => return Err(format!("unknown option {flag}\n{USAGE}")),
            }
        }
        Ok(o)
    }
}

fn number<T: std::str::FromStr>(flag: &str, value: &str) -> Result<T, String>
where
    T::Err: std::fmt::Display,
{
    value
        .parse()
        .map_err(|e| format!("{flag}: not a number: {value} ({e})"))
}

/// Runs the CLI; returns the process exit code (0 ok, 1 vector failures, 2 usage or host errors).
pub fn run(args: &[String], make: &mut OracleFactory<'_>, out: &mut dyn Write) -> i32 {
    match dispatch(args, make, out) {
        Ok(code) => code,
        Err(msg) => {
            let _ = writeln!(out, "error: {msg}");
            2
        }
    }
}

fn dispatch(
    args: &[String],
    make: &mut OracleFactory<'_>,
    out: &mut dyn Write,
) -> Result<i32, String> {
    let (cmd, rest) = args.split_first().ok_or(USAGE)?;
    let opts = Opts::parse(rest)?;
    match cmd.as_str() {
        "list" => {
            for c in CLASSES {
                say(
                    out,
                    &format!("{} ({} encodings)", c.name, c.encodings.len()),
                )?;
            }
            Ok(0)
        }
        "gen" => cmd_gen(&opts, make, out),
        "check" => cmd_check(&opts, make, out),
        "probe" => cmd_probe(&opts, make, out),
        _ => Err(USAGE.into()),
    }
}

fn say(out: &mut dyn Write, line: &str) -> Result<(), String> {
    writeln!(out, "{line}").map_err(|e| e.to_string())
}

fn classes(spec: &str) -> Result<Vec<&'static Class>, String> {
    if spec == "all" {
        return Ok(CLASSES.iter().collect());
    }
    spec.split(',')
        .map(|n| find(n).ok_or_else(|| format!("unknown class {n} (see `l1 list`)")))
        .collect()
}

fn cmd_gen(opts: &Opts, make: &mut OracleFactory<'_>, out: &mut dyn Write) -> Result<i32, String> {
    let selected = classes(opts.class.as_deref().ok_or("gen needs --class")?)?;
    if opts.out.is_some() && selected.len() != 1 {
        return Err("--out needs exactly one class".into());
    }
    let mut oracles = make().map_err(|e| e.to_string())?;
    let cfg = GenConfig {
        count: opts.count,
        seed: opts.seed,
        records_per_encoding: opts.records,
    };
    for class in selected {
        let path = opts
            .out
            .clone()
            .unwrap_or_else(|| opts.root.join("thumb").join(format!("{}.json", class.name)));
        let queue = opts
            .root
            .join("hw-capture-queue")
            .join(format!("{}-seed{}.jsonl", class.name, opts.seed));
        for existing in [&path, &queue] {
            if existing.exists() {
                return Err(format!(
                    "{} exists (vector files are add-only; pick --out or another seed)",
                    existing.display()
                ));
            }
        }
        let r = generate(class, &cfg, &mut oracles).map_err(|e| e.to_string())?;
        r.file
            .to_json()
            .as_ref()
            .map_err(ToString::to_string)
            .and_then(|text| write_file(&path, text))?;
        let recorded = record_disagreements(&opts.root, &queue, &r.disagreements)?;
        let total: usize = r.disagreement_counts.values().sum();
        let by_encoding: Vec<String> = r
            .disagreement_counts
            .iter()
            .map(|(k, v)| format!("{k}:{v}"))
            .collect();
        say(
            out,
            &format!(
                "gen {}: {} vectors, {} attempts, {} rejected, {total} disagreements [{}], {recorded} new records -> {}",
                class.name,
                r.file.tests.len(),
                r.attempts,
                r.rejected,
                by_encoding.join(" "),
                path.display()
            ),
        )?;
    }
    Ok(0)
}

/// Writes each new disagreement to `<root>/disagreements/<id>.json` and lists the new ones in the
/// hardware-capture queue file `queue` (one new file per run; nothing is written without new records).
/// Returns the number of new records.
fn record_disagreements(root: &Path, queue: &Path, list: &[Disagreement]) -> Result<usize, String> {
    let mut lines = String::new();
    let mut new = 0;
    for d in list {
        let rel = format!("disagreements/{}.json", d.id);
        let path = root.join(&rel);
        if path.exists() {
            continue;
        }
        json_pretty(d)
            .as_ref()
            .map_err(ToString::to_string)
            .and_then(|text| write_file(&path, &format!("{text}\n")))?;
        let entry = serde_json::json!({
            "id": d.id, "class": d.class, "encoding": d.encoding, "insn": d.insn, "file": rel,
            "reason": format!("oracles disagree: {}", d.outcomes.keys().cloned().collect::<Vec<_>>().join(" vs ")),
        });
        lines.push_str(&entry.to_string());
        lines.push('\n');
        new += 1;
    }
    if new > 0 {
        write_file(queue, &lines)?;
    }
    Ok(new)
}

fn write_file(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(dir).map_err(|e| io_err(dir, &e))?;
    std::fs::write(path, text).map_err(|e| io_err(path, &e))
}

/// Where `probe` writes its report unless `--out` says otherwise.
const PROBE_REPORT: &str = "target/l1-probe-report.md";

fn probe_report(opts: &Opts) -> PathBuf {
    opts.out
        .clone()
        .unwrap_or_else(|| PathBuf::from(PROBE_REPORT))
}

/// Runs the oracle probes and writes the report. Differing answers are the product, not a failure.
fn cmd_probe(
    opts: &Opts,
    make: &mut OracleFactory<'_>,
    out: &mut dyn Write,
) -> Result<i32, String> {
    let mut oracles = make().map_err(|e| e.to_string())?;
    let cases = probe::cases();
    let answers = probe::run(&mut oracles, &cases);
    let names: Vec<String> = oracles.iter().map(|o| o.name().to_string()).collect();
    let path = probe_report(opts);
    write_file(&path, &probe::render(&names, &cases, &answers))?;
    let differing = answers.iter().filter(|a| !probe::agree(a)).count();
    say(
        out,
        &format!(
            "probe: {} cases on {}, {differing} with differing answers -> {}",
            cases.len(),
            names.join(" + "),
            path.display()
        ),
    )?;
    Ok(0)
}

fn cmd_check(
    opts: &Opts,
    make: &mut OracleFactory<'_>,
    out: &mut dyn Write,
) -> Result<i32, String> {
    let files = vector_files(&opts.root.join("thumb"))?;
    let mut oracles = make().map_err(|e| e.to_string())?;
    let (mut total, mut failed) = (0, 0);
    for path in files {
        let (vectors, file_failed) = check_file(&path, &mut oracles, out)?;
        say(
            out,
            &format!(
                "check {}: {vectors} vectors, {file_failed} failures",
                path.display()
            ),
        )?;
        total += vectors;
        failed += file_failed;
    }
    say(
        out,
        &format!(
            "{} l1 check: {total} vectors, {failed} failures",
            if failed == 0 { "OK" } else { "FAIL" }
        ),
    )?;
    Ok(i32::from(failed != 0))
}

/// Replays the vectors of one file on every oracle that supports their state and prints the first mismatch.
/// Returns the number of vectors and of mismatches.
fn check_file(
    path: &Path,
    oracles: &mut [Box<dyn InstrOracle>],
    out: &mut dyn Write,
) -> Result<(usize, usize), String> {
    let text = std::fs::read_to_string(path).map_err(|e| io_err(path, &e))?;
    let file = VectorFile::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
    let mut failed = 0;
    for v in &file.tests {
        let insn =
            insn_bytes(&v.insn).map_err(|e| format!("{}: {}: {e}", path.display(), v.name))?;
        // Only the oracles that support the vector's state, as when it was generated.
        for o in oracles.iter_mut().filter(|o| o.supports(&v.initial)) {
            let got = o.step(&v.initial, &insn).map_err(|e| e.to_string())?;
            if got == v.outcome {
                continue;
            }
            if failed == 0 {
                let (name, expected) = (o.name(), &v.outcome);
                say(
                    out,
                    &format!(
                        "FAIL {} [{name}]: expected {expected:?}, got {got:?}",
                        v.name
                    ),
                )?;
            }
            failed += 1;
        }
    }
    Ok((file.tests.len(), failed))
}

#[cfg(test)]
mod tests {
    use super::super::oracle::Access;
    use super::super::state::{CpuSnapshot, FinalState, Outcome};
    use super::*;

    /// Echo oracle: the final state equals the initial state, PC advanced; `bump` changes r0 (disagreement).
    struct Echo {
        bump: u32,
        trace: Vec<Access>,
    }

    impl InstrOracle for Echo {
        fn name(&self) -> &'static str {
            if self.bump == 0 { "echo" } else { "bumpy" }
        }
        fn step(&mut self, init: &CpuSnapshot, insn: &[u8]) -> Result<Outcome, OracleError> {
            let mut regs = init.regs;
            regs[15] += u32::try_from(insn.len()).unwrap_or(0);
            if init.regs[1] != 0 {
                regs[0] = regs[0].wrapping_add(self.bump);
            }
            Ok(Outcome::Final(Box::new(FinalState {
                regs,
                xpsr: init.xpsr,
                writes: vec![],
                fp: init.fp.clone(),
            })))
        }
        fn accesses(&self) -> Option<&[Access]> {
            Some(&self.trace)
        }
        /// The bumpy oracle cannot establish FP state.
        fn supports(&self, init: &CpuSnapshot) -> bool {
            self.bump == 0 || init.fp.is_none()
        }
    }

    fn echo(bump: u32) -> Box<dyn InstrOracle> {
        Box::new(Echo {
            bump,
            trace: vec![],
        })
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("sim-l1-cli-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn cli(args: &str, make: &mut OracleFactory<'_>) -> (i32, String) {
        let args: Vec<String> = args.split_whitespace().map(String::from).collect();
        let mut out = Vec::new();
        let code = run(&args, make, &mut out);
        (code, String::from_utf8(out).unwrap())
    }

    #[test]
    fn gen_then_check_round_trip() {
        let root = tmp("round");
        let r = root.display();
        let mut agree = || Ok(vec![echo(0), echo(0)]);
        let (code, out) = cli(
            &format!("gen --class dp_16,misc_bits --count 5 --seed 3 --root {r}"),
            &mut agree,
        );
        assert_eq!(code, 0, "{out}");
        assert!(out.contains("gen dp_16: 5 vectors"));
        let (code, out) = cli(&format!("check --root {r}"), &mut agree);
        assert_eq!(
            (code, out.lines().last()),
            (0, Some("OK l1 check: 10 vectors, 0 failures"))
        );
        let (code, out) = cli(&format!("gen --class dp_16 --root {r}"), &mut agree);
        assert_eq!(code, 2);
        assert!(out.contains("add-only"));
        let mut differ = || Ok(vec![echo(0), echo(1)]);
        let (code, out) = cli(&format!("check --root {r}"), &mut differ);
        assert_eq!(code, 1);
        assert!(out.contains("FAIL dp_16/") && out.contains("[bumpy]"));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn check_skips_oracles_that_do_not_support_the_vectors_state() {
        let root = tmp("header");
        let r = root.display();
        // `bumpy` cannot take part in FP vectors, so the file lists `echo` alone and `check` skips `bumpy`.
        let mut oracles = || Ok(vec![echo(0), echo(1)]);
        let (code, out) = cli(
            &format!("gen --class fp_nocp --count 5 --root {r}"),
            &mut oracles,
        );
        assert_eq!(code, 0, "{out}");
        let text = std::fs::read_to_string(root.join("thumb/fp_nocp.json")).unwrap();
        assert!(text.contains(r#""oracles":["echo"]"#), "{text}");
        let (code, out) = cli(&format!("check --root {r}"), &mut oracles);
        assert_eq!(
            (code, out.lines().last()),
            (0, Some("OK l1 check: 5 vectors, 0 failures"))
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn gen_records_disagreements_once() {
        let root = tmp("dis");
        let r = root.display();
        let mut differ = || Ok(vec![echo(0), echo(1)]);
        let (code, out) = cli(
            &format!("gen --class divide --count 4 --root {r} --out {r}/a.json --records 1"),
            &mut differ,
        );
        assert_eq!(code, 0, "{out}");
        let queue_file = root.join("hw-capture-queue/divide-seed1.jsonl");
        let queue = std::fs::read_to_string(&queue_file).unwrap();
        assert_eq!(queue.lines().count(), 2, "one record per encoding");
        assert!(queue.contains(r#""reason":"oracles disagree: bumpy vs echo""#));
        let again = format!("gen --class divide --count 4 --root {r} --out {r}/b.json --records 1");
        let (code, out) = cli(&again, &mut differ);
        assert_eq!(code, 2);
        assert!(out.contains("divide-seed1.jsonl exists"), "{out}");
        std::fs::remove_file(&queue_file).unwrap();
        let (code, out) = cli(&again, &mut differ);
        assert_eq!(code, 0);
        assert!(out.contains("0 new records"), "{out}");
        assert!(!queue_file.exists(), "no queue file without new records");
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn usage_and_errors() {
        // Usage errors never reach the oracles: a failing factory shows they are not created.
        let mut fail = || Err(OracleError::Io("no qemu".into()));
        assert_eq!(cli("", &mut fail).0, 2);
        assert_eq!(cli("bogus", &mut fail).0, 2);
        let (code, out) = cli("list", &mut fail);
        assert_eq!(code, 0);
        assert!(out.starts_with("dp_imm ("));
        let option_errors = [
            ("gen", "needs --class"),
            ("gen --class", "needs a value"),
            ("gen --class nope", "unknown class nope"),
            ("gen --frob 1", "unknown option"),
            ("gen --count x", "not a number"),
            ("gen --class all --out x.json", "exactly one class"),
        ];
        for (args, msg) in option_errors {
            let (code, out) = cli(args, &mut fail);
            assert_eq!(code, 2, "{args}");
            assert!(out.contains(msg), "{args}: {out}");
        }
        assert!(cli("gen --class dp_16", &mut fail).1.contains("no qemu"));
    }

    #[test]
    fn check_errors() {
        let mut ok = || Ok(vec![echo(0)]);
        let mut fail = || Err(OracleError::Io("no qemu".into()));
        let root = tmp("err");
        let r = root.display();
        assert!(
            cli(&format!("check --root {r}"), &mut ok)
                .1
                .contains("error:")
        );
        std::fs::create_dir_all(root.join("thumb")).unwrap();
        assert!(
            cli(&format!("check --root {r}"), &mut fail)
                .1
                .contains("no qemu")
        );
        std::fs::write(root.join("thumb/bad.json"), "{").unwrap();
        assert!(
            cli(&format!("check --root {r}"), &mut ok)
                .1
                .contains("bad.json")
        );
        std::fs::write(
            root.join("thumb/bad.json"),
            VectorFile::parse(GOOD)
                .unwrap()
                .to_json()
                .unwrap()
                .replace("4408", "44"),
        )
        .unwrap();
        assert!(
            cli(&format!("check --root {r}"), &mut ok)
                .1
                .contains("halfword")
        );
        std::fs::write(root.join("thumb/bad.json"), GOOD).unwrap();
        let mut broken = || Ok(vec![Box::new(Broken) as Box<dyn InstrOracle>]);
        assert!(
            cli(&format!("check --root {r}"), &mut broken)
                .1
                .contains("engine")
        );
        std::fs::remove_file(root.join("thumb/bad.json")).unwrap();
        std::fs::create_dir_all(root.join("thumb/dir.json")).unwrap();
        assert!(
            cli(&format!("check --root {r}"), &mut ok)
                .1
                .contains("dir.json")
        );
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn gen_output_errors() {
        let mut ok = || Ok(vec![echo(0)]);
        let root = tmp("gen-err");
        let r = root.display();
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("blocked"), "").unwrap();
        let blocked = root.join("blocked/x.json");
        let (code, out) = cli(
            &format!("gen --class divide --count 1 --out {}", blocked.display()),
            &mut ok,
        );
        assert_eq!(code, 2);
        assert!(out.contains("blocked"), "{out}");
        let mut differ = || Ok(vec![echo(0), echo(1)]);
        let (_, out) = cli(
            &format!("gen --class divide --count 4 --root {r}/blocked --out {r}/c.json"),
            &mut differ,
        );
        assert!(out.contains("blocked"), "{out}");
        std::fs::create_dir_all(root.join("q")).unwrap();
        std::fs::write(root.join("q/hw-capture-queue"), "").unwrap();
        let (_, out) = cli(
            &format!("gen --class divide --count 4 --root {r}/q --out {r}/d.json"),
            &mut differ,
        );
        assert!(out.contains("hw-capture-queue"), "{out}");
        std::fs::remove_dir_all(&root).unwrap();
    }

    struct Broken;
    impl InstrOracle for Broken {
        fn name(&self) -> &'static str {
            "broken"
        }
        fn step(&mut self, _: &CpuSnapshot, _: &[u8]) -> Result<Outcome, OracleError> {
            Err(OracleError::Engine("dead".into()))
        }
    }

    const GOOD: &str = r#"{"format":1,"class":"x","isa":"i","seed":1,"oracles":[],"tests":[
{"name":"x/0","encoding":"E","insn":"4408","initial":{"regs":[0,0,0,0,0,0,0,0,0,0,0,0,0,0,0,0],"xpsr":16777216},"outcome":{"exception":"undef_instr"}}
]}"#;

    /// Fails the `fail_at`-th write call.
    struct Flaky {
        writes: usize,
        fail_at: usize,
    }

    impl Write for Flaky {
        fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
            self.writes += 1;
            if self.writes - 1 == self.fail_at {
                Err(std::io::Error::other("full"))
            } else {
                Ok(data.len())
            }
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Runs `args` with output failing at every write position until the command gets through.
    /// `output` (a file the command creates) is removed before each attempt.
    fn sweep_output_failures(args: &str, make: &mut OracleFactory<'_>, output: &Path) -> i32 {
        let args: Vec<String> = args.split_whitespace().map(String::from).collect();
        let mut fail_at = 0;
        loop {
            let _ = std::fs::remove_file(output);
            let code = run(&args, make, &mut Flaky { writes: 0, fail_at });
            if code != 2 {
                return code;
            }
            fail_at += 1;
        }
    }

    #[test]
    fn writer_errors_surface() {
        let root = tmp("writer");
        let r = root.display();
        let none = root.join("none");
        let mut ok = || Ok(vec![echo(0)]);
        assert_eq!(sweep_output_failures("list", &mut ok, &none), 0);
        Flaky {
            writes: 0,
            fail_at: 0,
        }
        .flush()
        .unwrap();
        let generate = format!("gen --class divide --count 2 --root {r}");
        assert_eq!(
            sweep_output_failures(&generate, &mut ok, &root.join("thumb/divide.json")),
            0
        );
        let mut differ = || Ok(vec![echo(0), echo(1)]);
        let code = sweep_output_failures(&format!("check --root {r}"), &mut differ, &none);
        assert_eq!(code, 1);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn probe_writes_the_report_and_surfaces_failures() {
        let root = tmp("probe");
        let report = root.join("p.md");
        let mut differ = || Ok(vec![echo(0), echo(1)]);
        let (code, out) = cli(&format!("probe --out {}", report.display()), &mut differ);
        assert_eq!(code, 0, "{out}");
        assert!(
            out.starts_with("probe: 50 cases on echo + bumpy, "),
            "{out}"
        );
        let text = std::fs::read_to_string(&report).unwrap();
        assert!(text.contains("| echo | bumpy | Verdict |"), "{text}");
        let default = Opts::parse(&[]).unwrap();
        assert_eq!(
            probe_report(&default),
            PathBuf::from("target/l1-probe-report.md")
        );
        let mut fail = || Err(OracleError::Io("no qemu".into()));
        assert_eq!(cli("probe", &mut fail).0, 2);
        // the parent of the report is a file
        let (code, out) = cli(
            &format!("probe --out {}/x.md", report.display()),
            &mut differ,
        );
        assert_eq!(code, 2);
        assert!(out.contains("p.md"), "{out}");
        let args = format!("probe --out {}", report.display());
        assert_eq!(sweep_output_failures(&args, &mut differ, &report), 0);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn file_system_and_oracle_failures_surface() {
        use std::os::unix::fs::PermissionsExt;
        let root = tmp("fs");
        let r = root.display();
        let mut broken = || Ok(vec![Box::new(Broken) as Box<dyn InstrOracle>]);
        let (code, out) = cli(
            &format!("gen --class divide --count 1 --root {r}"),
            &mut broken,
        );
        assert_eq!((code, out.contains("dead")), (2, true), "{out}");
        let mut ok = || Ok(vec![echo(0)]);
        assert!(
            cli("gen --seed x", &mut ok)
                .1
                .contains("--seed: not a number")
        );
        assert!(
            cli("gen --records x", &mut ok)
                .1
                .contains("--records: not a number")
        );
        std::fs::create_dir_all(root.join("ro")).unwrap();
        std::fs::set_permissions(root.join("ro"), std::fs::Permissions::from_mode(0o555)).unwrap();
        let (code, out) = cli(
            &format!("gen --class divide --count 1 --out {r}/ro/x.json"),
            &mut ok,
        );
        assert_eq!(code, 2);
        assert!(out.contains("ro/x.json"), "{out}");
        std::fs::create_dir_all(root.join("full/hw-capture-queue")).unwrap();
        std::fs::write(root.join("full/hw-capture-queue/divide-seed1.jsonl"), "").unwrap();
        let mut differ = || Ok(vec![echo(0), echo(1)]);
        let (code, out) = cli(
            &format!("gen --class divide --count 2 --root {r}/full --out {r}/f.json"),
            &mut differ,
        );
        assert_eq!(code, 2);
        assert!(out.contains("divide-seed1.jsonl exists"), "{out}");
        std::fs::set_permissions(root.join("ro"), std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::remove_dir_all(&root).unwrap();
    }
}

//! The commands of `./x vectors`: `gen`, `check`, `list`, and `conformance`, which `./x vectors` runs before the first two.
//!
//! `gen` generates a class's vectors on the oracles and stores the agreeing ones, `check` runs every stored vector of
//! this generator's format on the oracles again, `list` lists the classes, and `conformance` runs the
//! cases every oracle must reproduce. The oracles come from the caller, so
//! this crate stays free of the GPL Unicorn.

use std::io::Write;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use crate::cases::Class;
use crate::conformance::failures;
use crate::format::{Disagreement, VectorFile};
use crate::generate::{Config, Count, Generated};
use crate::oracle::{OracleError, Oracles};
use crate::parallel::generate_all;

/// What makes the oracles to compare, for a thread that asks.
pub type MakeOracles<'a> = dyn FnMut() -> Result<Oracles, OracleError> + Send + 'a;

/// The usage.
pub const USAGE: &str = "usage: sim-vectors gen --class <slug|a,b|all> [--root DIR] [--known DIR] [--out FILE] [--records N] [--jobs N]
       sim-vectors check [--root DIR]
       sim-vectors list
       sim-vectors conformance";

/// Runs the command `args` with the oracles of `oracles`, writing to `out`; the exit code: 0 done, 1 a stored vector
/// the oracles no longer give or a conformance case one gets wrong, 2 a usage or host error.
pub fn run(args: &[String], oracles: &mut MakeOracles<'_>, out: &mut dyn Write) -> i32 {
    match dispatch(args, oracles, out) {
        Ok(code) => code,
        Err(message) => {
            // Nothing is left to report a failed write of the error to.
            let _ = writeln!(out, "error: {message}");
            2
        }
    }
}

/// The options.
#[derive(Debug)]
struct Opts {
    class: Option<String>,
    root: PathBuf,
    known: Option<PathBuf>,
    out: Option<PathBuf>,
    records: usize,
    jobs: NonZeroUsize,
}

impl Opts {
    /// The options of `args`.
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Self {
            class: None,
            root: PathBuf::from("tests/vectors"),
            known: None,
            out: None,
            records: 2,
            jobs: default_jobs(std::env::var("CARGO_BUILD_JOBS").ok().as_deref()),
        };
        let mut it = args.iter();
        while let Some(flag) = it.next() {
            let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
            match flag.as_str() {
                "--class" => o.class = Some(value.clone()),
                "--root" => o.root = PathBuf::from(value),
                "--known" => o.known = Some(PathBuf::from(value)),
                "--out" => o.out = Some(PathBuf::from(value)),
                "--records" => o.records = number(flag, value)?,
                "--jobs" => o.jobs = number(flag, value)?,
                _ => return Err(format!("unknown option {flag}\n{USAGE}")),
            }
        }
        Ok(o)
    }
}

/// The threads of `gen` without `--jobs`: `cargo_build_jobs`, the variable's value, else 1.
fn default_jobs(cargo_build_jobs: Option<&str>) -> NonZeroUsize {
    cargo_build_jobs
        .and_then(|jobs| jobs.parse().ok())
        .unwrap_or(NonZeroUsize::MIN)
}

/// The number `value` of the option `flag`.
fn number<T: std::str::FromStr>(flag: &str, value: &str) -> Result<T, String>
where
    T::Err: std::fmt::Display,
{
    value
        .parse()
        .map_err(|e| format!("{flag}: not a number: {value} ({e})"))
}

fn dispatch(
    args: &[String],
    oracles: &mut MakeOracles<'_>,
    out: &mut dyn Write,
) -> Result<i32, String> {
    let (cmd, rest) = args.split_first().ok_or(USAGE)?;
    let opts = Opts::parse(rest)?;
    match cmd.as_str() {
        "list" => {
            for class in Class::all() {
                let n = class.encodings().len();
                say(
                    out,
                    &format!("{}: {}, {n} encodings", class.slug(), class.name()),
                )?;
            }
            Ok(0)
        }
        "gen" => gen_cmd(&opts, oracles, out),
        "check" => check(&opts, oracles, out),
        "conformance" => conformance(oracles, out),
        _ => Err(USAGE.into()),
    }
}

/// Writes `line` to `out`.
fn say(out: &mut dyn Write, line: &str) -> Result<(), String> {
    writeln!(out, "{line}").map_err(message)
}

/// The message of `e`.
fn message(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The classes `gen --class all` leaves out, each with its reason, agreed by the human.
pub(crate) const LEFT_OUT: [(&str, &str); 1] = [(
    "wfi",
    "no case completes on both oracles: Unicorn completes WFI on its own, QEMU's PE sleeps unless an interrupt is \
     pending, which needs an NVIC write Unicorn doesn't map",
)];

/// The classes of `spec`: `all` but [`LEFT_OUT`], or slugs separated by commas.
fn classes(spec: &str) -> Result<Vec<Class>, String> {
    if spec == "all" {
        let left_out = |c: &Class| LEFT_OUT.iter().any(|(slug, _)| c.slug() == *slug);
        return Ok(Class::all().into_iter().filter(|c| !left_out(c)).collect());
    }
    spec.split(',')
        .map(|s| Class::find(s).ok_or_else(|| format!("unknown class {s} (see `list`)")))
        .collect()
}

fn gen_cmd(opts: &Opts, oracles: &mut MakeOracles<'_>, out: &mut dyn Write) -> Result<i32, String> {
    let selected = classes(opts.class.as_deref().ok_or("gen needs --class")?)?;
    if opts.out.is_some() && selected.len() != 1 {
        return Err("--out needs exactly one class".into());
    }
    let files: Vec<Files> = selected.iter().map(|c| Files::of(opts, *c)).collect();
    if let Some(existing) = files.iter().find_map(Files::existing) {
        return Err(format!(
            "{} exists (vector files are add-only; pick --out or another root)",
            existing.display()
        ));
    }
    let config = Config {
        records: opts.records,
        stop: &AtomicBool::new(false),
    };
    let generated = generate_all(&selected, &config, opts.jobs, oracles)?;
    for (files, g) in files.iter().zip(&generated) {
        write_class(opts, files, g, out)?;
    }
    Ok(0)
}

/// The files of a class that `gen` writes and none may exist.
struct Files {
    slug: String,
    vectors: PathBuf,
    queue: PathBuf,
}

impl Files {
    /// Those of `class`.
    fn of(opts: &Opts, class: Class) -> Self {
        let slug = class.slug();
        let vectors = opts.root.join("thumb").join(format!("{slug}.txt"));
        let queue = format!("{slug}.jsonl");
        Self {
            slug,
            vectors: opts.out.clone().unwrap_or(vectors),
            queue: opts.root.join("hw-capture-queue").join(queue),
        }
    }

    /// One that exists.
    fn existing(&self) -> Option<&Path> {
        let files = [&self.vectors, &self.queue];
        files.into_iter().find(|p| p.exists()).map(PathBuf::as_path)
    }
}

/// Writes what a class gave, `g`, to its `files` and to `out`: a summary line, then a line per pair left with the
/// reasons of its cases, per encoding the pairs and triples no row can show, and the unexpected outcomes.
fn write_class(
    opts: &Opts,
    files: &Files,
    g: &Generated,
    out: &mut dyn Write,
) -> Result<(), String> {
    g.file
        .to_text()
        .map_err(message)
        .and_then(|text| write_file(&files.vectors, &text))?;
    let recorded = record(opts, &files.queue, &g.disagreements)?;
    let total: usize = g.counts.values().sum();
    let by: Vec<String> = g.counts.iter().map(|(k, v)| format!("{k}:{v}")).collect();
    let slug = &files.slug;
    let count = |c: &Count| format!("{} of {} ({} left)", c.shown, c.of, c.left);
    let mut lines = vec![format!(
        "gen {slug}: {} vectors, {} rows and {} again, {} attempts, {} rejected, pairs {}, triples {}, {total} \
         disagreements [{}], {recorded} new records -> {}",
        g.file.tests.len(),
        g.rows,
        g.again,
        g.attempts,
        g.rejected,
        count(&g.pairs),
        count(&g.triples),
        by.join(" "),
        files.vectors.display()
    )];
    lines.extend(g.left.iter().map(|line| format!("left {slug} {line}")));
    lines.extend(g.never.iter().map(|line| format!("never {slug} {line}")));
    lines.extend(g.unexpected.iter().map(|line| format!("unexpected {line}")));
    lines.iter().try_for_each(|line| say(out, line))
}

/// Writes each new disagreement to `<root>/disagreements/<id>.json` and lists the new ones in the capture queue file
/// `queue`, one new file per run, none without a new record; the number of new records. Its number is the first that no
/// other record of its class and encoding has, in the root or in `--known`, the root its files move to.
fn record(opts: &Opts, queue: &Path, list: &[Disagreement]) -> Result<usize, String> {
    let root = &opts.root;
    let roots: Vec<&Path> = std::iter::once(root)
        .chain(&opts.known)
        .map(PathBuf::as_path)
        .collect();
    let mut lines = String::new();
    let mut new = 0;
    let mut written = Vec::new();
    for d in list {
        let Some(d) = unrecorded(&roots, d, &written)? else {
            continue;
        };
        written.push(d.id.clone());
        let rel = format!("disagreements/{}.json", d.id);
        d.to_json()
            .map_err(message)
            .and_then(|text| write_file(&root.join(&rel), &format!("{text}\n")))?;
        let names: Vec<&str> = d.outcomes.keys().map(String::as_str).collect();
        let entry = serde_json::json!({
            "id": d.id, "class": d.class, "encoding": d.encoding, "insn": d.insn.to_string(), "file": rel,
            "reason": format!("oracles disagree: {}", names.join(" vs ")),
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

/// `d` under the first number no record of `roots` has; `None` where a record is it, but one of this run's, `written`. A
/// record that can't be read is no free number.
fn unrecorded(
    roots: &[&Path],
    d: &Disagreement,
    written: &[String],
) -> Result<Option<Disagreement>, String> {
    let mut d = d.clone();
    let stem =
        d.id.trim_end_matches(|c: char| c.is_ascii_digit())
            .to_owned();
    let mut number = 1;
    loop {
        d.id = format!("{stem}{number}");
        let recorded = roots.iter().map(|root| recorded(root, &d.id));
        let recorded: Vec<String> = recorded.collect::<Result<Vec<_>, _>>()?.concat();
        if recorded.is_empty() {
            return Ok(Some(d));
        }
        let same = |text: String| recorded.iter().any(|r| r.trim_end() == text);
        if !written.contains(&d.id) && d.to_json().is_ok_and(same) {
            return Ok(None);
        }
        number += 1;
    }
}

/// The text of the record `id` of `root`, none where there is no such file.
fn recorded(root: &Path, id: &str) -> Result<Vec<String>, String> {
    let path = root.join(format!("disagreements/{id}.json"));
    match std::fs::read_to_string(&path) {
        Ok(text) => Ok(vec![text]),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Writes `text` to `path`, its directory created.
fn write_file(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(path, text))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Runs the conformance cases on every oracle and prints each one it gets wrong.
fn conformance(oracles: &mut MakeOracles<'_>, out: &mut dyn Write) -> Result<i32, String> {
    let mut wrong = 0;
    for oracle in oracles().map_err(message)?.iter_mut() {
        let name = oracle.name();
        for failure in failures(oracle) {
            wrong += 1;
            say(out, &format!("FAIL conformance [{name}]: {failure}"))?;
        }
    }
    let verdict = if wrong == 0 { "OK" } else { "FAIL" };
    say(out, &format!("{verdict} conformance: {wrong} failures"))?;
    Ok(i32::from(wrong != 0))
}

/// The vector files of `dir`, format A's (`.txt`) and the legacy generator's JSON, sorted.
fn vector_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "txt" || x == "json"))
        .collect();
    files.sort();
    Ok(files)
}

fn check(opts: &Opts, oracles: &mut MakeOracles<'_>, out: &mut dyn Write) -> Result<i32, String> {
    let files = vector_files(&opts.root.join("thumb"))?;
    let mut oracles = oracles().map_err(message)?;
    let (mut total, mut failed) = (0, 0);
    for path in files {
        if path.extension().is_some_and(|x| x == "json") {
            say(
                out,
                &format!("skip {}: JSON, the legacy generator's", path.display()),
            )?;
            continue;
        }
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let file = VectorFile::parse(&text).map_err(|e| format!("{}: {e}", path.display()))?;
        let slug = path.file_stem().unwrap_or_default().to_string_lossy();
        let file_failed = check_file(&slug, &file, &mut oracles, out)?;
        say(
            out,
            &format!(
                "check {}: {} vectors, {file_failed} failures",
                path.display(),
                file.tests.len()
            ),
        )?;
        total += file.tests.len();
        failed += file_failed;
    }
    let verdict = if failed == 0 { "OK" } else { "FAIL" };
    say(
        out,
        &format!("{verdict} check: {total} vectors, {failed} failures"),
    )?;
    Ok(i32::from(failed != 0))
}

/// Runs the vectors of `file`, of the class `slug`, on every oracle and prints each oracle's first mismatch; the
/// number of mismatches. An oracle a rule's outcome overrode ([`crate::format::Ruled`]) must give what it gave then.
fn check_file(
    slug: &str,
    file: &VectorFile,
    oracles: &mut Oracles,
    out: &mut dyn Write,
) -> Result<usize, String> {
    let mut failed = vec![0; oracles.names().len()];
    for v in &file.tests {
        for (o, failed) in oracles.iter_mut().zip(&mut failed) {
            let name = o.name();
            let expected = v
                .ruled
                .as_ref()
                .and_then(|r| r.others.get(name))
                .unwrap_or(&v.outcome);
            let got = o.step(&v.initial, v.insn).map_err(message)?;
            let first = *failed == 0 && got != *expected;
            *failed += usize::from(got != *expected);
            if first {
                say(
                    out,
                    &format!(
                        "FAIL {slug}/{} {} [{name}]: expected {expected:?}, got {got:?}",
                        v.encoding, v.name
                    ),
                )?;
            }
        }
    }
    Ok(failed.iter().sum())
}

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_a;

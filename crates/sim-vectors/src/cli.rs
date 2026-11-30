//! The commands of `./x vectors`: `gen`, `check`, and `list`.
//!
//! `gen` generates a class's vectors on the oracles and stores the agreeing ones, `check` runs every stored vector of
//! this generator's format on the oracles again, and `list` lists the classes. The oracles come from the caller, so
//! this crate stays free of the GPL Unicorn.

use std::io::Write;
use std::path::{Path, PathBuf};

use crate::cases::Class;
use crate::format::{Disagreement, FORMAT, VectorFile};
use crate::generate::{Config, generate};
use crate::oracle::{Oracle, OracleError};

/// What makes the oracles to compare; the first must trace its accesses.
pub type Oracles<'a> = dyn FnMut() -> Result<Vec<Box<dyn Oracle>>, OracleError> + 'a;

/// The usage.
pub const USAGE: &str = "usage: sim-vectors gen --class <slug|a,b|all> [--random N] [--seed S] [--root DIR] [--out FILE] [--records N]
       sim-vectors check [--root DIR]
       sim-vectors list";

/// Runs the command `args` with the oracles of `oracles`, writing to `out`; the exit code: 0 done, 1 a stored vector
/// the oracles no longer give, 2 a usage or host error.
pub fn run(args: &[String], oracles: &mut Oracles<'_>, out: &mut dyn Write) -> i32 {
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
    random: usize,
    seed: u64,
    root: PathBuf,
    out: Option<PathBuf>,
    records: usize,
}

impl Opts {
    /// The options of `args`.
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Self {
            class: None,
            random: 2,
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
                "--random" => o.random = number(flag, value)?,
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
    oracles: &mut Oracles<'_>,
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

fn gen_cmd(opts: &Opts, oracles: &mut Oracles<'_>, out: &mut dyn Write) -> Result<i32, String> {
    let selected = classes(opts.class.as_deref().ok_or("gen needs --class")?)?;
    if opts.out.is_some() && selected.len() != 1 {
        return Err("--out needs exactly one class".into());
    }
    let mut oracles = oracles().map_err(message)?;
    let config = Config {
        random: opts.random,
        seed: opts.seed,
        records: opts.records,
    };
    for class in selected {
        let slug = class.slug();
        let path = opts
            .out
            .clone()
            .unwrap_or_else(|| opts.root.join("thumb").join(format!("{slug}.json")));
        let queue = opts
            .root
            .join("hw-capture-queue")
            .join(format!("{slug}-seed{}.jsonl", opts.seed));
        if let Some(existing) = [&path, &queue].into_iter().find(|p| p.exists()) {
            return Err(format!(
                "{} exists (vector files are add-only; pick --out or another seed)",
                existing.display()
            ));
        }
        let g = generate(class, &config, &mut oracles).map_err(message)?;
        g.file
            .to_json()
            .map_err(message)
            .and_then(|text| write_file(&path, &text))?;
        let recorded = record(&opts.root, &queue, &g.disagreements)?;
        let total: usize = g.counts.values().sum();
        let by: Vec<String> = g.counts.iter().map(|(k, v)| format!("{k}:{v}")).collect();
        say(
            out,
            &format!(
                "gen {slug}: {} vectors, {} attempts, {} rejected, {total} disagreements [{}], {recorded} new records -> {}",
                g.file.tests.len(),
                g.attempts,
                g.rejected,
                by.join(" "),
                path.display()
            ),
        )?;
        for line in &g.unexpected {
            say(out, &format!("unexpected {line}"))?;
        }
    }
    Ok(0)
}

/// Writes each new disagreement to `<root>/disagreements/<id>.json` and lists the new ones in the capture queue file
/// `queue`, one new file per run, none without a new record; the number of new records.
fn record(root: &Path, queue: &Path, list: &[Disagreement]) -> Result<usize, String> {
    let mut lines = String::new();
    let mut new = 0;
    for d in list {
        let rel = format!("disagreements/{}.json", d.id);
        let path = root.join(&rel);
        if path.exists() {
            continue;
        }
        d.to_json()
            .map_err(message)
            .and_then(|text| write_file(&path, &format!("{text}\n")))?;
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

/// Writes `text` to `path`, its directory created.
fn write_file(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(path, text))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// The JSON files of `dir`, sorted.
fn vector_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect();
    files.sort();
    Ok(files)
}

fn check(opts: &Opts, oracles: &mut Oracles<'_>, out: &mut dyn Write) -> Result<i32, String> {
    let files = vector_files(&opts.root.join("thumb"))?;
    let mut oracles = oracles().map_err(message)?;
    let (mut total, mut failed) = (0, 0);
    for path in files {
        let text =
            std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let file = match VectorFile::parse(&text) {
            Ok(file) => file,
            Err(crate::format::FormatError::Version(v)) => {
                say(
                    out,
                    &format!(
                        "skip {}: format {v}, not this generator's {FORMAT}",
                        path.display()
                    ),
                )?;
                continue;
            }
            Err(e) => return Err(format!("{}: {e}", path.display())),
        };
        let file_failed = check_file(&file, &mut oracles, out)?;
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

/// Runs the vectors of `file` on every oracle and prints each oracle's first mismatch; the number of mismatches. An
/// oracle a rule's outcome overrode ([`crate::format::Ruled`]) must give what it gave then.
fn check_file(
    file: &VectorFile,
    oracles: &mut [Box<dyn Oracle>],
    out: &mut dyn Write,
) -> Result<usize, String> {
    let mut failed = vec![0; oracles.len()];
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
                        "FAIL {} [{name}]: expected {expected:?}, got {got:?}",
                        v.name
                    ),
                )?;
            }
        }
    }
    Ok(failed.iter().sum())
}

#[cfg(test)]
mod tests;

//! The commands of `./x vectors` that run natively: `inputs`, `expect`, and `list`.
//!
//! `inputs` writes each class's inputs from its plan, `expect` the expected outcomes from the inputs and the board's
//! results alone. `record` and `gen` step the inputs on the board: `./x vectors record|gen` runs `vectors-oracle`
//! (hardware/fw) under `./x hw`.
//!
//! Each command overwrites its files, and the git diff is the review. The word `programs` before a command names the
//! board's programs (`programs::cli`).

use std::collections::BTreeMap;
use std::io::Write;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use crate::cases::Class;
use crate::expect::{Count, Expectation, expect};
use crate::format::{FormatError, InputFile, ResultFile};
use crate::inputs::inputs;
use crate::parallel::each_class;
use crate::programs;
use crate::tables::Set;

/// The usage.
pub const USAGE: &str = "usage: sim-vectors inputs --class <slug|a,b|all|fp> [--root DIR] [--jobs N]
       sim-vectors expect --class <slug|a,b|all|fp> [--root DIR]
       sim-vectors list [--class all|fp]
`all` is every class of the core, `fp` every class of the FPU.
`record` and `gen` run on the board: ./x vectors record [--class C] [--all] [--verify], ./x vectors gen [--class C]";

/// Runs the command `args`, writing to `out`; the exit code: 0 done, 2 a usage or host error.
pub fn run(args: &[String], out: &mut dyn Write) -> i32 {
    match dispatch(args, out) {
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
    jobs: NonZeroUsize,
}

impl Opts {
    /// The options of `args`.
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Self {
            class: None,
            root: PathBuf::from("tests/vectors"),
            jobs: default_jobs(std::env::var("CARGO_BUILD_JOBS").ok().as_deref()),
        };
        let mut it = args.iter();
        while let Some(flag) = it.next() {
            let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
            match flag.as_str() {
                "--class" => o.class = Some(value.clone()),
                "--root" => o.root = PathBuf::from(value),
                "--jobs" => o.jobs = number(flag, value)?,
                _ => return Err(format!("unknown option {flag}\n{USAGE}")),
            }
        }
        Ok(o)
    }

    /// The classes of `--class`.
    fn classes(&self, cmd: &str) -> Result<Vec<Class>, String> {
        classes(
            self.class
                .as_deref()
                .ok_or_else(|| format!("{cmd} needs --class"))?,
        )
    }

    /// The file of `class` in the directory `dir` of the root.
    fn file(&self, dir: &str, class: Class) -> PathBuf {
        self.root.join(dir).join(format!("{}.txt", class.slug()))
    }
}

/// The threads without `--jobs`: `cargo_build_jobs`, the variable's value, else 1.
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

fn dispatch(args: &[String], out: &mut dyn Write) -> Result<i32, String> {
    let usage = || format!("{USAGE}\n{}", programs::cli::USAGE);
    let (cmd, rest) = args.split_first().ok_or_else(usage)?;
    if cmd == "programs" {
        return programs::cli::dispatch(rest, out);
    }
    let opts = Opts::parse(rest)?;
    match cmd.as_str() {
        "list" => {
            for class in classes(opts.class.as_deref().unwrap_or("all"))? {
                let n = class.encodings().len();
                say(
                    out,
                    &format!("{}: {}, {n} encodings", class.slug(), class.name()),
                )?;
            }
            Ok(0)
        }
        "inputs" => inputs_cmd(&opts, out),
        "expect" => expect_cmd(&opts, out),
        _ => Err(usage()),
    }
}

/// Writes `line` to `out`.
pub(crate) fn say(out: &mut dyn Write, line: &str) -> Result<(), String> {
    writeln!(out, "{line}").map_err(message)
}

/// The message of `e`.
fn message(e: impl std::fmt::Display) -> String {
    e.to_string()
}

/// The classes of `spec`: `all`, every class of the core, `fp`, every class of the FPU, or slugs separated by commas.
fn classes(spec: &str) -> Result<Vec<Class>, String> {
    match spec {
        "all" => return Ok(Class::all()),
        "fp" => return Ok(Class::of(Set::Fpu)),
        _ => {}
    }
    spec.split(',')
        .map(|s| Class::find(s).ok_or_else(|| format!("unknown class {s} (see `list`)")))
        .collect()
}

fn inputs_cmd(opts: &Opts, out: &mut dyn Write) -> Result<i32, String> {
    let classes = opts.classes("inputs")?;
    let made = each_class(&classes, opts.jobs, &|i| inputs(classes[i]));
    for (class, file) in classes.iter().zip(&made) {
        let path = opts.file("inputs", *class);
        write_file(&path, file.to_text())?;
        let n = file.inputs.len();
        say(
            out,
            &format!("inputs {}: {n} cases -> {}", class.slug(), path.display()),
        )?;
    }
    Ok(0)
}

/// The inputs files of `classes`.
fn read_inputs(opts: &Opts, classes: &[Class]) -> Result<Vec<InputFile>, String> {
    classes
        .iter()
        .map(|class| {
            let path = opts.file("inputs", *class);
            InputFile::parse(&read_file(&path)?).map_err(|e| format!("{}: {e}", path.display()))
        })
        .collect()
}

fn expect_cmd(opts: &Opts, out: &mut dyn Write) -> Result<i32, String> {
    let classes = opts.classes("expect")?;
    let inputs = read_inputs(opts, &classes)?;
    let mut expected = Vec::new();
    for (class, inputs) in classes.iter().zip(&inputs) {
        let path = opts.file("results", *class);
        let results = ResultFile::parse(&read_file(&path)?, inputs)
            .map_err(|e| format!("{}: {e}", path.display()))?;
        expected
            .push(expect(*class, inputs, &results).map_err(|e| format!("{}: {e}", class.slug()))?);
    }
    write_expected(opts, (&classes, &inputs), &expected, out).map(|()| 0)
}

/// Writes the expected file of each of `classes`, and its lines: a summary line, then per encoding the pairs and
/// triples no row can show; last the totals.
fn write_expected(
    opts: &Opts,
    (classes, inputs): (&[Class], &[InputFile]),
    expected: &[Expectation],
    out: &mut dyn Write,
) -> Result<(), String> {
    let mut all = 0;
    let mut by_masks: BTreeMap<bool, usize> = BTreeMap::new();
    for ((class, inputs), e) in classes.iter().zip(inputs).zip(expected) {
        let path = opts.file("expected", *class);
        write_file(&path, e.expected.to_text(inputs))?;
        all += inputs.inputs.len();
        for line in &e.expected.lines {
            *by_masks.entry(line.masks != (0, 0)).or_default() += 1;
        }
        let slug = class.slug();
        let count = |c: &Count| format!("{} of {} ({} left)", c.shown, c.of, c.left);
        let mut lines = vec![format!(
            "expect {slug}: {} cases, pairs {}, triples {} -> {}",
            inputs.inputs.len(),
            count(&e.pairs),
            count(&e.triples),
            path.display()
        )];
        lines.extend(e.never.iter().map(|line| format!("never {slug} {line}")));
        lines.iter().try_for_each(|line| say(out, line))?;
    }
    say(
        out,
        &format!(
            "expect: {all} cases, {} with the case's own masks",
            by_masks.get(&true).copied().unwrap_or(0)
        ),
    )
}

/// The text of the file `path`.
pub(crate) fn read_file(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes `text` to `path`, its directory created; a text the format couldn't make fails with why.
pub(crate) fn write_file(path: &Path, text: Result<String, FormatError>) -> Result<(), String> {
    let text = text.map_err(|e| format!("{}: {e}", path.display()))?;
    let dir = path.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(path, text))
        .map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests;

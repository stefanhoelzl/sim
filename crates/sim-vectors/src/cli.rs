//! The commands of `./x vectors`: the three steps `inputs`, `record`, and `expect`, `gen`, which runs them with Unicorn
//! and QEMU, `list`, and `conformance`, which `./x vectors` runs before `record` and `gen`.
//!
//! `inputs` writes each class's inputs from its plan, `record` runs them on one oracle and writes its results, `expect`
//! merges the results into the expected outcomes and the disagreements; each overwrites its files, and the git diff is
//! the review. `list` lists the classes, and `conformance` runs the cases every oracle must reproduce. The oracles come
//! from the caller, so this crate stays free of the GPL Unicorn.

use std::collections::BTreeMap;
use std::io::Write;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

use crate::cases::Class;
use crate::conformance::failures;
use crate::expect::{Count, Expectation, expect};
use crate::format::{InputFile, ResultFile};
use crate::inputs::inputs;
use crate::oracle::MakeOracle;
use crate::parallel::{Slot, each_class};
use crate::record::record;

/// The oracles `gen` records and `expect` merges, in the order of the expected files' headers.
pub const ORACLES: [&str; 2] = ["unicorn", "qemu"];

/// The usage.
pub const USAGE: &str = "usage: sim-vectors inputs --class <slug|a,b|all> [--root DIR] [--jobs N]
       sim-vectors record --oracle <unicorn|qemu> --class <slug|a,b|all> [--root DIR] [--jobs N]
       sim-vectors expect --class <slug|a,b|all> [--root DIR]
       sim-vectors gen --class <slug|a,b|all> [--root DIR] [--jobs N]
       sim-vectors list
       sim-vectors conformance";

/// Runs the command `args` with the oracles `oracle` makes by name, writing to `out`; the exit code: 0 done, 1 a
/// conformance case an oracle gets wrong, 2 a usage or host error.
pub fn run(args: &[String], oracle: &mut MakeOracle<'_>, out: &mut dyn Write) -> i32 {
    match dispatch(args, oracle, out) {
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
    oracle: Option<String>,
    root: PathBuf,
    jobs: NonZeroUsize,
}

impl Opts {
    /// The options of `args`.
    fn parse(args: &[String]) -> Result<Self, String> {
        let mut o = Self {
            class: None,
            oracle: None,
            root: PathBuf::from("tests/vectors"),
            jobs: default_jobs(std::env::var("CARGO_BUILD_JOBS").ok().as_deref()),
        };
        let mut it = args.iter();
        while let Some(flag) = it.next() {
            let value = it.next().ok_or_else(|| format!("{flag} needs a value"))?;
            match flag.as_str() {
                "--class" => o.class = Some(value.clone()),
                "--oracle" => o.oracle = Some(value.clone()),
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

fn dispatch(
    args: &[String],
    oracle: &mut MakeOracle<'_>,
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
        "inputs" => inputs_cmd(&opts, oracle, out),
        "record" => record_cmd(&opts, oracle, out),
        "expect" => expect_cmd(&opts, out),
        "gen" => gen_cmd(&opts, oracle, out),
        "conformance" => conformance(oracle, out),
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

/// The classes `--class all` leaves out, each with its reason, agreed by the human.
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

/// The inputs of `classes`, on the threads of `opts`; no oracle is made.
fn make_inputs(
    opts: &Opts,
    classes: &[Class],
    oracle: &mut MakeOracle<'_>,
) -> Result<Vec<InputFile>, String> {
    each_class(classes, opts.jobs, ("", oracle), &|i, _, _| {
        Ok(inputs(classes[i]))
    })
}

/// The results of `inputs`, one file for each of `classes`, on the oracle `name`.
fn make_results(
    opts: &Opts,
    (classes, inputs): (&[Class], &[InputFile]),
    name: &str,
    oracle: &mut MakeOracle<'_>,
) -> Result<Vec<ResultFile>, String> {
    let work = |i: usize, slot: &mut Slot<'_, '_>, stop: &_| record(&inputs[i], slot.get()?, stop);
    each_class(classes, opts.jobs, (name, oracle), &work)
}

/// What `expect` gives for each of `classes` from its `inputs` and its `results`, one list per oracle.
fn make_expected(
    (classes, inputs): (&[Class], &[InputFile]),
    results: &[Vec<ResultFile>],
) -> Result<Vec<Expectation>, String> {
    let each = classes.iter().zip(inputs).enumerate();
    each.map(|(i, (class, inputs))| {
        let of: Vec<ResultFile> = results.iter().map(|r| r[i].clone()).collect();
        expect(*class, inputs, &of).map_err(|e| format!("{}: {e}", class.slug()))
    })
    .collect()
}

fn inputs_cmd(
    opts: &Opts,
    oracle: &mut MakeOracle<'_>,
    out: &mut dyn Write,
) -> Result<i32, String> {
    let classes = opts.classes("inputs")?;
    make_inputs(opts, &classes, oracle).and_then(|made| {
        let mut each = classes.iter().zip(&made);
        each.try_for_each(|(class, file)| write_inputs(opts, *class, file, out))
            .map(|()| 0)
    })
}

/// Writes the inputs `file` of `class` and its line.
fn write_inputs(
    opts: &Opts,
    class: Class,
    file: &InputFile,
    out: &mut dyn Write,
) -> Result<(), String> {
    let path = opts.file("inputs", class);
    let text = file.to_text().map_err(message);
    text.and_then(|text| write_file(&path, &text))?;
    let n = file.inputs.len();
    say(
        out,
        &format!("inputs {}: {n} cases -> {}", class.slug(), path.display()),
    )
}

/// The oracle of `--oracle`, one of [`ORACLES`].
fn oracle_of(opts: &Opts) -> Result<&str, String> {
    let name = opts.oracle.as_deref().ok_or("record needs --oracle")?;
    ORACLES
        .contains(&name)
        .then_some(name)
        .ok_or_else(|| format!("unknown oracle {name} (one of {})", ORACLES.join(", ")))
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

fn record_cmd(
    opts: &Opts,
    oracle: &mut MakeOracle<'_>,
    out: &mut dyn Write,
) -> Result<i32, String> {
    let name = oracle_of(opts)?;
    let classes = opts.classes("record")?;
    let inputs = read_inputs(opts, &classes)?;
    let results = make_results(opts, (&classes, &inputs), name, oracle)?;
    let mut each = classes.iter().zip(&inputs).zip(&results);
    each.try_for_each(|((class, inputs), file)| write_results(opts, *class, (inputs, file), out))
        .map(|()| 0)
}

/// Writes the results `file` of `class`, of its `inputs`, and its line.
fn write_results(
    opts: &Opts,
    class: Class,
    (inputs, file): (&InputFile, &ResultFile),
    out: &mut dyn Write,
) -> Result<(), String> {
    let path = opts.file(&format!("results/{}", file.oracle), class);
    let text = file.to_text(inputs).map_err(message);
    text.and_then(|text| write_file(&path, &text))?;
    let n = file.results.len();
    let slug = class.slug();
    say(
        out,
        &format!(
            "record {slug} [{}]: {n} cases -> {}",
            file.oracle,
            path.display()
        ),
    )
}

fn expect_cmd(opts: &Opts, out: &mut dyn Write) -> Result<i32, String> {
    let classes = opts.classes("expect")?;
    let inputs = read_inputs(opts, &classes)?;
    let mut results = Vec::new();
    for name in ORACLES {
        let mut of = Vec::new();
        for (class, inputs) in classes.iter().zip(&inputs) {
            let path = opts.file(&format!("results/{name}"), *class);
            let text = read_file(&path)?;
            of.push(
                ResultFile::parse(&text, inputs).map_err(|e| format!("{}: {e}", path.display()))?,
            );
        }
        results.push(of);
    }
    let expected = make_expected((&classes, &inputs), &results)?;
    write_expected(opts, (&classes, &inputs), &expected, out).map(|()| 0)
}

/// Writes the expected and the disagreements files of each of `classes`, and their lines: a summary line, then a line
/// per pair left with the reasons of its rows, per encoding the pairs and triples no row can show, and the unexpected
/// outcomes; last the totals.
fn write_expected(
    opts: &Opts,
    (classes, inputs): (&[Class], &[InputFile]),
    expected: &[Expectation],
    out: &mut dyn Write,
) -> Result<(), String> {
    let mut all = (0, 0, BTreeMap::new());
    for ((class, inputs), e) in classes.iter().zip(inputs).zip(expected) {
        let path = opts.file("expected", *class);
        let disagreements = opts.file("disagreements", *class);
        let texts = e.expected.to_text(inputs).and_then(|expected| {
            let other = e.disagreements.to_text(inputs);
            other.map(|disagreements| (expected, disagreements))
        });
        texts.map_err(message).and_then(|(expected, other)| {
            write_file(&path, &expected).and_then(|()| write_file(&disagreements, &other))
        })?;
        let (outcomes, reasons) = e.totals();
        all.0 += inputs.inputs.len();
        all.1 += outcomes;
        for (r, n) in &reasons {
            *all.2.entry(*r).or_insert(0) += n;
        }
        let slug = class.slug();
        let count = |c: &Count| format!("{} of {} ({} left)", c.shown, c.of, c.left);
        let by: Vec<String> = e.counts.iter().map(|(k, v)| format!("{k}:{v}")).collect();
        let mut lines = vec![format!(
            "expect {slug}: {} cases, {outcomes} expected, {}, pairs {}, triples {}, disagreements [{}] -> {}",
            inputs.inputs.len(),
            reasons_text(&reasons),
            count(&e.pairs),
            count(&e.triples),
            by.join(" "),
            path.display()
        )];
        lines.extend(e.left.iter().map(|line| format!("left {slug} {line}")));
        lines.extend(e.never.iter().map(|line| format!("never {slug} {line}")));
        lines.extend(e.unexpected.iter().map(|line| format!("unexpected {line}")));
        lines.iter().try_for_each(|line| say(out, line))?;
    }
    say(
        out,
        &format!(
            "expect: {} cases, {} expected, {}",
            all.0,
            all.1,
            reasons_text(&all.2)
        ),
    )
}

/// The count of each reason, `-<reason> <n>`, separated by commas.
fn reasons_text(reasons: &BTreeMap<crate::format::Reason, usize>) -> String {
    let each = crate::format::Reason::ALL.map(|r| {
        let n = reasons.get(&r).copied().unwrap_or(0);
        format!("-{} {n}", r.name())
    });
    each.join(", ")
}

fn gen_cmd(opts: &Opts, oracle: &mut MakeOracle<'_>, out: &mut dyn Write) -> Result<i32, String> {
    let classes = opts.classes("gen")?;
    let inputs = make_inputs(opts, &classes, oracle);
    let results = inputs.and_then(|inputs| {
        let each = ORACLES.map(|name| make_results(opts, (&classes, &inputs), name, oracle));
        let results: Vec<Vec<ResultFile>> = each.into_iter().collect::<Result<_, _>>()?;
        Ok((inputs, results))
    })?;
    let (inputs, results) = &results;
    make_expected((&classes, inputs), results).and_then(|expected| {
        let mut each = classes.iter().zip(inputs).enumerate();
        each.try_for_each(|(i, (class, file))| {
            write_inputs(opts, *class, file, out)?;
            let mut of = results.iter();
            of.try_for_each(|r| write_results(opts, *class, (file, &r[i]), out))
        })?;
        write_expected(opts, (&classes, inputs), &expected, out).map(|()| 0)
    })
}

/// The text of the file `path`.
fn read_file(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

/// Writes `text` to `path`, its directory created.
fn write_file(path: &Path, text: &str) -> Result<(), String> {
    let dir = path.parent().unwrap_or(Path::new(""));
    std::fs::create_dir_all(dir)
        .and_then(|()| std::fs::write(path, text))
        .map_err(|e| format!("{}: {e}", path.display()))
}

/// Runs the conformance cases on every oracle of [`ORACLES`] and prints each one it gets wrong.
fn conformance(oracle: &mut MakeOracle<'_>, out: &mut dyn Write) -> Result<i32, String> {
    let mut wrong = 0;
    for name in ORACLES {
        let mut made = oracle(name).map_err(message)?;
        for failure in failures(made.as_mut()) {
            wrong += 1;
            say(out, &format!("FAIL conformance [{name}]: {failure}"))?;
        }
    }
    let verdict = if wrong == 0 { "OK" } else { "FAIL" };
    say(out, &format!("{verdict} conformance: {wrong} failures"))?;
    Ok(i32::from(wrong != 0))
}

#[cfg(test)]
mod tests;

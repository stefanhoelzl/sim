//! The commands of `./x vectors programs` that run natively: `inputs`, `expect`, and `list`.
//!
//! `inputs` writes the programs that the plan generates, then checks every file against the plan and the rules, and
//! `expect` writes the expected outcomes from the board's results, each against its claim. `record` and `gen` run the
//! programs on the board (`vectors-oracle programs`, hardware/fw).

use std::io::Write;
use std::path::{Path, PathBuf};

use super::case::{Case, of};
use super::plan::groups;
use super::rules::check;
use crate::cli::{read_file, say, write_file};
use crate::format::programs::{
    Expected, ExpectedFile, ResultFile, Run, hash, needs_text, with_accesses,
};

/// The usage.
pub(crate) const USAGE: &str = "usage: sim-vectors programs inputs|expect [--group <name|a,b|all>] [--root DIR]
       sim-vectors programs list
`programs record` and `programs gen` run on the board: ./x vectors programs record [--group G] [--all] [--verify], \\
./x vectors programs gen [--group G]";

/// The groups and the root of the options `args`: `--group`, else every group, and `--root`.
fn options(args: &[String]) -> Result<(Vec<&'static str>, PathBuf), String> {
    let mut chosen = groups();
    let mut root = PathBuf::from("tests/vectors/programs");
    for pair in args.chunks(2) {
        match pair {
            [flag, value] if flag == "--group" => chosen = named(value)?,
            [flag, value] if flag == "--root" => root = PathBuf::from(value),
            _ => return Err(format!("not an option and its value: {}", pair.join(" "))),
        }
    }
    Ok((chosen, root))
}

/// The groups of `spec`: `all`, every group, or names separated by commas.
fn named(spec: &str) -> Result<Vec<&'static str>, String> {
    let all = groups();
    if spec == "all" {
        return Ok(all);
    }
    let find = |s: &str| all.iter().copied().find(|g| *g == s);
    spec.split(',')
        .map(|s| find(s).ok_or_else(|| format!("unknown group {s} (see `programs list`)")))
        .collect()
}

/// Runs the command `args` after the word `programs`; the exit code.
///
/// # Errors The usage for another command, a program that isn't the plan's or breaks a rule, a result that is missing
/// or doesn't hold its claim, and the files' errors.
pub(crate) fn dispatch(args: &[String], out: &mut dyn Write) -> Result<i32, String> {
    let (cmd, rest) = args.split_first().ok_or(USAGE)?;
    let (groups, root) = options(rest)?;
    match cmd.as_str() {
        "list" => groups.iter().try_for_each(|g| list(g, out))?,
        "inputs" => {
            for group in groups {
                write(&root, group)?;
                let n = inputs(&root, group)?;
                say(out, &format!("inputs {group}: {n} programs"))?;
            }
        }
        "expect" => {
            for group in groups {
                let path = file(&root, "expected", group);
                let expected = expect(&root, group)?;
                write_file(&path, expected.to_text())?;
                let n = expected.lines.len();
                let path = path.display();
                say(out, &format!("expect {group}: {n} programs -> {path}"))?;
            }
        }
        _ => return Err(USAGE.into()),
    }
    Ok(0)
}

/// The file of `group` in the directory `dir` of `root`.
fn file(root: &Path, dir: &str, group: &str) -> PathBuf {
    root.join(dir).join(format!("{group}.txt"))
}

/// Lists the programs of `group`.
fn list(group: &str, out: &mut dyn Write) -> Result<(), String> {
    of(group).iter().try_for_each(|p| {
        let needs = needs_text(&p.needs());
        let shows = p.shows.join(", ");
        say(
            out,
            &format!("{group}/{}: needs {needs}, shows {shows}", p.name),
        )
    })
}

/// Writes the files of `group` that the plan generates.
fn write(root: &Path, group: &str) -> Result<(), String> {
    of(group).iter().try_for_each(|p| match p.text() {
        Some(text) => write_file(&input(root, group, &p.name), Ok(text.into())),
        None => Ok(()),
    })
}

/// The file of the program `name` of `group`.
fn input(root: &Path, group: &str, name: &str) -> PathBuf {
    root.join(format!("inputs/{group}/{name}.s"))
}

/// Fails unless the files of `group` under `root` are the plan's programs, each with its rules kept, the text of one
/// that the plan generates, and the blocks that the plan says it needs; how many they are.
pub(super) fn inputs(root: &Path, group: &str) -> Result<usize, String> {
    let dir = root.join("inputs").join(group);
    let programs = of(group);
    let mut names = entries(&dir)?;
    names.retain(|n| programs.iter().all(|p| format!("{}.s", p.name) != *n));
    if let Some(name) = names.first() {
        return Err(format!("{group}/{name}: no program of the plan"));
    }
    for p in &programs {
        let id = format!("{group}/{}", p.name);
        let text = read_file(&input(root, group, &p.name))?;
        if p.text().is_some_and(|plan| plan != text) {
            return Err(format!("{id}: not the plan's text"));
        }
        let facts = check(&text).map_err(|e| format!("{id}: {e}"))?;
        if facts.leaves_stack && !p.leaves_stack() {
            return Err(format!("{id}: a stack out of its window, not by the plan"));
        }
        let needs = p.needs();
        if facts.needs != needs {
            return Err(format!(
                "{id}: the plan has the needs {}, its text {}",
                needs_text(&needs),
                needs_text(&facts.needs)
            ));
        }
    }
    Ok(programs.len())
}

/// The names of the files and directories of `dir`, sorted.
pub(super) fn entries(dir: &Path) -> Result<Vec<String>, String> {
    let name = |e: std::io::Result<std::fs::DirEntry>| {
        e.map(|e| e.file_name().to_string_lossy().into_owned())
    };
    let entries = std::fs::read_dir(dir).and_then(|d| d.map(name).collect());
    let mut names: Vec<String> = entries.map_err(|e| format!("{}: {e}", dir.display()))?;
    names.sort();
    Ok(names)
}

/// The expected outcomes of `group` from its results under `root`: each program's result, current by its hash, with
/// the blocks it needs, its claim checked.
pub(super) fn expect(root: &Path, group: &str) -> Result<ExpectedFile, String> {
    let path = file(root, "results", group);
    let results = ResultFile::parse(&read_file(&path)?);
    let results = results.map_err(|e| format!("{}: {e}", path.display()))?;
    let shared = [
        read_file(&root.join("common.inc"))?,
        read_file(&root.join("link.ld"))?,
    ];
    let line = |p: &Case| {
        let [common, link] = &shared;
        let source = read_file(&input(root, group, &p.name))?.into_bytes();
        let accesses = || read_file(&root.join("accesses.inc")).map(String::into_bytes);
        let source = with_accesses(source, accesses)?;
        let hash = hash(&source, common.as_bytes(), link.as_bytes());
        let current = |r: &&Run| r.name == p.name && r.hash == hash;
        let run = results.results.iter().map(|r| &r.run).find(current);
        let run = run.ok_or_else(|| format!("{group}/{}: no current result", p.name))?;
        let held = p.claim.check(&run.outcome);
        held.map_err(|e| format!("{group}/{}: not its claim: {e}", p.name))?;
        Ok(Expected {
            needs: p.needs(),
            run: run.clone(),
        })
    };
    Ok(ExpectedFile {
        group: group.into(),
        lines: of(group).iter().map(line).collect::<Result<_, String>>()?,
    })
}

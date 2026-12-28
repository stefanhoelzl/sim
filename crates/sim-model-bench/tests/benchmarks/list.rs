//! The list of the benchmarks and each one's verdict (specs/architecture/benchmarks.md, "The list"). The list is
//! `bench/numbers.toml`'s `[elfs]`, which the speed check holds current: `common.BENCHMARKS` in its order, read by a
//! reader of the line format `./x bench` writes (`bench.text`), the line `[elfs]`, then one line `"<name>" =
//! "<sha256>"` per benchmark up to the next blank line. Each entry has its stored cycles (`cycles.rs`), and its
//! expected lines in the file of the build list it belongs to, by the word its name starts with, as
//! `common.membench_lines` chooses by list membership (`tools/bench/test_expected.py` checks that the two agree).

use crate::cycles::STORED;

/// The file the list comes from.
const NUMBERS: &str = include_str!("../../../../bench/numbers.toml");

/// `CoreMark`'s expected lines, in output order; `#` lines are comments.
pub(crate) const COREMARK_EXPECTED: &str =
    include_str!("../../../../bench/firmware/coremark-port/expected.txt");

/// The expected files in membench's format, `<benchmark> <line>` per line, by the word of the build list (each name of
/// the list starts with it, followed by `-` or nothing).
const EXPECTED: [(&str, &str); 6] = [
    (
        "embench",
        include_str!("../../../../bench/firmware/embench-port/expected.txt"),
    ),
    (
        "membench",
        include_str!("../../../../bench/firmware/membench/expected.txt"),
    ),
    (
        "irqbench",
        include_str!("../../../../bench/firmware/irqbench/expected.txt"),
    ),
    (
        "sigbench",
        include_str!("../../../../bench/firmware/sigbench/expected.txt"),
    ),
    (
        "fpbench",
        include_str!("../../../../bench/firmware/fpbench/expected.txt"),
    ),
    (
        "dmabench",
        include_str!("../../../../bench/firmware/dmabench/expected.txt"),
    ),
];

/// The names of `[elfs]` in `text`, in order.
///
/// # Panics
/// Without a line `[elfs]`, with no name in it, or with a line of it in another format, the line named.
fn names(text: &str) -> Vec<&str> {
    let mut lines = text.lines().enumerate();
    lines
        .by_ref()
        .find(|(_, line)| *line == "[elfs]")
        .unwrap_or_else(|| panic!("bench/numbers.toml: no line [elfs]"));
    let names: Vec<&str> = lines
        .take_while(|(_, line)| !line.is_empty())
        .map(|(k, line)| {
            name(line).unwrap_or_else(|| {
                panic!(
                    "bench/numbers.toml:{}: not `\"<name>\" = \"<sha256>\"`: {line:?}",
                    k + 1
                )
            })
        })
        .collect();
    assert!(
        !names.is_empty(),
        "bench/numbers.toml: [elfs] lists no benchmark"
    );
    names
}

/// The name of the line `"<name>" = "<sha256>"`, or `None` for another format.
fn name(line: &str) -> Option<&str> {
    let (name, hash) = line.split_once(" = ")?;
    let name = name.strip_prefix('"')?.strip_suffix('"')?;
    let hash = hash.strip_prefix('"')?.strip_suffix('"')?;
    let named = !name.is_empty() && !name.contains('"');
    (named && hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit())).then_some(name)
}

/// The list's entries: each name of `[elfs]` with its stored cycles at `BKPT #1`, `#2`, and `#0`.
///
/// # Panics
/// For a list `names` refuses, a name of it without stored cycles, or stored cycles of a name not in it.
pub(crate) fn entries() -> Vec<(&'static str, [u64; 3])> {
    let names = names(NUMBERS);
    let unlisted: Vec<&str> = STORED
        .iter()
        .map(|&(name, _)| name)
        .filter(|name| !names.contains(name))
        .collect();
    assert!(
        unlisted.is_empty(),
        "cycles.rs: stored cycles of {unlisted:?}, not in bench/numbers.toml's [elfs]"
    );
    names
        .into_iter()
        .map(|name| {
            let stored = STORED.iter().find(|&&(stored, _)| stored == name);
            let &(_, cycles) = stored.unwrap_or_else(|| {
                panic!("{name}: in bench/numbers.toml's [elfs], without stored cycles in cycles.rs")
            });
            (name, cycles)
        })
        .collect()
}

/// The expected lines of `name` in the file of its build list's word, in order.
///
/// # Panics
/// For a word without a file, or a name without lines in its file.
fn expected_lines(name: &str) -> Vec<&'static str> {
    let word = name.split('-').next().unwrap_or(name);
    let &(_, file) = EXPECTED
        .iter()
        .find(|&&(listed, _)| listed == word)
        .unwrap_or_else(|| panic!("{name}: no expected file for the word {word:?}"));
    let lines: Vec<&str> = file
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .filter_map(|line| line.split_once(' '))
        .filter(|&(benchmark, _)| benchmark == name)
        .map(|(_, line)| line)
        .collect();
    assert!(!lines.is_empty(), "{name}: no lines in its expected file");
    lines
}

/// The verdict on the output `out` of the benchmark `name`, `common.verdict`'s rule: `CoreMark`'s lines in order with
/// no other line holding `ERROR`; every other benchmark's output exactly its lines.
///
/// # Panics
/// For an output the verdict refuses: its first divergence.
pub(crate) fn verdict(name: &str, out: &str) {
    if name == "coremark" {
        coremark(out);
        return;
    }
    let (out, want): (Vec<&str>, _) = (out.lines().collect(), expected_lines(name));
    if let Some(k) = (0..out.len().max(want.len())).find(|&k| out.get(k) != want.get(k)) {
        panic!(
            "{name}: output line {} is {:?}, not {:?}",
            k + 1,
            out.get(k),
            want.get(k)
        );
    }
}

/// `CoreMark`'s verdict: its lines of `COREMARK_EXPECTED` in order, and no other line holding `ERROR`.
fn coremark(out: &str) {
    let want: Vec<&str> = COREMARK_EXPECTED
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    let mut lines = out.lines();
    for line in &want {
        assert!(
            lines.any(|got| got == *line),
            "coremark: no line {line:?} in order"
        );
    }
    if let Some(extra) = out
        .lines()
        .find(|line| line.contains("ERROR") && !want.contains(line))
    {
        panic!("coremark: another ERROR line: {extra:?}");
    }
}

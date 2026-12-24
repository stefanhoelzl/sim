//! The replay of the board's programs (tests/vectors/README.md, "The programs"): each program of
//! `tests/vectors/programs/expected/` whose blocks are all built runs on a Cortex-M33 from the start state to its end,
//! and its whole outcome is the one that the STM32U575 gave; every other one is counted by the blocks it waits for.
//! The expected files alone are read: they hold the image that the board ran.
//!
//! ```text
//!  expected/<group>.txt ──► a shard's lines ──► the reader ──► needs built? ── no ──► counted by the missing blocks
//!                                                                 │ yes
//!                                                                 ▼
//!                                   the start state, the run to its end, the outcome ──► the board's?
//! ```
//!
//! The cases are split over the tests by their number, not by their names, so that a new file's cases run with no
//! change here, and each test keeps the unit tests' limits. A failure names its cases, each with the words that differ.

#![expect(
    clippy::expect_used,
    reason = "test helpers: a file that fails to read or parse fails its test"
)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
use sim_test_support as _;

mod checks;
mod machine;

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use sim_test_support::test_each;
use sim_vectors_format::programs::{Expected, ExpectedFile, Need, Outcome, start};

/// The blocks that are built: a case that needs these alone runs.
const BUILT: [Need; 3] = [Need::Scb, Need::Nvic, Need::Line];

/// The tests that the cases are split over, 8 times 8: with 721 cases a test has 11 or 12, and one whose 12 all run takes
/// about 30 ms of CPU under coverage.
const SHARDS: usize = 64;

test_each!(shard_agrees_with_the_board; [s0 = 0, s1 = 1, s2 = 2, s3 = 3, s4 = 4, s5 = 5, s6 = 6, s7 = 7]; [
    s0 = 0, s1 = 1, s2 = 2, s3 = 3, s4 = 4, s5 = 5, s6 = 6, s7 = 7,
]);

/// Each case of the shard `8 * eight + one` runs with the board's outcome, or waits.
fn shard_agrees_with_the_board(eight: usize, one: usize) {
    let shard = 8 * eight + one;
    let cases = cases(shard);
    let count = cases.len();
    let replay = replay(cases);
    let differences = replay.differences.join("\n");
    assert!(differences.is_empty(), "{differences}");
    let waiting: usize = replay.waiting.values().map(Vec::len).sum();
    assert_eq!(replay.ran.len() + waiting, count, "each runs or waits");
}

/// What a replay of some cases gives, each case as `<group>/<name>`.
#[derive(Default)]
struct Replay {
    /// The cases that ran.
    ran: Vec<String>,
    /// The cases that wait, by the names of the blocks that aren't built.
    waiting: BTreeMap<String, Vec<String>>,
    /// The cases that ran and differ from the board, each with its words that differ.
    differences: Vec<String>,
}

/// Runs each of `cases`, a case with its group's name, whose blocks are built, and compares its outcome with the
/// board's.
fn replay(cases: impl IntoIterator<Item = (String, Expected)>) -> Replay {
    let mut replay = Replay::default();
    for (group, case) in cases {
        let name = format!("{group}/{}", case.run.name);
        let missing = missing(&case.needs);
        if !missing.is_empty() {
            replay.waiting.entry(missing).or_default().push(name);
            continue;
        }
        let compared = machine::run(&case.run.image).and_then(|sim| compare(&case, &sim));
        if let Err(difference) = compared {
            replay.differences.push(format!("{name}: {difference}"));
        }
        replay.ran.push(name);
    }
    replay
}

/// The names of the blocks of `needs` that aren't built, a comma between.
fn missing(needs: &BTreeSet<Need>) -> String {
    let built = BTreeSet::from(BUILT);
    let names: Vec<&str> = needs.difference(&built).map(|n| n.name()).collect();
    names.join(",")
}

/// The whole outcome `sim` against the board's of `case`; the error has the words of each that the other lacks, as the
/// expected files write them: what differs from the start state.
fn compare(case: &Expected, sim: &Outcome) -> Result<(), String> {
    let board = &case.run.outcome;
    if board == sim {
        return Ok(());
    }
    let from = start(&case.run.image)?;
    let [board, sim] = [board, sim].map(|outcome| outcome.to_fields(&from));
    let (of_board, of_sim) = (only(&board, &sim), only(&sim, &board));
    Err(format!("the board {of_board}, sim {of_sim}"))
}

/// The words of the outcome's text `text` that `other` lacks, or `nothing`.
fn only(text: &str, other: &str) -> String {
    let (words, others) = (words(text), words(other));
    let own: Vec<&str> = words.into_iter().filter(|w| !others.contains(w)).collect();
    if own.is_empty() {
        "nothing".to_owned()
    } else {
        own.join(" ")
    }
}

/// The words of an outcome's text: its end, such as `bkpt 0`, then each change.
fn words(text: &str) -> Vec<&str> {
    let (end, changes) = text.split_once('|').unwrap_or((text, ""));
    let changes = changes.split(['|', ' ']).filter(|w| !w.is_empty());
    core::iter::once(end).chain(changes).collect()
}

/// The directory of the expected files.
fn directory() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/programs/expected")
}

/// The texts of the directory's files by their groups, the files' names, in the order of the names.
fn files() -> BTreeMap<String, String> {
    let entries = std::fs::read_dir(directory()).expect("the directory of the expected files");
    let file = |entry: std::io::Result<std::fs::DirEntry>| {
        let path = entry.expect("an entry of the directory").path();
        let group = path.file_stem().expect("a file's name").to_string_lossy();
        let text = std::fs::read_to_string(&path).expect("an expected file reads");
        (group.into_owned(), text)
    };
    entries.map(file).collect()
}

/// The part of each of `files` that is `shard`'s: its header, then its lines, every [`SHARDS`]th of all, so that the
/// cases of one group, which cost alike, spread over the shards.
fn parts(files: &BTreeMap<String, String>, shard: usize) -> BTreeMap<&str, String> {
    let all = files.iter().flat_map(|(group, text)| {
        let (header, lines) = text.split_once('\n').unwrap_or((text, ""));
        lines.lines().map(move |line| (group, header, line))
    });
    let mut parts = BTreeMap::new();
    for (group, header, line) in all.skip(shard).step_by(SHARDS) {
        let part = parts
            .entry(group.as_str())
            .or_insert_with(|| header.to_owned());
        part.push('\n');
        part.push_str(line);
    }
    parts
}

/// The cases of `shard`, each with its group.
fn cases(shard: usize) -> Vec<(String, Expected)> {
    let files = files();
    let read = |(group, text): (&str, String)| {
        let file = read(group, &text).expect("an expected file");
        let group = group.to_owned();
        file.lines.into_iter().map(move |e| (group.clone(), e))
    };
    parts(&files, shard).into_iter().flat_map(read).collect()
}

/// The expected file of `text`, the text of the group `group`, or the reader's error with that name.
fn read(group: &str, text: &str) -> Result<ExpectedFile, String> {
    ExpectedFile::parse(text).map_err(|e| format!("{group}: {e}"))
}

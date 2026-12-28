//! The table of `membench-registers`', `sigbench`'s, and `dmabench`'s rates is current
//! (specs/architecture/bench-board.md, "The guest's time"): `bench/rates.toml`, from which the competitors' bench clock takes sim's cycles per
//! instruction of each ELF, written by `tools/bench/rates.py`. A changed kernel changes its ELF's hash in
//! `bench/numbers.toml`, which the speed check holds current, and a changed cost moves its stored cycles
//! (`cycles.rs`), so either fails here until the table is written anew. In a window that sleeps, a changed cost can move
//! `idle` and `instructions` alone, which only `rates.py` shows.

use crate::list;

/// The table: per ELF the line `[<name>]`, then `elf = "<sha256>"`, `cycles = <n>`, `idle = <n>`, and `instructions = <n>`;
/// a blank line between two, and `#` comments.
const RATES: &str = include_str!("../../../../bench/rates.toml");

/// The file that holds each ELF's hash, in the lines `"<name>" = "<sha256>"` of `[elfs]`.
const NUMBERS: &str = include_str!("../../../../bench/numbers.toml");

/// An ELF's entry in the table.
#[derive(Debug, PartialEq)]
struct Rate {
    name: &'static str,
    elf: &'static str,
    cycles: u64,
    idle: u64,
    instructions: u64,
}

/// The table's entries, in order.
///
/// # Panics
/// For an entry in another format, the entry named.
fn rates() -> Vec<Rate> {
    let lines: Vec<&str> = RATES
        .lines()
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect();
    lines
        .chunks(5)
        .map(|entry| {
            rate(entry).unwrap_or_else(|| {
                panic!(
                    "bench/rates.toml: not a name, elf, cycles, idle, and instructions: {entry:?}"
                )
            })
        })
        .collect()
}

/// The entry of its five lines, or `None` for another format.
fn rate(entry: &[&'static str]) -> Option<Rate> {
    let &[name, elf, cycles, idle, instructions] = entry else {
        return None;
    };
    Some(Rate {
        name: name.strip_prefix('[')?.strip_suffix(']')?,
        elf: elf.strip_prefix("elf = \"")?.strip_suffix('"')?,
        cycles: cycles.strip_prefix("cycles = ")?.parse().ok()?,
        idle: idle.strip_prefix("idle = ")?.parse().ok()?,
        instructions: instructions.strip_prefix("instructions = ")?.parse().ok()?,
    })
}

/// The hash of the ELF `name` in `[elfs]`.
fn elf_hash(name: &str) -> Option<&'static str> {
    NUMBERS
        .lines()
        .skip_while(|line| *line != "[elfs]")
        .skip(1)
        .take_while(|line| !line.is_empty())
        .filter_map(|line| line.split_once(" = "))
        .find(|(listed, _)| listed.trim_matches('"') == name)
        .map(|(_, hash)| hash.trim_matches('"'))
}

#[test]
fn the_rates_are_of_the_current_elfs_and_their_stored_windows() {
    let rates = rates();
    let listed: Vec<(&str, [u64; 3])> = list::entries()
        .into_iter()
        .filter(|(name, _)| {
            ["membench-registers", "sigbench", "dmabench"]
                .iter()
                .any(|list| name.starts_with(list))
        })
        .collect();
    let names: Vec<&str> = rates.iter().map(|rate| rate.name).collect();
    let want: Vec<&str> = listed.iter().map(|&(name, _)| name).collect();
    assert_eq!(names, want, "the table's names and those of the list");
    let stale: Vec<String> = rates
        .iter()
        .zip(listed)
        .filter(|(rate, (name, [start, stop, _]))| {
            elf_hash(name) != Some(rate.elf)
                || rate.cycles != stop - start
                || !(1..=rate.cycles.saturating_sub(rate.idle)).contains(&rate.instructions)
        })
        .map(|(rate, (_, [start, stop, _]))| format!("{rate:?}, its window {}", stop - start))
        .collect();
    assert!(
        stale.is_empty(),
        "bench/rates.toml isn't current (another ELF, other cycles than the stored window's, or an \
         instruction under a cycle awake); uv run --no-project python -I tools/bench/rates.py --write:\n{}",
        stale.join("\n")
    );
}

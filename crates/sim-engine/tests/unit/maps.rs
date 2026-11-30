//! The arena's two maps (specs/planned/vectors-and-speed/two-maps.md): the protection of each map of the arena's
//! memfd, and a block of other code at an address that has run.

use sim::RunEnd;
use sim_engine::__private::{blocks, code_range, stats};
use sim_engine::Translator;

use crate::{B_SELF, CALL_LOOP, RAM_SIZE, core, memory, run};

/// A line of `/proc/self/maps`: the addresses, the protection, the device and inode, the path.
struct Map {
    start: usize,
    end: usize,
    protection: String,
    file: (String, String),
    path: String,
}

/// The maps of this process.
fn maps() -> Vec<Map> {
    let hex = |s: &str| usize::from_str_radix(s, 16).unwrap();
    std::fs::read_to_string("/proc/self/maps")
        .unwrap()
        .lines()
        .map(|line| {
            // `start-end protection offset device inode path`
            let mut words = line.split_ascii_whitespace();
            let mut next = || words.next().unwrap_or_default().to_owned();
            let (range, protection, _offset) = (next(), next(), next());
            let file = (next(), next());
            let (start, end) = range.split_once('-').unwrap();
            Map {
                start: hex(start),
                end: hex(end),
                protection,
                file,
                path: next(),
            }
        })
        .collect()
}

#[test]
fn the_arena_s_memfd_has_one_map_that_runs_and_one_that_writes() {
    let mut translator = Translator::new().unwrap();
    let mut core = core(&CALL_LOOP, &[]);
    assert_eq!(run(&mut translator, &mut core, 1000), RunEnd::BudgetSpent);
    let start = code_range(&translator).start;
    let maps = maps();
    let runs = maps
        .iter()
        .find(|m| (m.start..m.end).contains(&start))
        .unwrap();
    assert_eq!(runs.path, "/memfd:sim-arena");
    assert_eq!((runs.start, runs.protection.as_str()), (start, "r-xs"));
    // By device and inode: the name is that of every arena of the process.
    let mut arena: Vec<&Map> = maps.iter().filter(|m| m.file == runs.file).collect();
    arena.sort_by(|a, b| a.protection.cmp(&b.protection));
    let of: Vec<(&str, usize)> = arena
        .iter()
        .map(|m| (m.protection.as_str(), m.end - m.start))
        .collect();
    assert_eq!(of, [("r-xs", 64 << 20), ("rw-s", 64 << 20)]);
}

#[test]
fn a_flushed_block_s_address_runs_the_different_code_placed_there() {
    // MOVS r0, #1; MOVS r1, #2 and MOVS r0, #3; MOVS r1, #4 (T1, §C2.4.119), a cycle each, each with B ., in which the
    // deadline falls.
    let mut translator = Translator::new().unwrap();
    let first = [0x2001, 0x2102, B_SELF];
    let mut core_one = core(&first, &[]);
    assert_eq!(run(&mut translator, &mut core_one, 3), RunEnd::BudgetSpent);
    assert_eq!((core_one.state.r[0], core_one.state.r[1]), (1, 2));
    let before = blocks(&translator);
    let second = [0x2003, 0x2104, B_SELF];
    let mut core_two = core(&second, &[]);
    // Another region layout flushes the cache.
    core_two.address_space = memory(&second, 2 * RAM_SIZE, &[]);
    assert_eq!(run(&mut translator, &mut core_two, 3), RunEnd::BudgetSpent);
    assert_eq!((core_two.state.r[0], core_two.state.r[1]), (3, 4));
    let after = blocks(&translator);
    assert_eq!(stats(&translator).flushes, 1);
    assert_eq!(after[0].range.start, before[0].range.start);
    assert_ne!(after[0].code, before[0].code);
}

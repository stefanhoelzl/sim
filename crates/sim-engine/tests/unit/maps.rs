//! The arena's two maps (specs/planned/vectors-and-speed/two-maps.md): the protection of each map of the arena's
//! memfd, a block of other code at an address that has run, and the code stack's guard and mapping.

use sim::CoreState;
use sim_engine::__private::{blocks, code_range, code_stack, stats, with_arena};
use sim_engine::Translator;

use crate::{B_SELF, CALL_LOOP, run, timed};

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
    let hex = |s: &str| usize::from_str_radix(s, 16).expect("an address of the maps is hex");
    std::fs::read_to_string("/proc/self/maps")
        .expect("/proc/self/maps reads")
        .lines()
        .map(|line| {
            // `start-end protection offset device inode path`
            let mut words = line.split_ascii_whitespace();
            let mut next = || words.next().unwrap_or_default().to_owned();
            let (range, protection, _offset) = (next(), next(), next());
            let file = (next(), next());
            let (start, end) = range.split_once('-').expect("a map's range is start-end");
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
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&CALL_LOOP, &[]);
    assert_eq!(run(&mut translator, &mut core, 1000), CoreState::Running);
    let start = code_range(&translator).start;
    let maps = maps();
    let runs = maps
        .iter()
        .find(|m| (m.start..m.end).contains(&start))
        .expect("a map holds the arena's code");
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

/// The code's stack is one anonymous mapping: a guard of 64 KiB without access at its bottom, then the stack, readable
/// and writable, up to the context, 2 MiB above the guard's first byte, which the same map holds.
#[test]
fn the_code_stack_is_a_guard_below_2_mib_less_it_and_the_context_above() {
    let translator = Translator::<sim_isa_armv8m::Armv8m, crate::Memories>::new()
        .expect("the translator builds");
    let stack = code_stack(&translator);
    assert_eq!(stack.end - stack.start, 2 << 20);
    let maps = maps();
    let guard = maps
        .iter()
        .find(|m| m.start == stack.start)
        .expect("a map starts at the code stack");
    let of = |m: &Map| (m.protection.clone(), m.end - m.start, m.path.clone());
    assert_eq!(of(guard), ("---p".to_owned(), 64 << 10, String::new()));
    let rest = maps
        .iter()
        .find(|m| m.start == guard.end)
        .expect("a map starts above the guard");
    assert_eq!((rest.protection.as_str(), rest.path.as_str()), ("rw-p", ""));
    assert!(rest.end > stack.end, "{:x} {:x}", rest.end, stack.end);
}

#[test]
fn a_flushed_block_s_address_runs_the_different_code_placed_there() {
    // MOVS r0, #1; MOVS r1, #2 and MOVS r0, #3; MOVS r1, #4 (T1, §C2.4.119), a cycle each, each with B ., in which the
    // deadline falls.
    let mut translator =
        with_arena(512 << 10).expect("a translator with the smallest arena builds");
    let first = [0x2001, 0x2102, B_SELF];
    let mut core_one = timed(&first, &[]);
    assert_eq!(run(&mut translator, &mut core_one, 3), CoreState::Running);
    assert_eq!((core_one.state().r[0], core_one.state().r[1]), (1, 2));
    let before = blocks(&translator);
    // A full arena flushes the cache; the filler's last block takes the first core's place (`one_code.rs`), and runs
    // its own MOVS there: the k-th block's `MOVS r0, #k`.
    let filling = crate::one_code::fill(&mut translator);
    let filled = blocks(&translator);
    let movs = (filled[0].pc - crate::one_code::FILL) / 4 % 256;
    assert_eq!(filling.state().r[0], movs);
    let second = [0x2003, 0x2104, B_SELF];
    let mut core_two = timed(&second, &[]);
    assert_eq!(run(&mut translator, &mut core_two, 3), CoreState::Running);
    assert_eq!((core_two.state().r[0], core_two.state().r[1]), (3, 4));
    let after = blocks(&translator);
    // The filler's block where the first core's was, and the second core's block there after its key flushed the
    // filler's: other code each, the second core's stepping version after it. The flushes: the filler's key, the full
    // arena, the second core's key.
    let starts = (filled[0].range.start, after[0].range.start, after[0].pc);
    let expected = (before[0].range.start, before[0].range.start, before[0].pc);
    let flushes = stats(&translator).flushes;
    assert_eq!((flushes, after.len(), starts), (3, 2, expected));
    assert!(filled[0].code != before[0].code && after[0].code != before[0].code);
}

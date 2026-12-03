//! The stored guest cycles of each membench-registers benchmark on the bench machine: the cycle count at its start
//! trigger (`BKPT #1`), its stop trigger (`BKPT #2`), and its end (`BKPT #0`), with the costs of `costs::m4`. The
//! values come from feature 6b's first run on 2026-12-03: a baseline, not an oracle; the oracle of these benchmarks is
//! their lines of `expected.txt`.

/// Each benchmark's name and its cycles at the start trigger, the stop trigger, and the end.
const STORED: [(&str, [u64; 3]); 8] = [
    ("membench-registers", [9_776, 10_099_966, 10_111_334]),
    ("membench-registers-config", [6_315, 13_065_017, 13_068_242]),
    ("membench-registers-items", [8_079, 26_544_081, 26_546_399]),
    (
        "membench-registers-poll-long",
        [6_217, 8_077_180, 8_078_493],
    ),
    (
        "membench-registers-poll-short",
        [6_217, 7_902_719, 7_903_968],
    ),
    ("membench-registers-status", [6_260, 12_892_262, 12_894_874]),
    (
        "membench-registers-timebase",
        [6_263, 16_722_265, 16_723_521],
    ),
    ("membench-registers-writes", [7_543, 6_094_145, 6_094_923]),
];

/// The stored cycles of the benchmark `name` at its start trigger, its stop trigger, and its end.
///
/// # Panics
/// For a name `STORED` doesn't hold.
pub(crate) fn stored(name: &str) -> [u64; 3] {
    STORED
        .iter()
        .find(|(stored, _)| *stored == name)
        .map_or_else(|| panic!("{name}: no stored cycles"), |&(_, cycles)| cycles)
}

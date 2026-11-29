//! The stored guest cycles of each benchmark (specs/planned/handler-tier/switch.md, "The oracles after the switch"):
//! the cycle count at its start trigger (`BKPT #1`), its stop trigger (`BKPT #2`), and its end (`BKPT #0`), on the
//! CPU-only machine with the costs of `costs::m4`. The values come from the run of the class `bench` in `./x gate`
//! on the switch's first commit, where the interpreter and the translator gave the same cycles; they are the cost
//! oracle once the interpreter is gone.

/// Each benchmark's name and its cycles at the start trigger, the stop trigger, and the end.
const STORED: [(&str, [u64; 3]); 20] = [
    ("aha-mont64", [15_699, 3_970_847, 3_971_523]),
    ("coremark", [28_201, 4_381_017, 4_395_924]),
    ("crc32", [33_901, 4_736_812, 4_737_490]),
    ("cubic", [484_572, 5_265_710, 5_266_951]),
    ("edn", [63_306, 4_819_119, 4_839_065]),
    ("huffbench", [405_977, 4_659_819, 4_668_524]),
    ("matmult-int", [152_175, 5_901_103, 5_940_226]),
    ("minver", [14_732, 4_602_965, 4_606_199]),
    ("nbody", [3_158_263, 6_311_312, 6_316_263]),
    ("nettle-aes", [60_791, 4_114_655, 4_120_210]),
    ("nettle-sha256", [14_221, 3_708_807, 3_709_584]),
    ("nsichneu", [10_079, 4_632_525, 4_633_310]),
    ("picojpeg", [813_643, 5_636_452, 5_640_284]),
    ("qrduino", [831_423, 4_895_565, 4_896_665]),
    ("sglib-combined", [156_496, 4_135_752, 4_147_997]),
    ("slre", [39_469, 3_682_268, 3_682_945]),
    ("st", [323_688, 4_416_773, 4_417_823]),
    ("statemate", [8_226, 3_176_190, 3_177_761]),
    ("ud", [11_968, 4_577_555, 4_580_289]),
    ("wikisort", [2_640_359, 5_269_557, 5_347_080]),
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

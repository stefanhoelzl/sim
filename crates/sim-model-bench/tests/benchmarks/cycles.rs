//! The stored guest cycles of each benchmark of the list (`list.rs`), one table for all
//! (specs/architecture/benchmarks.md, "The list"): the cycle count at its start trigger (`BKPT #1`), its stop
//! trigger (`BKPT #2`), and its end (`BKPT #0`), on the bench machine with the costs of `costs::m4`, whose flash and
//! SRAM are those of the CPU-only machine on which most were first measured.
//!
//! CoreMark's and Embench's values come from the run of the class `bench` in `./x gate` on the switch's first commit
//! (specs/architecture/benchmarks.md, "The benchmark tests"), where the interpreter and the translator gave the same
//! cycles; they are the cost oracle once the interpreter is gone. The membench benchmarks' values
//! (specs/planned/memory-access/membench-data.md at 53b89502d) come from the translator on 2026-12-02: a baseline, not
//! an oracle, since nothing else has run them; those of membench-code (specs/planned/memory-access/code-in-ram.md at
//! 53b89502d) from feature 5b's on 2026-12-03, whose windows are membench-system's to the cycle; those of
//! membench-registers from feature 6b's first run on 2026-12-03 (specs/planned/memory-access/bench-peripherals.md at
//! 53b89502d), a baseline whose oracle is their lines of `expected.txt`, but its mix and its four kernels that wait
//! from their first run on the guest's time on 2026-12-25 (specs/architecture/bench-board.md, "The guest's time"),
//! whose oracle is the same; irqbench's (specs/architecture/benchmarks.md, "irqbench") from connections feature 6c's
//! first run on 2026-12-14, a baseline as membench's were, but its PendSV kernel's from the first run of the core's own
//! registers on 2026-12-23, a baseline whose oracle is its line, and its SysTick kernels' from the first run of
//! `SysTick` on 2026-12-24 (specs/architecture/interrupts.md), whose oracle is their lines and the time model: a tick
//! is its reload plus one cycles; sigbench's (specs/architecture/benchmarks.md, "sigbench") from connections feature
//! 7's first run on 2026-12-14, a baseline whose oracle is their lines of `expected.txt`, but K3's from its first run
//! on sim, and K5's and the mix's from their first runs with the key matrix, on 2027-01-01, whose oracle is their lines
//! too; fpbench's (specs/architecture/benchmarks.md, "`fpbench`") from their first run on sim on 2026-12-30, a baseline of the cost
//! table whose oracle is their lines, on which the competitors agree; and dmabench's
//! (specs/architecture/benchmarks.md, "dmabench") from dma feature 5c's first run on 2026-12-28, a baseline whose oracle
//! is their lines of `expected.txt`, the C model's counts (`events.rs`), and the cost table.

/// Each benchmark's name and its cycles at the start trigger, the stop trigger, and the end.
pub(crate) const STORED: [(&str, [u64; 3]); 85] = [
    ("coremark", [28_201, 4_381_017, 4_395_924]),
    ("embench-aha-mont64", [15_699, 3_970_847, 3_971_523]),
    ("embench-crc32", [33_901, 4_736_812, 4_737_490]),
    ("embench-cubic", [484_572, 5_265_710, 5_266_951]),
    ("embench-edn", [63_306, 4_819_119, 4_839_065]),
    ("embench-huffbench", [405_977, 4_659_819, 4_668_524]),
    ("embench-matmult-int", [152_175, 5_901_103, 5_940_226]),
    ("embench-minver", [14_732, 4_602_965, 4_606_199]),
    ("embench-nbody", [3_158_263, 6_311_312, 6_316_263]),
    ("embench-nettle-aes", [60_791, 4_114_655, 4_120_210]),
    ("embench-nettle-sha256", [14_221, 3_708_807, 3_709_584]),
    ("embench-nsichneu", [10_079, 4_632_525, 4_633_310]),
    ("embench-picojpeg", [813_643, 5_636_452, 5_640_284]),
    ("embench-qrduino", [831_423, 4_895_565, 4_896_665]),
    ("embench-sglib-combined", [156_496, 4_135_752, 4_147_997]),
    ("embench-slre", [39_469, 3_682_268, 3_682_945]),
    ("embench-st", [323_688, 4_416_773, 4_417_823]),
    ("embench-statemate", [8_226, 3_176_190, 3_177_761]),
    ("embench-ud", [11_968, 4_577_555, 4_580_289]),
    ("embench-wikisort", [2_640_359, 5_269_557, 5_347_080]),
    ("irqbench", [7_028, 10_241_520, 10_244_008]),
    ("irqbench-pendsv-switch", [7_017, 10_305_619, 10_307_123]),
    ("irqbench-svc-call", [6_197, 10_471_399, 10_472_362]),
    ("irqbench-svc-number", [6_204, 11_168_906, 11_169_679]),
    ("irqbench-svc-unprivileged", [6_978, 10_707_980, 10_708_759]),
    ("membench-arrays", [2_532_070, 76_718_381, 82_941_582]),
    ("membench-arrays-bignum", [12_800, 4_078_102, 9_102_341]),
    ("membench-arrays-biquad", [291_079, 4_282_176, 4_282_945]),
    ("membench-arrays-cipher", [34_171, 4_066_029, 4_216_046]),
    ("membench-arrays-dot", [742_026, 4_994_068, 4_994_837]),
    ("membench-arrays-fft", [331_935, 4_415_681, 4_439_207]),
    ("membench-arrays-hash", [690_014, 4_640_560, 4_647_498]),
    ("membench-arrays-pixels", [422_995, 4_269_657, 4_270_388]),
    ("membench-arrays-strided", [50_309, 4_213_895, 5_230_204]),
    ("membench-code", [199_129, 14_843_554, 15_692_867]),
    ("membench-code-alloc", [31_410, 4_060_762, 4_135_763]),
    ("membench-code-calls", [21_621, 4_041_203, 4_086_917]),
    ("membench-code-copies", [38_586, 4_022_163, 4_175_903]),
    ("membench-code-interpreter", [51_994, 4_093_196, 4_310_615]),
    ("membench-code-lists", [22_991, 4_024_725, 4_086_726]),
    ("membench-code-packets", [50_961, 4_027_433, 4_126_337]),
    ("membench-code-queue", [35_815, 4_009_857, 4_084_441]),
    ("membench-code-stream", [21_840, 4_008_139, 4_130_186]),
    ("membench-registers", [9_764, 9_977_947, 9_987_919]),
    ("membench-registers-config", [6_315, 13_065_017, 13_068_242]),
    ("membench-registers-items", [8_079, 26_544_081, 26_546_399]),
    (
        "membench-registers-poll-long",
        [6_211, 8_075_608, 8_076_390],
    ),
    (
        "membench-registers-poll-short",
        [6_211, 7_810_913, 7_811_695],
    ),
    ("membench-registers-status", [6_254, 12_590_256, 12_592_403]),
    (
        "membench-registers-timebase",
        [6_263, 16_572_265, 16_573_057],
    ),
    ("membench-registers-writes", [7_543, 6_094_145, 6_094_923]),
    ("membench-system", [149_969, 14_794_394, 15_643_707]),
    ("membench-system-alloc", [23_210, 4_052_562, 4_127_563]),
    ("membench-system-calls", [13_421, 4_033_003, 4_078_717]),
    ("membench-system-copies", [30_386, 4_013_963, 4_167_703]),
    (
        "membench-system-interpreter",
        [35_602, 4_076_804, 4_294_223],
    ),
    ("membench-system-lists", [14_791, 4_016_525, 4_078_526]),
    ("membench-system-packets", [34_569, 4_011_041, 4_109_945]),
    ("membench-system-queue", [27_615, 4_001_657, 4_076_241]),
    ("membench-system-stream", [13_640, 3_999_939, 4_121_986]),
    ("irqbench-systick-poll", [6_220, 4_006_707, 4_007_501]),
    ("irqbench-systick-wfi", [6_220, 4_008_772, 4_009_551]),
    ("irqbench-systick-preempt", [6_242, 4_010_394, 4_011_193]),
    ("sigbench-periodic", [6_284, 2_886_654, 2_887_436]),
    ("sigbench-deadline", [6_410, 4_033_504, 4_034_280]),
    ("sigbench-serial", [374_374, 7_050_518, 7_051_291]),
    ("sigbench-sampling", [49_129, 3_143_268, 3_144_051]),
    ("sigbench-chain", [7_685, 4_577_286, 4_578_065]),
    ("sigbench-clocks", [6_212, 3_366_499, 3_367_268]),
    ("sigbench", [419_193, 622_689_334, 622_693_926]),
    ("fpbench-filter", [9_821, 7_625_498, 7_651_205]),
    ("fpbench-control", [9_577, 6_784_039, 6_792_620]),
    ("fpbench-matrix", [17_000, 7_021_212, 7_039_352]),
    ("fpbench-switch", [8_771, 15_486_933, 15_490_845]),
    ("dmabench-copy", [49_288, 4_036_323, 4_061_724]),
    ("dmabench-message-irq", [13_257, 4_366_856, 4_413_109]),
    ("dmabench-message-poll", [27_211, 4_603_957, 4_626_463]),
    ("dmabench-ring-in", [7_189, 5_324_957, 5_338_325]),
    ("dmabench-ring-out", [30_799, 18_384_021, 18_425_801]),
    ("dmabench-periph", [6_701, 4_052_476, 4_053_928]),
    ("dmabench-list", [13_554, 3_988_785, 4_014_794]),
    ("dmabench-2d-poll", [56_915, 3_977_761, 5_078_146]),
    ("dmabench-2d-irq", [161_267, 7_045_316, 7_255_042]),
    ("dmabench-head", [6_523, 4_043_436, 4_045_108]),
    ("dmabench", [317_085, 694_741_348, 696_229_776]),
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

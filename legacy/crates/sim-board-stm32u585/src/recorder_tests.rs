//! The recorder on the board's firmware against main (profiling.md "Choosing the instantiation"): a counting
//! recorder counts what main's always-on counters counted, the `SIM-STATS` line is unchanged, a full recorder counts
//! the same and profiles what main's profiler did. The fixtures under `tests/fixtures/sim-stats-main/` were captured
//! on main's code before the recorder with the same firmware, board, execution mode and run length. A later rule
//! moves a count in one of two ways: in the fixture, where the commit that moved it names the rule, or in the test,
//! for two counts: the loads that the register image serves, and the blocks main split at a store that changes only
//! a field cell that nothing reacts to, a store that ends no block here. The test takes those counts, derived from
//! the firmware ([`IMAGE_SERVED`], [`FIELD_CELL_JOINS`]), off the fixture's.

use std::collections::BTreeMap;

use super::*;
use sim_loader::Image;
use sim_machine::{EngineConfig, Exit, Recorder};
use sim_periph::SimDuration;
use sim_profile::{Counter, Profile, RunCounts};
use sim_semihost::MemConsole;

/// The firmware of the fixtures, by the name in their file names.
const RUNS: [(&str, &[u8]); 4] = [
    (
        "s1",
        include_bytes!("../tests/firmware/s1-coremark-endless.elf"),
    ),
    ("s2-const", include_bytes!("../tests/firmware/s2-const.elf")),
    ("s3-timer", include_bytes!("../tests/firmware/s3-timer.elf")),
    ("s3-dma", include_bytes!("../tests/firmware/s3-dma.elf")),
];

/// The run counters and the access cache's counters at the end of each run on main.
const COUNTS: [&str; 4] = [
    include_str!("../tests/fixtures/sim-stats-main/counts-s1.txt"),
    include_str!("../tests/fixtures/sim-stats-main/counts-s2-const.txt"),
    include_str!("../tests/fixtures/sim-stats-main/counts-s3-timer.txt"),
    include_str!("../tests/fixtures/sim-stats-main/counts-s3-dma.txt"),
];

/// Main's counters right after the bench board was built (the power-on reset, no firmware).
const POWER_ON: &str = include_str!("../tests/fixtures/sim-stats-main/power-on.txt");

/// Main's full profiles of S2-const and S3-DMA, with exact block statistics: `weight\t<pc>\t<n>` per translation,
/// then `calls\t<stack>\t<n>` per guest-rooted `jit`, `interp` and `access` stack.
const PROFILES: [(&str, &[u8], &str); 2] = [
    (
        "s2-const",
        RUNS[1].1,
        include_str!("../tests/fixtures/sim-stats-main/profile-s2-const.txt"),
    ),
    (
        "s3-dma",
        RUNS[3].1,
        include_str!("../tests/fixtures/sim-stats-main/profile-s3-dma.txt"),
    ),
];

/// The simulated time of every run of the fixtures.
const RUN: SimDuration = SimDuration::from_ps(100_000_000_000);

/// The bench board with `recorder`, compiling every block first, `elf` loaded and run for [`RUN`] (or to its exit).
fn ran(elf: &[u8], recorder: Recorder) -> Board<MemConsole> {
    let jit = EngineConfig::compile_first();
    let mut board = Board::with_recorder(Bench::new(), MemConsole::new(), jit, recorder);
    board.load(&Image::from_elf(elf).unwrap()).unwrap();
    let exit = board.machine().run_for(RUN).unwrap();
    assert!(
        matches!(exit, Exit::TimeReached | Exit::ProbeExit(_)),
        "{exit:?}"
    );
    board
}

/// The `key=value` lines of a counts fixture as (counter, value): a run counter by its name, a cache counter by its
/// name without the `cache_` of [`Counter::name`].
fn fixture_counts(text: &str) -> Vec<(Counter, u64)> {
    text.lines()
        .map(|line| {
            let (key, value) = line.split_once('=').unwrap();
            let counter = Counter::ALL
                .into_iter()
                .find(|c| c.name() == key || c.name().strip_prefix("cache_") == Some(key))
                .unwrap_or_else(|| panic!("no counter {key}"));
            (counter, value.parse().unwrap())
        })
        .collect()
}

/// The loads of each run of [`RUNS`] that the register image serves: a word load of a register whose layout lets it
/// load from the image, after a load of the same word learned its route (mmio.md, the load kinds of the register
/// image), counts in neither `slow_loads` nor `mmio` (profiling.md, the counting rule of the slow counters), so the
/// counts are main's less these. Derived from the firmware, not from a run. S2-const (`s2_mmio.c`, 1 000 iterations):
/// the two `USART1_CR1` reads of each iteration's read-modify-writes but the first, 1 999, and two loads of
/// `plat_init` after a load of the same word (`FLASH_ACR` at 0x080005fe, `RCC_AHB1ENR` at 0x0800064a). Its loads of
/// `RCC_CR` at 0x08000622 and `RCC_CFGR1` at 0x08000638 after a load of the same word are not served: `CR.PLL1RDY` and
/// `CFGR1.SWS` are read methods (`#[read]` views), so the two registers allow a view only (register-dsl.md, the
/// allowances), and `plat_init` reads each too few times for the 16 green answers a view needs (mmio.md "View").
/// S2-const also has its 2 000 `USART1_ISR` reads (at 0x0800081e and 0x08000840) served but 62. `ISR` is a `&self`
/// read method, so it allows a view (register-dsl.md, the allowances), and USART1 has smartcard and synchronous, so no
/// field of it is absent (absence is per instance). The memo reads the field cells `CR1.UE`, `TE`, `RE` and `FIFOEN`,
/// not the `RXNEIE` the loop toggles, so it stays green. The word's place counts every access of the word toward the
/// doubling wait, its first included (`learn_place_kind`: 1, 3, 7, ... accesses of the word), so the view is tried at
/// the 1st, 3rd, 7th, 15th and 31st read, and the 31st is the first with the 16 green answers a view needs (mmio.md
/// "View"): 31 reads reach the model, where main's route cache, which counted only the routed reads after its learn,
/// let 32 reach it. The end of the idle frame that `TE` sends (USART-039-te-idle-frame, about 16 µs after
/// `plat_init`) changes cells the memo read, which clears the view; the value stays the same, the memo records again,
/// and 31 more reads reach the model, as on main. S3-timer and S3-dma run the same `plat_init`, so the same
/// two; the timer's status reads (a read method) and the GPDMA words (a deferred writer) take no load kind. `CoreMark`
/// reads one register once.
const IMAGE_SERVED: [u64; 4] = [0, 2001 + 1938, 2, 2];

/// The blocks of each run of [`RUNS`] that a store no longer ends, each run once and translated once, so the counts
/// are main's `blocks` and `translations` less these. A store that changes only fields no output, `#[continuous]`
/// method, or trigger reads ends no block (field cells; mmio.md "Block end"), where main's word cell ended it on a
/// change of any field of the word. Derived from the firmware, not from a run. S3-timer: the store `TIM2_DIER` = UIE
/// of `stm32_timer_start` (`str.w ip, [r2, #12]` at 0x080006ec) changes `UIE` only; TIM's `dma_request` (a
/// `#[continuous]` method) reads `UDE` of that word, and `irq` reads `UIE` but stays low while the counter is off, so
/// the store ends no block, and the block runs on to the `CR1` = CEN store (its `cen_at` trigger) with no split at
/// 0x080006f0. The other stores of `stm32_timer_start` change a field that a trigger or a `#[continuous]` method
/// reads (`ARR`, `EGR.UG`, `SR.UIF`, `CR1.CEN`) or change nothing (`CR1` and `PSC` at 0), as on main. S1, S2-const,
/// and S3-dma: 0, so the test holds them to main's counts unchanged.
const FIELD_CELL_JOINS: [u64; 4] = [0, 0, 1, 0];

/// The counts of `fixture` with the loads the register image serves (`served`) taken from `slow_loads` and `mmio`.
fn served_from(fixture: &str, served: u64) -> Vec<(Counter, u64)> {
    let mut counts = fixture_counts(fixture);
    for (counter, n) in &mut counts {
        if matches!(counter, Counter::SlowLoads | Counter::Mmio) {
            *n -= served;
        }
    }
    counts
}

/// Each counter with its count.
type Pairs = Vec<(Counter, u64)>;

/// The counts of `fixture`'s counters in `counts`, beside the fixture's less the loads the register image serves
/// (`served`, [`IMAGE_SERVED`]).
fn compare(counts: &RunCounts, fixture: &str, served: u64) -> (Pairs, Pairs) {
    let expected = served_from(fixture, served);
    let actual = expected.iter().map(|&(c, _)| (c, counts[c])).collect();
    (actual, expected)
}

/// The calls of the profile's counter pseudo-stacks `framework ◄ engine ◄ <name>`, by name.
fn counter_stacks(profile: &Profile) -> BTreeMap<String, i64> {
    let mut stacks = BTreeMap::new();
    for (stack, values) in profile.samples() {
        if let [f, e, c] = &stack.frames[..]
            && f.name == "framework"
            && e.name == "engine"
        {
            *stacks.entry(c.name.clone()).or_insert(0) += values[1];
        }
    }
    stacks
}

/// PROF1-1-counts-equal-main: a counting recorder counts the 12 run and 3 cache counters main counted, less the loads
/// the register image serves ([`IMAGE_SERVED`]), and less the blocks field cells join ([`FIELD_CELL_JOINS`]).
#[test]
fn prof1_1_counts_equal_main() {
    let runs = RUNS.into_iter().zip(COUNTS).zip(IMAGE_SERVED);
    for ((((name, elf), fixture), served), joined) in runs.zip(FIELD_CELL_JOINS) {
        let mut board = ran(elf, Recorder::counting());
        let (actual, mut expected) = compare(&board.machine().profiler().counts(), fixture, served);
        for (counter, n) in &mut expected {
            if matches!(counter, Counter::Blocks | Counter::Translations) {
                *n -= joined;
            }
        }
        assert_eq!(expected.len(), 15, "{name}: 12 run and 3 cache counters");
        assert_eq!(actual, expected, "{name}");
    }
}

/// `line`, a `SIM-STATS` line, with the loads the register image serves (`served`, [`IMAGE_SERVED`]) taken from its
/// `slow_loads` and `mmio`.
fn stats_served_from(line: &str, served: u64) -> String {
    let fields: Vec<String> = (line.split(' '))
        .map(|field| match field.split_once('=') {
            Some((key @ ("slow_loads" | "mmio"), n)) => {
                format!("{key}={}", n.trim_end().parse::<u64>().unwrap() - served)
            }
            _ => field.trim_end().to_owned(),
        })
        .collect();
    format!("{}\n", fields.join(" "))
}

/// PROF1-2-sim-stats-line: `--stats` prints main's `SIM-STATS` line, byte for byte, less the loads the register image
/// serves ([`IMAGE_SERVED`]).
#[test]
fn prof1_2_sim_stats_line_is_mains() {
    let s1 = RUNS[0].1;
    let s2 = RUNS[1].1;
    for (elf, args, fixture, served) in [
        (
            s2,
            &["--stats", "--interpreter=off", "--for=100ms"][..],
            include_str!("../tests/fixtures/sim-stats-main/stats-s2-const.txt"),
            IMAGE_SERVED[1],
        ),
        (
            s1,
            &["--stats", "--interpreter=off", "--for=20ms"][..],
            include_str!("../tests/fixtures/sim-stats-main/stats-s1.txt"),
            IMAGE_SERVED[0],
        ),
        (
            s2,
            &["--stats", "--lockstep=8", "--for=100ms"][..],
            include_str!("../tests/fixtures/sim-stats-main/stats-s2-const-lockstep.txt"),
            IMAGE_SERVED[1],
        ),
    ] {
        let mut argv: Vec<String> = args.iter().map(|&a| a.to_owned()).collect();
        argv.push("fw.elf".to_owned());
        let out = cli::<Bench, _>(&argv, |_| Ok::<_, String>(elf.to_vec()));
        let stderr = String::from_utf8(out.stderr).unwrap();
        let line = stderr.lines().find(|l| l.starts_with("SIM-STATS")).unwrap();
        let expected = stats_served_from(fixture, served);
        assert_eq!(format!("{line}\n"), expected, "{args:?}");
    }
}

/// PROF1-3-full-equals-counting, PROF1-16-pprof: a full recorder counts what a counting one counts, and its profile
/// has every counter's stack with the counts, also those with 0 calls.
#[test]
fn prof1_3_full_counts_what_counting_counts_and_profiles_every_counter() {
    let elf = RUNS[1].1;
    let counting = ran(elf, Recorder::counting()).machine().profiler().counts();
    let mut full = ran(elf, Recorder::full());
    let counts = full.machine().profiler().counts();
    assert_eq!(counts, counting, "a full recorder counts as a counting one");
    let stacks = counter_stacks(&full.machine().profiler().collect());
    let expected: BTreeMap<String, i64> = Counter::ALL
        .into_iter()
        .map(|c| (c.name().to_owned(), i64::try_from(counts[c]).unwrap()))
        .collect();
    assert_eq!(stacks, expected, "every counter's stack, also with 0 calls");
    assert!(expected.values().any(|&calls| calls == 0));
}

/// PROF1-7-power-on-counted: the power-on reset of `Machine::new` is counted as main counted it.
#[test]
fn prof1_7_power_on_is_counted() {
    let mut board = Board::with_recorder(
        Bench::new(),
        MemConsole::new(),
        EngineConfig::compile_first(),
        Recorder::counting(),
    );
    let (actual, expected) = compare(&board.machine().profiler().counts(), POWER_ON, 0);
    assert_eq!(actual, expected);
    assert!(expected.iter().any(|&(_, n)| n > 0), "the reset delivers");
}

/// PROF1-10-routed-mmio: S2's routed accesses count as on main, less the loads the register image serves
/// ([`IMAGE_SERVED`]), in a counting and a full recorder.
#[test]
fn prof1_10_routed_mmio_is_counted_in_both_recorders() {
    let (elf, fixture) = (RUNS[1].1, COUNTS[1]);
    let expected = served_from(fixture, IMAGE_SERVED[1])
        .into_iter()
        .find(|&(c, _)| c == Counter::Mmio)
        .unwrap();
    for recorder in [Recorder::counting(), Recorder::full()] {
        let mmio = ran(elf, recorder).machine().profiler().counts()[Counter::Mmio];
        assert_eq!((Counter::Mmio, mmio), expected, "{recorder:?}");
        assert!(mmio > 1000, "S2 accesses its models");
    }
}

/// The `calls` lines of a profile as main's fixture has them: every stack rooted at a guest PC whose second frame
/// is `jit`, `access` or `interp`, sorted.
fn guest_calls(profile: &Profile) -> Vec<String> {
    let mut lines: Vec<String> = profile
        .samples()
        .filter(|(s, _)| {
            s.frames.len() >= 2
                && s.frames[0].name.starts_with("guest:0x")
                && matches!(s.frames[1].name.as_str(), "jit" | "access" | "interp")
        })
        .map(|(s, v)| {
            let frames: Vec<_> = s.frames.iter().map(|f| f.name.as_str()).collect();
            format!("calls\t{}\t{}", frames.join(" <- "), v[1])
        })
        .collect();
    lines.sort();
    lines
}

/// The estimated host time of each `guest:<pc> ◄ jit` stack: the measured run time split by the translations'
/// weights ([`sim_profile::Aggregate::split_jit`]).
fn estimates(profile: &Profile) -> BTreeMap<u32, i64> {
    let mut est = BTreeMap::new();
    for (stack, values) in profile.samples() {
        if let [guest, jit] = &stack.frames[..]
            && jit.name == "jit"
            && let Some(pc) = guest.name.strip_prefix("guest:0x")
            && values[2] > 0
        {
            *est.entry(u32::from_str_radix(pc, 16).unwrap()).or_insert(0) += values[2];
        }
    }
    est
}

/// The entries of each translation in a profile fixture: the calls of its `guest:<pc> <- jit` line.
fn jit_entries(fixture: &str) -> BTreeMap<u32, u64> {
    fixture
        .lines()
        .filter_map(|l| l.strip_prefix("calls\tguest:0x"))
        .filter_map(|l| {
            let (pc, n) = l.split_once(" <- jit\t")?;
            Some((u32::from_str_radix(pc, 16).unwrap(), n.parse().unwrap()))
        })
        .collect()
}

/// The loads of the profiles of [`PROFILES`] that the register image serves, by the PC of their load ([`IMAGE_SERVED`]:
/// each serve leaves the slow path, so it has no `access ◄ load mmio` line). Both run `plat_init`, whose two served
/// loads after a load of the same word are at the same PCs; S2-const also reads `USART1_CR1` twice per iteration, at
/// 0x08000822 (served but in the first iteration, whose load learns the route) and 0x08000832, and `USART1_ISR` twice,
/// at 0x0800081e and 0x08000840, served but in the 62 reads before its view settles ([`IMAGE_SERVED`]): the first
/// settling, 31 reads from the first, ends on a read at 0x0800081e (in iteration 16), the second on one at 0x08000840,
/// so each PC has 31.
const PROFILE_SERVED: [&[(u32, u64)]; 2] = [
    &[
        (0x0800_05fe, 1),
        (0x0800_064a, 1),
        (0x0800_081e, 969),
        (0x0800_0822, 999),
        (0x0800_0832, 1000),
        (0x0800_0840, 969),
    ],
    &[(0x0800_05fe, 1), (0x0800_064a, 1)],
];

/// The `calls` lines of a profile fixture with the loads the register image serves (`served`, by PC) taken from its
/// `access ◄ load mmio` lines, a line left without calls dropped.
fn calls_served_from(fixture: &str, served: &[(u32, u64)]) -> Vec<String> {
    let lines = fixture.lines().filter(|l| l.starts_with("calls\t"));
    lines
        .filter_map(|line| {
            let Some((pc, n)) = (line.strip_prefix("calls\tguest:0x"))
                .and_then(|l| l.split_once(" <- access <- load mmio\t"))
            else {
                return Some(line.to_owned());
            };
            let (pc, n) = (
                u32::from_str_radix(pc, 16).unwrap(),
                n.parse::<u64>().unwrap(),
            );
            let less = served
                .iter()
                .find(|(at, _)| *at == pc)
                .map_or(0, |(_, n)| *n);
            let left = n - less;
            (left > 0).then(|| format!("calls\tguest:0x{pc:08x} <- access <- load mmio\t{left}"))
        })
        .collect()
}

/// PROF1-11-full-profile-equals-main: the entries, fast accesses and slow-reason roots of a full profile are main's,
/// and its weights main's up to the chained transitions' cells.
///
/// The fixtures are main's full profiles with exact block statistics, so main's translations counted their chained
/// transitions as a full recorder's do (D4: "`Chained` as counting"). Main added 1 to the frame field `CHAINED`
/// (load, add, store at the frame pointer); the code hook's action adds to the cell at its absolute address, which
/// is an `iconst` more: one hot instruction more per chained site (lower/chain.rs `enter`, `emit`). A block has at
/// most two chained sites (its taken and its fall-through successor), so an entry weighs at most 2 more; the share
/// of the skipped cycles of early exits takes off at most what the entries added. Compile-first forms no loop
/// regions (hybrid/tests/regions.rs: "Compile-first and interpret-only have no background compilation: nothing is
/// observed or formed"), so the per-exit refund of regions (D4 Regions) changes no value here; PROF1-26 tests it.
/// The s3-dma fixture is recaptured with the current recorder, so its 2-per-entry allowance goes unused, while the
/// s2-const fixture stays main's, except the translations that the order of actions in one instant (model.md
/// "The order of actions in one instant"), the flips of the cells a route entry read (memory-access.md
/// "Invalidation"), or the RCC's gate step, which the first walk of a gated window's place runs (mmio.md "Block end",
/// the generic path), moved, whose weights are the current recorder's.
#[test]
fn prof1_11_full_profile_equals_mains() {
    for ((name, elf, fixture), served) in PROFILES.into_iter().zip(PROFILE_SERVED) {
        let mut board = ran(elf, Recorder::full());
        let profile = board.machine().profiler().collect();
        let expected = calls_served_from(fixture, served);
        assert_eq!(
            guest_calls(&profile),
            expected,
            "{name}: entries, fast accesses and slow-reason roots"
        );
        let weights: BTreeMap<u32, u64> = fixture
            .lines()
            .filter_map(|l| l.strip_prefix("weight\t"))
            .map(|l| {
                let (pc, w) = l.split_once('\t').unwrap();
                let pc = u32::from_str_radix(pc.trim_start_matches("0x"), 16).unwrap();
                (pc, w.parse().unwrap())
            })
            .collect();
        let actual = board.machine().profiler().jit_weights();
        assert_eq!(
            actual.keys().collect::<Vec<_>>(),
            weights.keys().collect::<Vec<_>>(),
            "{name}: the translations"
        );
        let entries = jit_entries(fixture);
        for (pc, &main) in &weights {
            let more = actual[pc].checked_sub(main);
            let most = 2 * entries.get(pc).copied().unwrap_or(0);
            assert!(
                more.is_some_and(|more| more <= most),
                "{name} {pc:#010x}: weight {} against main's {main}, at most {most} more",
                actual[pc]
            );
        }
        // The estimate splits the generated code's time by these weights: exactly the weighted translations get a
        // share.
        assert_eq!(
            estimates(&profile).keys().collect::<Vec<_>>(),
            weights
                .iter()
                .filter(|&(_, &w)| w > 0)
                .map(|(pc, _)| pc)
                .collect::<Vec<_>>(),
            "{name}: the translations with a share of the estimate"
        );
    }
}

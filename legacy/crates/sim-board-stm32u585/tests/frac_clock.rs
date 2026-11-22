//! The 48 MHz clock without the PLL, whose period is not a whole number of picoseconds (20 833 1/3 ps per cycle, RCC-063-msi-range):
//! the bench firmware now runs at 160 MHz (6250 ps), so `tests/firmware/frac_48mhz.c` (built by `gen_frac.py`) keeps MSIS
//! at 48 MHz and runs GPDMA blocks, TIM2 update interrupts and WFI wake-ups, the interrupt and busy-loop counters in SRAM
//! depending on the cycle of every interrupt. Splitting a run into `run_for` calls changes nothing (`Machine::run_for`: run ends are absolute): the run in
//! one `run_for` call is the reference; runs split into fine slices of many lengths (one cycle rounded down and up, odd
//! lengths, odd offsets, 1 ps steps) must reach the same time, CPU cycle count and SRAM contents at every sample point.
//! The DMA beats of the first block sit exactly two cycles of the fractional period apart (the grid-phase check).
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Bench, Board};
use sim_loader::Image;
use sim_machine::Exit;
use sim_semihost::MemConsole;
use sim_types::SimDuration;

const FRAC_48MHZ: &[u8] = include_bytes!("firmware/frac-48mhz.elf");

/// The run's span and its sample points (absolute picoseconds, off any round number).
const SPAN_PS: u64 = 600_000_000;
const SAMPLES: u64 = 24;

/// An instant after the switch to 48 MHz (the startup code runs at 4 MHz until about 300 µs).
const FAST_FROM_PS: u64 = 400_000_000;

/// SRAM1..3 and SRAM4 (the board's RAMs): base address and size.
const RAMS: [(u32, usize); 2] = [(0x2000_0000, 768 << 10), (0x2800_0000, 16 << 10)];

/// What must not depend on the slicing, at one sample point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Sample {
    at_ps: u64,
    now_ps: u64,
    cpu_cycles: u64,
    sram_hash: u64,
}

fn boot() -> Board<MemConsole> {
    let mut board = Board::new(Bench::new(), MemConsole::new());
    board.load(&Image::from_elf(FRAC_48MHZ).unwrap()).unwrap();
    board
}

/// FNV-1a over every RAM byte.
fn sram_hash(board: &mut Board<MemConsole>) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for (base, size) in RAMS {
        let mut buf = vec![0; size];
        assert!(board.machine().read_memory(base, &mut buf));
        for byte in buf {
            hash = (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3);
        }
    }
    hash
}

fn sample_points() -> Vec<u64> {
    (1..=SAMPLES)
        .map(|k| k * SPAN_PS / SAMPLES + 7 * k)
        .collect()
}

/// Runs a fresh board to every sample point, with `run_for` ending additionally at every instant of `splits`
/// (absolute picoseconds, ascending); the state at each sample point.
fn run(splits: &[u64]) -> Vec<Sample> {
    let samples = sample_points();
    let mut ends: Vec<u64> = samples.iter().chain(splits).copied().collect();
    ends.sort_unstable();
    ends.dedup();
    let mut board = boot();
    let mut last = 0;
    let mut out = Vec::new();
    for at in ends {
        let exit = board
            .machine()
            .run_for(SimDuration::from_ps(at - last))
            .unwrap();
        assert_eq!(exit, Exit::TimeReached, "run to {at} ps");
        last = at;
        if samples.binary_search(&at).is_ok() {
            let m = board.machine();
            let (now_ps, cpu_cycles) = (m.now().as_ps(), m.cpu_cycles().get());
            let sram_hash = sram_hash(&mut board);
            out.push(Sample {
                at_ps: at,
                now_ps,
                cpu_cycles,
                sram_hash,
            });
        }
    }
    out
}

/// Ends every `step` ps from `from` (exclusive of 0) up to `to` (exclusive).
fn every(step: u64, from: u64, to: u64) -> Vec<u64> {
    (from..to)
        .step_by(usize::try_from(step).unwrap())
        .filter(|&t| t > 0)
        .collect()
}

fn word(board: &mut Board<MemConsole>, symbol: &str) -> u32 {
    let image = Image::from_elf(FRAC_48MHZ).unwrap();
    let addr = image
        .symbols()
        .iter()
        .find(|s| s.name == symbol)
        .unwrap()
        .addr;
    let mut buf = [0; 4];
    assert!(board.machine().read_memory(addr.get(), &mut buf));
    u32::from_le_bytes(buf)
}

#[test]
fn the_fractional_clock_runs_the_workload_at_48_mhz() {
    let mut board = boot();
    // The startup code runs at the reset clock (4 MHz) for about 300 µs; from the switch on, 100 µs are
    // 4 800 cycles (400 at 4 MHz), give or take the instruction the core may be ahead.
    let mut cycles_at = |ps| {
        let exit = board.machine().run_for(SimDuration::from_ps(ps)).unwrap();
        assert_eq!(exit, Exit::TimeReached);
        board.machine().cpu_cycles().get()
    };
    let (start, end) = (cycles_at(FAST_FROM_PS), cycles_at(100_000_000));
    assert!(
        (4_790..=4_810).contains(&(end - start)),
        "{} cycles in 100 µs",
        end - start
    );
    let (tim, dma) = (word(&mut board, "tim_irqs"), word(&mut board, "dma_irqs"));
    assert!(
        tim >= 30 && dma >= 10,
        "{tim} timer and {dma} DMA interrupts"
    );
}

/// Compares the split run with the reference at every sample point; the first difference fails the test.
#[track_caller]
fn assert_same(name: &str, reference: &[Sample], splits: &[u64]) {
    let got = run(splits);
    if let Some(i) = reference.iter().zip(&got).position(|(a, b)| a != b) {
        panic!(
            "{name} ({} run_for ends): first difference at sample {i}: {:?} instead of {:?} (previous: {:?})",
            splits.len(),
            got[i],
            reference[i],
            i.checked_sub(1).map(|p| reference[p])
        );
    }
    assert_eq!(got.len(), reference.len());
}

#[test]
fn splitting_a_run_on_a_fractional_period_changes_nothing() {
    let reference = run(&[]);
    assert_eq!(reference.len(), sample_points().len());
    assert_same(
        "one cycle rounded down (20 833 ps)",
        &reference,
        &every(20_833, 0, SPAN_PS),
    );
    assert_same(
        "one cycle rounded up (20 834 ps)",
        &reference,
        &every(20_834, 1, SPAN_PS),
    );
    assert_same("7 919 ps from 3 ps", &reference, &every(7_919, 3, SPAN_PS));
    assert_same("1 µs + 1 ps", &reference, &every(1_000_001, 1, SPAN_PS));
    let fast = FAST_FROM_PS;
    assert_same(
        "333 ps from 1 ps over 40 µs",
        &reference,
        &every(333, fast + 1, fast + 40_000_000),
    );
    assert_same(
        "1 ps over 100 ns",
        &reference,
        &every(1, fast + 300_000, fast + 400_000),
    );
}

// ---- GPDMA beats on the fractional clock ----------------------------------------------------------------------

/// One hclk cycle at 48 MHz is 1e12 / 48e6 = 62500 / 3 ps = 20833 1/3 ps. The framework starts cycle `m` after a clock's
/// anchor at `t0 + ceil(m x 62500 / 3)` ps (`Anchored<Clock>::edge_instant`: instants are rounded up to whole
/// picoseconds); `t0` (the instant of the clock switch) is not visible to the test, so three observed instants fix
/// the phase of the grid (`m` mod 3), see `grid_phase`.
const C48_PS_NUM: u64 = 62_500;
const C48_PS_DEN: u64 = 3;

/// The start of cycle `m` of a 48 MHz clock, relative to the clock's anchor, in whole picoseconds.
fn c48(m: u64) -> u64 {
    (m * C48_PS_NUM).div_ceil(C48_PS_DEN)
}

/// Runs to the absolute time `ps` (the guest runs forever).
fn to(board: &mut Board<MemConsole>, ps: u64) {
    let now = board.machine().now().as_ps();
    if ps > now {
        let exit = board
            .machine()
            .run_for(SimDuration::from_ps(ps - now))
            .unwrap();
        assert_eq!(exit, Exit::TimeReached, "run to {ps} ps");
    }
}

fn word_at(board: &mut Board<MemConsole>, addr: u32) -> u32 {
    let mut buf = [0; 4];
    assert!(board.machine().read_memory(addr, &mut buf));
    u32::from_le_bytes(buf)
}

/// The exact picosecond at which the word at `addr` leaves 0, searched in steps of 1 ps in `(from, to_ps]`.
fn change_ps(board: &mut Board<MemConsole>, addr: u32, (from, to_ps): (u64, u64)) -> u64 {
    for t in from + 1..=to_ps {
        to(board, t);
        if word_at(board, addr) != 0 {
            return t;
        }
    }
    panic!("the word at {addr:#x} did not change in ({from}, {to_ps}] ps");
}

/// The phase `r` (the cycle number mod 3, counted from the clock's anchor) of a
/// 48 MHz grid on which the instants `t[0] < t[1] < t[2]` are the starts of cycles `K`, `K + 2` and `K + 4`
/// (`K` = 3 q + r): the only `r` for which `c48(r + 2) - c48(r)` and `c48(r + 4) - c48(r + 2)` equal the observed
/// distances. Exactly one `r` fits (the sequence of rounded distances is 41667, 41667, 41666 from r = 0 and
/// shifted from the others), anything else is a failure of GPDMA-052-software-request's two cycles per word.
fn grid_phase(t: [u64; 3]) -> u64 {
    let fits: Vec<u64> = (0..3)
        .filter(|&r| c48(r + 2) - c48(r) == t[1] - t[0] && c48(r + 4) - c48(r + 2) == t[2] - t[1])
        .collect();
    assert_eq!(
        fits.len(),
        1,
        "the writes of words 1, 2, 3 at {t:?} ps are not 2 cycles of 48 MHz apart (phases fitting: {fits:?})"
    );
    fits[0]
}

/// The first GPDMA block of the workload (channel 0, SWREQ, 96 words, round 0: `src[i] = i x 0x9E3779B9`, `src[0] =
/// 0`) on the 48 MHz clock: with EN written at cycle w the word i is written at the start of cycle w + 2 + 2 i
/// (GPDMA-052-software-request). Word 1 is the first word that differs from the zero destination, at cycle K = w + 4,
/// word i at cycle K + 2 i - 2. A cycle starts at T1 + c48(r + d) - c48(r) ps (d cycles after word 1, exact
/// picoseconds); the phase r of K is fixed by the instants of words 1, 2 and 3 (the anchors, observed to the
/// picosecond), and every other word must then sit exactly at its cycle start: still 0 one picosecond before, written
/// at the instant itself.
#[test]
fn the_dma_beats_are_two_cycles_of_the_fractional_period_apart() {
    let image = Image::from_elf(FRAC_48MHZ).unwrap();
    let dst = image
        .symbols()
        .iter()
        .find(|s| s.name == "dst")
        .unwrap()
        .addr
        .get();
    let src = |i: u32| i.wrapping_mul(0x9E37_79B9);
    // The first change of word 1: steps of 20833 ps (< one cycle), then the exact picosecond within the last step.
    let mut probe = boot();
    let mut end = 20_833_u64;
    loop {
        assert!(end < 2_000_000_000, "word 1 never left 0");
        to(&mut probe, end);
        if word_at(&mut probe, dst + 4) != 0 {
            break;
        }
        end += 20_833;
    }
    // Time only moves forward: a second run, in one slice to the start of that step, then 1 ps steps.
    let mut board = boot();
    to(&mut board, end - 20_833);
    let t1 = change_ps(&mut board, dst + 4, (end - 20_833, end));
    // Words 2 and 3, 2 and 4 cycles later: searched around 41666 ps and 83333 ps after T1.
    let t2 = change_ps(&mut board, dst + 8, (t1 + 41_000, t1 + 42_000));
    let t3 = change_ps(&mut board, dst + 12, (t2 + 41_000, t2 + 42_000));
    assert_eq!(word_at(&mut board, dst + 8), src(2), "word 2");
    assert_eq!(word_at(&mut board, dst + 12), src(3), "word 3");
    let r = grid_phase([t1, t2, t3]);
    for i in [4_u32, 5, 40, 94, 95] {
        let d = 2 * u64::from(i) - 2;
        let at = t1 + c48(r + d) - c48(r);
        to(&mut board, at - 1);
        assert_eq!(
            word_at(&mut board, dst + 4 * i),
            0,
            "word {i} one picosecond before its write at word 1 + {d} cycles = {at} ps"
        );
        to(&mut board, at);
        assert_eq!(
            word_at(&mut board, dst + 4 * i),
            src(i),
            "word {i} at its write at word 1 + {d} cycles = {at} ps"
        );
    }
}

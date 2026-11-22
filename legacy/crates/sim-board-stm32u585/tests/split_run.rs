//! Splitting a run into `run_for` calls changes nothing (`Machine::run_for`: run ends are absolute), also when the
//! processor clock switches: `tests/firmware/split_160mhz.c` runs `plat_init`'s switch from 4 MHz to
//! 160 MHz (6250 ps per cycle, PLL1 from MSIS) and keeps GPDMA blocks, TIM2 update interrupts and WFI wake-ups going,
//! with the interrupt and busy-loop counters in SRAM depending on the cycle of every interrupt. The run in one `run_for` call is the reference;
//! runs split into fine slices of many lengths (one cycle rounded down, odd lengths, odd offsets, 1 ps steps) must
//! reach the same time, CPU cycle count and SRAM contents at every sample point.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

use sim_board_stm32u585::{Bench, Board};
use sim_loader::Image;
use sim_machine::Exit;
use sim_semihost::MemConsole;
use sim_types::SimDuration;

const SPLIT_160MHZ: &[u8] = include_bytes!("firmware/split-160mhz.elf");

/// The run's span and its sample points (absolute picoseconds, off any round number).
const SPAN_PS: u64 = 600_000_000;
const SAMPLES: u64 = 24;

/// An instant after the switch to 160 MHz (the startup code runs at 4 MHz until `plat_init` selects PLL1).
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
    board.load(&Image::from_elf(SPLIT_160MHZ).unwrap()).unwrap();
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
    let image = Image::from_elf(SPLIT_160MHZ).unwrap();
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
fn the_workload_runs_at_160_mhz_with_interrupts_and_dma() {
    let mut board = boot();
    // The startup code runs at the reset clock (4 MHz) until plat_init selects PLL1; from the switch on, 100 µs are
    // 100e6 ps / 6250 ps = 16 000 cycles (400 at 4 MHz), give or take the instruction the core may be ahead.
    let mut cycles_at = |ps| {
        let exit = board.machine().run_for(SimDuration::from_ps(ps)).unwrap();
        assert_eq!(exit, Exit::TimeReached);
        board.machine().cpu_cycles().get()
    };
    let (start, end) = (cycles_at(FAST_FROM_PS), cycles_at(100_000_000));
    assert!(
        (15_990..=16_010).contains(&(end - start)),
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
fn splitting_a_run_at_160_mhz_changes_nothing() {
    let reference = run(&[]);
    assert_eq!(reference.len(), sample_points().len());
    assert_same(
        "one cycle less one picosecond (6 249 ps)",
        &reference,
        &every(6_249, 0, SPAN_PS),
    );
    assert_same(
        "one cycle plus one picosecond (6 251 ps)",
        &reference,
        &every(6_251, 1, SPAN_PS),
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

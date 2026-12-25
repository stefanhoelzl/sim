//! The bench machine (crates/sim-model-bench/src/machine.rs, "The description"): its description of 59 windows, each
//! target through the chip's path, and the bench peripherals reached by translated code through feature 4's helper,
//! which doesn't end the block.

#![expect(
    clippy::expect_used,
    reason = "test helpers: a wrong value fails its test"
)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
use sim_test_support as _;

mod answers;
mod cpu_only;
mod holding;
mod models;
mod path;

use sim::Transfers;
use sim::memory::{Bus, BusFault, Change, Chip, Width};
use sim::time::{Freq, Instant};
use sim::{AccessKind, Fault, FaultKind};
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::{FLASH, FLASH_SIZE, SRAM, SRAM_SIZE, TestMachine};

/// The test machines' core clock, 160 MHz.
// compile-time: 160 MHz is in 1 Hz to 10^12 Hz.
const CLOCK: Freq = match Freq::from_hz(160_000_000) {
    Ok(freq) => freq,
    Err(_) => panic!("160 MHz is a frequency"),
};

/// The bench peripherals' base, 6a's fixed base.
const BENCH: u32 = 0x4040_0000;
/// `BenchCounter.UP` and `BenchFlag.DATA` (specs/architecture/bench-board.md, "membench's bench peripherals").
const UP: u32 = BENCH + 0x1010;
const DATA: u32 = BENCH + 0x0010;
/// An empty slot of the window, the 16th, which no peripheral is planned for.
const EMPTY: u32 = BENCH + 0xF000;

/// Sorted and apart, checked at compile time, of the bench machine: the CPU-only machine's two windows
/// first, the U585's dummy windows, membench's five blocks, and sigbench's six last, sorted by base, apart, each base
/// and size even; only the memories executable.
#[test]
fn the_bench_machine_description_is_sorted_and_its_ends_are_even() {
    let description = BenchMachine::TARGETS;
    let windows: Vec<(u32, u32)> = description
        .iter()
        .map(|t| (t.base, t.shape.size()))
        .collect();
    assert_eq!(windows[..2], [(FLASH, FLASH_SIZE), (SRAM, SRAM_SIZE)]);
    let blocks: Vec<(u32, u32)> = BLOCKS
        .iter()
        .chain(&SIG_BLOCKS)
        .map(|&base| (base, 0x1000))
        .collect();
    assert_eq!(windows[windows.len() - 11..], blocks);
    for pair in windows.windows(2) {
        let ((base, size), (next, _)) = (pair[0], pair[1]);
        assert!(u64::from(base) + u64::from(size) <= u64::from(next));
    }
    for &(base, size) in &windows {
        assert_eq!((base % 4, size % 4), (0, 0));
    }
    let bus = Bus::<BenchMachine>::new(BenchMachine::reset(CLOCK));
    let executable: Vec<bool> = description
        .iter()
        .map(|t| bus.fetch(t.base, Width::W16).is_ok())
        .collect();
    let mut memories_only = vec![false; windows.len()];
    memories_only[..2].fill(true);
    assert_eq!(executable, memories_only);
    let lengths = [FLASH, SRAM].map(|base| bus.view(base).map(<[u8]>::len));
    assert_eq!(
        lengths,
        [Some(FLASH_SIZE as usize), Some(SRAM_SIZE as usize)]
    );
    assert!(
        bus.view(SRAM)
            .expect("SRAM has a view")
            .iter()
            .all(|&b| b == 0)
    );
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = BenchMachine::TARGETS);

/// The bench machine's chip, its flash's first word `0x4433_2211`.
fn chip() -> Bus<BenchMachine> {
    let mut bus = Bus::new(BenchMachine::reset(CLOCK));
    bus.view_mut(FLASH).expect("the flash has a view")[..4]
        .copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
    bus
}

/// A word at `addr`.
fn word(addr: u32) -> Transfers {
    Transfers::split(addr, Width::W32)
}

/// The value of a read's answer, as host code takes it: the change dropped.
fn value(answer: Result<(u32, Option<Change>), BusFault>) -> Result<u32, BusFault> {
    answer.map(|(value, _)| value)
}

/// The instant of the accesses, but of the last reads of `UP`, which answers it.
const AT: Instant = Instant::from_ps(0);

/// The instant of the bench cycle `n`.
fn cycle(n: u64) -> Instant {
    Instant::from_ps(n * 6_250)
}

/// The memories through the chip's path: the flash reads its bytes and a write writes nothing, its bytes as they were;
/// the SRAM reads what was written at its last word; and both give their content to a fetch.
#[test]
fn the_bench_machine_s_memories_answer_the_path() {
    let mut soc = chip();
    assert_eq!(
        word(FLASH).write(0, &mut |t, v| soc.write(t, v, || AT)),
        Ok(())
    );
    assert_eq!(
        word(FLASH).read(&mut |t| value(soc.read(t, || AT))),
        Ok(0x4433_2211)
    );
    assert_eq!(soc.fetch(FLASH, Width::W32), Ok(0x4433_2211));
    let last = SRAM + SRAM_SIZE - 4;
    assert_eq!(
        word(last).write(0xCAFE, &mut |t, v| soc.write(t, v, || AT)),
        Ok(())
    );
    assert_eq!(
        word(last).read(&mut |t| value(soc.read(t, || AT))),
        Ok(0xCAFE)
    );
    assert_eq!(soc.fetch(last, Width::W32), Ok(0xCAFE));
    let sram = soc.view(SRAM).expect("SRAM has a view")[(last - SRAM) as usize];
    assert_eq!(sram, 0xFE);
}

/// The bench peripherals through the chip's path: a word reads and writes; a halfword and an empty slot are bus faults;
/// `UP` reads the instant.
#[test]
fn the_bench_peripherals_answer_the_path() {
    let mut soc = chip();
    assert_eq!(word(UP).read(&mut |t| value(soc.read(t, || AT))), Ok(0));
    assert_eq!(
        word(DATA).write(0x1234_5678, &mut |t, v| soc.write(t, v, || AT)),
        Ok(())
    );
    assert_eq!(
        word(DATA).read(&mut |t| value(soc.read(t, || AT))),
        Ok(0x1234_5678)
    );
    let bus = |addr, access| Fault {
        kind: FaultKind::Bus,
        addr,
        access,
    };
    let half = Transfers::split(UP, Width::W16);
    assert_eq!(
        half.read(&mut |t| value(soc.read(t, || AT))),
        Err(bus(UP, AccessKind::Read))
    );
    assert_eq!(
        half.write(0, &mut |t, v| soc.write(t, v, || AT)),
        Err(bus(UP, AccessKind::Write))
    );
    assert_eq!(
        word(EMPTY).read(&mut |t| value(soc.read(t, || AT))),
        Err(bus(EMPTY, AccessKind::Read))
    );
    assert_eq!(
        word(UP).read(&mut |t| value(soc.read(t, || cycle(3)))),
        Ok(3)
    );
    assert_ne!(soc, chip());
}

/// sigbench's six blocks' bases (specs/architecture/bench-board.md, "sigbench's bench blocks"): four timers, the
/// converter, and the clock block.
const SIG_BLOCKS: [u32; 6] = [
    BENCH + 0x5000,
    BENCH + 0x6000,
    BENCH + 0x7000,
    BENCH + 0x8000,
    BENCH + 0x9000,
    BENCH + 0xA000,
];

/// The five bench blocks' bases (specs/architecture/bench-board.md, "membench's bench peripherals").
const BLOCKS: [u32; 5] = [
    BENCH,
    BENCH + 0x1000,
    BENCH + 0x2000,
    BENCH + 0x3000,
    BENCH + 0x4000,
];

/// The U585's 46 peripheral windows refuse a read at their base and a write at their last word, as bus faults;
/// each of the five blocks answers a write and a read at its base, and `BenchCounter.UP` reads the instant
/// (crates/sim-model-bench/src/machine.rs, "The description").
#[test]
fn each_dummy_window_refuses_and_the_blocks_answer() {
    let mut soc = chip();
    let dummies: Vec<(u32, u32)> = BenchMachine::TARGETS
        .iter()
        .filter(|t| {
            soc.fetch(t.base, Width::W16).is_err()
                && !BLOCKS.contains(&t.base)
                && !SIG_BLOCKS.contains(&t.base)
        })
        .map(|t| (t.base, t.shape.size()))
        .collect();
    assert_eq!(dummies.len(), 46);
    for (base, size) in dummies {
        let bus = |addr, access| Fault {
            kind: FaultKind::Bus,
            addr,
            access,
        };
        let last = base + size - 4;
        assert_eq!(
            word(base).read(&mut |t| value(soc.read(t, || AT))),
            Err(bus(base, AccessKind::Read))
        );
        assert_eq!(
            word(last).write(1, &mut |t, v| soc.write(t, v, || AT)),
            Err(bus(last, AccessKind::Write))
        );
    }
    for base in BLOCKS {
        assert_eq!(
            word(base).write(0, &mut |t, v| soc.write(t, v, || AT)),
            Ok(())
        );
        assert_eq!(word(base).read(&mut |t| value(soc.read(t, || AT))), Ok(0));
    }
    assert_eq!(
        word(UP).read(&mut |t| value(soc.read(t, || cycle(10)))),
        Ok(10)
    );
}

//! The bench machine (specs/planned/memory-access/bench-peripherals.md): its description of three windows, each target
//! through the chip's path, and the bench peripherals reached by translated code through feature 4's helper, which
//! doesn't end the block.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: a wrong value fails its test"
)]

mod path;

use sim::Transfers;
use sim::memory::{Bus, Chip, ExecutableMemory, Width};
use sim::time::Instant;
use sim::{AccessKind, Fault, FaultKind};
use sim_model_bench::BenchMachine;
use sim_model_cortex_m::testing::{FLASH, FLASH_SIZE, SRAM, SRAM_SIZE, TestMachine};

/// The bench peripherals' window: 6a's fixed base, and the five blocks' span.
const BENCH: u32 = 0x4040_0000;
const BENCH_SIZE: u32 = 0xE000;
/// `BenchCounter.UP` and `BenchFlag.DATA` (bench-board.md).
const UP: u32 = BENCH + 0x2010;
const DATA: u32 = BENCH + 0x1010;

/// Invariants `description-sorted` and `even-ends` of the bench machine: the CPU-only machine's two windows and the
/// bench peripherals', sorted by base, apart, each base and size even; only the memories executable.
#[test]
fn the_bench_machine_description_is_sorted_and_its_ends_are_even() {
    let description = BenchMachine::TARGETS;
    let windows: Vec<(u32, u32)> = description.iter().map(|t| (t.base, t.size)).collect();
    assert_eq!(
        windows,
        [(FLASH, FLASH_SIZE), (SRAM, SRAM_SIZE), (BENCH, BENCH_SIZE)]
    );
    for pair in windows.windows(2) {
        let ((base, size), (next, _)) = (pair[0], pair[1]);
        assert!(u64::from(base) + u64::from(size) <= u64::from(next));
    }
    for (base, size) in windows {
        assert_eq!((base % 4, size % 4), (0, 0));
    }
    let executable: Vec<bool> = description.iter().map(|t| t.peek.is_some()).collect();
    assert_eq!(executable, [true, true, false]);
    let state = BenchMachine::reset();
    let memories = state.memories();
    let lengths = [memories.flash.bytes().len(), memories.sram.bytes().len()];
    assert_eq!(lengths, [FLASH_SIZE as usize, SRAM_SIZE as usize]);
    assert!(memories.sram.bytes().iter().all(|&b| b == 0));
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_window_s_route = BenchMachine::TARGETS);

/// The bench machine's chip, its flash's first word `0x4433_2211`.
fn chip() -> Bus<BenchMachine> {
    let mut state = BenchMachine::reset();
    state.memories_mut().flash.bytes_mut()[..4].copy_from_slice(&[0x11, 0x22, 0x33, 0x44]);
    Bus::new(state)
}

/// A word at `addr`.
fn word(addr: u32) -> Transfers {
    Transfers::split(addr, Width::W32)
}

/// The instant of the accesses: none of the targets reads it.
const AT: Instant = Instant::from_ps(0);

/// The memories through the chip's path: the flash reads its bytes and ignores a write, the SRAM reads what was
/// written at its last word, and both give their content to a peek.
#[test]
fn the_bench_machine_s_memories_answer_the_path() {
    let mut soc = chip();
    assert_eq!(
        word(FLASH).write(0, &mut |t, v| soc.write(t, v, || AT)),
        Ok(())
    );
    assert_eq!(
        word(FLASH).read(&mut |t| soc.read(t, || AT)),
        Ok(0x4433_2211)
    );
    assert_eq!(soc.peek(FLASH, Width::W32), Ok(0x4433_2211));
    let last = SRAM + SRAM_SIZE - 4;
    assert_eq!(
        word(last).write(0xCAFE, &mut |t, v| soc.write(t, v, || AT)),
        Ok(())
    );
    assert_eq!(word(last).read(&mut |t| soc.read(t, || AT)), Ok(0xCAFE));
    assert_eq!(soc.peek(last, Width::W32), Ok(0xCAFE));
    let sram = soc.state().memories().sram.bytes()[(last - SRAM) as usize];
    assert_eq!(sram, 0xFE);
}

/// The bench peripherals through the chip's path: a word reads and writes and counts; a halfword and a gap are bus
/// faults that don't count.
#[test]
fn the_bench_peripherals_answer_the_path() {
    let mut soc = chip();
    assert_eq!(word(UP).read(&mut |t| soc.read(t, || AT)), Ok(0));
    assert_eq!(
        word(DATA).write(0x1234_5678, &mut |t, v| soc.write(t, v, || AT)),
        Ok(())
    );
    assert_eq!(
        word(DATA).read(&mut |t| soc.read(t, || AT)),
        Ok(0x1234_5678)
    );
    let bus = |addr, access| Fault {
        kind: FaultKind::Bus,
        addr,
        access,
    };
    let half = Transfers::split(UP, Width::W16);
    assert_eq!(
        half.read(&mut |t| soc.read(t, || AT)),
        Err(bus(UP, AccessKind::Read))
    );
    assert_eq!(
        half.write(0, &mut |t, v| soc.write(t, v, || AT)),
        Err(bus(UP, AccessKind::Write))
    );
    assert_eq!(
        word(BENCH).read(&mut |t| soc.read(t, || AT)),
        Err(bus(BENCH, AccessKind::Read))
    );
    assert_eq!(word(UP).read(&mut |t| soc.read(t, || AT)), Ok(3));
    assert_ne!(soc, chip());
}

//! The bench machine (specs/planned/memory-access/bench-peripherals.md): its description of 53 windows, each target
//! through the chip's path, and the bench peripherals reached by translated code through feature 4's helper, which
//! doesn't end the block.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: a wrong value fails its test"
)]

mod answers;
mod cpu_only;
mod models;
mod path;

use sim::Transfers;
use sim::memory::{Bus, Chip, Peek, Width};
use sim::time::Instant;
use sim::{AccessKind, Fault, FaultKind};
use sim_model_bench::BenchMachine;
use sim_model_bench::cpu_only::{FLASH, FLASH_SIZE, SRAM, SRAM_SIZE, TestMachine};

/// The bench peripherals' base, 6a's fixed base.
const BENCH: u32 = 0x4040_0000;
/// `BenchCounter.UP` and `BenchFlag.DATA` (bench-board.md).
const UP: u32 = BENCH + 0x2010;
const DATA: u32 = BENCH + 0x1010;

/// Sorted and apart, checked at compile time; `even-ends` of the bench machine: the CPU-only machine's two windows
/// first, the U585's dummy windows, and the five blocks last, sorted by base, apart, each base and size even; only the
/// memories executable.
#[test]
fn the_bench_machine_description_is_sorted_and_its_ends_are_even() {
    let description = BenchMachine::TARGETS;
    let windows: Vec<(u32, u32)> = description.iter().map(|t| (t.base, t.size)).collect();
    assert_eq!(windows[..2], [(FLASH, FLASH_SIZE), (SRAM, SRAM_SIZE)]);
    let blocks = BLOCKS.map(|base| (base, 0x1000));
    assert_eq!(windows[windows.len() - 5..], blocks);
    for pair in windows.windows(2) {
        let ((base, size), (next, _)) = (pair[0], pair[1]);
        assert!(u64::from(base) + u64::from(size) <= u64::from(next));
    }
    for &(base, size) in &windows {
        assert_eq!((base % 4, size % 4), (0, 0));
    }
    let executable: Vec<bool> = description.iter().map(|t| t.peek.is_some()).collect();
    let mut memories_only = vec![false; windows.len()];
    memories_only[..2].fill(true);
    assert_eq!(executable, memories_only);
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

/// The five bench blocks' bases (bench-board.md).
const BLOCKS: [u32; 5] = [
    BENCH + 0x1000,
    BENCH + 0x2000,
    BENCH + 0x3000,
    BENCH + 0x4000,
    BENCH + 0xD000,
];

/// The U585's 46 peripheral windows refuse a read at their base and a write at their last word, as bus faults that
/// don't count; each of the five blocks answers a write and a read at its base, and the blocks share one count, which
/// `BenchCounter.UP` reads (route.md, "The bench machine").
#[test]
fn each_dummy_window_refuses_and_the_blocks_answer_with_one_count() {
    let mut soc = chip();
    let dummies: Vec<(u32, u32)> = BenchMachine::TARGETS
        .iter()
        .filter(|t| t.peek.is_none() && !BLOCKS.contains(&t.base))
        .map(|t| (t.base, t.size))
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
            word(base).read(&mut |t| soc.read(t, || AT)),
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
        assert_eq!(word(base).read(&mut |t| soc.read(t, || AT)), Ok(0));
    }
    assert_eq!(word(UP).read(&mut |t| soc.read(t, || AT)), Ok(10));
}

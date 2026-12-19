//! The bench peripherals of membench-registers: the five blocks at their offsets from the fixed base, each a target of
//! the bench machine, and their clock, the count of the accesses to them (specs/architecture/bench-board.md,
//! "`membench`'s bench peripherals"). The rules are that section's, which the competitors' C model keeps too; each
//! lives at the register function that keeps it, and the unit tests run its hand-worked cases.
//!
//! # The clock
//! [`AccessCount`] is the one clock of the five: a word access to any of them happens at the count of the accesses
//! before it, then the count rises by one. It never reads the access's instant, so every simulator that runs the
//! firmware makes the same polls. Only `BenchFlag`'s and `BenchCounter`'s register functions take it, since nothing of
//! `BenchFifo` or `BenchPort` depends on time. `BenchFlag` keeps its flags as set or pending until a count
//! (`Flags::Pending`), and `BenchCounter` its counting as held or running since a restart's count with the reloads a
//! `STATUS` read returned (`Counting::Running`). The count is a `u64`; `UP` reads its [`low_word()`]. The access's
//! instant plays no part.
//!
//! [`low_word()`]: AccessCount::low_word
//!
//! # The blocks as targets
//! Each block is a view of no bytes with one callback range over its 4 KB, both ways: every register counts its
//! access, so every access runs the block (specs/architecture/memory.md, "A transfer at its target"). The five share
//! one [`BenchPeripherals`] and its count; the bench machine gives each its own target, whose functions build a
//! [`BlockView`] of their [`Block`], a constant, so no access decodes its block from the offset. That callback takes a
//! word access only (`register()`); a narrower one is a `BusFault` before the count. Then it takes the access's count
//! (`tick()`), raises it, and calls the block's register function with the offset in the block. No callback stores a
//! byte. An offset between the blocks is no target's, so the route answers it with a bus fault that counts nothing.
//!
//! The window is Device memory in the default memory map, so the core refuses an unaligned access as UNALIGNED before
//! the bus; a narrower aligned one reaches the block and faults there.
//!
//! # Tests
//! The unit tests in `peripherals/tests.rs` run the hand-worked cases through the blocks' targets, starting the `UP`
//! case at the count 2^32 - 1 through [`BenchPeripherals::at`]. Beyond the table, they check each register's kept
//! bits, the two ports apart, that time is the count and not the access's instant, and `WRAP` held with `VALUE` while
//! `EN` is clear.
//!
//! # Decisions
//! - The count only where time acts. Why: an unused argument of `BenchFifo`'s and `BenchPort`'s functions would be
//!   dead weight.

mod counter;
mod fifo;
mod flag;
mod port;
#[cfg(test)]
mod tests;

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View, Width};

use counter::BenchCounter;
use fifo::BenchFifo;
use flag::BenchFlag;
use port::BenchPort;

/// The blocks' base, the fixed base of every platform, which `bench/firmware/membench/bench_regs.h` names too.
pub(crate) const BENCH_PERIPHERALS: u32 = 0x4040_0000;

/// The blocks' offsets from the base, each 4 KB.
pub(crate) const FLAG: u32 = 0x1000;
pub(crate) const COUNTER: u32 = 0x2000;
pub(crate) const FIFO: u32 = 0x3000;
pub(crate) const PORT: u32 = 0x4000;
pub(crate) const PORT2: u32 = 0xD000;
/// The bytes of a block.
pub(crate) const BLOCK: u32 = 0x1000;

/// The bench peripherals' clock: the accesses to them since reset, in `PCLK` cycles. An access happens at the count of
/// the accesses before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct AccessCount(u64);

impl AccessCount {
    /// The count `n`: the tests' seam, with [`BenchPeripherals::at`].
    #[cfg(test)]
    pub(crate) const fn new(n: u64) -> Self {
        Self(n)
    }

    /// The accesses.
    #[cfg(test)]
    pub(crate) const fn get(self) -> u64 {
        self.0
    }

    /// The count modulo 2^32.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "the low 32 bits are the value: the count modulo 2^32"
    )]
    pub(crate) const fn low_word(self) -> u32 {
        self.0 as u32
    }

    /// The count `n` accesses later.
    pub(crate) const fn after(self, n: u32) -> Self {
        Self(self.0 + n as u64)
    }

    /// The accesses from `earlier` to this count.
    pub(crate) const fn since(self, earlier: Self) -> u64 {
        self.0 - earlier.0
    }
}

/// The five bench peripherals and their count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct BenchPeripherals {
    count: AccessCount,
    flag: BenchFlag,
    counter: BenchCounter,
    fifo: BenchFifo,
    port: BenchPort,
    port2: BenchPort,
}

/// The peripheral of a block.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Block {
    Flag,
    Counter,
    Fifo,
    Port,
    Port2,
}

impl BenchPeripherals {
    /// The peripherals at reset with the count at `count`: the test seam of the count.
    pub(crate) fn at(count: AccessCount) -> Self {
        Self {
            count,
            flag: BenchFlag::default(),
            counter: BenchCounter::default(),
            fifo: BenchFifo::default(),
            port: BenchPort::default(),
            port2: BenchPort::default(),
        }
    }

    /// The register's offset in its block of a word access; a narrower access is a bus fault.
    fn register(access: Access) -> Result<u32, BusFault> {
        if access.width() == Width::W32 {
            Ok(access.offset())
        } else {
            Err(BusFault::new())
        }
    }

    /// The count of this access, the count then one higher.
    fn tick(&mut self) -> AccessCount {
        let t = self.count;
        self.count = t.after(1);
        t
    }

    /// The block `block` as the bus's model of its target.
    pub(crate) const fn block(&mut self, block: Block) -> BlockView<'_> {
        BlockView {
            peripherals: self,
            block,
        }
    }
}

impl Default for BenchPeripherals {
    fn default() -> Self {
        Self::at(AccessCount::default())
    }
}

/// A block as the bus sees it: one callback range over its 4 KB, both ways, and no bytes; its callbacks are the block's
/// read and write, at the offset in the block.
#[derive(Debug)]
pub(crate) struct BlockView<'a> {
    peripherals: &'a mut BenchPeripherals,
    block: Block,
}

impl MemoryView for BlockView<'_> {
    const SIZE: u32 = BLOCK;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: BLOCK,
        read: true,
        write: true,
    }];

    /// The read of `access` in the block, at its offset in the block: a word, counted.
    #[inline(always)]
    #[expect(
        clippy::inline_always,
        reason = "measured: with BenchCounter::read's, built into the word reads, whose three pushes go on every path (callgrind, membench-registers-poll-long -22.94 and -poll-short -19.81 host instructions per access; called, the pushes stay)"
    )]
    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        let register = BenchPeripherals::register(access)?;
        let p = &mut *self.peripherals;
        let t = p.tick();
        Ok(match self.block {
            Block::Flag => p.flag.read(register, t),
            Block::Counter => p.counter.read(register, t),
            Block::Fifo => p.fifo.read(register),
            Block::Port => p.port.read(register),
            Block::Port2 => p.port2.read(register),
        })
    }

    /// The write of `access` in the block, as [`BlockView::read`]'s; it writes no byte, the block having none.
    #[inline(always)]
    #[expect(
        clippy::inline_always,
        reason = "measured in the fast-path study (s1-f): called, the word writes keep 3 to 5 pushes on the g0 and U585-with-SRAM-apart maps, the seven maps' worst regret 6.02 % against 0.82 % (specs/planned/memory-access/views.md at 53b89502d, \"Decisions\")"
    )]
    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        let register = BenchPeripherals::register(access)?;
        let p = &mut *self.peripherals;
        let t = p.tick();
        match self.block {
            Block::Flag => p.flag.write(register, value, t),
            Block::Counter => p.counter.write(register, value, t),
            Block::Fifo => p.fifo.write(register, value),
            Block::Port => p.port.write(register, value),
            Block::Port2 => p.port2.write(register, value),
        }
        Ok(())
    }
}

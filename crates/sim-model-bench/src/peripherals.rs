//! The bench peripherals of membench-registers: the five blocks at their offsets from the fixed base, each a target of
//! the bench machine, on the bench clock (specs/architecture/bench-board.md, "`membench`'s bench peripherals"). The
//! rules are that section's, which the competitors' C model keeps too; each lives at the register function that keeps
//! it, and the unit tests run its hand-worked cases.
//!
//! # The clock
//! The bench clock, 160 MHz: an access happens at the bench cycle since reset, a [`BenchCycle`], as sigbench's blocks
//! have it. `BenchFlag` and `BenchCounter` each hold an [`Edges`] of it from reset, which their callback asks before
//! the register function, `edges.count(access.instant())`; nothing of `BenchFifo` or `BenchPort` depends on time.
//! `BenchFlag` keeps its flags as set or pending until a cycle (`Flags::Pending`), and `BenchCounter` its counting as
//! held or running since a restart's cycle with the reloads a `STATUS` read returned (`Counting::Running`). Accesses at
//! one instant act in their order. Neither schedules a wake-up: a value that depends on time is a function of the
//! access's cycle.
//!
//! `Chip::COUNTS` lists the two counts, so an access answers from the core's cycle. The core of every kernel runs on
//! the bench clock, one to one with the counts, so their accesses stay on the bus's quick path
//! (specs/architecture/signals.md, "A count at an access"); on another core clock they are right and slower.
//!
//! [`Edges`]: sim::signal::Edges
//! [`BenchCycle`]: crate::sig::BenchCycle
//!
//! # The blocks as targets
//! Each block is a view of no bytes with one callback range over its 4 KB, both ways, so every access runs the block
//! (specs/architecture/memory.md, "A transfer at its target"). The five share one [`BenchPeripherals`]; the bench
//! machine gives each its own target, whose functions build a [`BlockView`] of their [`Block`], a constant, so no
//! access decodes its block from the offset. That callback takes a word access only (`register()`); a narrower one is a
//! `BusFault`. Then it calls the block's register function with the offset in the block and, for `BenchFlag` and
//! `BenchCounter`, the access's cycle. No callback stores a byte. An offset in an empty slot is no target's, so the
//! route answers it with a bus fault.
//!
//! The window is Device memory in the default memory map, so the core refuses an unaligned access as UNALIGNED before
//! the bus; a narrower aligned one reaches the block and faults there.
//!
//! # Tests
//! The unit tests in `peripherals/tests.rs` run the hand-worked cases through the blocks' targets, the `UP` case from
//! the cycle 2^32 - 1. Beyond the table, they check each register's kept bits, the two ports apart, that time is the
//! access's instant and not a count of accesses, and `WRAP` held with `VALUE` while `EN` is clear.
//!
//! # Decisions
//! - The cycle only where time acts. Why: an unused argument of `BenchFifo`'s and `BenchPort`'s functions would be
//!   dead weight.
//! - The count asked once in the block's callback, not in its register functions. Why: the compiler then drops the call
//!   for a count that isn't one to one with the core's clock, which the bus's quick path has excluded; asked in
//!   `BenchFlag`'s functions, out of the callback's line, the call stays and brings a frame (`membench-registers`' mix
//!   +32 % in place of +8 %, `./x bench`).
//! - An `Edges` each in `BenchFlag` and `BenchCounter`. Why: a peripheral's clock is its own, and the two list their
//!   counts apart.

mod counter;
mod fifo;
mod flag;
mod port;
#[cfg(test)]
mod tests;

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, View, Width};
use sim::signal::Edges;

use counter::BenchCounter;
use fifo::BenchFifo;
use flag::BenchFlag;
use port::BenchPort;

/// The blocks' base, the fixed base of every platform, which `bench/firmware/membench/bench_regs.h` names too.
pub(crate) const BENCH_PERIPHERALS: u32 = 0x4040_0000;

/// The blocks' offsets from the base, each a slot of 4 KB (specs/architecture/bench-board.md, "Concepts").
pub(crate) const FLAG: u32 = 0x0000;
pub(crate) const COUNTER: u32 = 0x1000;
pub(crate) const FIFO: u32 = 0x2000;
pub(crate) const PORT: u32 = 0x3000;
pub(crate) const PORT2: u32 = 0x4000;
/// The bytes of a block.
pub(crate) const BLOCK: u32 = 0x1000;

/// The five bench peripherals.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct BenchPeripherals {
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
    /// The register's offset in its block of a word access; a narrower access is a bus fault.
    fn register(access: Access) -> Result<u32, BusFault> {
        if access.width() == Width::W32 {
            Ok(access.offset())
        } else {
            Err(BusFault::new())
        }
    }

    /// The count that `BenchFlag`'s callbacks ask at an access.
    pub(crate) const fn flag_edges(&mut self) -> &mut Edges {
        self.flag.edges()
    }

    /// The count that `BenchCounter`'s callbacks ask at an access.
    pub(crate) const fn counter_edges(&mut self) -> &mut Edges {
        self.counter.edges()
    }

    /// The block `block` as the bus's model of its target.
    pub(crate) const fn block(&mut self, block: Block) -> BlockView<'_> {
        BlockView {
            peripherals: self,
            block,
        }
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

    /// The read of `access` in the block, at its offset in the block: a word.
    #[inline(always)]
    #[expect(
        clippy::inline_always,
        reason = "measured: with BenchCounter::read's, built into the word reads, whose three pushes go on every path (callgrind, membench-registers-poll-long -22.94 and -poll-short -19.81 host instructions per access; called, the pushes stay)"
    )]
    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        let register = BenchPeripherals::register(access)?;
        let (p, at) = (&mut *self.peripherals, access.instant());
        Ok(match self.block {
            Block::Flag => p.flag.read(register, p.flag.cycle(at)),
            Block::Counter => p.counter.read(register, p.counter.cycle(at)),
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
        let (p, at) = (&mut *self.peripherals, access.instant());
        match self.block {
            Block::Flag => p.flag.write(register, value, p.flag.cycle(at)),
            Block::Counter => p.counter.write(register, value, p.counter.cycle(at)),
            Block::Fifo => p.fifo.write(register, value),
            Block::Port => p.port.write(register, value),
            Block::Port2 => p.port2.write(register, value),
        }
        Ok(())
    }
}

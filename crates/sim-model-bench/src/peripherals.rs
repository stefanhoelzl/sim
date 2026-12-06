//! The bench peripherals: the five blocks at bench-board.md's offsets from the fixed base, each a target of the bench
//! machine, and their clock, the count of the accesses to them. The rules are bench-board.md's "The behavior the models
//! share"; each lives at the register function that keeps it.

mod counter;
mod fifo;
mod flag;
mod port;
#[cfg(test)]
mod tests;

use sim::memory::{Access, BusFault, MemoryMapped, ReadResponse, Width, WriteResponse};

use counter::BenchCounter;
use fifo::BenchFifo;
use flag::BenchFlag;
use port::BenchPort;

/// The blocks' base, feature 6a's fixed base, which `bench/firmware/membench/bench_regs.h` names too.
pub(crate) const BENCH_PERIPHERALS: u32 = 0x4040_0000;

/// The blocks' offsets from the base, each 4 KB.
pub(crate) const FLAG: u32 = 0x1000;
pub(crate) const COUNTER: u32 = 0x2000;
pub(crate) const FIFO: u32 = 0x3000;
pub(crate) const PORT: u32 = 0x4000;
pub(crate) const PORT2: u32 = 0xD000;
/// The bytes of a block.
pub(crate) const BLOCK: u32 = 0x1000;
/// The bits of an offset in its block.
const IN_BLOCK: u32 = BLOCK - 1;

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

    /// The block of an access at `offset` from the base; a gap between the blocks is a bus fault.
    fn decode(offset: u32) -> Result<Block, BusFault> {
        match offset & !IN_BLOCK {
            FLAG => Ok(Block::Flag),
            COUNTER => Ok(Block::Counter),
            FIFO => Ok(Block::Fifo),
            PORT => Ok(Block::Port),
            PORT2 => Ok(Block::Port2),
            _ => Err(BusFault::new()),
        }
    }

    /// The register's offset in its block of a word access; a narrower access is a bus fault.
    fn register(access: Access) -> Result<u32, BusFault> {
        if access.width() == Width::W32 {
            Ok(access.offset() & IN_BLOCK)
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

    /// The read of `access` in the block `block`, at its offset in the block: the bench machine's target of the
    /// block.
    #[inline(always)]
    #[expect(
        clippy::inline_always,
        reason = "measured: with BenchCounter::read's, built into the word reads, whose three pushes go on every path (callgrind, membench-registers-poll-long -22.94 and -poll-short -19.81 host instructions per access; called, the pushes stay)"
    )]
    pub(crate) fn read_block(
        &mut self,
        block: Block,
        access: Access,
    ) -> Result<ReadResponse, BusFault> {
        let register = Self::register(access)?;
        let t = self.tick();
        let value = match block {
            Block::Flag => self.flag.read(register, t),
            Block::Counter => self.counter.read(register, t),
            Block::Fifo => self.fifo.read(register),
            Block::Port => self.port.read(register),
            Block::Port2 => self.port2.read(register),
        };
        Ok(ReadResponse::new(value))
    }

    /// The write of `access` in the block `block`, as [`BenchPeripherals::read_block`]'s.
    pub(crate) fn write_block(
        &mut self,
        block: Block,
        access: Access,
        value: u32,
    ) -> Result<WriteResponse, BusFault> {
        let register = Self::register(access)?;
        let t = self.tick();
        match block {
            Block::Flag => self.flag.write(register, value, t),
            Block::Counter => self.counter.write(register, value, t),
            Block::Fifo => self.fifo.write(register, value),
            Block::Port => self.port.write(register, value),
            Block::Port2 => self.port2.write(register, value),
        }
        Ok(WriteResponse::Accepted)
    }
}

impl Default for BenchPeripherals {
    fn default() -> Self {
        Self::at(AccessCount::default())
    }
}

/// The five blocks as one window from the base: the block an offset names, then its block's access.
impl MemoryMapped for BenchPeripherals {
    fn read(&mut self, access: Access) -> Result<ReadResponse, BusFault> {
        self.read_block(Self::decode(access.offset())?, access)
    }

    fn write(&mut self, access: Access, value: u32) -> Result<WriteResponse, BusFault> {
        self.write_block(Self::decode(access.offset())?, access, value)
    }
}

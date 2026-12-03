//! The boundaries inside each block of the arena, where a run whose deadline falls inside a block stops, and where a run
//! that starts inside one goes on (specs/planned/vectors-and-speed/early-exits.md). One store for the whole arena, in the order of the arena, which
//! fills from its start; its room is reserved up front, and a block whose boundaries don't fit it is one that doesn't fit
//! the arena, so a block's boundaries never grow it.

use core::num::NonZeroUsize;

use sim::{BlockCycles, BlockOut, Boundary};

use crate::arena::ALIGN;

/// The bytes of the arena the store has room for one boundary for: the gate's 20 benchmarks take 130 on the whole and
/// 65.0 at the least (nettle-sha256), with each block at a 64-byte line, which this leaves a quarter of margin below
/// (specs/planned/lean-code/spikes/block-alignment/). A store that fills first flushes the arena with it.
const BYTES: usize = 48;

/// A block of the arena.
#[derive(Clone, Copy, Debug)]
struct Block {
    /// The offset in the arena of its code.
    start: usize,
    /// The offset in its code past its check of the budget.
    entry: usize,
    /// The cycles the check takes off the budget.
    max: u32,
    /// The index of its first boundary.
    first: usize,
}

/// Where a run enters a block, past its check or at a boundary, and how it stops inside it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Inside {
    /// The offset in the arena of the code the run enters.
    pub(crate) code: usize,
    /// The block's cycles before that.
    pub(crate) before: u32,
    /// The cycles to take off the budget there.
    pub(crate) charge: u32,
    /// The boundary it stops at and the offset in the arena of its code: none if it doesn't stop inside the block, or
    /// stops where it enters.
    pub(crate) boundary: Option<(usize, Boundary)>,
    /// The instructions from there on to the boundary where the deadline falls, if it isn't there.
    pub(crate) span: Option<NonZeroUsize>,
}

/// The blocks of an arena and their boundaries.
#[derive(Debug)]
pub(crate) struct Boundaries {
    blocks: Vec<Block>,
    records: Vec<Boundary>,
    /// The most boundaries it holds.
    room: usize,
}

impl Boundaries {
    /// An empty store for an arena of `bytes`, with room for the most blocks it holds, one at each multiple of
    /// [`ALIGN`].
    pub(crate) fn with_capacity(bytes: usize) -> Self {
        let room = bytes / BYTES;
        Self {
            blocks: Vec::with_capacity(bytes / ALIGN),
            records: Vec::with_capacity(room),
            room,
        }
    }

    /// Whether `count` boundaries fit after those it holds.
    pub(crate) const fn fits(&self, count: usize) -> bool {
        self.records.len() + count <= self.room
    }

    /// Keeps the boundaries of the block `out` last wrote, placed at the offset `start` of the arena, past every block
    /// kept before.
    pub(crate) fn push(&mut self, start: usize, out: &BlockOut) {
        self.push_entered(start, out);
        self.records.extend_from_slice(out.boundaries());
    }

    /// Keeps the block `out` last wrote, placed at the offset `start` of the arena, past every block kept before, without
    /// its boundaries: a block a stop compiled, which a run enters only past its check and leaves at its end, so that no
    /// deadline falls inside it.
    pub(crate) fn push_entered(&mut self, start: usize, out: &BlockOut) {
        self.blocks.push(Block {
            start,
            entry: out.entry() as usize,
            max: out.max().get(),
            first: self.records.len(),
        });
    }

    /// Where a run goes on past the check of the block at the offset `start` of the arena, an offset in the arena, and
    /// the cycles the check takes off the budget.
    pub(crate) fn entered(&self, start: usize) -> (usize, u32) {
        let (block, _) = self.at(start);
        (start + block.entry, block.max)
    }

    /// Forgets every block.
    pub(crate) fn clear(&mut self) {
        self.blocks.clear();
        self.records.clear();
    }

    /// The block at the offset `start` of the arena and its boundaries.
    fn at(&self, start: usize) -> (Block, &[Boundary]) {
        let after = self.blocks.partition_point(|block| block.start <= start);
        let block = self.blocks[after - 1];
        let end = self
            .blocks
            .get(after)
            .map_or(self.records.len(), |next| next.first);
        (block, &self.records[block.first..end])
    }

    /// The boundary at the pc `pc` inside the block at the offset `start` of the arena, where a run goes on: its number,
    /// from 1 on, and its word. None where the block's cycles are the most there are: they may be more, so what the rest
    /// of the block costs isn't known.
    pub(crate) fn find(&self, start: usize, pc: u32) -> Option<(usize, u32)> {
        let (_, boundaries) = self.at(start);
        (1..).zip(boundaries).find_map(|(number, b)| {
            (b.pc == pc && b.cycles < BlockCycles::MAX).then_some((number, b.word))
        })
    }

    /// How a run with `left` cycles before its deadline goes on inside the block at the offset `start` of the arena, from
    /// its boundary `from`, 0 its start: it stops at the first boundary at or after the deadline, or, where the code
    /// doesn't hold the state there, at the last one before it where it does, or where the run goes on from.
    pub(crate) fn inside(&self, start: usize, from: usize, left: u64) -> Inside {
        let (block, boundaries) = self.at(start);
        let number = |n: usize| n.checked_sub(1).and_then(|k| boundaries.get(k));
        let (code, before) =
            number(from).map_or((block.entry, 0), |b| (b.code as usize, b.cycles.get()));
        let deadline = left.saturating_add(u64::from(before));
        let k = 1 + boundaries.partition_point(|b| u64::from(b.cycles.get()) < deadline);
        let stop = from.max(k - number(k).map_or(0, |b| b.span as usize));
        Inside {
            code: start + code,
            before,
            charge: block.max - before,
            boundary: number(stop)
                .filter(|_| stop > from)
                .map(|&b| (start + b.code as usize, b)),
            span: NonZeroUsize::new(k - stop),
        }
    }
}

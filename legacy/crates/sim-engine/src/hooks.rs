//! Code hooks (specs/architecture/profiling.md "Code hooks"): the compiler names the sites of the code it makes
//! ([`Site`]) and asks the engine's [`CodeHooks`] what to add there. The answer is data: [`Action`]s on [`Cell`]s,
//! words of a [`CellBlock`] the hooks own. The lowering emits one memory update per action on the cell's address;
//! the interpreter runs the actions of its sites as instructions of its program. A site without actions emits
//! nothing, so hooks that answer nothing give the code of an engine without hooks.
#![forbid(unsafe_code)]

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// One translation the compiler made: its identity and the start PC of its block.
///
/// A loop-region member is its block's translation, also as a callee copy; the identity is unique for the engine's
/// lifetime.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Unit {
    /// Unique per translation of the engine (a block translated again gets a new one).
    pub id: u64,
    /// The block's first instruction.
    pub start: u32,
}

/// The slow path an instruction calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SlowCall {
    /// A load that left the fast path.
    Load,
    /// A store that left the fast path.
    Store,
    /// A helper call.
    Helper,
}

/// A place in compiled code (or in an interpreter program) where hooks may add actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Site {
    /// The head of a compiled block, before its budget check.
    BlockEntry {
        /// The block's translation.
        unit: Unit,
    },
    /// The head of a loop-region member, before its budget check.
    MemberEntry {
        /// The member's translation.
        unit: Unit,
        /// The member's first instruction.
        pc: u32,
    },
    /// A load or store that took the fast path.
    FastAccess {
        /// The translation the access is in.
        unit: Unit,
        /// A store (else a load).
        store: bool,
    },
    /// An instruction calls a slow path; the actions run before the call.
    SlowCall {
        /// The translation the instruction is in.
        unit: Unit,
        /// The instruction's guest PC.
        pc: u32,
        /// Which slow path.
        kind: SlowCall,
    },
    /// An exit block that leaves before the last instruction and refunds the cycles of the instructions it skips.
    EarlyExit {
        /// The translation that exits.
        unit: Unit,
        /// The exit's number within its function.
        exit: u32,
        /// The cycles refunded.
        skipped_cycles: u64,
    },
    /// A jump into a linked successor: a chain site that enters a block, or an internal edge of a loop region.
    Chained {
        /// The translation that jumps.
        unit: Unit,
    },
}

/// What the engine asks its hooks (profiling.md "Code hooks"). Given at engine construction and shared with the
/// compile workers.
pub trait CodeHooks: Send + Sync + 'static {
    /// The actions at `site`, appended to `out` (none: the site emits nothing). Called while a block is compiled or
    /// its interpreter program is made (a compile worker, or the engine's thread), never while code runs.
    fn at(&self, site: Site, out: &mut Actions);
    /// Called on the engine's thread when the code of translation `unit` is installed, with what is known only after
    /// Cranelift: its hot-path IR instructions (its share of a loop region's) and the cycles of its block.
    fn installed(&self, unit: Unit, hot: u32, cycles: u64);
    /// The clock the compile workers time their jobs with (host ticks); `None` times none.
    fn worker_clock(&self) -> Option<fn() -> u64>;
    /// Whether the planner gives a constant-address word access of a register image its inline path (the kind
    /// test in generated code); `false` sends every such access to the slow path, which serves it from the image
    /// and reports it ([`crate::EngineProbe::ImageServed`]), for hooks that count every image-served access.
    fn plans_image(&self) -> bool {
        true
    }
}

/// Words that compiled code, the interpreter and their owner update in place: the storage of [`Cell`]s.
///
/// Code and the interpreter run on the engine's thread, which is the only one that reads and writes the words; other threads
/// (the compile workers) only take their addresses. Shared as an `Arc` by its owner and by the cells that point
/// into it, so it lives as long as any code with its addresses (the engine keeps the blocks of every installed
/// action, [`Actions`]).
#[derive(Debug)]
pub struct CellBlock {
    words: Box<[AtomicU64]>,
}

impl CellBlock {
    /// `len` words, zero.
    #[must_use]
    pub fn new(len: usize) -> Arc<Self> {
        let words = std::iter::repeat_with(|| AtomicU64::new(0))
            .take(len)
            .collect();
        Arc::new(Self { words })
    }

    /// The number of words.
    #[must_use]
    pub fn len(&self) -> usize {
        self.words.len()
    }

    /// Whether the block has no words.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }

    /// Word `i` (`None` past the end).
    #[must_use]
    pub fn get(&self, i: usize) -> Option<u64> {
        self.words.get(i).map(|w| w.load(Ordering::Relaxed))
    }

    /// Adds `n` to word `i` (nothing past the end), as an action does: a plain read and write, as compiled code makes
    /// them (only the engine's thread writes the words).
    pub fn add(&self, i: usize, n: u64) {
        if let Some(w) = self.words.get(i) {
            w.store(w.load(Ordering::Relaxed).wrapping_add(n), Ordering::Relaxed);
        }
    }

    /// The cell of word `i` of `block` (`None` past the end).
    #[must_use]
    pub fn cell(block: &Arc<Self>, i: usize) -> Option<Cell> {
        (i < block.words.len()).then(|| Cell {
            block: Arc::clone(block),
            index: i,
        })
    }
}

/// A word of a [`CellBlock`]: what an action updates. It keeps its block alive.
#[derive(Clone, Debug)]
pub struct Cell {
    block: Arc<CellBlock>,
    /// Below the block's length (checked by [`CellBlock::cell`]).
    index: usize,
}

impl Cell {
    /// The word's value.
    #[must_use]
    pub fn get(&self) -> u64 {
        self.word().load(Ordering::Relaxed)
    }

    /// The word.
    fn word(&self) -> &AtomicU64 {
        &self.block.words[self.index]
    }

    /// The word's host address (what compiled code updates; valid while the block lives).
    pub(crate) fn addr(&self) -> usize {
        self.word().as_ptr() as usize
    }

    /// The block the word is in.
    pub(crate) const fn block(&self) -> &Arc<CellBlock> {
        &self.block
    }
}

/// What the code at a site does to a cell.
#[derive(Clone, Debug)]
pub enum Action {
    /// Adds the amount to the cell.
    Add(Cell, u64),
    /// Sets the cell to the value.
    Set(Cell, u64),
}

impl Action {
    /// Runs the action, as compiled code does (the interpreter).
    pub(crate) fn run(&self) {
        match self {
            Self::Add(cell, n) => cell.block.add(cell.index, *n),
            Self::Set(cell, v) => cell.word().store(*v, Ordering::Relaxed),
        }
    }

    /// The cell the action updates.
    pub(crate) const fn cell(&self) -> &Cell {
        match self {
            Self::Add(cell, _) | Self::Set(cell, _) => cell,
        }
    }
}

/// The actions of one site, which [`CodeHooks::at`] appends to.
#[derive(Debug, Default)]
pub struct Actions(Vec<Action>);

impl Actions {
    /// Appends `action`.
    pub fn push(&mut self, action: Action) {
        self.0.push(action);
    }

    /// Appends `actions`.
    pub fn extend(&mut self, actions: impl IntoIterator<Item = Action>) {
        self.0.extend(actions);
    }

    /// The actions hooks give at `site`.
    pub(crate) fn at(hooks: &dyn CodeHooks, site: Site) -> Self {
        let mut out = Self::default();
        hooks.at(site, &mut out);
        out
    }

    /// The actions, in order.
    pub(crate) fn as_slice(&self) -> &[Action] {
        &self.0
    }

    /// Whether there are none.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The actions, owned.
    pub(crate) fn into_vec(self) -> Vec<Action> {
        self.0
    }
}

/// Hooks that add nothing: an engine with them makes the code of an engine without hooks.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoHooks;

impl CodeHooks for NoHooks {
    fn at(&self, _: Site, _: &mut Actions) {}

    fn installed(&self, _: Unit, _: u32, _: u64) {}

    fn worker_clock(&self) -> Option<fn() -> u64> {
        None
    }
}

/// The cell blocks the actions of installed code point into, each once: kept alive as long as the engine, since
/// compiled code holds their addresses.
#[derive(Debug, Default)]
pub(crate) struct Pinned(Vec<Arc<CellBlock>>);

impl Pinned {
    /// Keeps the blocks of `actions`.
    pub(crate) fn add<'a>(&mut self, actions: impl IntoIterator<Item = &'a Action>) {
        for a in actions {
            let block = a.cell().block();
            if !self.0.iter().any(|b| Arc::ptr_eq(b, block)) {
                self.0.push(Arc::clone(block));
            }
        }
    }

    /// Keeps the blocks `other` keeps.
    pub(crate) fn merge(&mut self, other: Self) {
        for block in other.0 {
            if !self.0.iter().any(|b| Arc::ptr_eq(b, &block)) {
                self.0.push(block);
            }
        }
    }
}

#[cfg(test)]
mod tests;

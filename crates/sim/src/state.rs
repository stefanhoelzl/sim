//! The state of a core: its pc and the words its ISA names.

use core::fmt;
use core::marker::PhantomData;
use core::ops::{Index, IndexMut};

/// The names of an ISA's state words: `COUNT` words, each name an index below it. The pc is no slot: the IR can't
/// name it, so only the transfers that end an instruction set it.
pub trait Slot: Copy {
    /// The number of state words.
    const COUNT: usize;
    /// The index of the word, below `COUNT`.
    fn index(self) -> usize;
}

/// The pc and the `S::COUNT` state words of a core, all 0 at first.
pub struct CoreState<S: Slot> {
    pc: u32,
    words: Box<[u32]>,
    slots: PhantomData<S>,
}

impl<S: Slot> CoreState<S> {
    /// The state with the pc and every word 0.
    #[must_use]
    pub fn new() -> Self {
        Self {
            pc: 0,
            words: vec![0; S::COUNT].into_boxed_slice(),
            slots: PhantomData,
        }
    }

    /// The pc: between runs, the next instruction, or the faulting one.
    #[must_use]
    pub const fn pc(&self) -> u32 {
        self.pc
    }

    /// Sets the pc.
    pub const fn set_pc(&mut self, pc: u32) {
        self.pc = pc;
    }

    /// Every word, in slot order: the executors' view.
    #[must_use]
    pub fn words(&self) -> &[u32] {
        &self.words
    }

    /// Every word, in slot order, to write: the translator's view, whose code writes them in place.
    pub fn words_mut(&mut self) -> &mut [u32] {
        &mut self.words
    }
}

impl<S: Slot> Default for CoreState<S> {
    fn default() -> Self {
        Self::new()
    }
}

impl<S: Slot> Clone for CoreState<S> {
    fn clone(&self) -> Self {
        Self {
            pc: self.pc,
            words: self.words.clone(),
            slots: PhantomData,
        }
    }
}

impl<S: Slot> PartialEq for CoreState<S> {
    fn eq(&self, other: &Self) -> bool {
        self.pc == other.pc && self.words == other.words
    }
}

impl<S: Slot> Eq for CoreState<S> {}

impl<S: Slot> fmt::Debug for CoreState<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CoreState")
            .field("pc", &self.pc)
            .field("words", &self.words)
            .finish()
    }
}

impl<S: Slot> Index<S> for CoreState<S> {
    type Output = u32;

    fn index(&self, slot: S) -> &u32 {
        &self.words[slot.index()]
    }
}

impl<S: Slot> IndexMut<S> for CoreState<S> {
    fn index_mut(&mut self, slot: S) -> &mut u32 {
        &mut self.words[slot.index()]
    }
}

//! Cell tracking: model state in cells ([`State<T>`]), the readers of each cell (`CellTable`), and red-green
//! memoization of the results the framework computes from them (`MemoTable`).
//!
//! ```text
//!  State<T> ──Deref──► frame words ──close──► memo mask, entry mask ──► watch, per-word index
//!     │                                                                    │
//!     │                                                                    ▼ installed in the mirror
//!     └──DerefMut──► dirty word, if watched ──take──► (word, bits) ──drain──► memos red, entries to flip
//! ```
//!
//! The recorder is `sim_types::track`. Each cell carries its place: the position of its word in the thread's dirty
//! buffer and its bit there. A framework section of one slot runs in an operation; a memo evaluation runs in a
//! frame inside it, and the words the frame read become the memo's mask, a sorted list of (word, bits) pairs. The
//! owner's watch of a row is the framework's cells, the cells a cache entry read, and the cells a green memo read;
//! an operation installs it in the thread's mirror, and a write lists its word only if the mirror has its bit. At
//! the operation's close, its take hands over the row's listed words through the watch and clears them. The drain
//! visits only the memos and entries that read a taken word (`cols`): their memos go red, and their cache entries
//! are handed over to be flipped. A red memo recomputes at its next use, and an equal result is no change
//! (backdating), so nothing downstream of it changes.
//!
//! A register field is a cell of its own: a read of a field records its cell, a read of the whole word the cells of
//! its fields, and a store the cells of the fields it changed ([`crate::regs::WordCell`]), so a memo of one field
//! stays green across a change of another field of its word.
//!
//! Places come from [`Cells::visit_cells`], in declaration order, at build, at a restore, and after an operation
//! that replaced a whole cell. A cell the visit can't reach has no place: it writes the scratch word, which no watch
//! holds, and a frame that reads it makes its memo direct.
//!
//! The visit also notes the framework's own cells of a model (a deferred writer's covered ranges and the cell of
//! each stream output), and the drain notes which of them an operation wrote (`Logged`): after a handler, the
//! framework acts only on those.

mod cell;
mod cols;
mod entries;
#[cfg(test)]
mod expiry_tests;
#[cfg(test)]
mod fields_tests;
#[cfg(test)]
mod held_tests;
mod inline;
mod memo;
#[cfg(test)]
mod model_tests;
mod table;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub(crate) use cell::{Alone, FrameworkCells};
pub use cell::{CellId, CellRef, CellVisitor, Cells, CellsSeal, State};
pub use entries::{
    EntryIndex, EntryMasks, EntryReaders, EntrySink, HOLD_BITS, HOLD_OVER, HoldIndex,
    MASTERED_ENTRIES, MasteredIndex, PageEntries,
};
#[cfg(test)]
pub(crate) use memo::RED_STREAK;
#[cfg(test)]
pub(crate) use memo::VIEW_GREENS;
pub(crate) use memo::{Dirty, MemoId, MemoTable, Memos};
pub(crate) use table::{CellTable, Logged};

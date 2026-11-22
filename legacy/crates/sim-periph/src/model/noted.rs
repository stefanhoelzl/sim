//! The noted store (ports.md "Decisions"): the input form of a receiver whose own rule takes a line's changes at its
//! own next event (the core's interrupt lines, GPDMA's request lines, the requesters' acknowledges). A commit stores
//! each changed line's change with its instant and notes the line, with no reaction; the receiver's next event hands
//! it the changes since its last one, in order, line by line in the order they were noted. The store applies no
//! device rule: what the changes mean is the receiver's.
//!
//! Per line it keeps the current value and a fixed buffer of [`CHANGES`] changes, allocated once with the store, so
//! a note allocates nothing; a change that would overflow a line's buffer asks the receiver to take the buffered
//! changes first ([`Noted::Full`]), so no change is merged. The store's state is snapshot state.
//!
//! Hidden: the model code that names these types (the core's line logic, the requesters) reaches them by this path;
//! the published pages don't show them. Interim: the store, [`Note`], and `#[on_noted]` go in the rebuild of the DMA
//! handshake, which moves the core's lines to polled inputs whose recorded changes the core reads, and GPDMA's
//! request lines and TIM's acknowledges to the rebuilt handshake.

use std::marker::PhantomData;

use serde::{Deserialize, Serialize};
use sim_types::Instant;

use crate::State;
use crate::state::StateError;

/// The changes a line keeps until the receiver's next event (two pulses).
pub const CHANGES: usize = 4;

/// A change of a noted line: a new level, or an occurrence (an acknowledge of a stream).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoteChange<T> {
    /// The line's value changed to this.
    Level(T),
    /// An occurrence on the line.
    Occurrence,
}

/// A change of line `line` at instant `at`, as the receiver's next event takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Note<T> {
    /// The line (the index of the input in its group).
    pub line: usize,
    /// The instant of the change.
    pub at: Instant,
    /// The change.
    pub change: NoteChange<T>,
}

/// One line of the store: its current value and its buffered changes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Line<T> {
    value: T,
    /// The changes since the receiver's last event, in order: `len` of them.
    buffer: [Option<(Instant, NoteChange<T>)>; CHANGES],
    len: u8,
}

/// What a note did ([`NotedLines::note`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Noted {
    /// The change is stored (`first`: the line is newly noted since the receiver's last event).
    Stored {
        /// The first change of the line since the receiver's last event.
        first: bool,
    },
    /// The line's buffer is full: the receiver takes its changes first ([`NotedLines::pop`]), then the change is
    /// noted again.
    Full,
    /// The value is the line's current one: nothing changed.
    Same,
}

/// The noted store of one input group of `T` (one line per input).
#[derive(Debug, Serialize, Deserialize)]
#[serde(bound(serialize = "T: Serialize", deserialize = "T: Deserialize<'de>"))]
pub struct NotedLines<T> {
    lines: Box<[Line<T>]>,
    /// The lines with buffered changes, in the order they were noted (capacity: every line).
    noted: Vec<usize>,
    /// Counts the notes and the takes: a tracked cell, so a read view over the store ([`NotedLines::pending`],
    /// [`NotedLines::is_noted`]) goes red at a note and at a take.
    notes: State<u64>,
}

/// Two stores are equal when their lines, noted lists, and note counts are.
impl<T: PartialEq> PartialEq for NotedLines<T> {
    fn eq(&self, other: &Self) -> bool {
        self.lines == other.lines && self.noted == other.noted && *self.notes == *other.notes
    }
}

impl<T: Clone + PartialEq> NotedLines<T> {
    /// The store of `count` lines, each at `value`, nothing noted; it allocates every buffer now.
    #[must_use]
    pub fn new(count: usize, value: &T) -> Self {
        let line = Line {
            value: value.clone(),
            buffer: [None, None, None, None],
            len: 0,
        };
        Self {
            lines: vec![line; count].into_boxed_slice(),
            noted: Vec::with_capacity(count),
            notes: State::new(0),
        }
    }

    /// The current value of `line`, a line of the group (an index of the group's `PortIndex`).
    ///
    /// # Panics
    /// If `line` lies past the group: the store has one line per index of its group (`noted-line-in-group`).
    pub(crate) fn at(&self, line: usize) -> &T {
        let _ = *self.notes;
        // invariant-not-enforced: noted-line-in-group the store has one line per index of its group
        &self.lines[line].value
    }

    /// The current value of `line` (`None` past the group).
    #[must_use]
    pub fn value(&self, line: usize) -> Option<&T> {
        let _ = *self.notes;
        self.lines.get(line).map(|l| &l.value)
    }

    /// Notes `change` of `line` at `at` (a commit's instant): a value equal to the current one is no change; an
    /// occurrence always is. Allocates nothing.
    ///
    /// # Panics
    /// If `line` lies past the group: the framework notes only the ports of the model's port table, one line each
    /// (`noted-line-in-group`).
    pub fn note(&mut self, line: usize, at: Instant, change: NoteChange<T>) -> Noted {
        // invariant-not-enforced: noted-line-in-group the framework notes only the ports of the input's group
        let l = &mut self.lines[line];
        if let NoteChange::Level(value) = &change
            && *value == l.value
        {
            return Noted::Same;
        }
        let len = usize::from(l.len);
        if len == CHANGES {
            return Noted::Full;
        }
        if let NoteChange::Level(value) = &change {
            l.value = value.clone();
        }
        l.buffer[len] = Some((at, change));
        l.len += 1;
        let first = len == 0;
        if first {
            self.noted.push(line);
        }
        *self.notes += 1;
        Noted::Stored { first }
    }

    /// The buffered changes, without taking them (a read view: it records a read of the store, so it goes red at a
    /// note), line by line in the order the lines were noted, each line's in order.
    pub fn pending(&self) -> impl Iterator<Item = Note<T>> + '_ {
        let _ = *self.notes;
        self.noted.iter().flat_map(move |&line| self.changes(line))
    }

    /// The store joins its source again at `at` (a reset of its model, ports.md "Joining"): the changes not taken
    /// go, and every line notes its current value, the source's, at `at`, so the receiver's next event takes each
    /// line's level as a change of the join instant (a line held high is noted after a reset). Allocates nothing.
    pub fn rejoin(&mut self, at: Instant) {
        self.noted.clear();
        for l in &mut self.lines {
            l.buffer = [
                Some((at, NoteChange::Level(l.value.clone()))),
                None,
                None,
                None,
            ];
            l.len = 1;
        }
        self.noted.extend(0..self.lines.len());
        *self.notes += 1;
    }

    /// Whether this store can take `saved` (a restore's check): a store of as many lines, which a save of it can
    /// write, so every later note, read, and take finds its line.
    ///
    /// # Errors
    /// [`StateError`] for a store of another number of lines, or one no save writes ([`NotedLines::damage`]).
    pub(crate) fn fits(&self, saved: &Self) -> Result<(), StateError> {
        let reason = if saved.lines.len() == self.lines.len() {
            saved.damage()
        } else {
            let (theirs, ours) = (saved.lines.len(), self.lines.len());
            Some(format!("{theirs} lines, the store has {ours}"))
        };
        reason.map_or(Ok(()), |reason| {
            Err(StateError {
                what: std::any::type_name::<Self>(),
                reason,
            })
        })
    }

    /// What makes this store one no save writes: a line that buffers more than [`CHANGES`] changes, or a noted list
    /// that is not each line with buffered changes once.
    fn damage(&self) -> Option<String> {
        if self.lines.iter().any(|l| usize::from(l.len) > CHANGES) {
            return Some(format!("a line buffers more than {CHANGES} changes"));
        }
        let mut listed = vec![false; self.lines.len()];
        for &line in &self.noted {
            match (listed.get_mut(line), self.lines.get(line)) {
                (Some(seen), Some(l)) if !*seen && l.len > 0 => *seen = true,
                _ => {
                    return Some(format!(
                        "line {line} is noted twice, without changes, or past the group"
                    ));
                }
            }
        }
        let buffered = self.lines.iter().filter(|l| l.len > 0).count();
        (buffered != self.noted.len()).then(|| "a line with changes is not noted".to_owned())
    }

    /// Takes the lines, the noted list, and the note count of `saved` (a restore that [`NotedLines::fits`] checked),
    /// keeping the place of the note count's cell and the list's capacity.
    pub(crate) fn restore(&mut self, saved: Self) {
        self.lines = saved.lines;
        self.noted.clear();
        self.noted.extend_from_slice(&saved.noted);
        *self.notes = *saved.notes;
    }

    /// Whether a change is buffered (the receiver has noted reactions to run); a read of the store, so a read view
    /// over it goes red at a note and at a take.
    #[must_use]
    pub fn is_noted(&self) -> bool {
        let _ = *self.notes;
        !self.noted.is_empty()
    }

    /// The receiver's event takes the first buffered change, line by line in the order the lines were noted, each
    /// line's in order: the first noted line's oldest change. `#[on_noted]` calls it once per change, so no borrow
    /// of the store spans the reaction. Allocates nothing; a read view over the store goes red at each take.
    pub fn pop(&mut self) -> Option<Note<T>> {
        let &line = self.noted.first()?;
        let l = &mut self.lines[line];
        l.buffer.rotate_left(1);
        l.len -= 1;
        let taken = l.buffer[CHANGES - 1].take();
        if l.len == 0 {
            self.noted.remove(0);
        }
        *self.notes += 1;
        taken.map(|(at, change)| Note { line, at, change })
    }

    /// The buffered changes of `line`, in order.
    fn changes(&self, line: usize) -> impl Iterator<Item = Note<T>> + '_ {
        let l = &self.lines[line];
        let buffered = l.buffer[..usize::from(l.len)].iter().flatten();
        buffered.map(move |(at, change)| Note {
            line,
            at: *at,
            change: change.clone(),
        })
    }
}

/// The store's one cell is its note count, which every read view over the store reads.
impl<T> crate::track::CellsSeal for NotedLines<T> {}

impl<T> crate::Cells for NotedLines<T> {
    fn visit_cells(&mut self, v: &mut crate::CellVisitor<'_>) {
        self.notes.visit_cells(v);
    }
}

/// A stream input whose items are noted occurrences: the acknowledges a requester takes at its own next event, until
/// the rebuild of the DMA handshake replaces them.
///
/// A commit notes each item of its source stream it has not seen as an [`NoteChange::Occurrence`] with the commit's
/// instant, with no reaction; the requester's noted reaction takes them ([`NotedStream::pop`]), and a read view
/// takes the instant of the last noted one as its clear before it does ([`Latch::noted`](crate::time::Latch::noted)).
/// The items' values are not kept: an acknowledge is an occurrence.
#[derive(Debug, Serialize, Deserialize)]
pub struct NotedStream<T> {
    /// One line, whose changes are the occurrences (they carry no value).
    lines: NotedLines<()>,
    /// The items of the source the stream has seen: noted, or counted at a join.
    seen: State<u64>,
    /// The item type of the source stream.
    #[serde(skip)]
    item: PhantomData<fn() -> T>,
}

impl<T> Default for NotedStream<T> {
    fn default() -> Self {
        Self {
            lines: NotedLines::new(1, &()),
            seen: State::new(0),
            item: PhantomData,
        }
    }
}

impl<T> NotedStream<T> {
    /// The instant of the last noted occurrence, which the receiver's noted reaction has not taken yet (a read of the
    /// store, so a read view over it goes red at a note).
    pub(crate) fn last_noted(&self) -> Option<Instant> {
        self.lines.pending().last().map(|note| note.at)
    }

    /// How many items of its source the stream has seen.
    #[must_use]
    pub fn count(&self) -> u64 {
        *self.seen
    }

    /// Whether an occurrence is noted (the receiver has its noted reaction to run).
    #[must_use]
    pub fn is_noted(&self) -> bool {
        self.lines.is_noted()
    }

    /// The receiver's noted reaction takes the first noted occurrence. `#[on_noted]` calls it once per occurrence,
    /// so no borrow of the store spans the reaction ([`NotedLines::pop`]).
    pub fn pop(&mut self) -> Option<Note<()>> {
        self.lines.pop()
    }

    /// Notes the next item of the source at `at` (a commit's instant): stored, or [`Noted::Full`].
    pub(crate) fn note(&mut self, at: Instant) -> Noted {
        let noted = self.lines.note(0, at, NoteChange::Occurrence);
        if noted != Noted::Full {
            *self.seen += 1;
        }
        noted
    }

    /// The stream joins its source, which has held `count` items (the build, a reset): they count as seen, none is
    /// noted.
    pub(crate) fn join(&mut self, count: u64) {
        *self.seen = count;
    }

    /// The stream joins its source again (a reset of its model, ports.md "Joining"): the occurrences not taken go;
    /// the items seen stay seen.
    pub fn rejoin(&mut self) {
        while self.lines.pop().is_some() {}
    }

    /// Visits the stream's store and count, for the framework's visit of the model's cells (generated code only).
    pub fn visit<V: super::ModelCellVisitor>(&mut self, v: &mut V) {
        v.noted(&mut self.lines);
        v.cell(&mut self.seen);
    }

    /// Reads the stream's store and count, for the framework's read-only visit (generated code only).
    pub fn read<V: super::CellReader>(&self, v: &mut V) {
        v.noted(&self.lines);
        v.cell(&self.seen);
    }
}

#[cfg(test)]
#[path = "noted_tests.rs"]
mod tests;

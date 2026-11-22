//! The recorder of the cell tracking: which cells a computation read, and which cells were written.
//!
//! A cell carries its [`Place`]: the position of its word in the thread's dirty buffer and its bit there. Its
//! owner lays out one row of words per slot ([`RowPlace`], sized by the slot's cell count) over that buffer; word 0
//! is the scratch word, outside every row, where a cell without a place writes; no watch holds it, so it is never
//! listed.
//!
//! Each word of the buffer has a mirror of the owner's watch of it: the cells whose write the owner acts on. An
//! operation installs its row's watch in the mirror before model code runs ([`install`]); a tag per row says
//! whose watch, and which version of it, the mirror holds, so an installed watch costs one load, and an install
//! for another owner clears the mirror first. A write notes that a cell was written; if the mirror has its bit,
//! it ORs the bit into its word and lists the word if it was clean. So a write has no id decoding, and an
//! unwatched write lists nothing; the cold paths of its two bounds checks grow the buffers. The owner takes its
//! row after each operation ([`take`]): only the words listed after the operation's [`Mark`], each through the
//! owner's watch, which also clears the mirror's bits of a watch that dropped. An owner nests its operations on
//! one thread, never two owners, and each operation takes its own row, so the list is empty after the thread's
//! outermost operation ([`enter`]).
//!
//! A read in a frame ORs its bit into the frame's word for the cell, its index the cell's position less the row's
//! offset; a cell outside the frame's row makes the frame's result unknown. Outside a frame a read tests one value.
//! A frame that opens over another frame's words moves them aside (a thread-local stack, used only then). A route
//! walk is a frame of its own kind ([`walk`]) that records its reads as a list, each under the table of the path
//! element that made it ([`record_for`]). The attempt of a register access is a walk too ([`attempt`]), which also
//! takes the words of each frame that closes right inside it, so a memo the access evaluates hands its reads up.
//! The framework's reads that no cell carries mark the innermost level instead ([`unmemoizable`]).
//!
//! Each level, a frame or a walk, also keeps the earliest instant at which a result it computed may change, its
//! expiry ([`expire`]): a result that asked a timeline for its value at the current instant holds only until the
//! timeline's next change. Unlike the words, a level's expiry also folds into the level it opened over when it
//! closes: a result that used an inner result expires with it.
//!
//! The recorder holds the instant of the running entry ([`at`], [`instant`]): the one source of the current
//! instant for model code. Each entry of the framework that runs model code sets it and restores the one before
//! when it returns, so a result depends only on the instant of its entry; outside every entry it is
//! `Instant::ZERO`. Beside it the entry sets its place in the order of the instant ([`order`]), which a stamp
//! records with its instant. An evaluation that serves stored results sets the memos it serves ([`serving`],
//! [`serve`]); a frame opened inside it serves the same ones ([`frame_serving`]). A tool's peek, which changes
//! nothing, sets the values a model reads by key in place of cells it may not write ([`peeking`], [`peeked`]).
//!
//! ```text
//!  write(place) ──► mirror[pos] has bit? ──► buffer[pos] |= bit, list pos ──take(row)──► (word, bits)
//!  read(place) ──► frame: words[pos - offset] |= bit ──close──► the frame's (word, bits)
//! ```

use std::cell::Cell;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::thread::LocalKey;

use crate::{BusError, Instant, TimedMark};

/// The bits of a cell id that hold its slot.
pub const SLOT_BITS: u32 = 12;

/// The bits of a cell id that hold its index in the slot's table.
pub const CELL_BITS: u32 = 32 - SLOT_BITS;

const CELL_MASK: u32 = (1 << CELL_BITS) - 1;

/// A slot whose cells have ids: below the slot of `u32::MAX`, the id of a cell without a place.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Row(u16);

impl Row {
    /// The highest slot with ids: the slot bits all set are the slot of a cell without a place.
    pub const LAST: u32 = Self::LAST_ROW as u32;

    /// [`Row::LAST`] as a row holds it: 16 bits, so a walk's read of a slot's table ([`Table`]) takes 4 bytes.
    const LAST_ROW: u16 = (1 << SLOT_BITS) - 2;

    /// Slot 0: a machine's core, or the one model of a harness.
    pub const FIRST: Self = Self(0);

    /// Every row, from slot 0 to [`Row::LAST`], in slot order.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..=Self::LAST_ROW).map(Self)
    }

    /// The slot's index.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.0 as u32
    }
}

/// A slot above [`Row::LAST`]: its cells can't have ids.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("slot {0} is above the last slot whose cells have ids, {last}", last = Row::LAST)]
pub struct NoRow(pub u32);

impl TryFrom<u32> for Row {
    type Error = NoRow;

    /// The slot `slot`, if it is at most [`Row::LAST`].
    fn try_from(slot: u32) -> Result<Self, NoRow> {
        match u16::try_from(slot) {
            Ok(row) if row <= Self::LAST_ROW => Ok(Self(row)),
            _ => Err(NoRow(slot)),
        }
    }
}

/// The id of cell `index` of slot `row`.
#[must_use]
pub const fn cell_id(row: Row, index: u32) -> u32 {
    ((row.0 as u32) << CELL_BITS) | (index & CELL_MASK)
}

/// The index of cell `id` in its slot's table.
#[must_use]
pub const fn index_of(id: u32) -> u32 {
    id & CELL_MASK
}

/// Where a write of a cell lands: the position of its word in the thread's dirty buffer, and its bit there.
///
/// [`Place::NONE`], position 0, is the scratch word: the place of a cell the framework did not place.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C, packed(4))]
pub struct Place {
    pos: u32,
    mask: u64,
}

impl Place {
    /// No place: the scratch word.
    pub const NONE: Self = Self { pos: 0, mask: 1 };

    #[inline]
    const fn at(pos: u32, bit: u32) -> Self {
        Self {
            pos,
            mask: 1 << (bit & 63),
        }
    }

    /// The position of the cell's word in the dirty buffer (0: the scratch word).
    #[must_use]
    #[inline]
    pub const fn pos(self) -> u32 {
        self.pos
    }

    /// The cell's bit in its word.
    #[inline]
    const fn mask(self) -> u64 {
        self.mask
    }

    /// The cell's bit index in the whole buffer, as a walk records it ([`RowPlace::local`] maps it back).
    #[inline]
    const fn raw(self) -> u32 {
        (self.pos << 6) | self.mask().trailing_zeros()
    }
}

impl std::fmt::Debug for Place {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (pos, bit) = (self.pos(), self.mask().trailing_zeros());
        write!(f, "Place({pos}, {bit})")
    }
}

/// The row of one slot in the dirty buffer: its first word and its number of words.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct RowPlace {
    offset: u32,
    words: u32,
}

impl RowPlace {
    /// No row: every cell's place is [`Place::NONE`].
    pub const UNPLACED: Self = Self {
        offset: 0,
        words: 0,
    };

    /// The row from word `offset` that holds `cells` cells (a word holds 64).
    #[must_use]
    pub const fn new(offset: NonZeroU32, cells: u32) -> Self {
        Self {
            offset: offset.get(),
            words: cells.div_ceil(64),
        }
    }

    /// The row's first word.
    #[must_use]
    pub const fn offset(self) -> u32 {
        self.offset
    }

    /// The row's words.
    #[must_use]
    pub const fn words(self) -> u32 {
        self.words
    }

    /// The word after the row: the offset of the next row.
    #[must_use]
    pub const fn end(self) -> u32 {
        self.offset + self.words
    }

    /// The place of cell `index` of the row; [`Place::NONE`] beyond it.
    #[must_use]
    pub const fn place(self, index: u32) -> Place {
        if index / 64 < self.words {
            Place::at(self.offset + index / 64, index % 64)
        } else {
            Place::NONE
        }
    }

    /// The places of `count` consecutive cells of the row from cell `first`; [`Span::NONE`] if they don't all fit.
    #[must_use]
    pub const fn span(self, first: u32, count: u32) -> Span {
        if (first % 64).saturating_add(count).div_ceil(64) + first / 64 <= self.words {
            Span {
                pos0: self.offset + first / 64,
                bit0: (first % 64) as u16,
                shift: 0,
            }
        } else {
            Span::NONE
        }
    }

    /// The row's word `w` as a buffer position, if the row has it.
    #[must_use]
    pub const fn pos_of(self, w: u32) -> Option<u32> {
        if w < self.words {
            Some(self.offset + w)
        } else {
            None
        }
    }

    /// The word index in the row of the buffer position `pos`, if the row holds it.
    #[must_use]
    #[inline]
    pub const fn word_of(self, pos: u32) -> Option<u32> {
        let w = pos.wrapping_sub(self.offset);
        if w < self.words { Some(w) } else { None }
    }

    /// The index in the row of the cell at `place`, if the row holds it.
    #[must_use]
    pub const fn index_of(self, place: Place) -> Option<u32> {
        self.local(place.raw())
    }

    /// The index in the row of the cell a walk recorded as `raw` ([`Read::cell`]), if the row holds it.
    #[must_use]
    pub const fn local(self, raw: u32) -> Option<u32> {
        match self.word_of(raw >> 6) {
            Some(w) => Some(w * 64 + (raw & 63)),
            None => None,
        }
    }
}

/// The places of consecutive cells: the field cells of a register block.
///
/// Cell `k` is at word `pos0 + ((bit0 + k) >> 6 >> shift)`, bit `(bit0 + k) & 63`, so a span not placed (`shift` 31)
/// maps every cell to the scratch word with no branch.
///
/// Its `Debug` shows no place: two equal models in two layouts print the same.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pos0: u32,
    /// Below 64.
    bit0: u16,
    /// 0, or 31 for no place: `(b >> 6) >> 31` is 0 for every cell `b` of a `u32`.
    shift: u16,
}

impl Span {
    /// No place: every cell writes the scratch word.
    pub const NONE: Self = Self {
        pos0: 0,
        bit0: 0,
        shift: 31,
    };

    /// The place of cell `k` of the span.
    #[must_use]
    #[inline]
    pub const fn place(self, k: u32) -> Place {
        let b = (self.bit0 as u32).wrapping_add(k);
        Place::at(self.pos0 + ((b >> 6) >> self.shift), b & 63)
    }

    /// The cells `bits` of the run of cells from cell `k` of the span (a register word's field cells), as one
    /// place with several bits. The cells lie in one word of the buffer: the owner lays out no run across words.
    #[must_use]
    #[inline]
    pub const fn lane(self, k: u32, bits: u32) -> Place {
        let b = (self.bit0 as u32).wrapping_add(k);
        Place {
            pos: self.pos0 + ((b >> 6) >> self.shift),
            mask: (bits as u64) << (b & 63),
        }
    }
}

impl std::fmt::Debug for Span {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Span")
    }
}

/// The cell table a walk's read names: the table of a slot with a row, or the machine's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Table {
    /// The table of the slot of this row: a read of a model's cell.
    Slot(Row),
    /// The machine's own table: a read of a cell no model holds.
    Machine,
}

/// A read the walk recorder recorded: the table that holds the cell, and the cell.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Read {
    /// The table the walk recorded for when the read was made: the slot of the path element that made it.
    pub table: Table,
    /// The cell: for a model's cell its bit index in the dirty buffer ([`RowPlace::local`] maps it to the cell's
    /// index in its row), for a cell [`read_in`] names the index it gave.
    pub cell: u32,
}

/// What an open frame keeps of the level it opened over.
#[derive(Clone, Copy, Debug)]
struct Saved {
    top: Top,
    /// Where the words it moved aside start on the spill stack, if it moved any.
    spill: Option<usize>,
    unknown: u8,
    wrote: bool,
    /// The expiry of the level it opened over (`u64::MAX`: none).
    expiry: u64,
    /// The memos served in the level it opened over ([`serving`]).
    served: Served,
}

/// Whether a cell was written while a closed frame was open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Wrote {
    /// No cell was written.
    Nothing,
    /// A cell was written or replaced.
    Cells,
}

/// Whether a placed cell was dropped ([`replaced`]) in the operation of a take or in one nested in it, while the
/// take's row had a listed word: then its owner places the cells again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub enum Closed {
    /// No cell was replaced.
    Kept,
    /// A cell was dropped (replaced by an assignment).
    Replaced,
}

/// What a closed frame held besides its words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use]
pub struct Recorded {
    /// Whether it read a cell outside its row (a cell without a place, or of another slot) or was marked
    /// unmemoizable ([`unmemoizable`]): the result is unmemoizable.
    pub unknown: bool,
    /// The earliest instant at which its result may change ([`expire`]), recorded in it or in a level nested in
    /// it ([`Expiry::NONE`]: none).
    pub expiry: Expiry,
}

/// The expiry of a level, a frame or a walk ([`Recorded`], [`walk_wrote`]): the earliest instant at which what it
/// read may change, or none.
///
/// It is the level's own `u64` of picoseconds, `u64::MAX` (`Instant::MAX`, an instant that never comes, as for
/// [`expire`]) for none, so a walk hands it back in a register. The earlier of two expiries is their minimum
/// ([`Ord`]); [`Expiry::instant`] gives it as an instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Expiry(u64);

impl Expiry {
    /// No expiry: a result that holds until an instant that never comes.
    pub const NONE: Self = Self(u64::MAX);

    /// Whether the instant `at` reached the expiry: a result that expires there no longer holds at `at`.
    #[must_use]
    pub const fn reached(self, at: Instant) -> bool {
        at.as_ps() >= self.0
    }

    /// The expiry as an instant; `None` for none.
    #[must_use]
    pub const fn instant(self) -> Option<Instant> {
        if self.0 == u64::MAX {
            None
        } else {
            Some(Instant::from_ps(self.0))
        }
    }
}

impl From<Expiry> for Option<Instant> {
    fn from(expiry: Expiry) -> Self {
        expiry.instant()
    }
}

/// The flag of a frame that read a cell outside its row ([`Frames::unknown`]).
const OUTSIDE: u8 = 1;
/// The flag of a frame marked unmemoizable ([`Frames::unknown`], [`unmemoizable`]).
const MARKED: u8 = 2;

/// The words of a mask that hold a bit, as (word index, bits) pairs.
pub type Words = Vec<(u32, u64)>;

#[derive(Clone, Copy, Debug)]
enum Top {
    Idle,
    /// A frame over the row from `offset`: `scratch` holds one word per word of the row.
    Frame {
        offset: u32,
        scratch: &'static [Cell<u64>],
    },
    /// A walk frame recording for this table; an attempt's ([`attempt`]) also takes the words of each frame that
    /// closes right inside it.
    Walk(Table, Kind),
}

/// The kind of a walk frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A route walk ([`walk`]).
    Route,
    /// The attempt of a register access ([`attempt`]).
    Attempt,
}

/// The write side of this thread: the dirty buffer, the list of its words a write made nonzero, the flags, and the
/// instant of the running entry.
struct Dirty {
    /// Per position: the dirty word and the watch mirror of the word. Position 0 is the scratch word, never
    /// watched; the rows follow at their owners' offsets.
    buf: Cell<&'static [Word]>,
    /// The owner whose watch the mirror holds ([`install`]); 0: none.
    owner: Cell<u64>,
    /// The tag of the watch installed last ([`installed`]); 0: none.
    last: Cell<u64>,
    /// Per row index: the tag of the watch installed in its words ([`install`]); 0: none.
    tags: Cell<&'static [Cell<u64>]>,
    /// The positions listed: `listed` of them. A write that makes its word nonzero lists the word, so a word is
    /// listed once, or again after an [`unwatch`] cleared it.
    list: Cell<&'static [Cell<u32>]>,
    listed: Cell<u32>,
    /// Whether a cell was written since the innermost frame opened.
    wrote: Cell<bool>,
    /// The records of register stores on the thread, wrapping ([`lane_writes`]).
    lanes: Cell<u32>,
    /// The drops of placed cells in the open operations ([`replaced`]); 0 once the outermost closes. A mark keeps
    /// the count at its operation's open, so a take tells the drops of its own operation from earlier ones.
    drops: Cell<u64>,
    /// The operations open ([`enter`]).
    depth: Cell<u32>,
    /// The instant of the running entry in picoseconds ([`at`]): beside the operation's own words, so an
    /// entry addresses one thread-local.
    instant: Cell<u64>,
    /// The place of the running entry in the order of its instant ([`at`]).
    order: Cell<u32>,
    /// The memos that answer from their stored results in the running evaluation ([`serving`]).
    served: Cell<Served>,
}

/// The memos of one row that answer from their stored results while an evaluation runs ([`serving`]): bit `i`
/// of a set the framework numbers, for the row at a place. None outside such an evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Served {
    bits: u64,
    offset: u32,
}

impl Served {
    /// No memo: outside every evaluation that serves.
    pub const NONE: Self = Self { bits: 0, offset: 0 };

    /// The memos `bits` of the row `row`.
    #[must_use]
    pub const fn new(row: RowPlace, bits: u64) -> Self {
        Self {
            bits,
            offset: row.offset,
        }
    }
}

/// The read side of this thread: the frames, and the scratch words of the innermost one.
struct Frames {
    top: Cell<Top>,
    /// One word per word of the innermost frame's row, and the list of the words it made nonzero.
    scratch: Cell<&'static [Cell<u64>]>,
    touched: Cell<&'static [Cell<u32>]>,
    count: Cell<u32>,
    /// Why the innermost frame's result is unmemoizable, if it is: [`OUTSIDE`], it read a cell outside its row;
    /// [`MARKED`], it was marked ([`unmemoizable`]), for which an attempt it closes in takes no read
    /// ([`gather`]). One byte, so the open and the close of a level keep one flag.
    unknown: Cell<u8>,
    /// The innermost level's expiry in picoseconds ([`expire`]); `u64::MAX`: none.
    expiry: Cell<u64>,
    /// The reads of the open walks, `walked` of them, the innermost walk's last.
    walk: Cell<&'static [Cell<Read>]>,
    walked: Cell<u32>,
}

/// The frames and walks open on all threads: while it is 0, no read records anything, and a read costs one load
/// of it (no call). A frame on another thread only sends a read through the thread-local test of its top.
static FRAMES: AtomicU32 = AtomicU32::new(0);

/// The source of owner and watch tags and of part ids: unique in the process, so a thread's mirror never mistakes
/// another owner's watch, or an older one, for the current one, and a dropped description's part id is never
/// handed out again.
static TAGS: AtomicU64 = AtomicU64::new(1);

/// A tag no owner, watch, or part had before.
#[must_use]
pub fn fresh_tag() -> u64 {
    TAGS.fetch_add(1, Ordering::Relaxed)
}

/// A dirty word and the mirror of its watch: a write sets its bit only if the mirror has it.
type Word = [Cell<u64>; 2];

/// Whether a frame or a walk may be open on this thread.
#[inline]
fn in_frame() -> bool {
    FRAMES.load(Ordering::Relaxed) != 0
}

thread_local! {
    static DIRTY: Dirty = const {
        Dirty {
            buf: Cell::new(&[]),
            owner: Cell::new(0),
            last: Cell::new(0),
            tags: Cell::new(&[]),
            list: Cell::new(&[]),
            listed: Cell::new(0),
            wrote: Cell::new(false),
            lanes: Cell::new(0),
            drops: Cell::new(0),
            depth: Cell::new(0),
            instant: Cell::new(0),
            order: Cell::new(0),
            served: Cell::new(Served::NONE),
        }
    };
    static FRAME: Frames = const {
        Frames {
            top: Cell::new(Top::Idle),
            scratch: Cell::new(&[]),
            touched: Cell::new(&[]),
            count: Cell::new(0),
            unknown: Cell::new(0),
            expiry: Cell::new(u64::MAX),
            walk: Cell::new(&[]),
            walked: Cell::new(0),
        }
    };
    /// The words moved aside by inner frames: per spill, its (word, bits) pairs, from where its frame notes.
    static SPILL: Cell<Vec<u64>> = const { Cell::new(Vec::new()) };
    /// The values of the running peek by key ([`peeking`]); empty outside one.
    static PEEKED: Cell<Vec<(u32, u32)>> = const { Cell::new(Vec::new()) };
    /// The timed answer of the running register access ([`put_timed`]); `None` outside one.
    static TIMED: Cell<Option<Timed>> = const { Cell::new(None) };
}

/// A buffer of at least `len` cells holding `old`'s values and `fill` after them, leaked: it lives as long as the
/// thread uses it, and each growth at least doubles it, so the leaked ones of a thread hold fewer cells than the
/// largest.
#[cold]
#[inline(never)]
fn grown<T: Copy>(old: &'static [Cell<T>], len: usize, fill: T) -> &'static [Cell<T>] {
    let size = len.max(2 * old.len()).max(64);
    let cells: Vec<Cell<T>> = (0..size)
        .map(|i| Cell::new(old.get(i).map_or(fill, Cell::get)))
        .collect();
    #[expect(
        clippy::disallowed_methods,
        reason = "a thread buffer of the tracking lives as long as the thread uses it (peripheral-model.md \"Limits\")"
    )]
    let leaked = Box::leak(cells.into_boxed_slice());
    leaked
}

/// Records a write of the cell at `place`.
///
/// The write sequence: the thread notes a write; if the word's watch mirror has the cell's bit, the word ORs it
/// and the list takes the position (counted only if the word was clean). An unwatched write lists nothing, so its
/// operation runs no take. The buffers grow on the cold paths of their bounds checks.
#[inline]
pub fn write(place: Place) {
    DIRTY.with(|d| {
        d.wrote.set(true);
        let Some([word, watch]) = d.buf.get().get(place.pos() as usize) else {
            return grow_buf(d, place);
        };
        if watch.get() & place.mask() != 0 {
            list_in(d, word, place);
        }
    });
}

/// Records a write of the cells `changed()` of a register word whose field cells are at `cells` (one place with a
/// bit per field, [`Span::lane`]); `changed()` is in the same word of the buffer.
///
/// The word-level fast path of a register store: while the watch mirror has none of `cells`, no reader watches a
/// field of the word, so the write lists nothing and `changed` (the lookup of the fields a store changed) is not
/// called. Otherwise the word ORs the watched cells of `changed()`.
#[inline]
pub fn write_lane(cells: Place, changed: impl FnOnce() -> Place) {
    // `inlined` (`try_with`): its fallback records nothing, where the thread ends.
    let _ = inlined(&DIRTY, |d| lane(d, cells, changed));
}

/// The records of register stores ([`write_lane`]) on this thread so far, wrapping (the tests' inspection seam): the
/// difference of two reads counts the stores between them.
#[must_use]
pub fn lane_writes() -> u32 {
    DIRTY.with(|d| d.lanes.get())
}

/// The record of a write of the cells `changed()` of a register word at `cells` ([`write_lane`]).
#[inline]
fn lane(d: &Dirty, cells: Place, changed: impl FnOnce() -> Place) {
    d.wrote.set(true);
    d.lanes.set(d.lanes.get().wrapping_add(1));
    let Some([word, watch]) = d.buf.get().get(cells.pos() as usize) else {
        // The words past the buffer have a clear mirror: nothing watches them.
        return grow_words(d, cells.pos() as usize + 1);
    };
    if watch.get() & cells.mask() != 0 {
        list_lane(d, (word, watch.get()), changed());
    }
}

/// ORs the watched cells of `changed` into its word `word` (watched by `watch`) and lists the word if it was
/// clean: out of line, so that a store's handle keeps its short path.
#[inline(never)]
fn list_lane(d: &Dirty, (word, watch): (&Cell<u64>, u64), changed: Place) {
    let bits = changed.mask() & watch;
    if bits != 0 {
        list_in(
            d,
            word,
            Place {
                pos: changed.pos,
                mask: bits,
            },
        );
    }
}

/// ORs the bit of `place` into its word `word` and lists the word if it was clean.
#[inline]
fn list_in(d: &Dirty, word: &Cell<u64>, place: Place) {
    let old = word.get();
    word.set(old | place.mask());
    let n = d.listed.get();
    let Some(at) = d.list.get().get(n as usize) else {
        return grow_list(d, place.pos(), old);
    };
    at.set(place.pos());
    d.listed.set(n + u32::from(old == 0));
}

#[cold]
#[inline(never)]
fn grow_buf(d: &Dirty, place: Place) {
    grow_words(d, place.pos() as usize + 1);
    write(place);
}

/// Grows the buffer to hold position `len - 1`, the watch mirror of the new words clear.
#[cold]
#[inline(never)]
fn grow_words(d: &Dirty, len: usize) {
    let old = d.buf.get();
    if old.len() < len {
        let size = len.max(2 * old.len()).max(64);
        let words: Vec<Word> = (0..size)
            .map(|i| {
                old.get(i).map_or([Cell::new(0), Cell::new(0)], |[w, m]| {
                    [Cell::new(w.get()), Cell::new(m.get())]
                })
            })
            .collect();
        #[expect(
            clippy::disallowed_methods,
            reason = "the dirty buffer of the tracking lives as long as the thread uses it (peripheral-model.md \
                      \"Limits\")"
        )]
        d.buf.set(Box::leak(words.into_boxed_slice()));
    }
}

#[cold]
#[inline(never)]
fn grow_list(d: &Dirty, pos: u32, old: u64) {
    let n = d.listed.get();
    d.list.set(grown(d.list.get(), n as usize + 1, 0));
    d.list.get()[n as usize].set(pos);
    d.listed.set(n + u32::from(old == 0));
}

/// Records that the cell at `place` was dropped (a cell replaced by an assignment).
///
/// Its word is listed like a write, whatever its watch, and the take of its row says [`Closed::Replaced`]. A cell
/// without a place, or a drop outside every operation (an owner dropped whole): nothing.
pub fn replaced(place: Place) {
    DIRTY.with(|d| {
        if place.pos() != 0 && d.depth.get() != 0 {
            d.wrote.set(true);
            d.drops.set(d.drops.get() + 1);
            grow_words(d, place.pos() as usize + 1);
            list_in(d, &d.buf.get()[place.pos() as usize][0], place);
        }
    });
}
/// Makes this thread's watch mirror of the row `row` the watch `watch` of owner `owner`.
///
/// The row has index `index` and its watch the tag `tag`; a mirror that holds them costs two loads. A mirror of
/// another owner is cleared first, so the mirror only ever holds bits of the owner whose operation runs, and
/// never lacks a bit its watch has. The watch becomes the one installed last ([`installed`]).
///
/// The watch of word `w` is `watch[0][w] | watch[1][w]`.
#[inline]
pub fn install(owner: u64, (index, tag): (u32, u64), row: RowPlace, watch: [&[u64]; 2]) {
    DIRTY.with(|d| {
        let installed = d.tags.get().get(index as usize).map(Cell::get);
        if d.owner.get() != owner || installed != Some(tag) {
            install_cold(d, owner, (index, tag), row, watch);
        }
        d.last.set(tag);
    });
}

/// Whether the watch tagged `tag` is the one this thread's mirror installed last ([`install`]): then the mirror
/// holds it, and an operation of its row installs nothing. One load.
///
/// A tag names one watch of one row of one owner ([`fresh_tag`]): until the next install, which sets the last
/// tag, nothing takes a bit of that watch out of the mirror, and a growth of the watch gives it a fresh tag.
#[must_use]
#[inline]
pub fn installed(tag: u64) -> bool {
    DIRTY.with(|d| d.last.get() == tag)
}

#[cold]
#[inline(never)]
fn install_cold(
    d: &Dirty,
    owner: u64,
    (index, tag): (u32, u64),
    row: RowPlace,
    watch: [&[u64]; 2],
) {
    if d.owner.get() != owner {
        d.buf.get().iter().for_each(|[_, m]| m.set(0));
        d.tags.get().iter().for_each(|t| t.set(0));
        d.owner.set(owner);
    }
    grow_words(d, row.end() as usize);
    if d.tags.get().len() <= index as usize {
        d.tags.set(grown(d.tags.get(), index as usize + 1, 0));
    }
    let words = d.buf.get();
    for w in 0..row.words() as usize {
        words[row.offset() as usize + w][1].set(watch[0][w] | watch[1][w]);
    }
    d.tags.get()[index as usize].set(tag);
}

/// Adds the bits `bits` to the watch mirror of word `w` of row `row`.
///
/// The row has index `index` and owner `owner`. If this thread's mirror holds the row's watch tagged `old`, the
/// bits join it and the tag becomes `new`; otherwise the next [`install`] brings them.
pub fn watch_more(
    owner: u64,
    (index, old, new): (u32, u64, u64),
    row: RowPlace,
    w: u32,
    bits: u64,
) {
    DIRTY.with(|d| {
        let tag = d.tags.get().get(index as usize);
        if d.owner.get() == owner
            && let Some(tag) = tag.filter(|t| t.get() == old)
            && let Some(pos) = row.pos_of(w)
            && let Some([_, mirror]) = d.buf.get().get(pos as usize)
        {
            mirror.set(mirror.get() | bits);
            tag.set(new);
        }
    });
}

/// The token of an open operation ([`enter`]): where its words start in the thread's list, and the drops before
/// it (the words listed and the cells dropped when it opened belong to the operations around it).
///
/// Only [`enter`] makes one, and [`leave`] consumes it: an operation closes once, and no close is without its
/// operation.
#[derive(Debug, PartialEq, Eq)]
#[must_use]
pub struct Mark(Since);

/// The position of a [`Mark`] in the list and in the drops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Since {
    at: u32,
    drops: u64,
}

/// Opens an operation of an owner on this thread: its takes are inner until it closes ([`leave`]).
///
/// Its mark: the words it lists and the cells it drops come after it; the outermost operation's words from the
/// start of the list.
#[inline]
pub fn enter() -> Mark {
    DIRTY.with(|d| {
        let depth = d.depth.get();
        d.depth.set(depth + 1);
        Mark(Since {
            at: if depth == 0 { 0 } else { d.listed.get() },
            drops: d.drops.get(),
        })
    })
}

/// Closes the operation of `mark` ([`enter`]); the outermost one's close forgets the drops.
#[inline]
#[expect(
    clippy::needless_pass_by_value,
    reason = "the close consumes the operation's token: a second close does not compile"
)]
pub fn leave(mark: Mark) {
    let Mark(_) = mark;
    DIRTY.with(|d| {
        let depth = d.depth.get() - 1;
        d.depth.set(depth);
        if depth == 0 {
            d.drops.set(0);
        }
    });
}

/// The words listed since the last take that took them: 0 while no write waits.
#[must_use]
#[inline]
pub fn listed() -> u32 {
    DIRTY.with(|d| d.listed.get())
}

/// Whether a word was listed after `mark`: whether the operation of the mark has something to take. One load.
#[must_use]
#[inline]
pub fn listed_since(mark: &Mark) -> bool {
    DIRTY.with(|d| d.listed.get() > mark.0.at)
}

/// Whether a placed cell was dropped in the open operations (the tests' inspection seam): never once the outermost
/// one closed.
#[must_use]
pub fn replacement_waits() -> bool {
    DIRTY.with(|d| d.drops.get() != 0)
}

/// Takes the row `row`: the words listed after `mark`, through its watch, into `out`.
///
/// Each listed word of the row goes through its watch, `watch(w)` for word `w`, into `out` as (word, bits), if a
/// watched bit was written, and is cleared. The words of other rows stay listed: an enclosing operation takes them.
/// The words before `mark` belong to the operations around the one that takes: a row's cells are written only in
/// operations of its own, and an owner never nests two operations of one row. Says whether a placed cell was dropped
/// after `mark` (in the operation or in one nested in it), if the row had a listed word.
///
/// The watch of word `w` is `watch[0][w] | watch[1][w]`: the owner's two watches, one word per row word each.
#[inline]
pub fn take(owner: u64, row: RowPlace, mark: &Mark, watch: [&[u64]; 2], out: &mut Words) -> Closed {
    DIRTY.with(|d| take_in(d, owner, (row, mark.0), watch, out))
}

/// [`take`] on this thread's write side `d`: out of line, the thread-local reached in the caller. An operation
/// that listed one word of its row (the common take) takes it without the scan of [`take_listed`].
#[inline(never)]
fn take_in(
    d: &Dirty,
    owner: u64,
    (row, mark): (RowPlace, Since),
    watch: [&[u64]; 2],
    out: &mut Words,
) -> Closed {
    let (n, list) = (d.listed.get(), d.list.get());
    if n.wrapping_sub(mark.at) == 1
        && let Some(pos) = list.get(mark.at as usize).map(Cell::get)
        && let Some(w) = row.word_of(pos)
    {
        let i = w as usize;
        let mine = d.owner.get() == owner;
        take_word(d.buf.get(), pos, watch[0][i] | watch[1][i], (w, mine), out);
        d.listed.set(mark.at);
        return closed(d, mark, true);
    }
    take_listed(d, owner, (row, mark), watch, out)
}

/// [`take`] of the words listed after `mark`, each of the row taken, each of another row kept in the list.
#[inline(never)]
fn take_listed(
    d: &Dirty,
    owner: u64,
    (row, mark): (RowPlace, Since),
    watch: [&[u64]; 2],
    out: &mut Words,
) -> Closed {
    let n = d.listed.get() as usize;
    let (buf, list, mine) = (d.buf.get(), d.list.get(), d.owner.get() == owner);
    let mut kept = mark.at as usize;
    let mut own = false;
    for pos in list.iter().take(n).skip(kept).map(Cell::get) {
        if let Some(w) = row.word_of(pos) {
            own = true;
            let i = w as usize;
            take_word(buf, pos, watch[0][i] | watch[1][i], (w, mine), out);
        } else {
            list[kept].set(pos);
            kept += 1;
        }
    }
    #[expect(clippy::cast_possible_truncation, reason = "kept <= listed, a u32")]
    d.listed.set(kept as u32);
    closed(d, mark, own)
}

/// The end of a take: whether a placed cell was dropped after `mark`, if the row had a listed word (`own`).
#[inline]
fn closed(d: &Dirty, mark: Since, own: bool) -> Closed {
    if own && d.drops.get() != mark.drops {
        Closed::Replaced
    } else {
        Closed::Kept
    }
}

/// Clears the word at `pos` and hands its watched bits `watch` to `out` as word `w`. If the mirror is the taking
/// owner's (`mine`), its bits of a watch that dropped go too.
#[inline]
fn take_word(buf: &[Word], pos: u32, watch: u64, (w, mine): (u32, bool), out: &mut Words) {
    let [word, mirror] = &buf[pos as usize];
    let bits = word.replace(0) & watch;
    if mine {
        mirror.set(mirror.get() & watch);
    }
    if bits != 0 {
        out.push((w, bits));
    }
}

/// Forgets the writes of the bits `bits` of word `w` of row `row` so far: they become watched now.
///
/// A write reaches the buffer only while the mirror has its bit, so only a bit left in the mirror after its watch
/// dropped (cleared at the word's next take) can hold a write from before.
pub fn unwatch(row: RowPlace, w: u32, bits: u64) {
    if let Some(pos) = row.pos_of(w) {
        DIRTY.with(|d| {
            if let Some([word, _]) = d.buf.get().get(pos as usize) {
                word.set(word.get() & !bits);
            }
        });
    }
}

impl Frames {
    #[inline]
    fn open(&self, top: Top, served: Served) -> Saved {
        let spill = (self.count.get() != 0).then(|| spill(self));
        let (wrote, served) = DIRTY.with(|d| (d.wrote.replace(false), d.served.replace(served)));
        let saved = Saved {
            top: self.top.replace(top),
            spill,
            unknown: self.unknown.replace(0),
            wrote,
            served,
            expiry: self.expiry.replace(u64::MAX),
        };
        FRAMES.fetch_add(1, Ordering::Relaxed);
        saved
    }

    /// Closes the innermost level, the one `saved` opened: its words go to `out`. Also whether it read a cell outside
    /// its row, for the attempt it may close right inside ([`gather`]).
    #[inline]
    fn close(&self, saved: Saved, out: &mut Words) -> (Wrote, Recorded, bool) {
        FRAMES.fetch_sub(1, Ordering::Relaxed);
        self.collect(out);
        let unknown = self.unknown.get();
        let expiry = self.expiry.get();
        self.expiry.set(saved.expiry.min(expiry));
        let wrote = DIRTY.with(|d| {
            d.served.set(saved.served);
            let wrote = d.wrote.get();
            d.wrote.set(saved.wrote || wrote);
            wrote
        });
        if let Some(start) = saved.spill {
            unspill(self, start);
        }
        self.unknown.set(saved.unknown);
        self.top.set(self.current(saved.top));
        let wrote = if wrote { Wrote::Cells } else { Wrote::Nothing };
        let expiry = Expiry(expiry);
        let recorded = Recorded {
            unknown: unknown != 0,
            expiry,
        };
        (wrote, recorded, unknown & OUTSIDE != 0)
    }

    /// The touched scratch words, as (word, bits) into `out`, cleared.
    fn collect(&self, out: &mut Words) {
        let (scratch, touched) = (self.scratch.get(), self.touched.get());
        for t in touched.iter().take(self.count.replace(0) as usize) {
            let w = t.get();
            out.push((w, scratch[w as usize].replace(0)));
        }
    }

    /// The scratch words for a frame over `words` words, grown first if needed.
    #[inline]
    fn scratch_for(&self, words: u32) -> &'static [Cell<u64>] {
        let words = words as usize;
        if self.scratch.get().len() < words {
            self.grow(words);
        }
        self.scratch.get().get(..words).unwrap_or(&[])
    }

    #[cold]
    #[inline(never)]
    fn grow(&self, words: usize) {
        self.scratch.set(grown(self.scratch.get(), words, 0));
        self.touched
            .set(grown(self.touched.get(), self.scratch.get().len(), 0));
    }

    /// `top` over the scratch words as they are now (a nested frame may have grown them).
    fn current(&self, top: Top) -> Top {
        match top {
            Top::Frame { offset, scratch } => Top::Frame {
                offset,
                scratch: self.scratch.get().get(..scratch.len()).unwrap_or(&[]),
            },
            other => other,
        }
    }

    /// Notes word `w` as touched by the innermost frame: a frame touches a word once, and the list has a place
    /// for each scratch word.
    #[inline]
    fn touch(&self, w: u32) {
        let n = self.count.get();
        self.touched.get()[n as usize].set(w);
        self.count.set(n + 1);
    }
}

/// Moves the innermost frame's words aside, for the frame that opens over them: where they start on the stack.
#[cold]
#[inline(never)]
fn spill(f: &Frames) -> usize {
    SPILL.with(|slot| {
        let mut stack = slot.take();
        let start = stack.len();
        let (scratch, touched) = (f.scratch.get(), f.touched.get());
        for t in touched.iter().take(f.count.replace(0) as usize) {
            let w = t.get();
            stack.extend([u64::from(w), scratch[w as usize].replace(0)]);
        }
        slot.set(stack);
        start
    })
}

/// Gives back the words spilled from `start` on: those of the frame that the closing frame opened over (frames
/// nest, so they are the top of the stack).
#[cold]
#[inline(never)]
fn unspill(f: &Frames, start: usize) {
    SPILL.with(|slot| {
        let mut stack = slot.take();
        let (scratch, touched) = (f.scratch.get(), f.touched.get());
        let (pairs, _) = stack[start..].as_chunks::<2>();
        for (&[w, bits], t) in pairs.iter().zip(touched) {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "a word index, pushed from a u32"
            )]
            let w = w as u32;
            scratch[w as usize].set(bits);
            t.set(w);
        }
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a frame touches each of its words once, counted in a u32"
        )]
        f.count.set(pairs.len() as u32);
        stack.truncate(start);
        slot.set(stack);
    });
}

/// Runs `compute` in a frame over the row `row`, which closes when `compute` returns, so frames nest.
///
/// Its reads go to the frame, except those in a frame nested in it; the words of the cells it read go to `reads`
/// as (word index in its row, bits). It says whether a cell was written while it ran and what it read. No memo
/// is served in it ([`frame_serving`]).
#[inline]
pub fn frame<R>(
    row: RowPlace,
    reads: &mut Words,
    compute: impl FnOnce() -> R,
) -> (R, Wrote, Recorded) {
    frame_serving((row, Served::NONE), reads, compute)
}

/// [`frame`] in which the memos `served` answer from their stored results ([`serve`]); the served set before it
/// again once it closes.
#[inline]
pub fn frame_serving<R>(
    (row, served): (RowPlace, Served),
    reads: &mut Words,
    compute: impl FnOnce() -> R,
) -> (R, Wrote, Recorded) {
    let saved = FRAME.with(|f| {
        let scratch = f.scratch_for(row.words);
        let top = Top::Frame {
            offset: row.offset,
            scratch,
        };
        f.open(top, served)
    });
    let result = compute();
    let start = reads.len();
    let (wrote, recorded, outside) = FRAME.with(|f| f.close(saved, reads));
    if let Top::Walk(table, Kind::Attempt) = saved.top {
        gather(table, (row.offset, &reads[start..]), outside);
    }
    (result, wrote, recorded)
}

/// Records the words `words` of a frame over the row at `offset` that closed right inside an attempt recording for
/// `table` as the attempt's reads ([`attempt`]); a frame that read a cell outside its row (`outside`) adds a read no
/// row holds, and a mark ([`unmemoizable`]) adds none. Here, after the close, not in it: a test in the close kept the
/// close of every memo frame out of line (`p3_isr_status` callgrind, gate profile: +0.5 %).
#[cold]
#[inline(never)]
fn gather(table: Table, (offset, words): (u32, &[(u32, u64)]), outside: bool) {
    FRAME.with(|f| {
        for &(w, bits) in words {
            let mut bits = bits;
            while bits != 0 {
                let cell = ((offset + w) << 6) | bits.trailing_zeros();
                f.walk_read(Read { table, cell });
                bits &= bits - 1;
            }
        }
        if outside {
            f.walk_read(Read {
                table,
                cell: u32::MAX,
            });
        }
    });
}

/// Runs `walk`, a route walk, in a frame of its own, which closes when `walk` returns, so it nests.
///
/// The frame records its reads as a list, under the table `table` until [`record_for`] says another; they go to
/// `reads`, in the order of the reads.
pub fn walk<R>(table: Table, reads: &mut Vec<Read>, walk: impl FnOnce() -> R) -> R {
    walk_wrote(table, reads, walk).0
}

/// [`walk`], which also says whether a cell was written while `walk` ran (a step that acted), and hands back the
/// walk's expiry ([`expire`]): the earliest instant at which what it read may change ([`Expiry`]).
pub fn walk_wrote<R>(
    table: Table,
    reads: &mut Vec<Read>,
    walk: impl FnOnce() -> R,
) -> (R, Wrote, Expiry) {
    let (saved, start) = FRAME.with(|f| {
        let top = Top::Walk(table, Kind::Route);
        (f.open(top, Served::NONE), f.walked.get())
    });
    let result = walk();
    let (wrote, expiry) = close_walk(saved, start, reads);
    (result, wrote, expiry)
}

/// Runs `access`, the attempt of a register access, in a walk frame of its own, which closes when `access` returns.
///
/// The model's cells are in the row of `table`. The reads go to `reads` as a walk's, those of each frame that closes
/// right inside it (a memo the access evaluates) included ([`frame_serving`]). A read no row holds, of a cell without
/// a place or of a frame that read outside its row (`u32::MAX`), goes to `reads` as well, for the caller to see; a
/// mark ([`unmemoizable`]) records nothing. Also gives the attempt's expiry ([`expire`]): the earliest instant at
/// which a timeline value it read, in it or in a level nested in it, may change, at which a stall repeats.
pub fn attempt<R>(table: Table, reads: &mut Vec<Read>, access: impl FnOnce() -> R) -> (R, Expiry) {
    let (saved, start) = FRAME.with(|f| {
        let top = Top::Walk(table, Kind::Attempt);
        (f.open(top, Served::NONE), f.walked.get())
    });
    let result = access();
    // Its writes are the model's, which its instance hands on as any access's.
    let (_, expiry) = close_walk(saved, start, reads);
    (result, expiry)
}

/// Runs `step`, a step of a chain's call, in a walk frame of its own; its reads go to `reads` if `keep` says so of
/// its answer.
///
/// The frame records for `table` until [`record_for`] says another. A kept answer is one that makes the access
/// timed, whose reads the master's hold takes; else the reads go. It gives the step's expiry ([`expire`]) for a kept
/// answer, at which a stall repeats, and `None` for another. The frame keeps only its reads and its expiry, which
/// also counts for the level it opened over, as a [`walk_wrote`]'s does; a write in it counts for that level at
/// once. So a call pays for no write flag or unknown flag of a step's own, and copies no read of a step whose
/// answer isn't kept.
pub fn call_step<R>(
    table: Table,
    reads: &mut Vec<Read>,
    step: impl FnOnce() -> R,
    keep: impl FnOnce(&R) -> bool,
) -> (R, Option<Expiry>) {
    let saved = FRAME.with(|f| f.open_step(table));
    let result = step();
    let kept = keep(&result);
    let expiry = FRAME.with(|f| f.close_step(saved, kept.then_some(reads)));
    (result, kept.then_some(expiry))
}

/// What the walk frame of a step of a call ([`call_step`]) keeps of the level it opened over.
#[derive(Clone, Copy, Debug)]
struct Stepped {
    top: Top,
    /// The memos served in the level it opened over ([`serving`]).
    served: Served,
    /// The expiry of the level it opened over (`u64::MAX`: none).
    expiry: u64,
    /// Where its reads start on the list of the open walks.
    start: u32,
}

impl Frames {
    /// Opens the walk frame of a step of a call recording for `table` ([`call_step`]). It moves no word of a frame it
    /// opens over aside: a walk touches no scratch word, and a frame nested in it moves them aside itself.
    #[inline]
    fn open_step(&self, table: Table) -> Stepped {
        let served = DIRTY.with(|d| d.served.replace(Served::NONE));
        let top = self.top.replace(Top::Walk(table, Kind::Route));
        FRAMES.fetch_add(1, Ordering::Relaxed);
        Stepped {
            top,
            served,
            expiry: self.expiry.replace(u64::MAX),
            start: self.walked.get(),
        }
    }

    /// Closes the walk frame of a step that `saved` opened: its reads go to `reads` if given, else they go; its
    /// expiry folds into the level it opened over. Its expiry. A walk touches no scratch word, so there are none to
    /// collect.
    #[inline]
    fn close_step(&self, saved: Stepped, reads: Option<&mut Vec<Read>>) -> Expiry {
        FRAMES.fetch_sub(1, Ordering::Relaxed);
        match reads {
            Some(reads) => self.hand_walked(saved.start, reads),
            None => self.walked.set(saved.start),
        }
        let expiry = self.expiry.get();
        self.expiry.set(saved.expiry.min(expiry));
        DIRTY.with(|d| d.served.set(saved.served));
        self.top.set(self.current(saved.top));
        Expiry(expiry)
    }
}

/// Closes the walk frame `saved` opened, whose reads start at `start`, hands its reads to `reads`, and says whether
/// a cell was written while it was open and when its result may change.
#[inline(never)]
fn close_walk(saved: Saved, start: u32, reads: &mut Vec<Read>) -> (Wrote, Expiry) {
    FRAME.with(|f| {
        // A walk frame's reads go to the list, never to the scratch words: it has no words to hand over.
        let (wrote, recorded, _) = f.close(saved, &mut Vec::new());
        f.hand_walked(start, reads);
        (wrote, recorded.expiry)
    })
}

/// Records a read of the cell at `place` in the innermost frame.
///
/// While no frame is open on any thread it costs one load, inlined into the caller.
#[inline]
pub fn read(place: Place) {
    if in_frame() {
        read_in_frame(place.pos(), place.mask());
    }
}

/// [`read`] of the cell at `place()`: the place is loaded only while a frame may be open.
#[inline]
pub fn read_with(place: impl FnOnce() -> Place) {
    if in_frame() {
        let place = place();
        read_in_frame(place.pos(), place.mask());
    }
}

/// [`read`] while a frame may be open on this thread, of the cell at position `pos` with bit `mask`.
#[inline(never)]
fn read_in_frame(pos: u32, mask: u64) {
    let _ = inlined(&FRAME, |f| f.read(pos, mask));
}

/// Marks the result of the innermost level unmemoizable, for the framework's reads that no cell carries.
///
/// Those are a register request's master, attributes, size, and lanes, and the instant a reply's latency or stall
/// counts from. A frame reports itself unmemoizable ([`Recorded::unknown`]); a route walk records a read of the
/// machine's reserved [`MARK_CELL`], which no table holds and lists no reader, and which a place and a hold skip as
/// reserved; an attempt ([`attempt`]) records nothing. The time a reply counts from is in its completion. While no
/// frame is open on any thread it costs one load, as a read does.
#[inline]
pub fn unmemoizable() {
    if in_frame() {
        mark_in_frame();
    }
}

/// [`unmemoizable`] while a frame may be open on this thread.
#[inline(never)]
fn mark_in_frame() {
    let _ = inlined(&FRAME, |f| match f.top.get() {
        Top::Frame { .. } => f.unknown.set(f.unknown.get() | MARKED),
        Top::Walk(_, Kind::Route) => f.walk_read(Read {
            table: Table::Machine,
            cell: MARK_CELL,
        }),
        Top::Walk(_, Kind::Attempt) | Top::Idle => {}
    });
}

/// `key.with(f)` without a call: `LocalKey::try_with` is `#[inline]`, and `LocalKey::with` is not, so the
/// compiler places it in a codegen unit of its own and calls it, through the key's accessor (`p3_isr_status`
/// callgrind, gate profile: a read in a frame cost 44 Ir in two calls). For `DIRTY` and `FRAME` `None` never
/// comes: each has a `const` initializer and no destructor, so it is never destroyed.
#[inline]
fn inlined<T: 'static, R>(key: &'static LocalKey<T>, f: impl FnOnce(&T) -> R) -> Option<R> {
    key.try_with(f).ok()
}

impl Frames {
    /// A read of the cell at position `pos` with bit `mask` in the innermost frame.
    #[inline]
    fn read(&self, pos: u32, mask: u64) {
        match self.top.get() {
            Top::Frame { offset, scratch } => {
                match scratch.get(pos.wrapping_sub(offset) as usize) {
                    Some(word) => self.read_word(word, pos.wrapping_sub(offset), mask),
                    None => self.unknown.set(self.unknown.get() | OUTSIDE),
                }
            }
            Top::Walk(table, _) => {
                // A read of several cells (a register word's, [`Span::lane`]) names each.
                let mut bits = mask;
                while bits != 0 {
                    self.walk_read(Read {
                        table,
                        cell: (pos << 6) | bits.trailing_zeros(),
                    });
                    bits &= bits - 1;
                }
            }
            Top::Idle => {}
        }
    }

    /// Reads of the cells `words` (word index in the row from `offset`, bits) in the innermost frame; `false` if
    /// the innermost level is a walk or a frame over another row. Nothing outside every level.
    fn read_words(&self, offset: u32, words: &[(u32, u64)]) -> bool {
        match self.top.get() {
            Top::Frame { offset: o, scratch } if o == offset => {
                // A word of the row is a word of the frame's scratch: the frame is over the row. A word past it is
                // a cell outside the row, as in `read`.
                for &(w, bits) in words {
                    match scratch.get(w as usize) {
                        Some(word) => self.read_word(word, w, bits),
                        None => self.unknown.set(self.unknown.get() | OUTSIDE),
                    }
                }
                true
            }
            Top::Idle => true,
            Top::Frame { .. } | Top::Walk(..) => false,
        }
    }

    /// Records `read` in the innermost walk, after the reads before it: out of line, so that a read in a frame
    /// keeps its short path.
    #[inline(never)]
    fn walk_read(&self, read: Read) {
        let n = self.walked.get();
        if self.walk.get().len() <= n as usize {
            self.grow_walk(read);
        }
        self.walk.get()[n as usize].set(read);
        self.walked.set(n + 1);
    }

    #[cold]
    #[inline(never)]
    fn grow_walk(&self, fill: Read) {
        (self.walk).set(grown(self.walk.get(), self.walk.get().len() + 1, fill));
    }

    /// Hands the reads of the walk that closed, those from `start` on, to `reads`, and forgets them.
    fn hand_walked(&self, start: u32, reads: &mut Vec<Read>) {
        let end = self.walked.replace(start) as usize;
        let walked = self.walk.get().get(start as usize..end).unwrap_or(&[]);
        reads.extend(walked.iter().map(Cell::get));
    }

    /// ORs `mask` into the frame's word `w`, `word`, and notes it touched if it was clean.
    #[inline]
    fn read_word(&self, word: &Cell<u64>, w: u32, mask: u64) {
        let old = word.get();
        word.set(old | mask);
        if old == 0 {
            self.touch(w);
        }
    }
}

/// Records that the result of the innermost frame or walk may change at `at`: its expiry becomes the earlier of
/// the two. `Instant::MAX`, an instant that never comes, is no expiry.
///
/// While no frame is open on any thread it costs one load, as a read does; outside every level of this thread
/// no frame keeps it.
#[inline]
pub fn expire(at: Instant) {
    if in_frame() {
        FRAME.with(|f| f.expiry.set(f.expiry.get().min(at.as_ps())));
    }
}

/// [`expire`] at the instant `at` gives, if any, evaluated only while a frame or walk may be open on this thread.
///
/// Outside every frame it costs one load and doesn't call `at` (a formula's next change, served outside any
/// memo's evaluation).
#[inline]
pub fn expire_with(at: impl FnOnce() -> Option<Instant>) {
    if in_frame()
        && let Some(at) = at()
    {
        FRAME.with(|f| f.expiry.set(f.expiry.get().min(at.as_ps())));
    }
}

/// Runs `entry`, an entry of model code, at instant `at` and place `order` in the order of the instant, and
/// restores the instant and the place before it when `entry` returns, so entries nest.
///
/// The framework numbers the places; an entry that has no place of its own (a pure read, a peek) passes the
/// running one ([`order`]).
///
/// ```
/// use sim_types::{Instant, track};
///
/// let inner = track::at(Instant::from_ps(100), 3, || {
///     track::at(Instant::from_ps(200), 7, || (track::instant(), track::order()))
/// });
/// assert_eq!(inner, (Instant::from_ps(200), 7));
/// assert_eq!((track::instant(), track::order()), (Instant::ZERO, 0), "restored");
/// ```
#[inline]
pub fn at<R>(at: Instant, order: u32, entry: impl FnOnce() -> R) -> R {
    let before = DIRTY.with(|d| (d.instant.replace(at.as_ps()), d.order.replace(order)));
    let result = entry();
    DIRTY.with(|d| {
        d.instant.set(before.0);
        d.order.set(before.1);
    });
    result
}

/// The instant of the running entry ([`at`]); `Instant::ZERO` outside every entry.
#[must_use]
#[inline]
pub fn instant() -> Instant {
    Instant::from_ps(inlined(&DIRTY, |d| d.instant.get()).unwrap_or(0))
}

/// The place of the running entry in the order of its instant ([`at`]); 0 outside every entry, before every
/// entry of the instant.
#[must_use]
#[inline]
pub fn order() -> u32 {
    inlined(&DIRTY, |d| d.order.get()).unwrap_or(0)
}

/// Runs `peek`, a tool's read of a model, with `values` the values [`peeked`] gives by key.
///
/// It restores the values before when it returns. A peek changes nothing: a lazy pin's input half reads the level
/// its drive's walk gives at the peek's instant in place of its cells' (ports.md "The pin pair"), and nothing is
/// written.
pub fn peeking<R>(values: Vec<(u32, u32)>, peek: impl FnOnce() -> R) -> R {
    let before = PEEKED.with(|p| p.replace(values));
    let result = peek();
    PEEKED.with(|p| p.set(before));
    result
}

/// The value of `key` in the running peek ([`peeking`]); `None` outside one.
#[must_use]
pub fn peeked(key: u32) -> Option<u32> {
    let values = PEEKED.with(Cell::take);
    let value = values.iter().find(|&&(k, _)| k == key).map(|&(_, v)| v);
    PEEKED.with(|p| p.set(values));
    value
}

/// Runs `evaluation` with `served` the memos that answer from their stored results ([`serve`]), and restores the
/// ones before when it returns, so evaluations nest.
#[inline]
pub fn serving<R>(served: Served, evaluation: impl FnOnce() -> R) -> R {
    let before = DIRTY.with(|d| d.served.replace(served));
    let result = evaluation();
    DIRTY.with(|d| d.served.set(before));
    result
}

/// Whether memo `i` of the served set ([`serving`]) answers from its stored result.
///
/// It does if it is served, of the row `row` its evaluation was recorded over, and none of the cells that
/// evaluation read, `words` (word index in the row, bits), was written since the last take of the row. Then the
/// innermost frame records `words` as if it ran the evaluation. `false` inside a walk or a frame over another
/// row, which record otherwise.
#[must_use]
pub fn serve(i: usize, row: RowPlace, words: &[(u32, u64)]) -> bool {
    let served = DIRTY.with(|d| {
        let served = d.served.get();
        let unwritten = || {
            let buf = d.buf.get();
            words.iter().all(|&(w, bits)| {
                (buf.get((row.offset + w) as usize))
                    .is_none_or(|[dirty, _]| dirty.get() & bits == 0)
            })
        };
        i < 64 && served.bits >> i & 1 != 0 && served.offset == row.offset && unwritten()
    });
    served && inlined(&FRAME, |f| f.read_words(row.offset, words)).unwrap_or(false)
}

/// The first reserved id of the machine's table: the ids from it to `u32::MAX` name no cell, and the machine
/// numbers its own cells below it.
pub const RESERVED: u32 = u32::MAX - 2;

/// The reserved cell of the machine's table that the mark of a read no cell carries ([`unmemoizable`]) names in a
/// route walk.
///
/// No cell holds it, so it lists no reader; the read says that the walk's answer depends on the access itself, its
/// own instant (the one a reply's latency or stall counts from) or its own request, which no cell carries.
pub const MARK_CELL: u32 = RESERVED;

/// The reserved cell of the machine's table that a read of a request's attributes names in a route walk.
///
/// No cell holds it, so it lists no reader; the read says that the walk's answer depends on the attributes.
pub const ATTRS_CELL: u32 = RESERVED + 1;

/// The reserved cell of the machine's table that a read of a reply's value names in a route walk.
///
/// No cell holds it, so it lists no reader; the read says that the walk's answer depends on the reply it got.
pub const REPLY_CELL: u32 = RESERVED + 2;

/// Whether `cell` of the machine's table is a reserved id ([`RESERVED`] and above), which no cell holds.
#[must_use]
pub const fn reserved(cell: u32) -> bool {
    cell >= RESERVED
}

/// Records a read of cell `cell` of table `table` in the innermost walk frame.
///
/// Whatever table the walk records for: a route walk's read of a cell of the machine's own table. Outside a walk
/// frame: nothing.
#[inline]
pub fn read_in(table: Table, cell: u32) {
    if in_frame() {
        read_in_walk(Read { table, cell });
    }
}

/// [`read_in`] while a frame may be open on this thread: `read` goes to the innermost level if it is a walk.
#[inline(never)]
fn read_in_walk(read: Read) {
    let _ = inlined(&FRAME, |f| {
        if let Top::Walk(..) = f.top.get() {
            f.walk_read(read);
        }
    });
}

/// Makes the innermost walk frame record its reads for `table`, and gives the table it recorded for before.
///
/// Without a walk frame on top it does nothing and gives `table` back.
#[must_use]
pub fn record_for(table: Table) -> Table {
    FRAME.with(|f| match f.top.get() {
        Top::Walk(old, kind) => {
            f.top.set(Top::Walk(table, kind));
            old
        }
        _ => table,
    })
}

/// The cell indices that the words `words` hold, ascending (for tests and diagnostics).
#[must_use]
pub fn ids(words: &[(u32, u64)]) -> Vec<u32> {
    let mut out = Vec::new();
    for &(w, v) in words {
        let mut bits = v;
        while bits != 0 {
            out.push(w * 64 + bits.trailing_zeros());
            bits &= bits - 1;
        }
    }
    out.sort_unstable();
    out
}

/// When a timed answer of a register access completes, counted from the instant of the step that answered.
///
/// A held access keeps it in a machine's snapshot (snapshots.md "Held accesses").
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Completion {
    /// The access completes at this instant (an answer after a latency); `None`: never (a latency on a clock that
    /// stopped).
    At(Option<Instant>),
    /// The access is held and repeated at this instant (a stall whose timeline has its value then); `None`: when
    /// what the attempt read changes (a stall on a timeline without a known next change).
    Repeat(Option<Instant>),
}

impl Completion {
    /// The completion of one access whose parts complete at `self` and at `other`: a repeat if one part repeats,
    /// at the first instant one of them may pass; else the later completion, never if one never completes.
    #[must_use]
    pub fn join(self, other: Self) -> Self {
        match (self, other) {
            (Self::At(a), Self::At(b)) => Self::At(a.zip(b).map(|(a, b)| a.max(b))),
            (Self::Repeat(Some(a)), Self::Repeat(Some(b))) => Self::Repeat(Some(a.min(b))),
            (Self::Repeat(a), Self::Repeat(b)) => Self::Repeat(a.or(b)),
            (repeat @ Self::Repeat(_), Self::At(_)) | (Self::At(_), repeat @ Self::Repeat(_)) => {
                repeat
            }
        }
    }

    /// The completion of a stall repeated at `expiry` at the latest, where a timeline value its attempt read may
    /// change ([`Completion::join`]); a latency's completion as it is: its answer is final.
    #[must_use]
    fn repeat_by(self, expiry: Instant) -> Self {
        match self {
            Self::Repeat(_) => self.join(Self::Repeat(Some(expiry))),
            at @ Self::At(_) => at,
        }
    }
}

/// The timed answer of a register access, beside the [`BusError::Timed`] marker that stands for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Timed {
    /// The answer: the value or the error (of a stall, its attempt's, which the repeat replaces).
    pub answer: Result<u32, BusError>,
    /// When the access completes.
    pub completion: Completion,
}

/// Hands the timed answer `answer` of the running register access, complete at `completion`, to its master.
///
/// It gives the marker that stands for it, the only way to make one; the master takes the answer ([`take_timed`]).
/// It replaces an answer no master took.
#[must_use]
pub fn put_timed(answer: Result<u32, BusError>, completion: Completion) -> BusError {
    TIMED.with(|t| t.set(Some(Timed { answer, completion })));
    BusError::Timed(TimedMark(()))
}

/// Takes the timed answer of the running register access, if it handed one over ([`put_timed`]).
///
/// ```
/// use sim_types::BusError;
/// use sim_types::track::{self, Completion, Timed};
///
/// let marker = track::put_timed(Ok(7), Completion::Repeat(None));
/// assert!(matches!(marker, BusError::Timed(_)));
/// assert_eq!(track::take_timed(), Some(Timed { answer: Ok(7), completion: Completion::Repeat(None) }));
/// assert_eq!(track::take_timed(), None, "taken once");
/// ```
#[must_use]
pub fn take_timed() -> Option<Timed> {
    TIMED.with(Cell::take)
}

/// The timed answer of the running register access repeats at `expiry` at the latest, if it is a stall.
///
/// That is the answer it handed over ([`put_timed`]), if it did, joined with a repeat at `expiry`
/// ([`Completion::join`]) where it is a stall; the marker that stands for it stays the same.
pub fn repeat_timed_by(expiry: Instant) {
    TIMED.with(|t| {
        let timed = t.get().map(|timed| Timed {
            completion: timed.completion.repeat_by(expiry),
            ..timed
        });
        t.set(timed);
    });
}

#[cfg(test)]
#[path = "track_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "serve_tests.rs"]
mod serve_tests;

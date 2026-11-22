//! Red-green memoization: [`MemoTable`], the memoized results of one instance with the words of the cells they
//! read.

use sim_types::track::{self, Closed, Mark, Recorded, RowPlace, Served, Words, Wrote};
use sim_types::{BitSet, Instant, Members};
use std::ops::Range;

#[cfg(test)]
use super::cell::CellId;
use super::cell::Cells;
#[cfg(test)]
use super::cols::word_in;
use super::cols::{Columns, overlapping};
use super::entries::EntryReaders;
use super::inline::InlineStores;
use super::table::CellTable;
use crate::Warning;

/// The refresh epochs in a row with a recording, or the recorded evaluations in a row that wrote a cell, before a
/// memo turns direct ([`MemoTable::red_streak`]).
pub(crate) const RED_STREAK: u8 = 4;

/// The green answers a read method's memo gave since its last recording before the register image serves its result
/// (a view, [`MemoTable::green_result`]): a view costs a registration of every cell the memo read, so only a
/// settled memo gets one.
pub(crate) const VIEW_GREENS: u32 = 16;

/// The cap of the exponent `k` of the way back: a direct memo records again at its `2^k`-th use
/// ([`MemoTable::stays_direct`]).
const MAX_TURNS: u8 = 16;

/// The index of a memo in its instance's [`MemoTable`], assigned at build.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct MemoId(usize);

impl MemoId {
    pub(crate) const fn new(index: usize) -> Self {
        Self(index)
    }

    /// The memo's index in its table.
    pub(crate) const fn index(self) -> usize {
        self.0
    }
}

/// Whether an evaluation gave another result than the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// The result is the one before: green, or recomputed to an equal result (backdated).
    Unchanged,
    /// The result is new.
    Changed,
}

/// The memoized results of one instance, indexed by [`MemoId`].
///
/// A memo is red until it is computed, again after a cell its mask holds is written, and from its expiry on: the
/// earliest instant at which a timeline its evaluation asked may change ([`track::expire`]). A red memo recomputes
/// in a frame of the recorder, and the frame's words replace its mask and its expiry. A result that read a cell
/// outside the instance's row ([`super::CellId::NONE`], or another slot's) is unmemoizable: the memo turns direct.
/// A memo a refresh evaluates that is red in [`RED_STREAK`] refresh epochs in a row turns direct too, though its
/// result is memoizable ([`MemoTable::red_streak`]).
///
/// The masks are sparse: a memo's mask lists only the words it read, and a per-word index of the memos that read each
/// word (`cols`) leads a drain to them, so a drain costs in proportion to the words taken, not to the row's width.
#[derive(Debug)]
pub(crate) struct MemoTable<R> {
    results: Vec<Kept<R>>,
    /// Bit `m`: memo `m` is green without an expiry. A drain scans only these and the `timed` ones.
    green: Vec<u64>,
    /// Bit `m`: memo `m` is direct. Its last recorded evaluation was unmemoizable (it read the time, the access, or
    /// a cell outside the row), or its last [`RED_STREAK`] recorded evaluations wrote a cell, or it was red in its
    /// last [`RED_STREAK`] refresh epochs ([`MemoTable::red_streak`]). It computes as a plain call, without a
    /// frame: it is never green, so no mask is needed. An unmemoizable one stays direct until the next
    /// [`MemoTable::all_red`] (a restore) or for `u32::MAX` uses; one that turned direct for its
    /// writes or its red streak records again at its `2^k`-th use (the way back, [`MemoTable::stays_direct`]), so
    /// a quiet one turns green again.
    direct: Vec<u64>,
    /// Bit `m`: memo `m` records every evaluation ([`MemoTable::record_always`]): its read set is watched (the cycle
    /// check of the derivations through polled inputs), so it turns direct neither for its writes nor for a red
    /// streak, and one that read the unknown stays direct but records again at each evaluation.
    always: Vec<u64>,
    /// Bit `m`: memo `m`, a lazy pin's drive (ports.md "Guarantees"), leaves the read watch when it turns red, so
    /// the writes of the cells only it read list nothing until it records again.
    narrowing: Vec<u64>,
    /// Whether a narrowing memo may hold cells in the read watch: set when one records, cleared once none is green.
    lazy_watched: bool,
    /// Per memo: the recorded evaluations in a row that wrote a cell.
    writes: Vec<u8>,
    /// Per memo: how often it turned direct for its writes or its red streak since the last
    /// [`MemoTable::all_red`] (`k`, at most [`MAX_TURNS`]), and, while it is direct, the uses left until it records
    /// again: `2^k`, or `u32::MAX` for an unmemoizable memo, whose recording after so many uses turns it direct
    /// again (a decrement and a test per use, whatever the cause).
    turns: Vec<u8>,
    left: Vec<u32>,
    /// Per memo: the refresh epoch of its last recorded evaluation that wrote nothing ([`MemoTable::tick`]) and the
    /// refresh epochs in a row, up to that one, it was recorded in ([`MemoTable::red_streak`]).
    last: Vec<u32>,
    reds: Vec<u8>,
    refresh_epoch: u32,
    /// The memos of the model's read methods, which have no red streak ([`MemoTable::red_streak`]); none for a model
    /// without one.
    read_methods: Range<usize>,
    /// The row of the instance's cells (from the last [`MemoTable::assign`]).
    place: RowPlace,
    /// Per memo: the words of the cells its last recorded evaluation read, sorted.
    masks: Vec<Words>,
    /// The mask a memo had before its last recording, emptied: the next frame records into it (kept for its
    /// capacity).
    spare: Words,
    /// The union of the masks of the memos that turned green since the last [`MemoTable::all_red`] or since a memo
    /// turned direct for its writes or its red streak ([`MemoTable::narrow_read`]), one word per row word: a
    /// superset of the cells a green memo reads.
    read: Vec<u64>,
    /// Per row word: the memos whose mask has a bit in it, so a drain visits only the memos that read a written
    /// word.
    cols: Columns,
    /// The cells written since the last [`MemoTable::settle`], while a memo was green (one word per row word), and
    /// the words of them that hold a bit.
    pending: Vec<u64>,
    pending_words: Vec<u32>,
    /// Per memo: the expiry of its last recorded evaluation in picoseconds, valid while its bit in `timed` is set.
    expiry: Vec<u64>,
    /// Bit `m`: memo `m` is green until its expiry (its bit in `green` is clear). Only these pay the comparison with
    /// the instant, so a memo without an expiry costs what it did before memos had one.
    timed: Vec<u64>,
    /// Whether a memo turned green with an expiry since the last [`MemoTable::all_red`]: while none did, the
    /// verify of a red memo looks at no expiry.
    any_timed: bool,
    /// The cells whose place an assignment changed (kept for its capacity).
    changed: Words,
    /// Per word of a held range ([`MemoTable::hold`]): the bits of its memos that were green, with or without an
    /// expiry, when it was held, then those a recording turned green since, without and with an expiry (kept for
    /// its capacity).
    held: Vec<[u64; 2]>,
    /// The memos of the model's `#[continuous]` methods, in method order ([`MemoTable::serving`]); none for a
    /// model without one.
    continuous: Range<usize>,
    /// While a range is held ([`MemoTable::hold`]): the memos of `continuous` served, those green when it was held.
    /// A memo recorded while it is held stores its result only after the evaluations, so none is served before.
    held_served: Option<u64>,
    /// The owner of the instance ([`MemoTable::own`]) and the tag of its watch: a fresh one whenever the watch grows
    /// or the cells move, so each thread installs it again.
    owner: u64,
    tag: u64,
    /// The field cells whose stores the register image may serve inline: a memo that turns green with one in its mask,
    /// or one that turns direct, ends their store kinds ([`InlineStores`]).
    inline: InlineStores,
    /// The warnings the last recorded evaluation of a memo raised, for the memos that raised any: a view that warns
    /// reports them again on each read its green memo answers, each with the register bits of the read method that
    /// raised it, for the reads whose byte lanes meet them.
    warned: Vec<(usize, Warned)>,
    /// The scratch of the warnings a view's evaluation raises, each with its register bits
    /// ([`Memos::with_view_bits`]): its capacity stays, so an evaluation in steady state allocates nothing for it.
    view_bits: Vec<(Warning, u32)>,
}

/// The warnings one memo's last recorded evaluation raised, each with the register bits of the read method that
/// raised it: one inline, more in a list of their own.
#[derive(Debug)]
enum Warned {
    One((Warning, u32)),
    Many(Vec<(Warning, u32)>),
}

impl Warned {
    /// The warnings `raised` (at least one) with their bits.
    fn of(raised: &[(Warning, u32)]) -> Self {
        match raised {
            [w] => Self::One(*w),
            _ => Self::Many(raised.to_vec()),
        }
    }

    /// The warnings with their bits, in the order they were raised.
    fn as_slice(&self) -> &[(Warning, u32)] {
        match self {
            Self::One(w) => std::slice::from_ref(w),
            Self::Many(ws) => ws,
        }
    }

    /// Takes `raised` (at least one warning) with their bits, keeping the list's capacity.
    fn set(&mut self, raised: &[(Warning, u32)]) {
        match (self, raised) {
            (Self::Many(ws), [_, _, ..]) => {
                ws.clear();
                ws.extend_from_slice(raised);
            }
            (this, _) => *this = Self::of(raised),
        }
    }
}

/// What a [`MemoTable`] keeps of one memo beside its bits: its result, and the uses it answered green since its
/// last recording that wrote nothing. Side by side, so a green answer counts its use with no second bounds check.
#[derive(Debug)]
struct Kept<R> {
    result: Option<R>,
    /// Modulo `2^32`, one increment per use: a wrap only delays the view of one memo ([`VIEW_GREENS`]).
    greens: u32,
}

impl<R> Kept<R> {
    const NONE: Self = Self {
        result: None,
        greens: 0,
    };
}

/// The take of an operation: the words of the cells it wrote that the owner watches, and whether it replaced a
/// cell. The buffer keeps its capacity from one take to the next.
#[derive(Debug)]
pub(crate) struct Dirty {
    words: Words,
    closed: Closed,
}

impl Dirty {
    pub(crate) const fn new() -> Self {
        Self {
            words: Vec::new(),
            closed: Closed::Kept,
        }
    }

    /// The words taken, for the tests of the cost.
    #[cfg(test)]
    pub(crate) fn words(&self) -> &[(u32, u64)] {
        &self.words
    }
}

impl<R: PartialEq> MemoTable<R> {
    /// `count` memos, all red.
    pub(crate) fn new(count: usize) -> Self {
        Self {
            results: (0..count).map(|_| Kept::NONE).collect(),
            green: vec![0; count.div_ceil(64)],
            direct: vec![0; count.div_ceil(64)],
            always: vec![0; count.div_ceil(64)],
            narrowing: vec![0; count.div_ceil(64)],
            lazy_watched: false,
            writes: vec![0; count],
            turns: vec![0; count],
            left: vec![0; count],
            last: vec![0; count],
            reds: vec![0; count],
            refresh_epoch: 1,
            read_methods: 0..0,
            place: RowPlace::UNPLACED,
            masks: (0..count).map(|_| Words::new()).collect(),
            spare: Words::new(),
            read: Vec::new(),
            cols: Columns::default(),
            pending: Vec::new(),
            pending_words: Vec::new(),
            expiry: vec![u64::MAX; count],
            timed: vec![0; count.div_ceil(64)],
            any_timed: false,
            changed: Words::new(),
            held: Vec::new(),
            continuous: 0..0,
            held_served: None,
            owner: 0,
            tag: track::fresh_tag(),
            inline: InlineStores::default(),
            warned: Vec::new(),
            view_bits: Vec::new(),
        }
    }

    /// The number of memos (the tests' own memos come after the instance's).
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.results.len()
    }

    /// `count` more memos, all red (the tests' own memos after an instance's).
    #[cfg(test)]
    pub(crate) fn grow(&mut self, count: usize) {
        let len = self.results.len() + count;
        self.results.resize_with(len, || Kept::NONE);
        self.masks.resize_with(len, Words::new);
        self.green.resize(len.div_ceil(64), 0);
        self.direct.resize(len.div_ceil(64), 0);
        self.always.resize(len.div_ceil(64), 0);
        self.narrowing.resize(len.div_ceil(64), 0);
        self.timed.resize(len.div_ceil(64), 0);
        self.expiry.resize(len, u64::MAX);
        self.last.resize(len, 0);
        self.reds.resize(len, 0);
        self.writes.resize(len, 0);
        self.turns.resize(len, 0);
        self.left.resize(len, 0);
    }

    /// Whether `id` must recompute before its result is used at `now` (the verify).
    #[inline]
    pub(crate) fn is_red(&self, id: MemoId, now: Instant) -> bool {
        if self.green[id.0 / 64] & (1 << (id.0 % 64)) == 0
            && !(self.any_timed && self.green_until(id, now))
        {
            return true;
        }
        !self.pending_words.is_empty()
            && (self.masks[id.0].iter()).any(|&(w, bits)| self.pending[w as usize] & bits != 0)
    }

    /// Whether `id`, not green without an expiry, is green at `now` until its expiry: out of line, so the verify
    /// of a memo without an expiry stays as small as before.
    #[inline(never)]
    fn green_until(&self, id: MemoId, now: Instant) -> bool {
        self.expiry(id).is_some_and(|at| now < at)
    }

    /// The expiry of memo `id`, if it is green until it.
    #[inline]
    pub(crate) fn expiry(&self, id: MemoId) -> Option<Instant> {
        let timed = self.timed[id.0 / 64] & (1 << (id.0 % 64)) != 0;
        timed.then(|| Instant::from_ps(self.expiry[id.0]))
    }

    /// Word `w` of the members of `of` (memo ids, from 0) whose memo may be red, bit `m % 64` for memo
    /// `m`.
    #[inline]
    pub(crate) fn red_word(&self, of: &BitSet, w: usize) -> u64 {
        let o = of.words().get(w).copied().unwrap_or(0);
        if self.pending_words.is_empty() {
            o & !self.green.get(w).copied().unwrap_or(0)
        } else {
            o
        }
    }

    /// Whether every member of `of` (memo ids) is green without an expiry and no write waits to be applied: one AND
    /// per word. A member green until its expiry counts as not green, as for [`MemoTable::red_word`].
    #[inline]
    pub(crate) fn all_green(&self, of: &BitSet) -> bool {
        self.pending_words.is_empty()
            && (of.words().iter().enumerate())
                .all(|(w, &o)| o & !self.green.get(w).copied().unwrap_or(0) == 0)
    }

    /// Whether one of the members of `of` (memo ids of the table, from 0, none in a word before `from`) is red at
    /// `now`: one AND per word from `from` on, and a comparison of the expiry of each member that has one. While
    /// writes wait to be applied, each member is tested.
    pub(crate) fn any_red_of(&self, of: &BitSet, from: usize, now: Instant) -> bool {
        if !self.pending_words.is_empty() {
            return of.iter().any(|m| self.is_red(MemoId(m), now));
        }
        let words = of.words().iter().take(self.green.len()).enumerate();
        (words.skip(from)).any(|(w, &bits)| self.red_in_word(w, bits, now))
    }

    /// Whether one of the memos `ids` is red at `now`: one AND per word it spans, and a comparison of the expiry of
    /// each member that has one. While writes wait to be applied, each member is tested.
    #[inline]
    pub(crate) fn any_red_in(&self, ids: Range<usize>, now: Instant) -> bool {
        let w = ids.start / 64;
        if ids.is_empty() || !self.pending_words.is_empty() || w != (ids.end - 1) / 64 {
            return self.any_red_spanned(ids, now);
        }
        self.red_in_word(w, bits_in(&ids, w), now)
    }

    /// [`MemoTable::any_red_in`] of a range over several words, or while writes wait to be applied, out of line.
    #[inline(never)]
    fn any_red_spanned(&self, ids: Range<usize>, now: Instant) -> bool {
        if !self.pending_words.is_empty() {
            return ids.into_iter().any(|m| self.is_red(MemoId(m), now));
        }
        words_of(&ids).any(|w| self.red_in_word(w, bits_in(&ids, w), now))
    }

    /// Whether one of the memos `bits` of word `w` is red at `now`: neither green nor green until an expiry, or
    /// green until an expiry it reached. Writes waiting to be applied aren't tested.
    #[inline]
    fn red_in_word(&self, w: usize, bits: u64, now: Instant) -> bool {
        let timed = self.timed[w];
        bits & !(self.green[w] | timed) != 0
            || (bits & timed != 0 && self.any_expired(w, bits & timed, now))
    }

    /// Whether one of the memos `timed` of word `w`, each green until its expiry, reached it at `now`: only these
    /// members pay the comparison, most often one.
    #[inline]
    fn any_expired(&self, w: usize, mut timed: u64, now: Instant) -> bool {
        while timed != 0 {
            if now.as_ps() >= self.expiry[w * 64 + timed.trailing_zeros() as usize] {
                return true;
            }
            timed &= timed - 1;
        }
        false
    }

    /// Makes `continuous` the memos of the model's `#[continuous]` methods, in method order: an evaluation over
    /// the model serves the stored result of each that is green ([`MemoTable::serving`]).
    pub(crate) fn set_continuous(&mut self, continuous: Range<usize>) {
        self.continuous = continuous;
    }

    /// Makes `read_methods` the memos of the model's read methods: none has a red streak
    /// ([`MemoTable::red_streak`]), and each counts its green answers toward its view ([`MemoTable::settled`]).
    pub(crate) fn set_read_methods(&mut self, read_methods: Range<usize>) {
        self.read_methods = read_methods;
    }

    /// The served set of an evaluation over the instance's model (a memo's, or the open of an instant): the
    /// model's `#[continuous]` methods whose memo is green without an expiry ([`track::serve`]). Nothing for a
    /// model without such a method.
    #[inline]
    fn served(&self) -> Option<Served> {
        (!self.continuous.is_empty()).then(|| {
            let bits =
                (self.held_served).unwrap_or_else(|| self.served_bits(self.continuous.clone()));
            Served::new(self.place, bits)
        })
    }

    /// Applies the writes handed over ([`MemoTable::settle`]) for a model with `#[continuous]` methods, so that an
    /// evaluation starting now serves each green one.
    pub(crate) fn settle_served(&mut self) {
        if !self.continuous.is_empty() {
            self.settle();
        }
    }

    /// Runs `evaluation`, an evaluation over the instance's model, serving [`MemoTable::served`]
    /// ([`track::serving`]); with none served, as it is.
    #[inline]
    pub(crate) fn serving<T>(&self, evaluation: impl FnOnce() -> T) -> T {
        match self.served() {
            Some(served) => track::serving(served, evaluation),
            None => evaluation(),
        }
    }

    /// The memos of `ids` that may answer from their stored results ([`track::serve`]): bit `i` for memo
    /// `ids.start + i`, of the first 64, set if it is green without an expiry; none while writes wait to be
    /// applied ([`MemoTable::settle`]).
    pub(crate) fn served_bits(&self, ids: Range<usize>) -> u64 {
        if !self.pending_words.is_empty() {
            return 0;
        }
        let (w, shift) = (ids.start / 64, ids.start % 64);
        let word = |w: usize| self.green.get(w).copied().unwrap_or(0);
        let bits = (word(w) >> shift) | (word(w + 1) << (63 - shift) << 1);
        bits & bits_in(&(0..ids.len()), 0)
    }

    /// The words of the cells memo `id` read, while it is green without an expiry; none otherwise.
    pub(crate) fn green_mask(&self, id: MemoId) -> &[(u32, u64)] {
        if self.green[id.0 / 64] & (1 << (id.0 % 64)) != 0 {
            &self.masks[id.0]
        } else {
            &[]
        }
    }

    /// Holds the memos `ids` ([`MemoTable::keep_recorded`]): the writes handed over so far are applied, and the
    /// memos green at `now`, without an expiry or before it, are noted.
    pub(crate) fn hold(&mut self, ids: Range<usize>, now: Instant) {
        self.settle();
        self.held.clear();
        for w in words_of(&ids) {
            let timed = Members::over(&[bits_in(&ids, w) & self.timed[w]])
                .filter(|&b| self.green_until(MemoId(w * 64 + b), now))
                .fold(0, |bits, b| bits | 1 << b);
            self.held
                .push([bits_in(&ids, w) & self.green[w] | timed, 0]);
        }
        self.held_served = Some(self.served_bits(self.continuous.clone()));
    }

    /// Keeps green the memos of `ids`, held before ([`MemoTable::hold`]), that a recording turned green since,
    /// with or without an expiry as it did: the writes handed over since then are applied to every other memo. For
    /// writes whose cells those memos, evaluated again after them, read with the result they gave (the anchors'
    /// commit, [`crate::instance::Tracked::with_memos_kept`]).
    pub(crate) fn keep_recorded(&mut self, ids: Range<usize>) {
        for (held, w) in self.held.iter_mut().zip(words_of(&ids)) {
            let recorded = bits_in(&ids, w) & !held[0];
            *held = [recorded & self.green[w], recorded & self.timed[w]];
        }
        self.held_served = None;
        self.settle();
        for (&[green, timed], w) in self.held.iter().zip(words_of(&ids)) {
            self.green[w] |= green;
            self.timed[w] |= timed;
        }
    }

    /// Applies the writes handed over since the last call: the green memos that read one go red. The verify
    /// counts them before ([`MemoTable::is_red`]); a recompute and a collect apply them.
    #[inline]
    pub(crate) fn settle(&mut self) {
        if !self.pending_words.is_empty() {
            self.settle_pending();
        }
    }

    /// [`MemoTable::settle`] with writes waiting: out of line, as most settles find none.
    #[inline(never)]
    fn settle_pending(&mut self) {
        let words = std::mem::take(&mut self.pending_words);
        for &w in &words {
            let d = std::mem::take(&mut self.pending[w as usize]);
            self.mark_word(w, d);
        }
        self.pending_words = words;
        self.pending_words.clear();
        if self.lazy_watched {
            self.narrow_lazy();
        }
    }

    /// After writes marked memos red, while a narrowing memo ([`MemoTable::narrowing`]) may hold cells in the read
    /// watch: if one of them turned red, the watch narrows to the green memos' masks.
    #[inline(never)]
    fn narrow_lazy(&mut self) {
        let Self {
            narrowing,
            green,
            timed,
            ..
        } = self;
        let mut red = false;
        let mut watched = false;
        for (g, &lazy) in narrowing.iter().enumerate() {
            let live = green[g] | timed[g];
            red |= lazy & !live != 0;
            watched |= lazy & live != 0;
        }
        if red {
            self.narrow_read();
        }
        self.lazy_watched = watched;
    }

    /// A narrowing memo recorded its cells into the read watch: the next marks check whether it turned red.
    pub(crate) const fn watch_lazy(&mut self) {
        self.lazy_watched = true;
    }

    /// Whether any memo is green: whether a write of the instance's cells can change anything memoized.
    fn watched(&self) -> bool {
        (self.green.iter().zip(&self.timed)).any(|(&g, &t)| g | t != 0)
    }

    fn set_red(&mut self, m: usize) {
        self.green[m / 64] &= !(1 << (m % 64));
        self.timed[m / 64] &= !(1 << (m % 64));
    }

    /// Answers from the green memo `id`: its expiry, if it has one, goes to the open frame or walk
    /// ([`track::expire`]), so a result built on the answer expires with it.
    #[inline]
    fn serve(&self, id: MemoId) {
        if let Some(at) = self.expiry(id) {
            track::expire(at);
        }
    }

    /// Notes a use that the green memo `id` answered: an evaluation its last recording saved, toward the view of a
    /// read method's memo ([`MemoTable::settled`]).
    #[inline]
    fn used_green(&mut self, id: MemoId) {
        let greens = &mut self.results[id.0].greens;
        *greens = greens.wrapping_add(1);
    }

    /// The result of `id` at `now`, kept in the table: the memoized one while it is green (its expiry handed to the
    /// open frame or walk), else `compute`'s, recorded in a frame ([`MemoTable::recompute`]). Says whether the
    /// result changed.
    pub(crate) fn evaluate(
        &mut self,
        id: MemoId,
        (cells, now): (&CellTable, Instant),
        compute: impl FnOnce() -> R,
    ) -> (Change, &R) {
        let red = self.is_red(id, now);
        let (change, result) = match self.results[id.0].result.take() {
            Some(old) if !red => {
                self.serve(id);
                self.used_green(id);
                (Change::Unchanged, old)
            }
            old => {
                let result = self.recompute(id, cells, compute);
                let change = if old.is_some_and(|old| old == result) {
                    Change::Unchanged
                } else {
                    Change::Changed
                };
                (change, result)
            }
        };
        (change, self.results[id.0].result.insert(result))
    }

    /// Keeps `raised`, the warnings the evaluation of `id` that just ran raised, each with the register bits of the
    /// read method that raised it, for its green answers to report again ([`MemoTable::warnings`]); none drops what
    /// it kept.
    pub(crate) fn keep_warnings(&mut self, id: MemoId, raised: &[(Warning, u32)]) {
        let at = self.warned.iter().position(|(m, _)| *m == id.0);
        match (at, raised) {
            (None, []) => {}
            (Some(i), []) => {
                self.warned.swap_remove(i);
            }
            (Some(i), _) => self.warned[i].1.set(raised),
            (None, _) => self.warned.push((id.0, Warned::of(raised))),
        }
    }

    /// The warnings the last recorded evaluation of `id` raised, in order, each with its register bits
    /// ([`MemoTable::keep_warnings`]).
    pub(crate) fn warnings(&self, id: MemoId) -> &[(Warning, u32)] {
        (self.warned.iter())
            .find(|(m, _)| *m == id.0)
            .map_or(&[], |(_, w)| w.as_slice())
    }

    /// Computes `id` in a frame over the instance's row, for a memo whose result its caller keeps (an output's in
    /// its buffer, a `#[continuous]` method's carried part in its anchor): the frame's words become its mask, and it
    /// turns green, unless it turns direct. It turns direct for a result that is unmemoizable (one that read a cell
    /// outside the row, the time, or the access, or whose section wrote a cell: its writes, warnings, and emissions
    /// happen on every call), or for a red streak ([`MemoTable::red_streak`]).
    pub(crate) fn recompute<T>(
        &mut self,
        id: MemoId,
        cells: &CellTable,
        compute: impl FnOnce() -> T,
    ) -> T {
        if self.is_direct(id) && !self.records_always(id.0) && self.stays_direct(id) {
            return self.serving(compute);
        }
        self.settle();
        let mut mask = std::mem::take(&mut self.spare);
        let served = (self.place, self.served().unwrap_or(Served::NONE));
        let (result, wrote, recorded) = track::frame_serving(served, &mut mask, compute);
        self.keep_mask(id, mask);
        self.recorded(id, (wrote, recorded), cells);
        result
    }

    /// Makes `mask`, the words a frame recorded, the mask of memo `id`, sorted. The per-word index changes only
    /// where the mask's words differ from those of the mask before (a memo recorded again mostly reads the same
    /// words); the mask before is kept, emptied, for the next frame.
    fn keep_mask(&mut self, id: MemoId, mut mask: Words) {
        mask.sort_unstable_by_key(|&(w, _)| w);
        let Self { masks, cols, .. } = self;
        let old = &masks[id.0];
        if old.len() != mask.len() || old.iter().zip(&mask).any(|(a, b)| a.0 != b.0) {
            for &(w, _) in old {
                cols.remove(w, id.0);
            }
            for &(w, _) in &mask {
                cols.insert(w, id.0);
            }
        }
        let mut old = std::mem::replace(&mut masks[id.0], mask);
        old.clear();
        self.spare = old;
    }

    /// Memo `id` records every evaluation from now on (`always`): a memo direct now records at its next one.
    pub(crate) fn record_always(&mut self, id: MemoId) {
        self.always[id.0 / 64] |= 1 << (id.0 % 64);
    }

    /// Whether memo `m` records every evaluation.
    #[inline]
    fn records_always(&self, m: usize) -> bool {
        self.always[m / 64] & (1 << (m % 64)) != 0
    }

    /// Whether memo `id` is direct.
    #[inline]
    pub(crate) fn is_direct(&self, id: MemoId) -> bool {
        self.direct[id.0 / 64] & (1 << (id.0 % 64)) != 0
    }

    /// Counts a use of the direct memo `id`; whether it stays a plain call. At its `2^k`-th use since it turned
    /// direct for its writes or its red streak, it leaves direct and records ([`MemoTable::recorded`]) one writing
    /// evaluation or one red refresh epoch short of turning direct again, then with `k` + 1. So a memo that stays
    /// unmemoizable pays a recording at logarithmic intervals, and a quiet one turns green.
    #[inline]
    fn stays_direct(&mut self, id: MemoId) -> bool {
        let left = &mut self.left[id.0];
        *left = left.wrapping_sub(1);
        if *left != 0 {
            return true;
        }
        self.come_back(id.0);
        false
    }

    /// The way back of memo `m`: it leaves direct, one writing evaluation short of [`RED_STREAK`] and, if it
    /// turned direct for its red streak, one red refresh epoch short of it, the epoch of the recording it makes now
    /// counted.
    #[inline(never)]
    fn come_back(&mut self, m: usize) {
        self.direct[m / 64] &= !(1 << (m % 64));
        self.writes[m] = self.writes[m].min(RED_STREAK - 1);
        if self.reds[m] >= RED_STREAK {
            (self.last[m], self.reds[m]) = (self.refresh_epoch, RED_STREAK - 1);
        }
    }

    /// After the recorded evaluation of `id`: it turns direct, stays red (it wrote a cell), or turns green with the
    /// cells it read watched and its expiry kept. Not generic over the result, so every result type takes one
    /// code path.
    fn recorded(&mut self, id: MemoId, (wrote, recorded): (Wrote, Recorded), cells: &CellTable) {
        let (m, g, bit) = (id.0, id.0 / 64, 1 << (id.0 % 64));
        let always = self.records_always(m);
        self.set_red(m);
        self.direct[g] &= !(u64::from(always) << (id.0 % 64));
        if recorded.unknown {
            self.direct[g] |= bit;
            self.left[m] = u32::MAX;
            self.inline.lose_all();
            return;
        }
        if wrote == Wrote::Cells {
            self.writes[m] = self.writes[m].saturating_add(1);
            if self.writes[m] >= RED_STREAK && !always {
                self.turn_direct(m);
            }
            return;
        }
        self.writes[m] = 0;
        if self.red_streak(m) && !always {
            self.turn_direct(m);
            return;
        }
        if let Some(at) = recorded.expiry.instant() {
            self.expiry[id.0] = at.as_ps();
            self.timed[g] |= bit;
            self.any_timed = true;
        } else {
            self.green[g] |= bit;
        }
        self.watch_read(m, cells);
    }

    /// Memo `m` turns direct for its writes or its red streak: it records again at its `2^k`-th use. The read watch
    /// narrows to the green memos' masks ([`MemoTable::narrow_read`]).
    fn turn_direct(&mut self, m: usize) {
        self.direct[m / 64] |= 1 << (m % 64);
        let k = (self.turns[m] + 1).min(MAX_TURNS);
        (self.turns[m], self.left[m]) = (k, 1 << k);
        self.narrow_read();
        self.inline.lose_all();
    }

    /// Makes the read watch the union of the masks of the memos green now, with or without an expiry: the cells
    /// that only red memos read, such as one that turned direct, leave the owner's watch, so a write of them
    /// lists nothing and wakes no drain. The mirror drops their bits at the next take of their word; a recording
    /// that reads them again watches them again ([`MemoTable::watch_read`]).
    fn narrow_read(&mut self) {
        self.read.fill(0);
        let Self {
            green,
            timed,
            masks,
            read,
            ..
        } = self;
        for (g, (&green, &timed)) in green.iter().zip(timed.iter()).enumerate() {
            for b in Members::over(&[green | timed]) {
                watch_mask(read, &masks[g * 64 + b]);
            }
        }
    }

    /// Counts a recorded evaluation of memo `m` that wrote no cell, in the current refresh epoch; whether it
    /// completes a red streak, which turns `m` direct. A memo other than a read method's is one a refresh evaluates
    /// (an output, a `#[continuous]` method, a trigger): each refresh epoch it is recorded in without writing a cell
    /// counts once toward [`RED_STREAK`]. A refresh epoch without such a recording, between its last one and this
    /// one, starts the count again: one the memo answered green in, one that didn't evaluate it, and one whose only
    /// recordings wrote a cell. A read method is not asked in a refresh, so its memo has no red streak: it stays
    /// memoized however often it goes red. A writing recording counts toward [`RED_STREAK`] instead.
    fn red_streak(&mut self, m: usize) -> bool {
        self.results[m].greens = 0;
        if self.read_methods.contains(&m) {
            return false;
        }
        let gap = self.refresh_epoch.wrapping_sub(self.last[m]);
        self.last[m] = self.refresh_epoch;
        let reds = &mut self.reds[m];
        *reds = match gap {
            0 => (*reds).max(1),
            1 => reds.saturating_add(1),
            _ => 1,
        };
        *reds >= RED_STREAK
    }

    /// Starts a refresh epoch: an evaluation round of the instance (a refresh of its outputs).
    pub(crate) const fn tick(&mut self) {
        self.refresh_epoch = self.refresh_epoch.wrapping_add(1);
    }

    /// Adds the cells memo `m` read to the watch. A bit the owner did not watch before (neither this table nor
    /// `cells`) forgets its writes so far: the memo read the written value.
    fn watch_read(&mut self, m: usize, cells: &CellTable) {
        let masks = std::mem::take(&mut self.masks[m]);
        for &(w, bits) in &masks {
            let r = &mut self.read[w as usize];
            let new = bits & !(*r | cells.watch(w as usize));
            *r |= bits;
            if new != 0 {
                track::unwatch(self.place, w, new);
                self.watch_more(cells, w, new);
            }
        }
        self.masks[m] = masks;
        if !self.inline.is_empty() {
            self.inline.read_masks(&self.masks[m]);
        }
    }

    /// The owner's watch of word `w` grew by `bits`: this thread's mirror of the row gets them, and the watch a
    /// fresh tag, so every other thread installs it again ([`track::install`]).
    pub(crate) fn watch_more(&mut self, cells: &CellTable, w: u32, bits: u64) {
        let index = cells.row().index();
        let tag = track::fresh_tag();
        track::watch_more(self.owner, (index, self.tag, tag), self.place, w, bits);
        self.tag = tag;
    }

    /// Makes the instance belong to owner `owner` (its machine or harness): the owner whose watch a thread's mirror
    /// holds.
    pub(crate) fn own(&mut self, owner: u64) {
        self.owner = owner;
        self.tag = track::fresh_tag();
    }

    /// Installs the owner's watch of the instance's row in this thread's mirror ([`track::install`]): before an
    /// operation's model code runs. One load when the mirror installed it last ([`track::installed`]).
    #[inline]
    pub(crate) fn install(&self, cells: &CellTable) {
        if !track::installed(self.tag) {
            let watch = [cells.watch_words(), &self.read[..]];
            track::install(
                self.owner,
                (cells.row().index(), self.tag),
                cells.place(),
                watch,
            );
        }
    }

    /// The result of read method memo `id` while it is green at `now` and settled ([`VIEW_GREENS`] green answers
    /// since its last recording), with its expiry if it has one: what a view serves until then. `None` for a memo
    /// of no read method.
    pub(crate) fn green_result(&self, id: MemoId, now: Instant) -> Option<(&R, Option<Instant>)> {
        if !self.settled(id, now) {
            return None;
        }
        (self.results[id.0].result.as_ref()).map(|result| (result, self.expiry(id)))
    }

    /// Whether read method memo `id` is green at `now` and settled ([`VIEW_GREENS`] green answers since its last
    /// recording): a view may serve its result, or a formula its counter, which the caller keeps (a formula slot).
    pub(crate) fn settled(&self, id: MemoId, now: Instant) -> bool {
        self.is_read_method(id) && !self.is_red(id, now) && self.results[id.0].greens >= VIEW_GREENS
    }

    /// Whether `id` is the memo of a read method.
    pub(crate) fn is_read_method(&self, id: MemoId) -> bool {
        self.read_methods.contains(&id.0)
    }

    /// Whether a memo green now (with or without an expiry) read the cells `bits` of word `w`: exactly, by the masks
    /// of the memos that read the word, not by the read watch's superset.
    pub(crate) fn green_reads(&self, w: u32, bits: u64) -> bool {
        (self.cols.of(w).iter().enumerate()).any(|(g, &col)| {
            let green = col & (self.green[g] | self.timed[g]);
            overlapping(&self.masks, g, green, (w, bits)).0 != 0
        })
    }

    /// Whether a memo of the instance is direct: it has no read set, so it counts as a reader of every cell.
    pub(crate) fn any_direct(&self) -> bool {
        self.direct.iter().any(|&d| d != 0)
    }

    /// The store kind of image entry `entry` on the word whose cell has local id `cell` ends when a reader comes to
    /// the cell ([`InlineStores`]).
    pub(crate) fn inline_store(&mut self, cell: u32, entry: u32) {
        self.inline.add(cell, entry);
    }

    /// The cells `bits` of word `w` gained a reader other than a memo (a cache entry): their store kinds end.
    pub(crate) fn inline_read(&mut self, w: u32, bits: u64) {
        self.inline.read(w, bits);
    }

    /// Whether a store kind ended since the last [`MemoTable::hand_lost`].
    #[inline]
    pub(crate) fn any_lost(&self) -> bool {
        self.inline.any_lost()
    }

    /// Moves the image entries whose store kinds ended into `out`, to be flipped.
    pub(crate) fn hand_lost(&mut self, out: &mut EntryReaders) {
        self.inline.hand_over(out);
    }

    /// Word `w` of the cells a green memo read (since the last [`MemoTable::all_red`]).
    pub(crate) fn read_word(&self, w: usize) -> u64 {
        self.read.get(w).copied().unwrap_or(0)
    }

    /// Takes the instance's row into `dirty`, through the owner's watch: the framework's cells, those a cache entry
    /// read ([`CellTable::watch`]), and those a green memo read. The words listed after `mark` are the operation's
    /// ([`track::take`]).
    #[inline]
    pub(crate) fn take(&self, cells: &CellTable, mark: &Mark, dirty: &mut Dirty) {
        dirty.words.clear();
        dirty.words.reserve(cells.width());
        dirty.closed = track::take(
            self.owner,
            cells.place(),
            mark,
            [cells.watch_words(), &self.read],
            &mut dirty.words,
        );
    }

    /// Marks memo `id` red: a lazy pin's drive that its consumer evaluates afresh (ports.md "Guarantees").
    pub(crate) fn redden(&mut self, id: MemoId) {
        let (word, bit) = (id.0 / 64, 1 << (id.0 % 64));
        self.green[word] &= !bit;
        self.timed[word] &= !bit;
    }

    /// Marks every memo red (a restore), and records again the next evaluation of each.
    pub(crate) fn all_red(&mut self) {
        self.lazy_watched = false;
        self.green.fill(0);
        self.timed.fill(0);
        self.any_timed = false;
        self.direct.fill(0);
        self.results.iter_mut().for_each(|kept| kept.greens = 0);
        self.reds.fill(0);
        self.writes.fill(0);
        self.turns.fill(0);
        self.read.fill(0);
        for &w in &self.pending_words {
            self.pending[w as usize] = 0;
        }
        self.pending_words.clear();
    }

    /// Marks red every green memo whose mask overlaps the cells `dirty` (word, bits). A narrowing memo it turns red
    /// leaves the read watch at the next settle of writes ([`MemoTable::narrow_lazy`]).
    fn mark(&mut self, dirty: &[(u32, u64)]) {
        for &(w, d) in dirty {
            self.mark_word(w, d);
        }
    }

    /// Marks red every green memo whose mask overlaps the bits `d` of word `w`.
    fn mark_word(&mut self, w: u32, d: u64) {
        let Self {
            cols,
            green,
            timed,
            masks,
            ..
        } = self;
        for (g, &col) in cols.of(w).iter().enumerate() {
            let red = !overlapping(masks, g, col & (green[g] | timed[g]), (w, d)).0;
            green[g] &= red;
            timed[g] &= red;
        }
    }

    /// Memo `id` leaves the read watch when it turns red if `narrowing`: a lazy pin's drive (ports.md "Guarantees"),
    /// which nothing evaluates again until the pin is read.
    pub(crate) fn set_narrowing(&mut self, id: MemoId, narrowing: bool) {
        let (word, bit) = (id.0 / 64, 1 << (id.0 % 64));
        if narrowing {
            self.narrowing[word] |= bit;
        } else {
            self.narrowing[word] &= !bit;
        }
    }

    /// Marks the readers of an operation's take: every memo whose mask overlaps the written cells goes red and the
    /// entries that read them move into `flips`. After a replacement, the cells of `model` get their places again,
    /// and each moved cell counts as written.
    pub(crate) fn drain<M: Cells + ?Sized>(
        &mut self,
        cells: &mut CellTable,
        dirty: &Dirty,
        model: &mut M,
        flips: &mut EntryReaders,
    ) {
        if !dirty.words.is_empty() {
            if self.watched() {
                self.hand_over(&dirty.words);
            }
            cells.written(&dirty.words, flips);
        }
        if dirty.closed == Closed::Replaced {
            self.assign(cells, model, flips);
        }
    }

    /// Adds the cells `dirty` (word, bits) to the writes waiting for the next [`MemoTable::settle`].
    fn hand_over(&mut self, dirty: &[(u32, u64)]) {
        for &(w, d) in dirty {
            let p = &mut self.pending[w as usize];
            if *p == 0 {
                self.pending_words.push(w);
            }
            *p |= d;
        }
    }

    /// Gives the cells of `model` their places (at build and at a restore); each moved cell counts
    /// as written.
    pub(crate) fn assign<M: Cells + ?Sized>(
        &mut self,
        cells: &mut CellTable,
        model: &mut M,
        flips: &mut EntryReaders,
    ) {
        self.settle();
        let mut changed = std::mem::take(&mut self.changed);
        cells.assign(model, &mut changed);
        self.tag = track::fresh_tag();
        if cells.place() != self.place {
            self.place = cells.place();
            let width = cells.width();
            self.pending.clear();
            self.pending.resize(width, 0);
            self.pending_words.reserve(width);
            self.read.clear();
            self.read.resize(width, 0);
            self.all_red();
        }
        self.mark(&changed);
        cells.written(&changed, flips);
        self.changed = changed;
    }

    /// Counts every cell as written (a restore): every memo goes red, and every entry that
    /// read a cell moves into `flips`.
    pub(crate) fn written_all(&mut self, cells: &mut CellTable, flips: &mut EntryReaders) {
        cells.written_all(flips);
        self.all_red();
    }

    /// The memos of an instance with the cells of its table, for an evaluation at `now` in an operation of the
    /// instance.
    pub(crate) const fn with<'a>(&'a mut self, cells: &'a CellTable, now: Instant) -> Memos<'a, R> {
        Memos {
            table: self,
            cells,
            now,
        }
    }

    /// The memos whose mask holds `id`, for the tests.
    #[cfg(test)]
    pub(crate) fn readers(&self, id: CellId) -> Vec<MemoId> {
        let (w, bit) = (id.local() / 64, 1 << (id.local() % 64));
        (0..self.results.len())
            .filter(|&m| word_in(&self.masks[m], w) & bit != 0)
            .map(MemoId)
            .collect()
    }

    /// How often memo `id` turned direct for its writes or its red streak since the last [`MemoTable::all_red`],
    /// for the tests of the way back.
    #[cfg(test)]
    pub(crate) fn turns(&self, id: MemoId) -> u8 {
        self.turns[id.0]
    }

    /// The uses memo `id` answered green since its last recording that wrote nothing, for the tests of the view.
    #[cfg(test)]
    pub(crate) fn greens(&self, id: MemoId) -> u32 {
        self.results[id.0].greens
    }

    /// The words of the cells memo `id`'s last recorded evaluation read, sorted.
    pub(crate) fn mask(&self, id: MemoId) -> &[(u32, u64)] {
        &self.masks[id.0]
    }
}

/// ORs the bits of `mask`, a memo's (word, bits) list, into the read watch `read`.
fn watch_mask(read: &mut [u64], mask: &[(u32, u64)]) {
    for &(w, bits) in mask {
        read[w as usize] |= bits;
    }
}

/// The words of a memo bitset that the memos `ids` span.
fn words_of(ids: &Range<usize>) -> Range<usize> {
    ids.start / 64..ids.end.div_ceil(64)
}

/// The bits of the memos `ids` in word `w` of a memo bitset.
#[inline]
fn bits_in(ids: &Range<usize>, w: usize) -> u64 {
    let from =
        |m: usize| u64::MAX.checked_shl(u32::try_from(m.saturating_sub(w * 64)).unwrap_or(64));
    from(ids.start).unwrap_or(0) & !from(ids.end).unwrap_or(0)
}

/// The memos of one instance and the cells of its table, lent for the evaluations of one section at its instant:
/// the outputs after a handler, the read methods of one access.
#[derive(Debug)]
pub(crate) struct Memos<'a, R> {
    table: &'a mut MemoTable<R>,
    cells: &'a CellTable,
    now: Instant,
}

impl<R: PartialEq + Copy> Memos<'_, R> {
    /// The same memos for a shorter time.
    pub(crate) const fn reborrow(&mut self) -> Memos<'_, R> {
        Memos {
            table: self.table,
            cells: self.cells,
            now: self.now,
        }
    }

    /// Whether `id` must recompute before its result is used.
    #[inline]
    pub(crate) fn is_red(&self, id: MemoId) -> bool {
        self.table.is_red(id, self.now)
    }

    /// [`MemoTable::redden`].
    pub(crate) fn redden(&mut self, id: MemoId) {
        self.table.redden(id);
    }

    /// [`MemoTable::set_narrowing`].
    pub(crate) fn set_narrowing(&mut self, id: MemoId, narrowing: bool) {
        self.table.set_narrowing(id, narrowing);
    }

    /// [`MemoTable::watch_lazy`].
    pub(crate) const fn watch_lazy(&mut self) {
        self.table.watch_lazy();
    }

    /// The instant of the evaluations.
    pub(crate) const fn now(&self) -> Instant {
        self.now
    }

    /// The row of the instance's cells, the one the masks' words are words of.
    pub(crate) const fn row(&self) -> RowPlace {
        self.cells.place()
    }

    /// [`MemoTable::red_word`].
    #[inline]
    pub(crate) fn red_word(&self, of: &BitSet, w: usize) -> u64 {
        self.table.red_word(of, w)
    }

    /// Whether `id` computes as a plain call ([`MemoTable::recompute`]), its result never kept; counts the use of
    /// a direct memo for its way back ([`MemoTable::stays_direct`]).
    #[inline]
    pub(crate) fn direct_use(&mut self, id: MemoId) -> bool {
        self.table.is_direct(id) && self.table.stays_direct(id)
    }

    /// Whether `id` is direct, without counting a use, for the tests.
    #[cfg(test)]
    pub(crate) fn is_direct(&self, id: MemoId) -> bool {
        self.table.is_direct(id)
    }

    /// [`MemoTable::recompute`] of `id`: the caller keeps the result.
    pub(crate) fn recompute<T>(&mut self, id: MemoId, compute: impl FnOnce() -> T) -> T {
        self.table.recompute(id, self.cells, compute)
    }

    /// [`MemoTable::green_mask`] of `id`.
    pub(crate) fn green_mask(&self, id: MemoId) -> &[(u32, u64)] {
        self.table.green_mask(id)
    }

    /// [`MemoTable::mask`] of `id`: the words of the cells its last recorded evaluation read.
    #[inline]
    pub(crate) fn mask(&self, id: MemoId) -> &[(u32, u64)] {
        self.table.mask(id)
    }

    /// [`MemoTable::evaluate`] of `id`: the result kept in the table.
    pub(crate) fn evaluate(&mut self, id: MemoId, compute: impl FnOnce() -> R) -> R {
        *self.table.evaluate(id, (self.cells, self.now), compute).1
    }

    /// The result of `id` while it is green, without computing it, for a use of it: its expiry goes to the open
    /// frame or walk, as in [`MemoTable::evaluate`], and the answer is an evaluation the memo saved
    /// ([`MemoTable::used_green`]; a read method's memo holds its result while it is green).
    #[inline]
    pub(crate) fn use_green(&mut self, id: MemoId) -> Option<R> {
        if self.table.is_red(id, self.now) {
            return None;
        }
        self.table.serve(id);
        self.table.used_green(id);
        self.table.results[id.0].result
    }

    /// [`MemoTable::keep_warnings`] of `id`.
    pub(crate) fn keep_warnings(&mut self, id: MemoId, raised: &[(Warning, u32)]) {
        self.table.keep_warnings(id, raised);
    }

    /// [`MemoTable::warnings`] of `id`.
    pub(crate) fn warnings(&self, id: MemoId) -> &[(Warning, u32)] {
        self.table.warnings(id)
    }

    /// `f` of these memos and the table's scratch of the register bits of a view's warnings
    /// ([`MemoTable::view_bits`]), whose capacity stays for the next.
    pub(crate) fn with_view_bits<T>(
        &mut self,
        f: impl FnOnce(&mut Self, &mut Vec<(Warning, u32)>) -> T,
    ) -> T {
        let mut bits = std::mem::take(&mut self.table.view_bits);
        let out = f(self, &mut bits);
        self.table.view_bits = bits;
        out
    }

    /// Notes a use of the green memo `id` that its caller answers from a result it keeps (a formula slot):
    /// [`MemoTable::used_green`].
    #[inline]
    pub(crate) fn used_green(&mut self, id: MemoId) {
        self.table.used_green(id);
    }
}

//! The image entries of the engine cache (mmio.md "Register image"): per word of every mapped window site and per
//! direction, one entry that sets the kind bit of the word's slot in the engine's image mapping, and that the cells
//! its place's walk read list as their reader (`EntryIndex::Image`), so a change of one clears the kind again. An
//! access names its entry by the word it reaches: the site of the window's slot at the access's address less the
//! offset in the window, so a front that rewrites the address sets no kind on the word at the address.
//!
//! The place of the CPU's word access to a window teaches the word its kind (`path::learn_place_kind`): a load the
//! load kind, the view, or the formula its register allows, a store its store kind where the model allows it, and the
//! cells the place's walk read list the entry. A place that read an attribute or a timeline gives none
//! (`DV4-attr-place-no-kind`: a kind byte holds for every privilege and security state). A failed try waits before
//! the next ([`ImageEntries::due`]).
//!
//! The table is sized at build by the words of the mapped sites, so no eviction ever touches a kind. An
//! entry's id names its site, word, and direction: the site's first id plus twice the word, plus one for a store. The
//! entries are the one record of which kind bits are set; the engine's kind byte of a slot is the union of the
//! entries that reach it (a plain register's load and store entries share its stored word's slot). The table also
//! names the register behind each slot of every mapping, for the profile of the accesses the image serves.
//!
//! The kinds are per view of the CPU's table key, as the engine's kind bytes are: the entries hold the bits of the
//! engine's current view and park those of the others ([`ImageEntries::switch`]). A flip clears an entry in every
//! view, since the cells an entry's walk read are the same in each: the current view's byte at once, a parked view's
//! when the view is current again; an evicted view's bits go with it ([`ImageEntries::evict`]).
//!
//! A view: the load entry of a register whose `&self` read method's memo is green serves the memo's value from the
//! register's view slot. A word read a place serves, or one the place index serves, tries one after a doubling
//! wait per entry (1, 3, 7, ... 127 reads; none while the memo is direct, until a restore); the cells the memo read
//! and those the place's walk read list the entry, and a timed view ends at its expiry ([`ImageEntries::expire`],
//! which visits only the timed list). A counter register's entry, whose read method returns an anchored counter, tries
//! a formula the same way: the counter's formula record goes into the mapping and the slot gets `KIND_FORMULA`, with
//! no expiry, as the record holds every wrap.
//!
//! A store kind: the store entry of a plain register, whose field cell no one reads, lets the image take the word's
//! stores inline. The learn of a word store sets it when the model allows it
//! (`Instance::store_ok`); a reader that comes to a field cell, or a memo of the model that turns direct, hands
//! the entry to the flips. The place stays, so the store retries after the same doubling wait.
//!
//! ```text
//!  site ──► first id: word 0 load, word 0 store, word 1 load, ... (2 x the extent's words)
//!  learn of a word load ──► load entry: kind bit set ──► mem.set_word_kind(mapping, slot, byte)
//!  learn of a word store, or routed store, wait over ──► store_ok ──► store entry: kind bit set
//!  routed read, wait over ──► green memo: mem.set_image_word(view slot), kind bit set; timed: the timed list
//!  flip of a cell it read, a reader of the word, expiry ──► kind bit cleared ──► mem.set_word_kind(...)
//! ```

use sim_engine::{ImageKind, MappingId, TableKey};
use sim_types::Instant;
use sim_types::image::{
    ALLOW_FORMULA, ALLOW_LOAD, ALLOW_STORE, ALLOW_VIEW, FormulaRecord, KIND_FORMULA, KIND_LOAD,
    KIND_STORE, MappedLayout,
};

use crate::host::GuestMem;

/// A window site whose register image the engine maps (at build): its guest base, the engine's mapping, its layout,
/// the slot of the window's model, and whether the model is a deferred writer, whose words get no kind: a read of
/// one must catch the writer up first.
#[derive(Clone, Debug)]
pub(crate) struct MappedSite {
    pub(crate) base: u32,
    pub(crate) mapping: MappingId,
    pub(crate) layout: MappedLayout,
    pub(crate) owner: usize,
    pub(crate) deferred: bool,
}

/// Whether a word of a block laid out as `layout` can take a kind: a register of it allows a load, a store, a view,
/// or a formula. A block without one gets no mapping (a Default Stub's, every register `unmodeled`).
pub(crate) fn takes_kinds(layout: &MappedLayout) -> bool {
    let kinds = ALLOW_LOAD | ALLOW_STORE | ALLOW_VIEW | ALLOW_FORMULA;
    (0..layout.block().registers()).any(|index| layout.allowance(index) & kinds != 0)
}

/// The kinds the image does not serve (an inspection seam of the differential tests): a bit per
/// [`ImageKind`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ImageOff(u8);

impl ImageOff {
    /// `self` with `kind` off too.
    pub(crate) const fn with(self, kind: ImageKind) -> Self {
        Self(self.0 | Self::bit(kind))
    }

    /// Whether `kind` is off.
    const fn has(self, kind: ImageKind) -> bool {
        self.0 & Self::bit(kind) != 0
    }

    const fn bit(kind: ImageKind) -> u8 {
        1 << kind as u8
    }
}

/// A mapped site whose words may get kinds, with the id of its first entry and the words of its extent.
#[derive(Clone, Debug)]
struct Kinded {
    site: MappedSite,
    first: u32,
    words: u16,
}

impl Kinded {
    /// The slot of the site's word `word` that a word access of the direction (a store if `store`) reaches: the
    /// stored word for a store, the slot a load reads for a load.
    fn slot(&self, word: u16, store: bool) -> u16 {
        match self.site.layout.load_slot(word) {
            Some(slot) if !store => slot,
            _ => word,
        }
    }
}

/// The image entries of a machine: per mapped site whose words may get kinds, two per word of its extent.
#[derive(Debug, Default)]
pub(crate) struct ImageEntries {
    /// The sites whose words may get kinds, by guest base.
    sites: Vec<Kinded>,
    /// Per slot of a model: its sites (its window's aliases) as a range of `slot_sites`, which lists the sites slot
    /// by slot.
    by_slot: Vec<(u32, u32)>,
    slot_sites: Vec<SlotSite>,
    /// Every mapped site, by mapping.
    mappings: Vec<MappedSite>,
    /// Per entry: the kind bits it set in its slot's kind byte of the current view (0: none).
    kinds: Vec<u8>,
    /// The engine key of the current view of the CPU's table key, whose kind bytes `kinds` mirrors.
    key: TableKey,
    /// The views parked while `key`'s is current.
    parked: Vec<ParkedKinds>,
    /// Per entry: the accesses left before its next try ([`ImageEntries::due`]; [`NEVER`]: none until a restore),
    /// and the wait of its last failed try (1, 3, 7, ... [`MAX_WAIT`]). A load entry tries a view or a formula, a
    /// store entry its store kind again; an entry that never tries (a register without a `&self` read method, a
    /// store entry of a register without a store allowance, the kind off) waits [`NEVER`] after [`NO_VIEW`].
    waits: Vec<u8>,
    backoff: Vec<u8>,
    /// The timed views: per view, its entry and its expiry, and the earliest expiry. A view's flip leaves its
    /// record, which then clears nothing.
    timed: Vec<(u32, Instant)>,
    earliest: Option<Instant>,
    /// The timed views the expiries visited (the seam of the tests: an expiry visits only the timed list).
    #[cfg(test)]
    visited: usize,
    /// The number of entries.
    count: u32,
    off: ImageOff,
}

/// The wait of an entry that tries nothing: a load entry whose memo is direct until a restore, and an entry that
/// never tries ([`NO_VIEW`]) for good.
const NEVER: u8 = u8::MAX;

/// The longest wait between two tries of an entry.
const MAX_WAIT: u8 = 127;

/// The last wait of an entry that never tries a view, a formula, or a store kind, above every wait of one that does.
const NO_VIEW: u8 = u8::MAX;

/// A site as a routed access of its slot finds it: its guest base, its first entry, the words of its extent, and its
/// index in the sites.
#[derive(Clone, Copy, Debug)]
struct SlotSite {
    base: u32,
    first: u32,
    words: u32,
    site: u32,
}

/// The kinds of a view of a CPU table key parked while another key's is current: its key, its entries' kind bits,
/// and the entries a flip cleared while it was parked, whose bytes the engine gets once the view is current again (a
/// parked view's engine bytes take no write).
#[derive(Debug)]
struct ParkedKinds {
    key: TableKey,
    kinds: Vec<u8>,
    pending: Vec<u32>,
}

/// What a try of a view, a formula, or a store kind gave ([`ImageEntries::tried`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Tried {
    /// A view, a formula, or a store kind: the next try comes at the next routed access after its flip.
    Made,
    /// None now: the next try after a doubled wait.
    Failed,
    /// The memo is direct: no try until a restore.
    Never,
}

impl ImageEntries {
    /// The entries of the window sites `sites`, every kind clear, the kinds of `off` never set. A deferred writer's
    /// site gets none.
    pub(crate) fn new(sites: impl IntoIterator<Item = MappedSite>, off: ImageOff) -> Self {
        let mut mappings: Vec<MappedSite> = sites.into_iter().collect();
        mappings.sort_by_key(|s| s.mapping);
        // The extent's words of a site: the number of its first view slot.
        let mut kinded: Vec<(MappedSite, u16)> = (mappings.iter())
            .filter(|s| !s.deferred)
            .map(|s| (s.clone(), s.layout.block().extent_words()))
            .collect();
        kinded.sort_by_key(|(s, _)| s.base);
        let mut count = 0u32;
        let sites: Vec<Kinded> = (kinded.into_iter())
            .map(|(site, words)| {
                let first = count;
                count += 2 * u32::from(words);
                Kinded { site, first, words }
            })
            .collect();
        let (by_slot, slot_sites) = by_slot(&sites);
        let (waits, backoff) = first_waits(&sites, count, off);
        Self {
            sites,
            by_slot,
            slot_sites,
            mappings,
            kinds: vec![0; count as usize],
            key: TableKey::UNSELECTED,
            parked: Vec::new(),
            waits,
            backoff,
            timed: Vec::new(),
            earliest: None,
            #[cfg(test)]
            visited: 0,
            count,
            off,
        }
    }

    /// The engine switched to the view of `key`: the current kinds are parked, and those of `key` come back, `mem`
    /// getting the byte of each entry a flip cleared while they were parked; a key without kinds starts with every kind
    /// clear, as the engine's fresh view does. The current key's changes nothing.
    pub(crate) fn switch(&mut self, key: TableKey, mem: &mut dyn GuestMem) {
        if key == self.key {
            return;
        }
        let (kinds, mut pending) = match self.parked.iter().position(|v| v.key == key) {
            Some(at) => {
                let view = self.parked.swap_remove(at);
                (view.kinds, view.pending)
            }
            None => (vec![0; self.count as usize], Vec::new()),
        };
        let kinds = std::mem::replace(&mut self.kinds, kinds);
        let was = std::mem::replace(&mut self.key, key);
        for &id in &pending {
            self.write(id, mem);
        }
        // The pending list goes with the view parked now, so a flip while it is parked allocates nothing.
        pending.clear();
        self.parked.push(ParkedKinds {
            key: was,
            kinds,
            pending,
        });
    }

    /// The engine dropped the view of `key`, a parked one: its kinds go. The chains never evict the current view (its
    /// tuple holds each CPU port's current key, which no table of the port loses; `path.rs`).
    pub(crate) fn evict(&mut self, key: TableKey) {
        self.parked.retain(|v| v.key != key);
    }

    /// Writes the current kind byte of entry `id`'s slot into `mem` ([`ImageEntries::byte`]). Every id below the
    /// table's count names a site's word.
    fn write(&self, id: u32, mem: &mut dyn GuestMem) {
        let at = self.slot_of(id).into_iter();
        at.for_each(|(mapping, slot, shared)| {
            mem.set_word_kind(mapping, slot, self.byte(id as usize, shared));
        });
    }

    /// The mapping and the slot that entry `id`'s word access reaches, and whether its sibling (the other direction)
    /// shares the slot; `None` for an id past the table.
    fn slot_of(&self, id: u32) -> Option<(MappingId, u16, bool)> {
        let (site, word, store) = self.place(id)?;
        let slot = site.slot(word, store);
        Some((site.site.mapping, slot, site.slot(word, !store) == slot))
    }

    /// The kind byte of the slot of entry `i` in the current view: its bits, and its sibling's where they share the
    /// slot (`shared`).
    fn byte(&self, i: usize, shared: bool) -> u8 {
        let other = if shared { self.kinds[i ^ 1] } else { 0 };
        self.kinds[i] | other
    }

    /// Clears entry `id` in every parked view, its byte there waiting for the view to be current; whether one had bits.
    fn clear_parked(&mut self, id: u32) -> bool {
        let i = id as usize;
        let mut any = false;
        for view in &mut self.parked {
            if view.kinds[i] != 0 {
                view.kinds[i] = 0;
                view.pending.push(id);
                any = true;
            }
        }
        any
    }

    /// The load entry of an aligned word read at offset `offset` of the window of `slot` at guest address `addr`:
    /// of the site of the slot at `addr - offset`, at the word of the offset inside its extent.
    #[expect(clippy::inline_always, reason = "as `view_due`")]
    #[inline(always)]
    fn load_entry(&self, slot: u32, addr: u32, offset: u32) -> Option<u32> {
        self.slot_site(slot, addr, offset)
            .map(|s| s.first + offset / 2)
    }

    /// The site of [`ImageEntries::load_entry`], if the offset is an aligned word inside its extent.
    #[expect(clippy::inline_always, reason = "as `view_due`")]
    #[inline(always)]
    fn slot_site(&self, slot: u32, addr: u32, offset: u32) -> Option<&SlotSite> {
        let &(from, to) = self.by_slot.get(slot as usize)?;
        let base = addr.wrapping_sub(offset);
        let site = (self.slot_sites[from as usize..to as usize].iter()).find(|s| s.base == base)?;
        let inside = offset / 4 < site.words && offset.trailing_zeros() >= 2;
        inside.then_some(site)
    }

    /// The load entry of a word read at offset `offset` of the window of `slot` at guest address `addr`, if it tries
    /// a kind: the load kind, a view, or a formula.
    pub(crate) fn view(&self, slot: u32, addr: u32, offset: u32) -> Option<u32> {
        let id = self.load_entry(slot, addr, offset)?;
        (self.backoff[id as usize] != NO_VIEW).then_some(id)
    }

    /// Counts a routed access that could try entry `id`; whether the try is due: its wait is over (and the entry
    /// tries at all, not [`NEVER`]).
    #[inline]
    pub(crate) fn due(&mut self, id: u32) -> bool {
        let wait = &mut self.waits[id as usize];
        match *wait {
            0 => true,
            NEVER => false,
            _ => {
                *wait -= 1;
                false
            }
        }
    }

    /// Entry `id` tried a view with outcome `tried`: a view resets its wait, a failed try doubles it (up to
    /// taught by places, until a restore.
    pub(crate) fn tried(&mut self, id: u32, tried: Tried) {
        let i = id as usize;
        let backoff = &mut self.backoff[i];
        (self.waits[i], *backoff) = match tried {
            Tried::Made => (0, 0),
            Tried::Failed => {
                let next = (*backoff * 2 + 1).min(MAX_WAIT);
                (next, next)
            }
            Tried::Never => (NEVER, *backoff),
        };
    }

    /// Makes load entry `id` a view of `value` until `expiry`, if it has one: `mem` gets the value in the entry's
    /// slot, then its load kind; whether the kind byte changed. A timed view joins the timed list. The word is the
    /// mapping's, shared by every view, so a parked view's kind of the entry serves the new value, and the timed
    /// record's expiry clears the entry in every view.
    pub(crate) fn set_view(
        &mut self,
        id: u32,
        (value, expiry): (u32, Option<Instant>),
        mem: &mut dyn GuestMem,
    ) -> bool {
        let Some((site, word, _)) = self.place(id) else {
            return false;
        };
        mem.set_image_word(site.site.mapping, site.slot(word, false), value);
        self.timed.retain(|&(e, _)| e != id);
        if let Some(at) = expiry {
            self.timed.push((id, at));
            self.earliest = Some(self.earliest.map_or(at, |e| e.min(at)));
        }
        self.put(id, KIND_LOAD, mem)
    }

    /// Whether load entry `id` belongs to a counter register, whose read method returns an anchored counter: its tries
    /// make a formula, not a view ([`ImageEntries::set_formula`]).
    pub(crate) fn formula(&self, id: u32) -> bool {
        self.allows(id, ALLOW_FORMULA)
    }

    /// Whether load entry `id` belongs to a register whose `&self` read method allows a view: taught by places, its
    /// tries make a view, not its load kind ([`ImageEntries::set_view`]).
    pub(crate) fn allows_view(&self, id: u32) -> bool {
        self.allows(id, ALLOW_VIEW)
    }

    /// Whether the register of entry `id`'s word has `allow` in its allowance.
    fn allows(&self, id: u32, allow: u8) -> bool {
        self.place(id).is_some_and(|(site, word, _)| {
            let layout = &site.site.layout;
            let index = layout.block().register(usize::from(word));
            index.is_some_and(|i| layout.allowance(i) & allow != 0)
        })
    }

    /// Makes load entry `id` a formula of `record` ([`ImageEntries::formula`]): `mem` gets the record in the
    /// mapping, then the slot's `KIND_FORMULA`; whether the kind byte changed. No expiry: the record holds every
    /// wrap, so it serves until a cell the counter read changes.
    pub(crate) fn set_formula(
        &mut self,
        id: u32,
        record: &FormulaRecord,
        mem: &mut dyn GuestMem,
    ) -> bool {
        let Some((site, word, _)) = self.place(id) else {
            return false;
        };
        mem.set_formula(site.site.mapping, site.slot(word, false), record);
        self.put(id, KIND_FORMULA, mem)
    }

    /// The earliest expiry of a view, if one is timed.
    pub(crate) const fn earliest(&self) -> Option<Instant> {
        self.earliest
    }

    /// Clears every timed view whose expiry is at or before `at` (`mem` gets the bytes); the number of entries
    /// whose bits changed. Only the timed list is visited.
    pub(crate) fn expire(&mut self, at: Instant, mem: &mut dyn GuestMem) -> u64 {
        let mut timed = std::mem::take(&mut self.timed);
        #[cfg(test)]
        self.note_visits(timed.len());
        let mut changed = 0;
        timed.retain(|&(id, expiry)| {
            let ends = expiry <= at;
            if ends {
                changed += u64::from(self.clear(id, mem));
            }
            !ends
        });
        self.earliest = timed.iter().map(|&(_, expiry)| expiry).min();
        self.timed = timed;
        changed
    }

    /// The store entry of a word store at offset `offset` of the window of `slot` at guest address `addr`: as
    /// the load entry, for a register whose allowance permits a store kind, while store kinds are not off.
    pub(crate) fn store(&self, slot: u32, addr: u32, offset: u32) -> Option<u32> {
        self.entry((slot, addr, offset), (ImageKind::Store, ALLOW_STORE))
            .map(|id| id + 1)
    }

    /// The load entry of a word access at offset `offset` of the window of `slot` at guest address `addr` to a
    /// register whose allowance has `allow`, while `kind` is not off.
    fn entry(
        &self,
        (slot, addr, offset): (u32, u32, u32),
        (kind, allow): (ImageKind, u8),
    ) -> Option<u32> {
        if self.off.has(kind) {
            return None;
        }
        let at = self.slot_site(slot, addr, offset)?;
        let layout = &self.sites[at.site as usize].site.layout;
        let index = layout.block().register(offset as usize / 4)?;
        (layout.allowance(index) & allow != 0).then_some(at.first + offset / 2)
    }

    /// Sets the store kind of store entry `id` ([`ImageEntries::store`]); whether its bits changed.
    pub(crate) fn set_store(&mut self, id: u32, mem: &mut dyn GuestMem) -> bool {
        self.put(id, KIND_STORE, mem)
    }

    /// The model's slot and the register index behind slot `slot` of mapping `mapping`: the register stored there,
    /// or the register whose view slot it is; `None` for a slot of no register.
    pub(crate) fn register_of(&self, mapping: MappingId, slot: u16) -> Option<(usize, usize)> {
        let at = self
            .mappings
            .binary_search_by_key(&mapping, |s| s.mapping)
            .ok()?;
        let site = &self.mappings[at];
        let block = site.layout.block();
        let index = (block.register(usize::from(slot))).or_else(|| block.view_register(slot))?;
        Some((site.owner, index))
    }

    /// The site of entry `id` and the entry's word and direction (a store if `true`); `None` for an id past the
    /// table: the word of the id's site is a `u16` below the site's extent.
    fn place(&self, id: u32) -> Option<(&Kinded, u16, bool)> {
        let at = self.sites.partition_point(|s| s.first <= id);
        let site = self.sites[..at].last()?;
        let offset = id - site.first;
        let word = (u16::try_from(offset / 2).ok()).filter(|&word| word < site.words)?;
        Some((site, word, offset % 2 == 1))
    }

    /// Sets the kind bits of entry `id` to `bits` and writes its slot's kind byte into `mem`; whether the bits
    /// changed. An id past the table changes nothing.
    fn put(&mut self, id: u32, bits: u8, mem: &mut dyn GuestMem) -> bool {
        let Some((site, word, store)) = self.place(id) else {
            return false;
        };
        let (mapping, slot) = (site.site.mapping, site.slot(word, store));
        let shared = site.slot(word, !store) == slot;
        let i = id as usize;
        if self.kinds[i] == bits {
            return false;
        }
        self.kinds[i] = bits;
        let other = if shared { self.kinds[i ^ 1] } else { 0 };
        mem.set_word_kind(mapping, slot, bits | other);
        true
    }

    /// Sets the load kind of load entry `id`; whether its bits changed.
    pub(crate) fn set_load(&mut self, id: u32, mem: &mut dyn GuestMem) -> bool {
        self.put(id, KIND_LOAD, mem)
    }

    /// Clears the kind entry `id` set (a cell its place read changed) in every view: the cells its place read are the
    /// same whatever the view. Whether its bits changed in one.
    pub(crate) fn clear(&mut self, id: u32, mem: &mut dyn GuestMem) -> bool {
        let parked = !self.parked.is_empty() && self.clear_parked(id);
        self.put(id, 0, mem) || parked
    }

    /// Clears every kind in every view (every place is forgotten), and every entry tries again at its next
    /// access; the number of entries whose bits changed.
    pub(crate) fn clear_all(&mut self, mem: &mut dyn GuestMem) -> u64 {
        let mut changed = 0;
        let parked = !self.parked.is_empty();
        for id in 0..self.count {
            if parked || self.kinds[id as usize] != 0 {
                changed += u64::from(self.clear(id, mem));
            }
        }
        for (wait, backoff) in self.waits.iter_mut().zip(&mut self.backoff) {
            if *backoff != NO_VIEW {
                (*wait, *backoff) = (0, 0);
            }
        }
        self.timed.clear();
        self.earliest = None;
        changed
    }

    /// The timed views the expiries visited so far, for the tests of the timed list.
    #[cfg(test)]
    pub(crate) const fn visited(&self) -> usize {
        self.visited
    }

    /// Counts `n` timed views an expiry visits, for [`ImageEntries::visited`].
    #[cfg(test)]
    const fn note_visits(&mut self, n: usize) {
        self.visited += n;
    }

    /// The number of parked views, for the tests of their eviction.
    #[cfg(test)]
    pub(crate) const fn parked_views(&self) -> usize {
        self.parked.len()
    }

    /// The kind bits entry `id` set (0: none): a place whose word has a kind teaches it nothing again.
    pub(crate) fn kinds(&self, id: u32) -> u8 {
        self.kinds[id as usize]
    }

    /// The accesses entry `id` waits for before its next try, for the tests.
    #[cfg(test)]
    pub(crate) fn wait(&self, id: u32) -> u8 {
        self.waits[id as usize]
    }
}

/// Per slot of a model, its sites as a range of the second list, which holds the sites slot by slot.
fn by_slot(sites: &[Kinded]) -> (Vec<(u32, u32)>, Vec<SlotSite>) {
    let mut order: Vec<(u32, &Kinded)> = (0..).zip(sites).collect();
    order.sort_by_key(|(_, s)| s.site.owner);
    let slots = order.last().map_or(0, |(_, s)| s.site.owner + 1);
    let mut ranges = vec![(0, 0); slots];
    for (at, (_, s)) in (0..).zip(&order) {
        let range = &mut ranges[s.site.owner];
        if range.0 == range.1 {
            *range = (at, at);
        }
        range.1 = at + 1;
    }
    let slot_sites = (order.iter())
        .map(|&(site, s)| SlotSite {
            base: s.site.base,
            first: s.first,
            words: u32::from(s.words),
            site,
        })
        .collect();
    (ranges, slot_sites)
}

/// The first waits of the `count` entries of `sites` as the places of the CPU's accesses teach them
/// (`path::learn_place_kind`), and their last waits: 0 for the load entry of a register whose allowance permits a
/// load kind, a view, or a formula while that kind is not off in `off`, and for the store entry of a register whose
/// allowance permits a store kind while store kinds are not off; [`NEVER`] after [`NO_VIEW`] for every other entry.
fn first_waits(sites: &[Kinded], count: u32, off: ImageOff) -> (Vec<u8>, Vec<u8>) {
    let mut waits = vec![NEVER; count as usize];
    let mut backoff = vec![NO_VIEW; count as usize];
    let on = |kinds: &[(ImageKind, u8)]| {
        (kinds.iter())
            .filter(|(kind, _)| !off.has(*kind))
            .fold(0, |on, (_, allow)| on | allow)
    };
    let loads = on(&[
        (ImageKind::Load, ALLOW_LOAD),
        (ImageKind::View, ALLOW_VIEW),
        (ImageKind::Formula, ALLOW_FORMULA),
    ]);
    let stores = on(&[(ImageKind::Store, ALLOW_STORE)]);
    for site in sites {
        let layout = &site.site.layout;
        let block = layout.block();
        let words = (0..usize::from(block.extent_words()))
            .filter_map(|w| block.register(w).map(|i| (w, i)));
        for (word, index) in words {
            let allowance = layout.allowance(index);
            let id = site.first as usize + 2 * word;
            let tries = [(loads, id), (stores, id + 1)];
            for (_, id) in tries.into_iter().filter(|&(on, _)| allowance & on != 0) {
                (waits[id], backoff[id]) = (0, 0);
            }
        }
    }
    (waits, backoff)
}
#[cfg(test)]
#[path = "images_tests.rs"]
mod tests;

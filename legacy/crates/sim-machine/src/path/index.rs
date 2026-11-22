//! The place index (mmio.md "The routed path"): the CPU's places whose target is a register of a model's window, by
//! the access they serve, each with its resolved target, so such an access reaches the model by one call. It's a
//! derived view of the place store: an entry names a live place, because the store reports every place that goes
//! ([`Chain::take_went`](sim_periph::__private::Chain::take_went)) and the index clears that place's entries
//! ([`PlaceIndex::went`]); a hit compares the key alone (with the attribute bits its place is kept for) and notes
//! itself in its entry, which a full place store takes before an access that may evict ([`PlaceIndex::take_hits`]),
//! so the place counts as used there. A port's new key (a selector's switch) empties the index,
//! as the places of the old key's table stay live ([`Chains::reselect`](crate::path::Chains::reselect)). An entry
//! that goes while its place stays live (another key takes it, or a switch empties the index) hands its note to its
//! place's store first.
//!
//! Each entry number has what its entry names (the key, the place, and the stage: a candidate or armed), and an armed
//! entry has its copy in the table of armed entries, which the hits read: a flat entry with the place and the resolved
//! target, so a hit is one masked compare. The table starts with the first armed entry, as every entry of it holds a
//! place and a target.
//!
//! ```text
//!  entry number (the key's folded word address and direction) ─► the armed entry: key, place, target
//!                                                                     │ same key
//!                                                                     ▼
//!                                                                one call of the model
//!  a place goes ─► the store reports its slot ─► the slot's list of entries ─► each entry cleared
//!  a port's key changes ─► every entry cleared
//! ```

use sim_periph::__private::{PLACES, PlaceId};
use sim_periph::RouteAccess;
use sim_periph::access::MasterPort;

/// The entries of the place index: one per entry number, a `u8`, so an entry number indexes a table of them with no
/// bounds check.
const ENTRIES: usize = 1 << u8::BITS;

/// The resolved target of an armed entry of the place index: the window's slot and its register access, which the one
/// call of the model takes, the CPU's master port whose list the place is on (a due try of the word's image kind asks
/// it), and the word's image entry in the access's direction, if one.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ShortTarget {
    /// The slot of the window's model: the core's own window is slot 0.
    pub(crate) slot: u32,
    /// The register access in the window.
    pub(crate) access: RouteAccess,
    /// The CPU's master port whose list the place is on.
    pub(crate) on: MasterPort,
    /// The image entry of the word, if one.
    pub(crate) image: Option<u32>,
}

/// The stage of an entry that names a place: a candidate (the place served one access of the key; the next arms it),
/// or armed, so the accesses of its key hit it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    /// No access hits it yet.
    Candidate,
    /// The accesses of its key hit it.
    Armed,
}

/// How an entry fills ([`PlaceIndex::keep`]): a candidate, or armed with its resolved target.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Fill {
    /// A candidate.
    Candidate,
    /// Armed, with the resolved target.
    Armed(ShortTarget),
}

/// What an entry number names: the masked key, the bits `mask` it compares (address, width, direction, and the
/// attribute bits its place is kept for, [`crate::route::Key::place_mask`]), the place, and the stage.
#[derive(Clone, Copy, Debug)]
struct Named {
    key: u64,
    mask: u64,
    place: PlaceId,
    stage: Stage,
}

/// An armed entry of the place index, flat: its masked key and mask as in [`Named`], the place, the resolved target,
/// and whether it hit since its place's store last took the hits ([`PlaceIndex::take_hits`]). A hit is one masked
/// compare of the key, which an empty entry doesn't pass.
#[derive(Clone, Copy, Debug)]
struct Armed {
    key: u64,
    mask: u64,
    place: PlaceId,
    target: ShortTarget,
    hit: bool,
}

impl Armed {
    /// The entry empty: an access key is never 0 (its width is at least one byte), so with all bits compared, no
    /// access hits it. It keeps the place and the target it had, which only the compare would reach.
    const fn emptied(self) -> Self {
        Self {
            key: 0,
            mask: u64::MAX,
            hit: false,
            ..self
        }
    }

    /// The entry's place if it hit since the last take; its note clears.
    fn take_hit(&mut self) -> Option<PlaceId> {
        std::mem::take(&mut self.hit).then_some(self.place)
    }
}

/// An entry's neighbors in its place's list of entries.
#[derive(Clone, Copy, Debug, Default)]
struct Links {
    prev: Option<u8>,
    next: Option<u8>,
}

/// The place index of the CPU's places: per entry number what it names and its armed entry, and per slot of the place
/// stores the entries that name its place, as a list threaded through the entries (an entry is in the list of its
/// place's slot only).
#[derive(Debug)]
pub(crate) struct PlaceIndex {
    /// The armed entries, from the first armed entry on (before it, no access hits); an entry number that names no
    /// armed entry has an empty one.
    armed: Option<Box<[Armed; ENTRIES]>>,
    /// What each entry number names, if anything.
    named: Box<[Option<Named>; ENTRIES]>,
    links: Box<[Links; ENTRIES]>,
    /// Per slot of the place stores ([`PlaceId::slot_index`]), the first entry of its list.
    heads: Vec<Option<u8>>,
    /// The fills of an entry, a candidate or an armed one: the index's misses that a place served, for the tests.
    #[cfg(test)]
    pub(crate) fills: u64,
}

impl Default for PlaceIndex {
    /// The index of no place (a machine without chains).
    fn default() -> Self {
        Self::new(0)
    }
}

impl PlaceIndex {
    /// The empty index of the places of `slots` slots.
    pub(crate) fn new(slots: usize) -> Self {
        Self {
            armed: None,
            named: Box::new([None; ENTRIES]),
            links: Box::new([Links::default(); ENTRIES]),
            heads: vec![None; slots],
            #[cfg(test)]
            fills: 0,
        }
    }

    /// The place and the resolved target of the access of `key` at entry `index`, if the entry is armed for it: one
    /// masked compare; the entry notes the hit, in its own word, for its place's store ([`PlaceIndex::take_hits`]).
    #[inline]
    pub(crate) fn hit(&mut self, (key, index): (u64, u8)) -> Option<(&PlaceId, &ShortTarget)> {
        let entry = &mut self.armed.as_mut()?[usize::from(index)];
        if key & entry.mask != entry.key {
            return None;
        }
        entry.hit = true;
        Some((&entry.place, &entry.target))
    }

    /// The places of the chain numbered `chain` whose entries hit since the last take: each entry's note clears, and
    /// `served` gets each such place (a place with several entries once per entry that hit). Before the first armed
    /// entry, none hit.
    pub(crate) fn take_hits(&mut self, chain: usize, mut served: impl FnMut(PlaceId)) {
        let Some(armed) = self.armed.as_mut() else {
            return;
        };
        let slots = chain * usize::from(PLACES)..(chain + 1) * usize::from(PLACES);
        for k in slots {
            let mut at = self.heads[k];
            while let Some(i) = at {
                let i = usize::from(i);
                at = self.links[i].next;
                armed[i].take_hit().into_iter().for_each(&mut served);
            }
        }
    }

    /// The stage of entry `index` where it names the place `place` for `key`; `None` where it names nothing, or
    /// another key or place.
    pub(crate) fn indexed(&self, (key, index): (u64, u8), place: PlaceId) -> Option<Stage> {
        let named = self.named[usize::from(index)]?;
        (key & named.mask == named.key && named.place == place).then_some(named.stage)
    }

    /// The live place `place` serves the accesses of `key` at entry `index` whose bits `mask` are the key's, as `fill`;
    /// the entry's former place, if one, loses it, and is the result if that entry hit since the last take (its note,
    /// which the caller hands to the place's store).
    #[expect(
        clippy::large_stack_arrays,
        reason = "the armed entries, built once per machine: a fixed length lets a `u8` entry number index them with \
                  no bounds check on a hit (spike SP4-ROUTE)"
    )]
    pub(crate) fn keep(
        &mut self,
        (key, index): (u64, u8),
        mask: u64,
        place: PlaceId,
        fill: Fill,
    ) -> Option<PlaceId> {
        let i = usize::from(index);
        let hot = self.empty(index);
        let key = key & mask;
        let stage = match fill {
            Fill::Candidate => Stage::Candidate,
            Fill::Armed(target) => {
                let entry = Armed {
                    key,
                    mask,
                    place,
                    target,
                    hit: false,
                };
                let armed =
                    (self.armed).get_or_insert_with(|| Box::new([entry.emptied(); ENTRIES]));
                armed[i] = entry;
                Stage::Armed
            }
        };
        self.named[i] = Some(Named {
            key,
            mask,
            place,
            stage,
        });
        let head = &mut self.heads[slot_of(place)];
        self.links[i] = Links {
            prev: None,
            next: head.replace(index),
        };
        if let Some(next) = self.links[i].next {
            self.links[usize::from(next)].prev = Some(index);
        }
        #[cfg(test)]
        let () = self.fills += 1;
        hot
    }

    /// Entry `index` names nothing: it leaves the list of its place's slot, if it named a place, and its armed entry
    /// empties; its place if that entry hit since the last take.
    fn empty(&mut self, index: u8) -> Option<PlaceId> {
        let i = usize::from(index);
        let former = self.named[i].take()?;
        self.unlink(index, former.place);
        let armed = &mut self.armed.as_mut()?[i];
        let hit = armed.take_hit();
        *armed = armed.emptied();
        hit
    }

    /// The places of the slots `went` of the chain numbered `chain` went (bit `k` for slot `k`): their entries go.
    pub(crate) fn went(&mut self, chain: usize, mut went: u32) {
        while went != 0 {
            let k = went.trailing_zeros() as usize;
            went &= went - 1;
            let mut at = self.heads[chain * usize::from(PLACES) + k].take();
            while let Some(i) = at {
                let i = usize::from(i);
                at = std::mem::take(&mut self.links[i]).next;
                self.forget(i);
            }
        }
    }

    /// Entry number `i` names nothing, and its armed entry is empty; it is in no list.
    fn forget(&mut self, i: usize) {
        self.named[i] = None;
        if let Some(armed) = self.armed.as_mut() {
            armed[i] = armed[i].emptied();
        }
    }

    /// Every entry goes (a restore, a switch of a port's table key once its hits are taken).
    pub(crate) fn clear(&mut self) {
        if let Some(armed) = self.armed.as_mut() {
            armed.iter_mut().for_each(|entry| *entry = entry.emptied());
        }
        self.named.fill(None);
        self.links.fill(Links::default());
        self.heads.fill(None);
    }

    /// Entry `index`, which is in the list of `place`'s slot, leaves it.
    fn unlink(&mut self, index: u8, place: PlaceId) {
        let Links { prev, next } = std::mem::take(&mut self.links[usize::from(index)]);
        if let Some(next) = next {
            self.links[usize::from(next)].prev = prev;
        }
        match prev {
            Some(prev) => self.links[usize::from(prev)].next = next,
            None => self.heads[slot_of(place)] = next,
        }
    }
}

/// The index of the slot of `place` in the place stores.
fn slot_of(place: PlaceId) -> usize {
    place.slot_index() as usize
}

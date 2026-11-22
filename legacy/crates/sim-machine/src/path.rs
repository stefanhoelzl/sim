//! The chains of a machine's interconnects and their places (memory-access.md "Places and `within`"): an access
//! decodes to its master port's list, runs that list's chain (`sim_periph`'s walk), and leaves a place that
//! serves the later accesses of its range until a cell its walk read changes, or the next change of a timeline value
//! a step or a rule read.
//!
//! ```text
//!  access (port, key, addr) ─► the port's decode ─► the list's chain
//!                                   │ no output          │
//!                                   ▼                    ▼
//!                              default slave      the places of the port's table of the key: one holds the access
//!                                                   ─► serve; none ─► walk, keep the place
//!
//!  a change of a cell ─► the flip marks every place whose walk read it ─► the next access drops each marked place
//!  a change of a cell a selector read ─► the key is stale ─► reselect: the port's key of the new values
//!                                                           (a CPU port's also switches the CPU's view)
//!  a key past the port's bound of tables ─► the least recently used table goes, with its places
//!                                            (a CPU port's key also loses the engine's views that hold it)
//!  an access at or past a place's expiry ─► the place goes, the access walks again
//!  a restore ─► every place goes
//! ```
//!
//! The build turns the interconnects' lists ([`Paths`]) into one chain per list: each step on the part index of its
//! middleware's part, the target by its index, and the decode of each master port. Each chain keeps its places by
//! table, and a place's id names its chain by the chain's index in the list order. A master port has up to
//! [`TABLES`] tables, one per table key (its selectors' values), the least recently used evicted (`W4-4`); without a
//! selector, a port's accesses all take the key [`TableKey::UNSELECTED`].
//!
//! A selector (memory-access.md "Selectors") is a model a step is on that implements `Selector`: its value is a view
//! of its owner's cells, which lists the selector as their reader (`EntryIndex::Selector`), so a change of one makes
//! it stale; one whose reads list no reader, or that read a timeline, is stale at every point. The machine computes
//! the stale selectors again ([`Chains::reselect`]) at these points: the start, the end of a chain access, the end of
//! an open instant, the end of `Machine::run_for`, and a restore; so the CPU's view follows the new key before its
//! next access. A port's key names the values of the selectors on its paths, compared by their own `Eq`: a new key
//! takes a table at once, and values a table holds take that table again with its places. The places don't list the
//! cells that a selector whose owner is a step on their list read ([`Chains::unselected`]): the key stands for them.
//! The engine keeps a view per table key of the CPU's, the tuple of its ports' current keys, which the machine names
//! by one engine key ([`CpuViews`]); a key a CPU port's tables lose evicts every view whose tuple holds it, so its
//! engine view and blocks go
//! ([`Chains::hand_over`]). A place an access keeps comes back with
//! the cells its walk read: the machine lists it as their reader under its id
//! ([`EntryIndex::Place`](sim_periph::EntryIndex::Place)), and drops the places a flip marked before its next access
//! ([`Chains::drop_place`]). A place also goes at the next change of a timeline value a step or a rule read, which
//! the access's instant shows ([`Chains::access`]); places aren't snapshot state, so a restore empties every chain's
//! places ([`Chains::clear`]): a place whose walk read no cell has no change that drops it.

use std::ops::Range;

use sim_engine::TableKey;
use sim_periph::__private::{
    Chain, Kept, PLACES, Parts, Paused, Place, PlaceId, SelectorValue, Visit, Went,
};
use sim_periph::access::{BusError, MasterPort, Neutral, Request};
use sim_periph::describe::PartId;
use sim_periph::model::Reply;
use sim_periph::{CellRef, MasterId};
use sim_types::Instant;

use crate::cache::{Cache, Marked, ViewChange};
use crate::error::BuildError;
use crate::host::GuestMem;
use crate::interconnect::{Decode, List, MasterRef, Paths};
use crate::system::is_cpu;

mod index;
mod machine;

pub(crate) use index::PlaceIndex;
pub(crate) use index::{Fill, ShortTarget, Stage};
pub(crate) use machine::{
    ChainParts, MachineParts, PlaceOf, Resolved, Stepped, Targeted, answer, learn_place_kind,
    learn_shortcut, memory, stepped, window,
};

/// The bound of tables per master port (`W4-4`).
const TABLES: usize = 4;

/// The most chains a machine has: a place's id names its chain by a `u16` (`chain-ids-fit`).
const CHAINS: usize = 1 << 16;

/// What the chains of a machine's interconnects take from the build: where each part's model is, and the master port
/// and the target each reference names.
pub(crate) trait Resolve {
    /// The part index the walk's parts find the model of part `part` at.
    fn part(&self, part: PartId) -> usize;

    /// The master port `index` of the master part `part`.
    fn port(&self, part: PartId, index: usize) -> MasterPort;

    /// The index of the target the target part `part` is, which the walk's parts answer ([`Parts::answer`]);
    /// `None` for a part that answers no access.
    fn target(&self, part: PartId) -> Option<usize>;

    /// Whether the model of the step part `part` is a selector (it implements `Selector`).
    fn selects(&self, part: PartId) -> bool;
}

/// The values of the selectors on a master port's paths that one of its keys stands for, in the order of the port's
/// selectors.
type Values = Box<[Box<dyn SelectorValue>]>;

/// A key a master port's tables hold: its name, its table's number, and the values it stands for.
#[derive(Debug)]
struct Held {
    key: TableKey,
    table: usize,
    values: Values,
}

/// A master port's tables: the keys it holds, the most recently used first.
#[derive(Debug)]
struct Tables {
    held: Vec<Held>,
    /// The number of the port's first table; its tables are this and the `bound - 1` after it.
    first: usize,
    /// The key the port's accesses take: the name of the values of the selectors on its paths
    /// ([`Chains::reselect`]), [`TableKey::UNSELECTED`] without one. A key a selection names takes its table at once,
    /// so no key that no table took gets a view.
    key: TableKey,
    /// The selectors on the port's paths, by their index in the chains' owners ([`Owner`]).
    selectors: Box<[usize]>,
    /// The name the port gives its next new key ([`fresh_name`]).
    named: u32,
}

impl Tables {
    /// The tables of the port that numbers its tables from `first`, with the selectors `selectors` on its paths,
    /// none held yet.
    fn new(first: usize, bound: usize, selectors: Box<[usize]>) -> Self {
        Self {
            held: Vec::with_capacity(bound),
            first,
            key: TableKey::UNSELECTED,
            selectors,
            named: 0,
        }
    }

    /// The table of the port's key: the most recently used one, since a selection makes its key's table that
    /// ([`Tables::select`]). A port that holds no table yet (one without a selector, or whose selectors no point
    /// computed) takes its first table for [`TableKey::UNSELECTED`], with no values, at its first access.
    fn table(&mut self) -> usize {
        if self.held.is_empty() {
            let (key, table) = (self.key, self.first);
            let values = Values::default();
            self.held.push(Held { key, table, values });
        }
        self.held[0].table
    }

    /// The table of `key`, which no table holds, for the values `values`, now the most recently used: the next
    /// table, or past the bound the least recently used one, which goes with its key.
    fn insert(
        &mut self,
        key: TableKey,
        values: Values,
        bound: usize,
    ) -> (usize, Option<(usize, TableKey)>) {
        let (table, evicted) = if self.held.len() < bound {
            (self.first + self.held.len(), None)
        } else {
            let lru = &self.held[bound - 1];
            let (table, lru_key) = (lru.table, lru.key);
            self.held.truncate(bound - 1);
            (table, Some((table, lru_key)))
        };
        self.held.insert(0, Held { key, table, values });
        (table, evicted)
    }

    /// The port's key becomes the one of the selectors' values `values`, its table the most recently used: the key a
    /// table holds for them, or a new name, which takes a table at once ([`Tables::insert`]). Whether the key changed,
    /// and the table evicted for a new key with its key, if one was.
    fn select<'a>(
        &mut self,
        values: impl Iterator<Item = &'a dyn SelectorValue> + Clone,
        bound: usize,
    ) -> (bool, Option<(usize, TableKey)>) {
        let found = self
            .held
            .iter()
            .position(|h| same(&h.values, values.clone()));
        let (key, evicted) = if let Some(i) = found {
            self.held[..=i].rotate_right(1);
            (self.held[0].key, None)
        } else {
            let held = &self.held;
            let key = fresh_name(&mut self.named, |k| held.iter().any(|h| h.key == k));
            let values = values.map(SelectorValue::boxed).collect();
            (key, self.insert(key, values, bound).1)
        };
        (std::mem::replace(&mut self.key, key) != key, evicted)
    }
}

/// The port at index `port` lost its table `table` of the key `key`: its places go from every chain, and the CPU's
/// views whose tuple holds the key at that port go into `evicted` for the engine ([`CpuViews::lost`]).
fn lose(
    lists: &mut [Chain<Neutral>],
    cpu: &mut CpuViews,
    evicted: &mut Vec<TableKey>,
    (port, (table, key)): (usize, (usize, TableKey)),
) {
    for chain in lists {
        chain.drop_table(table);
    }
    cpu.lost(port, key, evicted);
}

/// The next name of the counter `named` that no key in use (`used`) has, wrapping past `u32::MAX`: the ports name
/// their keys and the CPU its views alike.
fn fresh_name(named: &mut u32, used: impl Fn(TableKey) -> bool) -> TableKey {
    loop {
        let key = TableKey::from(*named);
        *named = named.wrapping_add(1);
        if !used(key) {
            return key;
        }
    }
}

/// Whether the values `held` are `values`, one by one, by each value's own `Eq`.
fn same<'a>(
    held: &[Box<dyn SelectorValue>],
    values: impl Iterator<Item = &'a dyn SelectorValue>,
) -> bool {
    let mut n = 0;
    for value in values {
        if !held.get(n).is_some_and(|h| h.same(value)) {
            return false;
        }
        n += 1;
    }
    n == held.len()
}

/// A part a step of the chains is on, as a selector (memory-access.md "Selectors"): the selector's value and the
/// cells it read when last computed. A part whose model has no selector keeps no value: its first computation lists
/// no reader, so it is never stale again.
#[derive(Debug)]
struct Owner {
    part: usize,
    value: Option<Box<dyn SelectorValue>>,
    cells: Vec<CellRef>,
}

/// The engine's views of the CPU's table keys (design-leads.md "Tables and keys"): the CPU's table key is the tuple of
/// its ports' current keys, and the machine names each tuple by one engine key, the tuple of keys
/// [`TableKey::UNSELECTED`] by `UNSELECTED`, the view an engine starts with. A key a CPU port's tables lose evicts
/// every view whose tuple holds it at that port, so a view's tuple holds only keys its ports hold, and the views are
/// bounded as the ports' tables are.
#[derive(Debug, Default)]
struct CpuViews {
    /// The indices in [`Chains`]'s ports of the CPU's ports: the positions of a tuple.
    ports: Vec<usize>,
    /// Each view's tuple and its engine key.
    views: Vec<(Box<[TableKey]>, TableKey)>,
    /// The name the CPU gives its next new view ([`CpuViews::view`]).
    named: u32,
    /// The engine key of the view of the CPU's current table key.
    current: TableKey,
}

impl CpuViews {
    /// The views of the CPU, whose ports are those of `ports` that `is_cpu` names: the first view, of the tuple of
    /// keys `UNSELECTED`.
    fn of(ports: &[(MasterPort, Decode, Tables)]) -> Self {
        let cpu = |(i, (p, ..)): (usize, &(MasterPort, Decode, Tables))| {
            is_cpu(MasterId::from(*p)).then_some(i)
        };
        let ports: Vec<usize> = ports.iter().enumerate().filter_map(cpu).collect();
        let first = vec![TableKey::UNSELECTED; ports.len()].into_boxed_slice();
        Self {
            ports,
            views: vec![(first, TableKey::UNSELECTED)],
            named: 0,
            current: TableKey::UNSELECTED,
        }
    }

    /// The port at index `port` lost its table of `key`: every view whose tuple holds `key` at that port goes, its
    /// engine key into `evicted`. Another master's port has no position in a tuple.
    fn lost(&mut self, port: usize, key: TableKey, evicted: &mut Vec<TableKey>) {
        let Some(at) = self.ports.iter().position(|&p| p == port) else {
            return;
        };
        self.views.retain(|(tuple, view)| {
            let holds = tuple[at] == key;
            if holds {
                evicted.push(*view);
            }
            !holds
        });
    }

    /// The engine key of the view of the tuple of the keys `keys`, named now if the tuple has no view, by a name no
    /// view has and none that waits in `evicted` for the engine ([`fresh_name`]); only a new tuple allocates.
    fn view(
        &mut self,
        keys: impl Iterator<Item = TableKey> + Clone,
        evicted: &[TableKey],
    ) -> TableKey {
        let found = self
            .views
            .iter()
            .find(|(t, _)| t.iter().copied().eq(keys.clone()));
        if let Some((_, view)) = found {
            return *view;
        }
        let views = &self.views;
        let used = |k| views.iter().any(|(_, v)| *v == k) || evicted.contains(&k);
        let view = fresh_name(&mut self.named, used);
        self.views.push((keys.collect(), view));
        view
    }
}

/// The chains of a machine's interconnects, one per list, each master port's decode and tables, and the selectors on
/// their paths.
#[derive(Debug, Default)]
pub(crate) struct Chains {
    lists: Vec<Chain<Neutral>>,
    ports: Vec<(MasterPort, Decode, Tables)>,
    /// The bound of tables per port.
    bound: usize,
    /// The engine's views of the CPU's table keys.
    cpu: CpuViews,
    /// The engine keys of the views evicted since the last hand-over to the engine, which go with its switch
    /// ([`Chains::hand_over`]).
    evicted: Vec<TableKey>,
    /// The engine key of the view of the CPU's table key, if it changed since the last hand-over.
    switch: Option<TableKey>,
    /// The parts the chains' steps are on, as selectors: an owner's index names its selector
    /// (`EntryIndex::Selector`).
    owners: Vec<Owner>,
    /// The owners whose selector is stale: computed at the next [`Chains::reselect`].
    stale: Vec<usize>,
    /// Per owner: whether its value changed in the running [`Chains::reselect`].
    moved: Vec<bool>,
    /// Per list: the owners its steps are on.
    list_owners: Vec<Box<[usize]>>,
    /// Whether an owner's selector read a cell when last computed: derived by [`Chains::reselect`], the one place an
    /// owner's cells change, so [`Chains::unselected`] tests one flag on a machine whose selectors read none.
    reading: bool,
    /// The place the last access that took a table visited, with its port: the one record of the place that served
    /// it or that its walk kept ([`Chains::holding`] asks it first, [`Chains::served`]).
    last: Option<Visited>,
    /// The place index of the CPU's places whose target is a register of a model's window ([`PlaceIndex`]).
    index: PlaceIndex,
    /// The chain whose places that went the index hasn't cleared yet: the chain of the last access that took a
    /// table, whose place store reports them after the access, until its caller settles the index ([`Chains::settle`]).
    unsettled: Option<usize>,
    /// The CPU's accesses the index served, for the tests: a hit whose call doesn't serve takes the full path and
    /// counts nothing (`System::place_hit`).
    #[cfg(test)]
    pub(crate) shortcut_hits: u64,
    /// The accesses that took a table of a chain ([`Chains::access`]), for the tests: an access the index serves
    /// takes none.
    #[cfg(test)]
    pub(crate) walks: u64,
}

/// The place an access that took a table visited ([`Chains::access`]): the index of the access's port, the place's id,
/// and whether the place served the access (else the access's walk kept it).
#[derive(Clone, Copy, Debug)]
struct Visited {
    port: usize,
    place: PlaceId,
    served: bool,
}

impl Chains {
    /// The chains of the lists of `paths`, their parts, ports, and targets as `resolve` names them, and where each
    /// master port leads.
    ///
    /// # Errors
    /// [`BuildError::Unmapped`] for a list whose target answers no access; [`BuildError::SelectorOnItsOwnList`] for a
    /// selector's owner that is a step and the target of one list; [`BuildError::TooManyChains`] for more
    /// lists than a place's id can name.
    pub(crate) fn new(paths: &Paths, resolve: &impl Resolve) -> Result<(Self, Leads), BuildError> {
        let chain = |list: &List| {
            let owner = list.target().id();
            if resolve.selects(owner) && (list.steps().iter()).any(|s| s.part() == owner) {
                return Err(BuildError::SelectorOnItsOwnList(list.name().to_owned()));
            }
            let steps = list.steps().iter().map(|s| s.on(resolve.part(s.part())));
            let target = (resolve.target(list.target().id()))
                .ok_or_else(|| BuildError::Unmapped(list.name().to_owned()))?;
            let led = (target, list.base(), list.steps().is_empty());
            Ok((Chain::new(steps.collect(), target, list.base()), led))
        };
        let built: Vec<_> = paths.lists().iter().map(chain).collect::<Result<_, _>>()?;
        let (lists, led): (Vec<_>, Vec<_>) = built.into_iter().unzip();
        let leads = Leads::of(&led, paths.ports(), resolve);
        let port = |p: &MasterRef| resolve.port(p.part(), p.index());
        let ports = paths.ports().iter().map(|(p, d)| (port(p), d.clone()));
        Self::of(lists, ports.collect(), TABLES).map(|chains| (chains, leads))
    }

    /// The chains `lists`, one per list, with the decodes `ports` and `bound` tables per port, no place yet. Every
    /// part a step is on is an owner, numbered by [`Chains::owners`], which the machine makes stale at once, so the
    /// first [`Chains::reselect`] finds whether it's a selector; a port's selectors are the owners on the lists its
    /// decode leads to.
    ///
    /// # Errors
    /// [`BuildError::TooManyChains`] for more lists than a place's id can name ([`CHAINS`]).
    fn of(
        lists: Vec<Chain<Neutral>>,
        ports: Vec<(MasterPort, Decode)>,
        bound: usize,
    ) -> Result<Self, BuildError> {
        if lists.len() > CHAINS {
            let count = lists.len();
            return Err(BuildError::TooManyChains { count, max: CHAINS });
        }
        let mut stepped: Vec<usize> = lists.iter().flat_map(Chain::parts).collect();
        stepped.sort_unstable();
        stepped.dedup();
        // The index of a part among the sorted parts, every step's part among them.
        let owner = |part: &usize| stepped.partition_point(|p| p < part);
        let selectors = |decode: &Decode| {
            let mut on: Vec<usize> = (decode.iter())
                .flat_map(|(_, list)| lists[*list].parts().map(|part| owner(&part)))
                .collect();
            on.sort_unstable();
            on.dedup();
            on.into_boxed_slice()
        };
        let tables = |(i, (port, decode)): (usize, (MasterPort, Decode))| {
            let tables = Tables::new(i * bound, bound, selectors(&decode));
            (port, decode, tables)
        };
        let ports: Vec<_> = ports.into_iter().enumerate().map(tables).collect();
        let list_owners = (lists.iter())
            .map(|list| {
                let mut on: Vec<usize> = list.parts().map(|part| owner(&part)).collect();
                on.sort_unstable();
                on.dedup();
                on.into_boxed_slice()
            })
            .collect();
        let owners = (stepped.iter())
            .map(|&part| Owner {
                part,
                value: None,
                cells: Vec::new(),
            })
            .collect();
        let slots = lists.len() * usize::from(PLACES);
        Ok(Self {
            lists,
            cpu: CpuViews::of(&ports),
            ports,
            bound,
            evicted: Vec::new(),
            switch: None,
            stale: Vec::new(),
            moved: vec![false; stepped.len()],
            owners,
            list_owners,
            reading: false,
            last: None,
            index: PlaceIndex::new(slots),
            unsettled: None,
            #[cfg(test)]
            shortcut_hits: 0,
            #[cfg(test)]
            walks: 0,
        })
    }

    /// Counts an access the index served (`shortcut_hits`, the tests' count; nothing outside the tests). One call in
    /// every build, so the code of `System::place_hit` is the same with the tests' count and without it.
    #[inline]
    #[cfg_attr(
        not(test),
        expect(
            clippy::unused_self,
            reason = "the tests' count only: outside the tests the call is empty"
        )
    )]
    pub(crate) fn count_hit(&mut self) {
        #[cfg(test)]
        let () = self.shortcut_hits += 1;
    }

    /// The place and the resolved target of the CPU's access of `key` (address, width, direction) at its entry number
    /// `index`, if the index has the key armed. No entry names a place that went: the one access that takes a table,
    /// `access_chains_on`, settles the index at its end ([`Chains::settle`]), and every other drop settles at once.
    #[inline]
    pub(crate) fn shortcut(&mut self, key: (u64, u8)) -> Option<(&PlaceId, &ShortTarget)> {
        self.index.hit(key)
    }

    /// The stage of the index's entry `index` where it names the place `place` for `key` already, armed or a
    /// candidate; `None` where it names another key or place. An entry of a place that went in the last access may
    /// still be there until [`Chains::settle`]; its id names no live place.
    pub(crate) fn indexed(&self, key: (u64, u8), place: PlaceId) -> Option<Stage> {
        self.index.indexed(key, place)
    }

    /// The live place `place` serves the CPU's accesses of `key` at entry number `index` whose bits `mask` are the
    /// key's, as `fill`: a candidate, or armed with its target. The entry's former place, live after the settle, gets the hits
    /// of that entry (`Chain::reference`).
    pub(crate) fn keep_shortcut(&mut self, key: (u64, u8), mask: u64, place: PlaceId, fill: Fill) {
        self.settle();
        if let Some(hot) = self.index.keep(key, mask, place, fill) {
            self.lists[usize::from(hot.chain())].reference(hot);
        }
    }

    /// The fills of the place index so far, for the tests.
    #[cfg(test)]
    pub(crate) const fn index_fills(&self) -> u64 {
        self.index.fills
    }

    /// The index clears the entries of the places of the last access's chain that went in it.
    pub(crate) fn settle(&mut self) {
        if let Some(chain) = self.unsettled.take() {
            self.went(chain);
        }
    }

    /// The index clears the entries of the places of chain `chain` that went.
    fn went(&mut self, chain: usize) {
        let went = self.lists[chain].take_went();
        self.index.went(chain, went);
    }

    /// The place `id`, if it's still in its slot: an id these chains' place stores gave.
    pub(crate) fn place_by_id(&self, id: PlaceId) -> Option<&Place<Neutral>> {
        self.lists[usize::from(id.chain())].place(id)
    }

    /// The number of the slots of the chains' place stores: each place's [`PlaceId::slot_index`] is below it.
    pub(crate) fn slots(&self) -> usize {
        self.lists.len() * usize::from(PLACES)
    }

    /// The number of the owners, the parts a step is on: the selectors are numbered below it.
    pub(crate) fn owners(&self) -> u32 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "an owner per part a step is on, and the parts are a machine's slots, far below `u32::MAX`"
        )]
        let owners = self.owners.len() as u32;
        owners
    }

    /// The selector `id`, an owner's (below [`Chains::owners`]), is stale (a cell it read changed): the next
    /// [`Chains::reselect`] computes it again. The ids come from the cache's list of stale selectors, each once.
    pub(crate) fn stale(&mut self, id: u32) {
        self.stale.push(id as usize);
    }

    /// Computes each stale selector again, `compute` of its index, its part, its kept value, and the cells it reads
    /// (whether its value changed; never for a part whose model has no selector), and gives each master port whose
    /// selectors' values changed the key of their values ([`Tables::select`]), whose table it takes at once: a lost
    /// table's places go, and the engine views of a CPU port's lost key wait for the engine. A CPU port's change
    /// switches the CPU's view to the view of the tuple of its ports' keys at the next hand-over
    /// ([`Chains::hand_over`]). The steps under a selector's owner don't record the cells the selector reads
    /// ([`Chains::unselected`]), so a switch back to a known key finds its table as it was. A port's new key
    /// empties the place index ([`Chains::switched`]).
    pub(crate) fn reselect(
        &mut self,
        mut compute: impl FnMut(
            u32,
            usize,
            &mut Option<Box<dyn SelectorValue>>,
            &mut Vec<CellRef>,
        ) -> bool,
    ) {
        let Self {
            lists,
            owners,
            stale,
            moved,
            ports,
            bound,
            cpu,
            evicted,
            switch,
            reading,
            ..
        } = self;
        for id in stale.drain(..) {
            let owner = &mut owners[id];
            #[expect(
                clippy::cast_possible_truncation,
                reason = "an owner per part, and the parts are a machine's slots, far below `u32::MAX`"
            )]
            let changed = compute(id as u32, owner.part, &mut owner.value, &mut owner.cells);
            moved[id] = changed;
        }
        *reading = owners.iter().any(|o| !o.cells.is_empty());
        let mut cpu_moved = false;
        let mut switched = false;
        for (p, (.., tables)) in ports.iter_mut().enumerate() {
            if !tables.selectors.iter().any(|&s| moved[s]) {
                continue;
            }
            let selectors = std::mem::take(&mut tables.selectors);
            let values = (selectors.iter()).filter_map(|&s| owners[s].value.as_deref());
            let (changed, lost) = tables.select(values, *bound);
            tables.selectors = selectors;
            switched |= changed;
            if let Some(lost) = lost {
                lose(lists, cpu, evicted, (p, lost));
            }
            cpu_moved |= changed && cpu.ports.contains(&p);
        }
        moved.fill(false);
        if cpu_moved {
            // A CPU port's new key is a new tuple of the ports' keys, so its view isn't the current one.
            let at = std::mem::take(&mut cpu.ports);
            let view = cpu.view(at.iter().map(|&p| ports[p].2.key), evicted);
            cpu.ports = at;
            cpu.current = view;
            *switch = Some(view);
        }
        if switched {
            self.switched();
        }
    }

    /// The reads `reads` of an access of the master port `on` to `addr` without the cells that the selectors whose
    /// owners are steps on the access's list read: the key stands for them (memory-access.md "Selectors": the steps
    /// under the owner). The reads on a list the owner is no step on, a target's rule reads among them, stay.
    pub(crate) fn unselected(&self, on: MasterPort, addr: u32, reads: &mut Vec<CellRef>) {
        if !self.reading {
            return;
        }
        // Only a port with a selector that read a cell has cells to strip: the others skip the decode.
        let selects =
            |tables: &Tables| (tables.selectors.iter()).any(|&s| !self.owners[s].cells.is_empty());
        let ports = (self.ports.iter()).filter(|(p, _, tables)| *p == on && selects(tables));
        let chains = ports.filter_map(|(_, ranges, _)| decode(ranges, addr));
        for &s in chains.flat_map(|(_, chain)| self.list_owners[chain].iter()) {
            let cells = &self.owners[s].cells;
            if !cells.is_empty() {
                reads.retain(|read| !cells.contains(read));
            }
        }
    }

    /// The engine key of the view of the CPU's table key, which the CPU's accesses through the chains take.
    pub(crate) const fn cpu_view(&self) -> TableKey {
        self.cpu.current
    }

    /// Where `req` went on the models of `parts`, on the list of the master port `on`: the port that issued it
    /// (`req.master()`), or for a debug access the core's port by the core's port rule
    /// ([`Debugger`](crate::probe::Debugger)). The chain the port decodes the address to answers it in the port's
    /// table, or a step's latency pauses it ([`Chains::resume`]); an address the port doesn't decode gets the
    /// default slave's error answer. With it, the place the access kept, if it kept one: its id and the cells its
    /// walk read. The access is at `at`, the master's instant: a place goes at its expiry ([`Chain::access`]).
    ///
    /// An access another port issued than `on` (a debug access) uses no table: it neither keeps a place nor is
    /// served from one, and it calls every step of the chain ([`Chain::call_unkept`]), since a place isn't keyed by
    /// the master, so a step that decides on `req.master()` answers each master its own.
    ///
    /// The access takes the port's table of the port's key ([`Tables::table`]): a selector's new key took its table
    /// at once, and the places of the table it evicted went ([`Chains::reselect`]).
    pub(crate) fn access<P: Parts<Neutral>>(
        &mut self,
        parts: &mut P,
        on: MasterPort,
        (req, at): (&Request<Neutral>, Instant),
    ) -> (Went<Neutral>, Option<Kept<'_>>) {
        self.last = None;
        let unmapped = || (Went::Answered(Reply::err(BusError::Unmapped)), None);
        let Some(port) = self.ports.iter().position(|(p, ..)| *p == on) else {
            return unmapped();
        };
        let Some((output, chain)) = decode(&self.ports[port].1, req.addr()) else {
            return unmapped();
        };
        if req.master() != on {
            return (self.lists[chain].call_unkept(parts, chain, req), None);
        }
        self.settle();
        #[cfg(test)]
        let () = self.walks += 1;
        let table = self.ports[port].2.table();
        // The access may evict a place or find one past its expiry: the index clears their entries before its next
        // use.
        self.unsettled = Some(chain);
        // Only a full store evicts: it takes the places the index served first, which count as used
        // (`Chain::reference`); a hit itself only notes itself in its entry.
        let list = &mut self.lists[chain];
        if list.is_full() {
            self.index.take_hits(chain, |place| list.reference(place));
        }
        let (went, visit) = list.access(parts, (chain, table), (req, at), output);
        self.last = match visit {
            Visit::Served(place) => Some(Visited {
                port,
                place,
                served: true,
            }),
            Visit::Kept(place, _) => Some(Visited {
                port,
                place,
                served: false,
            }),
            Visit::Walked => None,
        };
        (went, visit.kept())
    }

    /// The id of the place that served the last access that took a table; `None` after an access a walk answered: the
    /// index takes a place from its second access on, so a place that goes after one access costs no entry
    /// ([`machine::learn_shortcut`]).
    pub(crate) fn served(&self) -> Option<PlaceId> {
        (self.last).and_then(|last| last.served.then_some(last.place))
    }

    /// Hands the engine of `mem` what changed in its views since the last hand-over: the view of the CPU's new table
    /// key, which it switches to (`sim_engine::Engine::switch_table`), then the views evicted since, which it drops with
    /// their blocks (`sim_engine::Engine::evict_table`); the machine's views of the cache follow in the same order
    /// ([`Cache::follow`]). Whether there was anything to hand over. A view goes only with a switch: a CPU port loses
    /// a key only to a new key, which changes the CPU's view ([`Chains::reselect`]).
    #[inline]
    pub(crate) fn hand_over(&mut self, cache: &mut Cache, mem: &mut dyn GuestMem) -> bool {
        let Some(view) = self.switch.take() else {
            return false;
        };
        self.hand_over_changes(view, cache, mem);
        true
    }

    /// [`Chains::hand_over`] of the switch to `view`. Out of line: it is rare.
    #[cold]
    #[inline(never)]
    fn hand_over_changes(&mut self, view: TableKey, cache: &mut Cache, mem: &mut dyn GuestMem) {
        mem.switch_table(view);
        cache.queue(ViewChange::Switch(view));
        for key in self.evicted.drain(..) {
            mem.evict_table(key);
            cache.queue(ViewChange::Evict(key));
        }
    }

    /// The rest of `paused`, an access a step's latency paused, on the models of `parts` at the latency's end, on
    /// the chain it paused on ([`Chain::resume`]).
    pub(crate) fn resume<P: Parts<Neutral>>(
        &mut self,
        parts: &mut P,
        paused: Paused<Neutral>,
    ) -> Went<Neutral> {
        let chain = paused.chain();
        let went = self.lists[chain].resume(parts, paused);
        self.went(chain);
        went
    }

    /// Whether `paused`, an access read back from a snapshot, can resume: its chain is one of these, and it fits it
    /// ([`Chain::fits`]).
    pub(crate) fn fits(&self, paused: &Paused<Neutral>) -> bool {
        (self.lists.get(paused.chain())).is_some_and(|chain| chain.fits(paused))
    }

    /// The place that serves `req`, an access on the list of the master port `on`, in the port's table of its key:
    /// the one an access like it just kept or was served from; `None` where the access walks (no place holds it) and
    /// where the port doesn't decode its address. It changes nothing: no table becomes the most recently used, and no
    /// place goes at its expiry.
    pub(crate) fn holding(
        &self,
        on: MasterPort,
        req: &Request<Neutral>,
    ) -> Option<&Place<Neutral>> {
        // The place the last access of `on` was served by or kept, by its id, without a search, where it is still in
        // its slot and holds the access asked about: the learners of the CPU's access ask right after it.
        if let Some(last) = self.last
            && self.ports[last.port].0 == on
            && let Some(place) = self.place_by_id(last.place)
            && place.holds(req)
        {
            return Some(place);
        }
        // One port and one table at most: an iterator, so a port or a table that isn't there just finds no place.
        let ports = self.ports.iter().filter(|(p, ..)| *p == on);
        let mut places = ports.flat_map(|(_, ranges, tables)| {
            let chain = decode(ranges, req.addr()).map(|(_, chain)| &self.lists[chain]);
            let held = tables.held.iter().filter(|h| h.key == tables.key);
            chain
                .into_iter()
                .flat_map(move |chain| held.clone().flat_map(|h| chain.places(h.table)))
        });
        places.find(|place| place.holds(req))
    }

    /// The place `id` goes, if it's still in its slot: the id of a place that went drops nothing ([`PlaceId`]).
    pub(crate) fn drop_place(&mut self, id: PlaceId) {
        self.drop_marked(Marked::Place(id));
    }

    /// What a flip marked stale goes, in the chain its id names (exactly: `chain-ids-fit`): the place, if it's still in
    /// its slot, or the slot's place, whatever its generation, which drops at most a live place that walks again.
    pub(crate) fn drop_marked(&mut self, marked: Marked) {
        let (Marked::Place(id) | Marked::Slot(id)) = marked;
        let k = usize::from(id.chain());
        let chain = &mut self.lists[k];
        match marked {
            Marked::Place(id) => chain.drop_place(id),
            Marked::Slot(id) => chain.drop_slot(id),
        }
        self.went(k);
    }

    /// Every place of every chain goes (a restore): the ids of the places that went name nothing, so their marks and
    /// their reader entries drop nothing.
    pub(crate) fn clear(&mut self) {
        for chain in &mut self.lists {
            chain.clear();
        }
        self.empty_index();
    }

    /// A port's key changed ([`Chains::reselect`]): the last access's table may no longer be its port's, nor the place
    /// that served it a place of its port's table, nor the index's places, which a key of another table keeps live, so
    /// the index empties ([`Chains::empty_index`]) and takes no entry from the access that switched. Those places stay
    /// live, so their hits go to their stores first (`Chain::reference`). Every noted entry names a live place: an
    /// indexed place has no expiry, a full store takes the hits before the access that may evict, a marked place's
    /// drop settles at once, and a table the switch lost is none of the current ones, so the index names none of its
    /// places.
    fn switched(&mut self) {
        self.last = None;
        self.unindexed();
    }

    /// A tap was armed: the index empties, and no entry fills while a tap is armed
    /// ([`machine::learn_shortcut`]), so the CPU's hit needs no test of the Watch and every access a tap may want
    /// takes the full path, behind which the Watch sees it. The places stay live: their hits go to their stores first.
    pub(crate) fn tap_armed(&mut self) {
        self.unindexed();
    }

    /// The index empties while its places stay live: their hits go to their stores first (`Chain::reference`).
    fn unindexed(&mut self) {
        for (k, list) in self.lists.iter_mut().enumerate() {
            self.index.take_hits(k, |place| list.reference(place));
        }
        self.empty_index();
    }

    /// The index has no entry, and no chain reports a place that went before now: the places of every chain go, or
    /// the places the index named may be live under another key.
    fn empty_index(&mut self) {
        for chain in &mut self.lists {
            chain.take_went();
        }
        self.unsettled = None;
        self.index.clear();
    }
}

/// Where each master port an interconnect attaches leads, apart from the chains and their places: per output of
/// its decode, the target of the output's list, the address of the target's offset 0, and whether the list has no
/// step. The build derives it from the interconnects' lists with the chains ([`Chains::new`]), and it never changes, so a
/// master reaches it while a walk has the chains (a deferred writer's grants and its own beats, `host.rs`).
#[derive(Debug, Default)]
pub(crate) struct Leads {
    ports: Vec<(MasterPort, Vec<Lead>)>,
}

#[cfg(test)]
thread_local! {
    /// The compares of an output's first address with an address that [`Leads::lead_of`] made on this thread, for
    /// the tests.
    pub(crate) static LEAD_COMPARES: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// Where an output of a master port's decode leads ([`Leads`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Lead {
    /// The index of the list's target.
    pub(crate) target: usize,
    /// The address of the target's offset 0.
    pub(crate) base: u32,
    /// The output's first address and its size.
    pub(crate) output: (u32, u32),
    /// The list has no step: an access answers at the target, after its Reconcile step.
    pub(crate) plain: bool,
}

impl Leads {
    /// Whether an interconnect attaches the master port `port`.
    pub(crate) fn attached(&self, port: MasterPort) -> bool {
        self.ports.iter().any(|(p, _)| *p == port)
    }

    /// Where the output of the decode of the master port `port` that holds `addr` leads; `None` for a port no
    /// interconnect attaches and an address its decode doesn't hold (the default slave's).
    ///
    /// A port's outputs are sorted by address and don't overlap (the build's decode), so the output is a binary
    /// search of that one port's.
    pub(crate) fn lead_of(&self, port: MasterPort, addr: u32) -> Option<Lead> {
        let (_, outputs) = self.ports.iter().find(|(p, _)| *p == port)?;
        let after = outputs.partition_point(|lead| {
            #[cfg(test)]
            LEAD_COMPARES.with(|n| n.set(n.get() + 1));
            lead.output.0 <= addr
        });
        let lead = outputs[after.checked_sub(1)?];
        let (start, size) = lead.output;
        (addr.wrapping_sub(start) < size).then_some(lead)
    }

    /// Every output of every master port of slot `slot` an interconnect attaches, with its port.
    pub(crate) fn outputs_of_slot(
        &self,
        slot: u32,
    ) -> impl Iterator<Item = (MasterPort, Lead)> + '_ {
        let of_slot = move |(p, _): &&(MasterPort, Vec<Lead>)| MasterId::from(*p).index() == slot;
        let ports = self.ports.iter().filter(of_slot);
        ports.flat_map(|(p, outputs)| outputs.iter().map(move |lead| (*p, *lead)))
    }

    /// Where the `len` bytes from `addr` lead on every master port of slot `slot` an interconnect attaches, if they
    /// all lead them, each through the output that holds all of them, to the same target through a list with no
    /// step; `None` otherwise, and for a slot without an attached port.
    pub(crate) fn plain_of(&self, slot: u32, addr: u32, len: u32) -> Option<Lead> {
        let end = u64::from(addr) + u64::from(len);
        let holds = |lead: &&Lead| {
            let (start, size) = lead.output;
            start <= addr && end <= u64::from(start) + u64::from(size)
        };
        let of_slot = |(p, _): &&(MasterPort, Vec<Lead>)| MasterId::from(*p).index() == slot;
        let mut leads =
            (self.ports.iter().filter(of_slot)).map(|(_, outputs)| outputs.iter().find(holds));
        let first = leads.next().flatten().copied()?;
        (first.plain && leads.all(|lead| lead == Some(&first))).then_some(first)
    }

    /// Where the master ports of `ports` lead, each output to its list in `lists` (its target, the address of the
    /// target's offset 0, and whether it has no step), the ports as `resolve` names them.
    fn of(
        lists: &[(usize, u32, bool)],
        ports: &[(MasterRef, Decode)],
        resolve: &impl Resolve,
    ) -> Self {
        let outputs = |decode: &Decode| {
            let output = |(r, list): &(Range<u32>, usize)| {
                let (target, base, plain) = lists[*list];
                let output = (r.start, r.end - r.start);
                Lead {
                    target,
                    base,
                    output,
                    plain,
                }
            };
            decode.iter().map(output).collect()
        };
        let port = |(p, decode): &(MasterRef, Decode)| {
            (resolve.port(p.part(), p.index()), outputs(decode))
        };
        Self {
            ports: ports.iter().map(port).collect(),
        }
    }
}

/// The output range and the chain `ranges`, a master port's decode, decodes `addr` to, if any.
fn decode(ranges: &Decode, addr: u32) -> Option<(Range<u32>, usize)> {
    let (range, chain) = ranges.iter().find(|(r, _)| r.contains(&addr))?;
    Some((range.clone(), *chain))
}

#[cfg(test)]
#[path = "path_tests.rs"]
mod tests;

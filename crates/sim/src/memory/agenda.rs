//! The agenda of a chip (specs/architecture/agenda.md, "Concepts"): one slot per model of
//! [`Chip::MODELS`](super::Chip::MODELS) and, after them, one per master of [`Chip::MASTERS`](super::Chip::MASTERS),
//! the instant of its next wake-up, in a tournament tree allocated once, whose root is the head, the earliest slot; the
//! end of the core's run, whether a slot lies before it, and whether an operation ended the run; and what the
//! interceptors' catch-ups need: their ranges, the route's table with the marks, and the turn.

use super::Hull;
use super::intercept::{AddressRange, Ranges};
use super::table::Table;
use crate::time::{AccessInstant, Instant};

/// The earlier of two slots, an empty one later than every instant.
#[inline]
const fn earlier(a: Option<Instant>, b: Option<Instant>) -> Option<Instant> {
    match (a, b) {
        (Some(a), Some(b)) => Some(if a.as_ps() <= b.as_ps() { a } else { b }),
        (Some(a), None) => Some(a),
        (None, b) => b,
    }
}

/// Whether the slot `slot` lies at or before `t`: an empty one never does.
#[inline]
pub(super) const fn due(slot: Option<Instant>, t: Instant) -> bool {
    match slot {
        Some(slot) => slot.as_ps() <= t.as_ps(),
        None => false,
    }
}

/// Sets the node `node` of `nodes` to `at`; nothing past them, where no walk reaches.
fn put(nodes: &mut [Option<Instant>], node: usize, at: Option<Instant>) {
    if let Some(held) = nodes.get_mut(node) {
        *held = at;
    }
}

/// The slots of a chip's models and masters, to read and set; a model here is either: the agenda's tree, node 1 the
/// root, node `k`'s children `2k` and `2k + 1`, the slot of model `m` the leaf `width + m`, each inner node the earlier
/// of its children. Every node lies in the tree, whose length is twice the leaves' width, a power of two, so that no
/// walk leaves it.
#[derive(Debug)]
pub(super) struct Slots<'a> {
    agenda: &'a mut Agenda,
}

impl Slots<'_> {
    /// The ranges of the chip's interceptors.
    pub(super) const fn ranges(&self) -> &Ranges {
        &self.agenda.ranges
    }

    /// The ranges, and the table whose marks follow from them, to change both.
    pub(super) const fn ranges_mut(&mut self) -> (&mut Ranges, &mut Table) {
        (&mut self.agenda.ranges, &mut self.agenda.table)
    }

    /// The range `range` was set: the core's run ends at the boundary after its instruction, as where a slot moved before
    /// its end ([`Agenda::moved`]), since the next run's limits keep the generated code below it; and where its reads
    /// call, it is one of the [`Agenda::outputs`].
    pub(super) fn note(&mut self, range: AddressRange) {
        self.agenda.moved = true;
        if range.read {
            let (lo, hi) = (range.start, range.end);
            self.agenda.outputs = self.agenda.outputs.join(Hull { lo, hi });
        }
    }

    /// [`Place::plain`](super::intercept::Place::plain) of `range` for the master whose slot is `slot`, in the target of
    /// its first address: none where the master has no interceptor.
    pub(super) fn plain(&self, slot: usize, range: AddressRange) -> Option<AddressRange> {
        let table = &self.agenda.table;
        let places = table.places()?;
        let first = u32::try_from(range.start).ok();
        let first = first.filter(|_| table.intercepts(slot))?;
        places.at(table, first)?.plain(range)
    }

    /// The slot of model `model`.
    #[inline]
    pub(super) fn get(&self, model: usize) -> Option<Instant> {
        let nodes = &self.agenda.nodes;
        nodes.get(nodes.len() / 2 + model).copied().flatten()
    }

    /// Empties the slot of model `model` alone: the nodes over it stay as they were until it is set, before anything
    /// reads the head.
    #[inline]
    pub(super) fn empty(&mut self, model: usize) {
        let nodes = &mut self.agenda.nodes;
        put(nodes, nodes.len() / 2 + model, None);
    }

    /// Sets the slot of model `model` to `at`, and walks its leaf to the root; a slot set before the end of the run
    /// lies before it from then on ([`Agenda::moved`], which [`Slots::note`] sets too).
    #[inline]
    pub(super) fn set(&mut self, model: usize, at: Option<Instant>) {
        let agenda = &mut *self.agenda;
        agenda.moved |= at.is_some_and(|at| at < agenda.end);
        let nodes = &mut agenda.nodes;
        let mut node = nodes.len() / 2 + model;
        put(nodes, node, at);
        // #[gamma::skip(relational.gt_to_ge, reason = "node 0, which no walk reads")]
        // #[gamma::skip(literal.int_decrement, reason = "node 0, which no walk reads")]
        while node > 1 {
            let left = node & !1;
            let pair = nodes
                .get(left..left + 2)
                .and_then(|pair| earlier(pair[0], pair[1]));
            node /= 2;
            put(nodes, node, pair);
        }
    }
}

/// The agenda of a chip: its models' and masters' slots, the end of the core's next run, whether a slot lies before it,
/// and whether an operation ended the run; beside them, since every leaf and every view with a slot reaches it, the
/// route and what the interceptors configured.
pub(super) struct Agenda {
    /// The tree of [`Slots`]: twice the leaves' width, the smallest power of two that holds every model, at least 1.
    nodes: Box<[Option<Instant>]>,
    /// The end of the core's run: an operation that moves a slot before it, or sets a range of an interceptor, ends the
    /// run.
    end: Instant,
    /// Whether the run ends at the boundary after the access that runs: a slot may lie before the end, or an interceptor
    /// set a range ([`Slots::note`]). Set where either happened since the end was set, so that an access tests it, one
    /// load, before it compares the head with its instant ([`Agenda::head`]); a slot set and emptied again leaves it set,
    /// which ends the run early at worst.
    pub(super) moved: bool,
    /// Whether an operation ended the core's run since the last end was set or taken.
    pub(super) ended: bool,
    /// The route: the page table of the chip's windows, with the marks of the ranges.
    pub(super) table: Table,
    /// The ranges of the chip's interceptors.
    pub(super) ranges: Ranges,
    /// The turn: the latest instant at which something woke or an access came while a range stood, and the last slot
    /// that woke at it, past every slot where all have ([`Agenda::complete`]).
    turn: (Instant, usize),
    /// The slot of the master whose wake-up runs, on a chip that lists an interceptor: nothing calls its catch-up,
    /// since it was caught up before, and may be in the middle of a unit.
    waking: Option<usize>,
    /// The hull of the ranges set whose reads call since the engine last took it: what a transfer writes, so that what
    /// was translated from it goes ([`Bus::take_outputs`](super::Bus::take_outputs)).
    pub(super) outputs: Hull,
    /// The hull of what the catch-ups stored since then.
    pub(super) late: Hull,
}

/// A clone builds a table of its own where the original has ranges, from them: no table is copied.
impl Clone for Agenda {
    fn clone(&self) -> Self {
        let mut table = self.table.unmarked();
        self.ranges.mark(&mut table);
        Self {
            nodes: self.nodes.clone(),
            end: self.end,
            moved: self.moved,
            ended: self.ended,
            table,
            ranges: self.ranges.clone(),
            turn: self.turn,
            waking: self.waking,
            outputs: self.outputs,
            late: self.late,
        }
    }
}

/// By hand: the table left out, whose marks follow from the ranges.
impl core::fmt::Debug for Agenda {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Agenda")
            .field("nodes", &self.nodes)
            .field("end", &self.end)
            .field("moved", &self.moved)
            .field("ended", &self.ended)
            .field("ranges", &self.ranges)
            .field("turn", &self.turn)
            .field("waking", &self.waking)
            .finish_non_exhaustive()
    }
}

impl Agenda {
    /// The agenda of `models` models on the route `table`, every slot empty, the end of the run the last instant.
    pub(super) fn new(models: usize, table: Table) -> Self {
        let width = models.next_power_of_two();
        Self {
            nodes: vec![None; 2 * width].into_boxed_slice(),
            end: Instant::MAX,
            moved: false,
            ended: false,
            table,
            ranges: Ranges::default(),
            turn: (Instant::from_ps(0), 0),
            waking: None,
            outputs: Hull::EMPTY,
            late: Hull::EMPTY,
        }
    }

    /// The slot `slot` wakes at `at`: the slots up to it have had their turn there.
    #[inline]
    pub(super) fn wakes_at(&mut self, at: Instant, slot: usize) {
        self.turn = self.turn.max((at, slot));
    }

    /// An access comes at `at`, after every wake-up there: each slot has had its turn.
    #[inline]
    pub(super) fn complete(&mut self, at: Instant) {
        self.wakes_at(at, usize::MAX);
    }

    /// [`Agenda::wakes_at`] while a range stands, on a chip that lists an interceptor, `intercepts`, a constant of the
    /// caller's, as in the next two: on every other all three are nothing. Not generic over the chip, so that one
    /// instance takes every arm.
    #[inline]
    pub(super) fn woken_at(&mut self, intercepts: bool, at: Instant, slot: usize) {
        if intercepts && self.ranges.stand() {
            self.wakes_at(at, slot);
        }
    }

    /// [`Agenda::complete`] at an access's instant, which is computed only while a range stands.
    #[inline]
    pub(super) fn accessed_at(&mut self, intercepts: bool, at: AccessInstant<'_>) {
        if intercepts && self.ranges.stand() {
            self.complete(at.into());
        }
    }

    /// The wake-up of the master whose slot is `slot` starts, or, for none, ends.
    #[inline]
    pub(super) fn wake_of(&mut self, intercepts: bool, slot: Option<usize>) {
        if intercepts {
            self.waking = slot;
        }
    }

    /// Whether the wake-up of the master whose slot is `slot` runs.
    #[inline]
    pub(super) fn is_waking(&self, slot: usize) -> bool {
        self.waking == Some(slot)
    }

    /// How far the master whose slot is `slot` is caught up for something that acts at `at`: through `at` where it has
    /// had its turn there; else up to before it, since the act comes before its units at `at`.
    pub(super) fn through(&self, slot: usize, at: Instant) -> Instant {
        if self.turn >= (at, slot) {
            at
        } else {
            Instant::from_ps(at.as_ps().saturating_sub(1))
        }
    }

    /// The head: the earliest slot; `None` where every slot is empty.
    #[inline]
    pub(super) fn head(&self) -> Option<Instant> {
        self.nodes.get(1).copied().flatten()
    }

    /// The slots, to read and set.
    #[inline]
    pub(super) const fn slots(&mut self) -> Slots<'_> {
        Slots { agenda: self }
    }

    /// Sets the end of the run, and clears the end an operation reported: a slot lies before it where the head does.
    pub(super) fn end_at(&mut self, end: Instant) {
        self.end = end;
        self.moved = self.head().is_some_and(|head| head < end);
        self.ended = false;
    }

    /// The first model in the list whose slot is `at`, by a walk from the root: the left child where it holds `at`.
    pub(super) fn first_at(&self, at: Instant) -> Option<usize> {
        let width = self.nodes.len() / 2;
        // #[gamma::skip(literal.int_decrement, reason = "node 0, which no walk reads: the descent from it goes to node 1")]
        let mut node = 1;
        while node < width {
            let left = 2 * node;
            node = if self.nodes.get(left).copied().flatten() == Some(at) {
                left
            } else {
                left + 1
            };
        }
        (self.nodes.get(node).copied().flatten() == Some(at)).then_some(node - width)
    }

    /// The first model in the list due at the head, where the head lies at or before `through`, and the head.
    #[inline]
    pub(super) fn first_through(&self, through: Instant) -> Option<(usize, Instant)> {
        let at = self.head().filter(|&head| head <= through)?;
        self.first_at(at).map(|model| (model, at))
    }

    /// Whether the slots are `other`'s.
    pub(super) fn slots_eq(&self, other: &Self) -> bool {
        self.nodes == other.nodes
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Chip, Target};
    use super::{Agenda, Table, due, earlier, put};
    use crate::time::Instant;

    /// A chip of no target, whose table the agendas take.
    struct Nothing;

    impl Chip for Nothing {
        type State = ();
        const TARGETS: &'static [Target<()>] = &[];
    }

    /// Its table.
    fn table() -> Table {
        Table::of::<Nothing>()
    }

    #[expect(
        clippy::unnecessary_wraps,
        reason = "a slot, an Option, of the instant `ps`"
    )]
    const fn ps(ps: u64) -> Option<Instant> {
        Some(Instant::from_ps(ps))
    }

    /// Setting the end of the run clears the end an operation reported; two agendas are equal where their slots are.
    #[test]
    fn the_end_clears_the_reported_end_and_slots_compare() {
        let mut agenda = Agenda::new(2, table());
        agenda.ended = true;
        agenda.end_at(Instant::from_ps(100));
        assert!(!agenda.ended);
        let other = agenda.clone();
        assert!(agenda.slots_eq(&other));
        agenda.slots().set(1, ps(50));
        assert!(!agenda.slots_eq(&other));
    }

    /// The head is the earliest slot through every set, earlier and later, of each of 5 models, and the first model at
    /// an instant is the lowest of those whose slot it is.
    #[test]
    fn the_head_is_the_earliest_slot_and_the_first_at_an_instant_the_lowest() {
        let mut agenda = Agenda::new(5, table());
        assert_eq!(agenda.head(), None);
        let mut slots = [None; 5];
        for (model, at) in [
            (3, ps(30)),
            (1, ps(10)),
            (4, ps(10)),
            (1, ps(50)),
            (0, None),
            (4, None),
            (3, None),
        ] {
            agenda.slots().set(model, at);
            slots[model] = at;
            let head = slots.iter().copied().fold(None, earlier);
            assert_eq!(agenda.head(), head, "{model} {at:?}");
            assert_eq!(agenda.slots().get(model), at);
            let first = head.and_then(|h| slots.iter().position(|&s| s == Some(h)));
            assert_eq!(head.and_then(|h| agenda.first_at(h)), first);
        }
        assert_eq!(agenda.first_at(Instant::from_ps(7)), None);
    }

    /// A node past the tree is set nowhere.
    #[test]
    fn a_node_past_the_tree_is_set_nowhere() {
        let mut nodes = [None; 2];
        put(&mut nodes, 2, ps(1));
        put(&mut nodes, 1, ps(2));
        assert_eq!(nodes, [None, ps(2)]);
    }

    /// One model is the root itself; no model leaves the head empty.
    #[test]
    fn one_model_is_the_root_and_none_leaves_the_head_empty() {
        let mut one = Agenda::new(1, table());
        one.slots().set(0, ps(5));
        assert_eq!(
            (one.head(), one.first_at(Instant::from_ps(5))),
            (ps(5), Some(0))
        );
        let mut none = Agenda::new(0, table());
        assert_eq!((none.head(), none.slots().get(0)), (None, None));
    }

    /// An empty slot is never due; one at or before an instant is. A slot set before the end lies before it: not one set
    /// at the end or emptied, until the end is set again, which takes the head's place.
    #[test]
    fn a_slot_set_before_the_end_lies_before_it_until_the_end_is_set_again() {
        let t = Instant::from_ps(10);
        assert_eq!(
            [due(None, t), due(ps(10), t), due(ps(11), t), due(ps(9), t)],
            [false, true, false, true]
        );
        let mut agenda = Agenda::new(2, table());
        agenda.end_at(t);
        agenda.slots().set(1, ps(10));
        agenda.slots().set(0, None);
        assert!(!agenda.moved);
        agenda.slots().set(0, ps(9));
        assert!(agenda.moved);
        agenda.end_at(Instant::from_ps(9));
        assert!(!agenda.moved);
        agenda.end_at(Instant::from_ps(11));
        assert!(agenda.moved);
    }
}

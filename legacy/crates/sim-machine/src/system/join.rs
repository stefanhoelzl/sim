//! The joins of the start (ports.md "Joining"; instants.md "The start"): every wired input takes its source's value
//! with no reaction, in an order the sources' read sets give, so no reset-time rounds run.
//!
//! 1. Every polled clock input joins the stopped clock, and the clocks commit until quiet (the build refuses a cycle of
//!    clock wires).
//! 2. The ordered pass: every item (a value wire, then a pin wire, then a lone pin, each in table order) joins on
//!    demand by read set. Before an item joins, the items feeding the inputs its sources' last evaluations read join
//!    first (sampled, polled, pin, and polled clock inputs); an item reached again inside its own join is left, so
//!    its input keeps the value it holds, its unconnected default (instants.md "The start"). A join reads the
//!    sources' current evaluations, so no commit runs between joins.
//! 3. The clock phase: while a commit of clocks moved a clock input, the items whose sources read a moved clock
//!    input join again, and after each the items whose sources read an input it feeds. Each item carries its
//!    ancestry: the items whose joins its value derives from, through values and clocks. An item that a moved clock
//!    derived from its own join would join again is left (the cut of the start for a loop through a
//!    clock: the value stays the one computed with the clock as it was before the item's join).
//!
//! The graph's tables (the items, their sources and fed inputs, the items feeding each input, the producer of each
//! clock input, the drives of each pin item) are computed once, before the first step; the joins reuse their
//! scratch space.
//!
//! ```text
//!  stopped clocks ──► clocks quiet ──► ordered pass (on demand by read set) ──► clock phase ──► cycle check
//! ```

use sim_periph::{Arrival, Instant};
use sim_profile::Counter;
use sim_types::BitSet;

use crate::profiling::{CountingHooks, NoopHooks, ProfileHooks};

use super::{Cx, Routes, System};
use crate::host::slot_of;
use crate::pins::{self, PinItem};
use crate::recorder::Kind;
use crate::wire::End;

/// A thing the start joins.
#[derive(Clone, Copy, Debug)]
enum Item {
    /// A `#[model]` value wire: (source slot, output port, index among the port's nets).
    Wire(usize, usize, usize),
    /// A pin wire or a lone pin.
    Pin(PinItem),
}

/// Where an item is in the ordered pass.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Open,
    Joining,
    Joined,
}

/// The flat index of every input an item feeds or a clock net reaches: `base[s] + input` for input `input` of slot
/// `s`, below `base[s + 1]`.
struct Inputs {
    base: Vec<usize>,
}

impl Inputs {
    /// The index of the inputs `ends` name, by slot, and the flat index of each of `ends`, in their order.
    fn of(ends: &[End]) -> (Self, Vec<usize>) {
        let mut counts: Vec<usize> = Vec::new();
        for &(s, input) in ends {
            if counts.len() <= s {
                counts.resize(s + 1, 0);
            }
            counts[s] = counts[s].max(input + 1);
        }
        let mut base = Vec::with_capacity(counts.len() + 1);
        let mut at = 0;
        for count in counts {
            base.push(at);
            at += count;
        }
        base.push(at);
        let flat = ends.iter().map(|&(s, input)| base[s] + input).collect();
        (Self { base }, flat)
    }

    /// The flat index of `end`, `None` for an input no item feeds and no clock net reaches.
    fn at(&self, (s, input): End) -> Option<usize> {
        let bounds = self.base.windows(2).nth(s)?;
        (bounds[0] + input < bounds[1]).then_some(bounds[0] + input)
    }

    /// The number of indexed inputs.
    fn len(&self) -> usize {
        self.base.last().copied().unwrap_or(0)
    }
}

/// The items with their sources, the inputs they feed, and the clock net of each clock input; the state of the
/// pass, the ancestry of each item, and the scratch space of the joins.
struct Graph {
    items: Vec<Item>,
    /// Per item: the outputs (slot, flat output port) its value derives from.
    sources: Vec<Vec<End>>,
    /// Per item: the inputs it feeds.
    fed: Vec<Vec<End>>,
    inputs: Inputs,
    /// Per indexed input: the items feeding it.
    feeds: Vec<Vec<usize>>,
    /// Per indexed input: the producer (slot, clock output port) of a clock input.
    clocks: Vec<Option<End>>,
    /// Per item: the drives of a pin item, as (slot, output port, index among the port's drives).
    drives: Drives,
    state: Vec<State>,
    /// Per item: the items its last join derives from, itself included.
    anc: Vec<BitSet>,
    /// Where an item's new ancestry is built before it replaces the old one.
    scratch: BitSet,
    /// The reads of the open joins, a stack: each join reads above the reads of the joins it runs inside.
    ends: Vec<End>,
    /// The open items each join of the pass found, a stack as `ends`.
    open: Vec<usize>,
    /// The clock phase's work: the items to join again, and per item the ancestry of what moved it.
    work: BitSet,
    cause: Vec<BitSet>,
}

/// The drives of each pin item, as (slot, output port, index among the port's drives).
type Drives = Vec<Vec<(usize, usize, usize)>>;

/// The items of a graph with their sources and the inputs they feed, by item.
#[derive(Default)]
struct Items {
    all: Vec<Item>,
    sources: Vec<Vec<End>>,
    fed: Vec<Vec<End>>,
}

impl Items {
    /// Item `item` with its sources `sources`, feeding the inputs `fed`.
    fn push(&mut self, item: Item, sources: Vec<End>, fed: Vec<End>) {
        self.all.push(item);
        self.sources.push(sources);
        self.fed.push(fed);
    }
}

/// Every element of the table `table` (by slot, then port) with its slot and port.
fn by_port<T>(table: &[Vec<T>]) -> impl Iterator<Item = (usize, usize, &T)> {
    let slots = table.iter().enumerate();
    slots.flat_map(|(s, ports)| ports.iter().enumerate().map(move |(p, at)| (s, p, at)))
}

/// The value wires, then the pin wires and the lone pins, of `routes` and `pins` as items; the drives of each item.
fn items(routes: &Routes, pins: &pins::Pins) -> (Items, Drives) {
    let mut g = Items::default();
    for (s, p, list) in by_port(&routes.models) {
        for (k, net) in list.iter().enumerate() {
            g.push(
                Item::Wire(s, p, k),
                vec![(s, p)],
                vec![(net.ends.1, net.input)],
            );
        }
    }
    let first_pin = g.all.len();
    let (nets, lones) = pins.counts();
    let pin_items = (0..nets)
        .map(PinItem::Net)
        .chain((0..lones).map(PinItem::Lone));
    for item in pin_items {
        let mut readers = Vec::new();
        pins.item_readers(item, &mut |end| readers.push(end));
        g.push(Item::Pin(item), Vec::new(), readers);
    }
    let mut drives = vec![Vec::new(); g.all.len()];
    for (s, p, list) in by_port(&routes.drives) {
        for (k, drive) in list.iter().enumerate() {
            let at = first_pin
                + match drive.target() {
                    PinItem::Net(n) => n,
                    PinItem::Lone(l) => nets + l,
                };
            g.sources[at].push((s, p));
            drives[at].push((s, p, k));
        }
    }
    (g, drives)
}

/// Every clock input of `routes` with its producer, as (producer, input).
fn clock_inputs(routes: &Routes) -> Vec<(End, End)> {
    let driven = by_port(&routes.drivers).filter_map(|(s, p, net)| Some(((s, p), (*net)?)));
    let sinks = driven
        .flat_map(|(producer, net)| routes.sinks[net].iter().map(move |sink| (producer, sink)));
    sinks
        .map(|(producer, sink)| (producer, sink.end()))
        .collect()
}

impl Graph {
    fn new(routes: &Routes, pins: &pins::Pins) -> Self {
        let (
            Items {
                all: items,
                sources,
                fed,
            },
            drives,
        ) = items(routes, pins);
        let sinks = clock_inputs(routes);
        let ends: Vec<End> = (fed.iter().flatten().copied())
            .chain(sinks.iter().map(|&(_, end)| end))
            .collect();
        let (inputs, flat) = Inputs::of(&ends);
        let mut flat = flat.into_iter();
        let mut feeds = vec![Vec::new(); inputs.len()];
        for (i, ends) in fed.iter().enumerate() {
            for at in flat.by_ref().take(ends.len()) {
                feeds[at].push(i);
            }
        }
        let mut clocks = vec![None; inputs.len()];
        for ((producer, _), at) in sinks.into_iter().zip(flat) {
            clocks[at] = Some(producer);
        }
        let n = items.len();
        Self {
            items,
            sources,
            fed,
            inputs,
            feeds,
            clocks,
            drives,
            state: vec![State::Open; n],
            anc: vec![BitSet::new(n); n],
            scratch: BitSet::new(n),
            ends: Vec::new(),
            open: Vec::new(),
            work: BitSet::new(n),
            cause: vec![BitSet::new(n); n],
        }
    }

    /// The producer of clock input `end`, if it is one.
    fn clock(&self, end: End) -> Option<End> {
        self.inputs.at(end).and_then(|at| self.clocks[at])
    }

    /// Pushes the open items feeding the reads from `from` on onto the stack of open items.
    fn push_open(&mut self, from: usize) {
        for at in from..self.ends.len() {
            let Some(input) = self.inputs.at(self.ends[at]) else {
                continue;
            };
            let feeding = self.feeds[input].iter().copied();
            (self.open).extend(feeding.filter(|&m| self.state[m] == State::Open));
        }
    }
}

impl System {
    /// The joins of the start (module doc).
    pub(super) fn start_joins(&mut self, cx: &mut Cx<'_>) {
        let mut routes = std::mem::take(&mut self.routes);
        let mut g = Graph::new(&routes, &self.sh.pins);
        let stopped = sim_periph::__private::stopped_clock();
        for sink in routes.sinks.iter().flatten() {
            let (r, input) = sink.end();
            if slot_of(&mut cx.core, &mut self.sh.slots, r).polled(input) {
                sink.store(&stopped, Arrival::Join, &mut self.host(cx), Instant::ZERO);
            }
        }
        let mut moved = Vec::new();
        self.clocks_quiet(cx, &mut routes, &mut moved);
        for net in routes.models.iter().flatten().flatten() {
            net.note(&mut self.host(cx), Instant::ZERO);
        }
        pins::note_readers(&mut self.host(cx), Instant::ZERO);
        for i in 0..g.items.len() {
            if g.state[i] == State::Open {
                self.join_item(cx, &routes, &mut g, i);
            }
        }
        self.clock_phase(cx, &mut routes, &mut g, &mut moved);
        self.routes = routes;
    }

    /// The commits of clocks with a join, until quiet; `moved` gets the clock inputs that took a new clock.
    fn clocks_quiet(&mut self, cx: &mut Cx<'_>, routes: &mut Routes, moved: &mut Vec<End>) {
        moved.clear();
        let took = &mut |end| moved.push(end);
        match self.recorder {
            Kind::Off => {
                while self.commit_clocks::<NoopHooks, _>(cx, routes, (Arrival::Join, &mut *took)) {}
            }
            Kind::Counting | Kind::Full => {
                while self.commit_clocks::<CountingHooks, _>(
                    cx,
                    routes,
                    (Arrival::Join, &mut *took),
                ) {}
            }
        }
    }

    /// Pushes the inputs the sources of item `i` read in their last evaluations onto the reads' stack.
    fn reads(&mut self, cx: &mut Cx<'_>, g: &mut Graph, i: usize) {
        for &(s, p) in &g.sources[i] {
            slot_of(&mut cx.core, &mut self.sh.slots, s)
                .start_reads(p, &mut |input| g.ends.push((s, input)));
        }
    }

    /// Adds the ancestry of the clock of producer `k` to `anc`: the items its evaluation derives from, through
    /// values and clocks (the clock wires form no cycle, so the recursion ends).
    fn clock_anc(&mut self, cx: &mut Cx<'_>, g: &mut Graph, k: End, anc: &mut BitSet) {
        let mark = g.ends.len();
        slot_of(&mut cx.core, &mut self.sh.slots, k.0)
            .start_reads(k.1, &mut |input| g.ends.push((k.0, input)));
        for at in mark..g.ends.len() {
            let end = g.ends[at];
            add_feeding(g, end, anc);
            if let Some(producer) = g.clock(end) {
                self.clock_anc(cx, g, producer, anc);
            }
        }
        g.ends.truncate(mark);
    }

    /// The ancestry of item `i` from what its sources read now, with `cause` and itself: it replaces `g.anc[i]`.
    fn item_anc(&mut self, cx: &mut Cx<'_>, g: &mut Graph, i: usize, cause: &BitSet) {
        let mut anc = std::mem::take(&mut g.scratch);
        anc.fill_with(|w| cause.words().get(w).copied().unwrap_or(0));
        anc.insert(i);
        let mark = g.ends.len();
        self.reads(cx, g, i);
        for at in mark..g.ends.len() {
            let end = g.ends[at];
            add_feeding(g, end, &mut anc);
            if let Some(producer) = g.clock(end) {
                self.clock_anc(cx, g, producer, &mut anc);
            }
        }
        g.ends.truncate(mark);
        std::mem::swap(&mut g.anc[i], &mut anc);
        g.scratch = anc;
    }

    /// The ordered pass's join of item `i`: after the open items feeding what its sources read.
    fn join_item(&mut self, cx: &mut Cx<'_>, routes: &Routes, g: &mut Graph, i: usize) {
        g.state[i] = State::Joining;
        loop {
            let (ends, open) = (g.ends.len(), g.open.len());
            self.reads(cx, g, i);
            g.push_open(ends);
            g.ends.truncate(ends);
            if g.open.len() == open {
                break;
            }
            self.join_open(cx, routes, g, open);
            g.open.truncate(open);
        }
        self.perform(cx, routes, g, i);
        self.item_anc(cx, g, i, &BitSet::new(0));
        g.state[i] = State::Joined;
    }

    /// The open items from `from` on of the stack of open items join, each that is open still.
    fn join_open(&mut self, cx: &mut Cx<'_>, routes: &Routes, g: &mut Graph, from: usize) {
        for at in from..g.open.len() {
            let m = g.open[at];
            if g.state[m] == State::Open {
                self.join_item(cx, routes, g, m);
            }
        }
    }

    /// Item `i` joins: a wire hands its source's current value, a pin wire or lone pin takes the current drives of
    /// its `#[model]` parties and resolves them.
    fn perform(&mut self, cx: &mut Cx<'_>, routes: &Routes, g: &Graph, i: usize) {
        match g.items[i] {
            Item::Wire(slot, port, k) => {
                routes.models[slot][port][k].hand(Arrival::Join, &mut self.host(cx), Instant::ZERO);
            }
            Item::Pin(pin) => {
                for &(slot, port, k) in &g.drives[i] {
                    routes.drives[slot][port][k].join_hand(&mut self.host(cx));
                }
                let delivered = pins::join_item(&mut self.host(cx), pin, Instant::ZERO);
                if self.recorder != Kind::Off {
                    CountingHooks::counter(&self.sh.state.counts, Counter::Deliveries, delivered);
                }
            }
        }
    }

    /// The clock phase (module doc, 3).
    fn clock_phase(
        &mut self,
        cx: &mut Cx<'_>,
        routes: &mut Routes,
        g: &mut Graph,
        moved: &mut Vec<End>,
    ) {
        loop {
            self.clocks_quiet(cx, routes, moved);
            if moved.is_empty() || !self.moved_work(cx, g, moved) {
                return;
            }
            while let Some(i) = g.work.next(0) {
                g.work.remove(i);
                let cause = std::mem::take(&mut g.cause[i]);
                self.perform(cx, routes, g, i);
                self.item_anc(cx, g, i, &cause);
                g.cause[i] = cause;
                g.cause[i].clear();
                self.downstream_work(cx, g, i);
            }
        }
    }

    /// The items whose sources read a clock input in `moved` and that the moved clock does not derive from (no item
    /// of its ancestry) go to the work, with that clock's ancestry as their cause; whether any did.
    fn moved_work(&mut self, cx: &mut Cx<'_>, g: &mut Graph, moved: &[End]) -> bool {
        let mut any = false;
        let mut cause = BitSet::new(g.items.len());
        for i in 0..g.items.len() {
            let mark = g.ends.len();
            self.reads(cx, g, i);
            for at in mark..g.ends.len() {
                any |= self.moved_read(cx, g, (i, g.ends[at]), (moved, &mut cause));
            }
            g.ends.truncate(mark);
        }
        any
    }

    /// Item `i`, whose sources read input `end`, goes to the work if `end` is a clock input in `moved` and the moved
    /// clock (its ancestry, built in `cause`) does not derive from the item; whether it went.
    fn moved_read(
        &mut self,
        cx: &mut Cx<'_>,
        g: &mut Graph,
        (i, end): (usize, End),
        (moved, cause): (&[End], &mut BitSet),
    ) -> bool {
        let Some(producer) = g.clock(end).filter(|_| moved.contains(&end)) else {
            return false;
        };
        cause.clear();
        self.clock_anc(cx, g, producer, cause);
        if cause.contains(i) {
            return false;
        }
        g.work.insert(i);
        add_all(&mut g.cause[i], cause);
        true
    }

    /// After item `i` joined again: every item outside its ancestry whose sources read an input it feeds goes to the
    /// work, with that ancestry as its cause.
    fn downstream_work(&mut self, cx: &mut Cx<'_>, g: &mut Graph, i: usize) {
        for j in 0..g.items.len() {
            if g.anc[i].contains(j) {
                continue;
            }
            let mark = g.ends.len();
            self.reads(cx, g, j);
            let reads = g.ends[mark..].iter().any(|end| g.fed[i].contains(end));
            g.ends.truncate(mark);
            if reads {
                g.work.insert(j);
                add_all(&mut g.cause[j], &g.anc[i]);
            }
        }
    }
}

/// Adds the items feeding input `end`, with their ancestries, to `anc`.
fn add_feeding(g: &Graph, end: End, anc: &mut BitSet) {
    let Some(input) = g.inputs.at(end) else {
        return;
    };
    for &m in &g.feeds[input] {
        anc.insert(m);
        add_all(anc, &g.anc[m]);
    }
}

/// Adds every member of `of` to `to`.
fn add_all(to: &mut BitSet, of: &BitSet) {
    for m in of {
        to.insert(m);
    }
}

#[cfg(test)]
mod tests {
    use super::Inputs;

    #[test]
    fn each_end_gets_its_flat_index_by_slot_and_the_index_finds_it_again() {
        // Slot 2 has inputs up to 1, slot 0 up to 3 (twice named), slot 1 none: bases 0, 4, 4, 6.
        let ends = [(2, 1), (0, 3), (0, 0), (2, 0), (0, 3)];
        let (inputs, flat) = Inputs::of(&ends);
        assert_eq!(flat, [5, 3, 0, 4, 3]);
        assert_eq!(inputs.len(), 6);
        let found: Vec<_> = ends.iter().map(|&end| inputs.at(end)).collect();
        assert_eq!(found, flat.iter().map(|&at| Some(at)).collect::<Vec<_>>());
        assert_eq!(inputs.at((1, 0)), None, "a slot without indexed inputs");
        assert_eq!(inputs.at((3, 0)), None, "a slot past the last");
    }
}

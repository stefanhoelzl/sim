//! The framework side of a model's `#[on(timeline)]` triggers (timelines.md "Triggers on timelines") and of the
//! next changes of its timeline outputs (timelines.md "Timeline outputs"), kept in its [`crate::Instance`] as a
//! [`TimerQueue`]: every entry in one deterministic event queue in root time. The owner's agenda holds the queue's
//! earliest entry per instance.

use crate::{Anchored, Clock, SlotId};
use queue::{EventHandle, EventQueue};
use sim_types::Instant;

mod queue;
mod timelines;
pub use timelines::{ChangeFilter, Filtered, SeekFilter, Watch};

/// What an entry of a [`TimerQueue`] stands for.
///
/// An action of one of the model's `#[on]` methods: the next change of the timeline of an `#[on(timeline)]` trigger,
/// or the sampling of a watched input (its reaction); or the next change of the timeline an
/// `#[output]` method with this output port returned, which the framework delivers without calling the model. One
/// word: an action's [`Place`] (14 bits) and the input port of a reaction (16 bits), or the output port (30 bits),
/// and a tag bit; the word is also the low half of the entry's `key`, so equal instants run a slot's actions in
/// source order (model.md "The order of actions in one instant"), then its outputs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineEntry(u32);

impl LineEntry {
    /// The next change of value output `port` (its output port index).
    ///
    /// # Panics
    /// If `port` is 2^30 or more (`entry-ports`).
    #[must_use]
    pub(crate) fn output(port: usize) -> Self {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: entry-ports a model has fewer than 2^30 output ports; no type bounds \
                      the length of the port table `#[model]` generates"
        )]
        let port = (u32::try_from(port).ok())
            .filter(|&p| p < TIMELINE)
            .expect("a model has fewer than 2^30 output ports");
        Self(OUTPUT | port)
    }

    /// The next change of the timeline of the `#[on(timeline)]` trigger at `place`: before the outputs.
    #[must_use]
    #[inline]
    pub(crate) fn timeline(place: Place) -> Self {
        Self(TIMELINE | place.bits())
    }

    /// The sampling of input `port` by its `#[on]` method at `place`: the trigger at a place and the inputs of one
    /// place (the inputs without a reaction) are told apart by the port.
    fn reaction(place: Place, port: u16) -> Self {
        Self(TIMELINE | place.bits() | u32::from(port))
    }
}

/// The tag bit of an output's [`LineEntry`], above every index and the timeline tag.
const OUTPUT: u32 = 1 << 31;

/// The tag bit of an `#[on(timeline)]` trigger's [`LineEntry`], above every index.
const TIMELINE: u32 = 1 << 30;

/// The place of an action among the `#[on]` methods of its model in source order, as its [`LineEntry`] holds it:
/// below [`PLACES`] ([`place`]), or [`AFTER_REACTIONS`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Place(u16);

impl Place {
    /// The place bits of a [`LineEntry`], above its port and below [`TIMELINE`].
    fn bits(self) -> u32 {
        u32::from(self.0) << 16
    }
}

impl From<Place> for usize {
    /// The `#[on]` method's index in source order ([`AFTER_REACTIONS`] is past every method's).
    fn from(place: Place) -> Self {
        Self::from(place.0)
    }
}

/// The last place of an action's [`LineEntry`]: the place of the inputs without a reaction, after every reaction.
const PLACES: u16 = (1 << 14) - 1;

/// The place of the inputs without a reaction in a [`TimerQueue::of_model`] table: [`PLACES`], after every
/// reaction.
pub(crate) const AFTER_REACTIONS: Place = Place(PLACES);

/// The place of the `#[on]` method at `position` in source order, as a [`TimerQueue::of_model`] table holds it:
/// below [`PLACES`], the place of the inputs without a reaction.
///
/// # Panics
/// If the model has [`PLACES`] or more `#[on]` methods (`reaction-places`).
pub(crate) fn place(position: usize) -> Place {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: reaction-places a model has fewer than 16 383 `#[on]` methods; no type \
                  bounds the length of the port table `#[model]` generates"
    )]
    u16::try_from(position)
        .ok()
        .filter(|&p| p < PLACES)
        .map(Place)
        .expect("a model has fewer than 16 383 `#[on]` methods")
}

/// The places of the `#[on]` methods at `positions` in source order ([`place`]).
#[cfg(test)]
pub(crate) fn places(positions: &[usize]) -> Vec<Place> {
    positions.iter().map(|&p| place(p)).collect()
}

/// Flat input port `port` of a sampling, as a reaction's [`LineEntry`] holds it below its place.
///
/// # Panics
/// If `port` is 2^16 or more (`entry-ports`).
fn input_port(port: usize) -> u16 {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: entry-ports a model samples only flat input ports below 2^16; no type \
                  bounds the port counts of the port table `#[model]` generates"
    )]
    u16::try_from(port).expect("a model samples only flat input ports below 2^16")
}

/// An entry of a [`TimerQueue`]'s event queue: an output's next change, the next change of a trigger's timeline,
/// or the sampling of a watched input ([`TimerQueue::sample`]); also
/// what [`TimerQueue::take_due`] took.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Due {
    /// The next change of value output `.0`: the framework delivers the value it holds for it.
    Output(usize),
    /// A sampling of an input port for one of its reactions (ports.md "Sampled inputs"): one taken before the
    /// delivery of its instant makes the delivery, which latches the ports sampled then, and each reaction runs at its
    /// own place if its port's latch changed it.
    Sample(Sampling),
    /// The next change of the timeline of `#[on(timeline)]` trigger `.0`: its action runs.
    Timeline(usize),
}

/// The framework side of a model's triggers and timeline outputs, kept in its [`crate::Instance`]: the next change
/// of each scheduled `#[on(timeline)]` trigger and of each consumed timeline output in one event queue, and the
/// anchored clock each `#[output] #[continuous]` method last handed to the owner. It holds the samplings of the
/// watched inputs as well ([`TimerQueue::sample`]; a snapshot holds them,
/// [`crate::SampledInputs`]).
#[derive(Debug, Default)]
pub(crate) struct TimerQueue {
    queue: EventQueue<Due>,
    /// The sampling entries of the input ports: one per reaction of a port's input, one for an input without one.
    entries: Entries,
    /// The scheduled sampling per sampling entry, with its instant, its edge on a sampling clock, and its latch.
    samples: Vec<Option<Scheduled>>,
    /// The input ports whose change waits for a stopped sampling clock, in the order they asked.
    waiting: Vec<usize>,
    /// Whether a sampling on a clock input was placed or waits (only then does a clock change move samplings).
    clocked: bool,
    /// The place of each trigger among the `#[on]` methods in source order (`ModelDef::PORTS`), part of its entries'
    /// [`key`].
    triggers: Box<[Place]>,
    /// The placed next change per output port, with its instant (consumed timeline outputs only;
    /// the value it delivers is in the output's slot).
    outputs: Vec<Option<NextChange>>,
    /// Whether the model masters the bus (part of every entry's [`key`]).
    master: bool,
    /// The scheduled next change of each `#[on(timeline)]` trigger, by trigger index (sized at the first
    /// schedule).
    timelines: Vec<timelines::Scheduled>,
    /// The anchored clock each `#[output] #[continuous]` method last handed to the owner, by method index (none
    /// yet: its first commit hands it).
    continuous: Vec<Option<Anchored<Clock>>>,
    /// How many next changes a collect placed after a handler (the tests' inspection seam).
    #[cfg(test)]
    pub(crate) placed: usize,
}

impl TimerQueue {
    /// Nothing placed, for a model of the `#[model]` form that masters the bus if `master` (its entries come first in
    /// an instant), whose input `n` with `reactions[n].1` ports samples each port at the places `reactions[n].0` of
    /// its `#[on]` methods (one entry each), and whose `#[on(timeline)]` trigger `i` runs at the place `triggers[i]`.
    pub(crate) fn of_model(
        master: bool,
        (reactions, triggers): (Vec<(Vec<Place>, usize)>, Vec<Place>),
    ) -> Self {
        let entries = Entries::new(&reactions);
        Self {
            master,
            samples: vec![None; entries.places.len()],
            entries,
            triggers: triggers.into(),
            ..Self::default()
        }
    }

    /// `#[output] #[continuous]` method `index` holds `clock` at a commit at `now`: whether it goes to the owner
    /// (its timeline differs from the one handed last, or from the stopped clock an unconnected input holds when
    /// none was), which it then is. A clock without edges whose count is the one handed is no change (the
    /// same timeline): a closed gate's clock at its first commit is the consumer's stopped clock.
    pub(crate) fn hand_continuous(
        &mut self,
        index: usize,
        clock: Anchored<Clock>,
        now: Instant,
    ) -> bool {
        let held = element(&mut self.continuous, index);
        let before = held.unwrap_or_else(Anchored::stopped);
        *held = Some(clock);
        !before.same_timeline(&clock, now)
    }

    /// After a refresh in instance `slot` that evaluated a timeline output (or a restore): the next change of output
    /// port `port` is placed at its instant `at`, in place of the one placed (`None`: none); a next change placed
    /// already at the same instant stays (its key is the port's, as the slot is the queue's), and the queue doesn't
    /// change. Placed under [`LineEntry::output`]: equal instants order by its [`key`], after the slot's triggers.
    /// Whether the queue changed (an entry was cancelled or scheduled), so its head may have moved.
    #[inline]
    pub(crate) fn place_next(
        &mut self,
        (port, at): (usize, Option<Instant>),
        slot: SlotId,
    ) -> bool {
        let held = self.outputs.get(port).copied().flatten();
        if held.map(|p| p.at) == at {
            return false;
        }
        self.replace_next((port, at), slot);
        true
    }

    /// [`TimerQueue::place_next`] of a next change that moved, so an entry is cancelled, scheduled, or both: out of
    /// line, as an output's next change moves rarely.
    #[inline(never)]
    fn replace_next(&mut self, (port, at): (usize, Option<Instant>), slot: SlotId) {
        #[cfg(test)]
        let () = self.placed += 1;
        if let Some(old) = element(&mut self.outputs, port).take() {
            self.queue.cancel(old.handle);
        }
        let order = key(slot, LineEntry::output(port), self.master);
        self.outputs[port] = at.map(|at| NextChange {
            handle: self.queue.schedule_ordered(at, order, Due::Output(port)),
            at,
        });
    }

    /// Schedules the sampling of input `port` of the model in instance `slot` at `at` (edge `edge` of its sampling
    /// clock, none on the root clock): one entry per `#[on]` method of the input, each at the method's place in
    /// source order; unless the port's sampling is scheduled already (it takes what the input keeps then).
    pub(crate) fn sample(&mut self, port: usize, (at, edge): (Instant, Option<u64>), slot: SlotId) {
        let entries = self.entries.of(port);
        if self.samples[entries.clone()].iter().any(Option::is_some) {
            return;
        }
        self.clocked |= edge.is_some();
        for entry in entries {
            self.place_sample(entry, (at, edge, None), slot);
        }
    }

    /// Places sampling entry `entry` at `at` with its latch `fresh` (no sampling of it is placed).
    fn place_sample(
        &mut self,
        entry: usize,
        (at, edge, fresh): (Instant, Option<u64>, Option<bool>),
        slot: SlotId,
    ) {
        let (port, reaction) = self.entries.port_of(entry);
        let line = LineEntry::reaction(self.entries.places[entry], input_port(port));
        let order = key(slot, line, self.master);
        let sampling = Sampling {
            entry,
            port,
            reaction,
            fresh: None,
        };
        let handle = (self.queue).schedule_ordered(at, order, Due::Sample(sampling));
        self.samples[entry] = Some(Scheduled {
            handle,
            at,
            edge,
            fresh,
        });
    }

    /// Takes the sampling of `port` out, every entry of it, if one is placed (its input joined its source).
    pub(crate) fn unsample(&mut self, port: usize) {
        for entry in self.entries.of(port) {
            if let Some(scheduled) = self.samples[entry].take() {
                self.queue.cancel(scheduled.handle);
            }
        }
        self.waiting.retain(|&p| p != port);
    }

    /// The delivery of instant `at` at a sampling (the entry of port `port` was taken before the delivery of `at`)
    /// latches every port with a sampling at `at` that hasn't latched, `port` first: `latch` latches a port and says
    /// whether its reactions run, which each entry of the port left at `at` keeps for its place. Whether the
    /// reactions of `port` run.
    pub(crate) fn latch(
        &mut self,
        (port, at): (usize, Instant),
        mut latch: impl FnMut(usize) -> bool,
    ) -> bool {
        let fresh = latch(port);
        self.latched(port, at, fresh);
        self.latch_waiting(at, latch);
        fresh
    }

    /// Latches every port with a sampling at `at` that hasn't latched, in port order, as [`TimerQueue::latch`]
    /// does: the delivery of the instant before a trigger that runs ahead of its first sampling. Whether the
    /// reactions of one of them run. A sampling waiting at `at` is an entry of the queue, so a queue with no entry
    /// at or before `at` has none, and its ports aren't visited.
    pub(crate) fn latch_waiting(
        &mut self,
        at: Instant,
        mut latch: impl FnMut(usize) -> bool,
    ) -> bool {
        if self.queue.next_key().is_none_or(|(next, _)| next > at) {
            return false;
        }
        let mut reacts = false;
        for port in 0..self.entries.ports() {
            if self.waits_at(port, at) {
                let fresh = latch(port);
                self.latched(port, at, fresh);
                reacts |= fresh;
            }
        }
        reacts
    }

    /// Whether port `port` has a sampling at `at` that hasn't latched.
    fn waits_at(&self, port: usize, at: Instant) -> bool {
        // The entries of a sampling are placed together and latch together, and a taken entry has latched: its
        // last entry tells.
        let last = self.entries.of(port).end - 1;
        self.samples[last].is_some_and(|s| s.at == at && s.fresh.is_none())
    }

    /// The entries of port `port` placed at `at` keep its latch `fresh`.
    fn latched(&mut self, port: usize, at: Instant, fresh: bool) {
        for entry in self.entries.of(port) {
            if let Some(scheduled) = self.samples[entry].as_mut().filter(|s| s.at == at) {
                scheduled.fresh = Some(fresh);
            }
        }
    }

    /// Input `port`'s change waits for its sampling clock to run again.
    pub(crate) fn wait(&mut self, port: usize) {
        self.clocked = true;
        if !self.waiting.contains(&port) {
            self.waiting.push(port);
        }
    }

    /// The sampling clocks changed: each placed sampling on a clock moves to the instant `edge` gives its edge now
    /// (`None`: the clock stopped, and its input waits for the restart). Out of line: a sampling clock changes
    /// rarely.
    #[inline(never)]
    pub(crate) fn move_clocked(
        &mut self,
        mut edge: impl FnMut(usize, u64) -> Option<Instant>,
        slot: SlotId,
    ) {
        for port in 0..self.entries.ports() {
            let entries = self.entries.of(port);
            let first = self.samples[entries.clone()].iter().flatten().next();
            let Some(&Scheduled {
                edge: Some(n),
                at,
                fresh: None,
                ..
            }) = first
            else {
                continue;
            };
            let moved = edge(port, n);
            if moved != Some(at) {
                self.move_port((port, n), moved, slot);
            }
        }
    }

    /// The unlatched sampling of `port` at edge `n` of its clock moves to `moved`, every entry of it (they are all
    /// placed, at one instant); `None`: the port waits for its clock's restart.
    fn move_port(&mut self, (port, n): (usize, u64), moved: Option<Instant>, slot: SlotId) {
        self.unsample(port);
        match moved {
            Some(moved) => {
                for entry in self.entries.of(port) {
                    self.place_sample(entry, (moved, Some(n), None), slot);
                }
            }
            None => self.wait(port),
        }
    }

    /// After the sampling clocks changed ([`TimerQueue::move_clocked`]): each waiting input, in the order they asked,
    /// gets the sampling `retry` gives it (`None`: its clock still stands).
    #[inline(never)]
    pub(crate) fn retry_waiting(
        &mut self,
        mut retry: impl FnMut(usize) -> Option<(Instant, Option<u64>)>,
        slot: SlotId,
    ) {
        let mut i = 0;
        while i < self.waiting.len() {
            let port = self.waiting[i];
            if let Some(sampling) = retry(port) {
                self.waiting.remove(i);
                self.sample(port, sampling, slot);
            } else {
                i += 1;
            }
        }
    }

    /// Whether a sampling on a clock input was placed or waits since the queue was made: only then does a change of
    /// a clock input move samplings.
    pub(crate) const fn clocked(&self) -> bool {
        self.clocked
    }

    /// The sampling entries that are placed, in entry order, with their instants, edges, and latches, and the inputs
    /// that wait for a stopped clock (a snapshot's in-flight state, [`crate::SampledInputs`]).
    pub(crate) fn samplings(&self) -> (Vec<Placed>, &[usize]) {
        let placed = self.samples.iter().enumerate();
        let placed = placed.filter_map(|(entry, s)| s.map(|s| (entry, s.at, s.edge, s.fresh)));
        (placed.collect(), &self.waiting)
    }

    /// Whether `sampled` lists samplings this queue can hold ([`TimerQueue::samplings`] of a model of its type): its
    /// placed entries in ascending entry order, each of a port that samples, with an edge exactly when the port
    /// samples on a clock, and its waiting ports each one that samples on a clock. `on_clock` of a flat port says
    /// whether it samples on a clock (`Some(true)`), on the root clock (`Some(false)`), or never (`None`).
    pub(crate) fn fits(
        &self,
        sampled: &crate::SampledInputs,
        on_clock: impl Fn(usize) -> Option<bool>,
    ) -> bool {
        let mut next = 0;
        let placed_fit = sampled.placed().all(|(entry, _, edge, _)| {
            let fits = (next..self.samples.len()).contains(&entry)
                && on_clock(self.entries.port_of(entry).0) == Some(edge.is_some());
            next = entry + 1;
            fits
        });
        placed_fit && sampled.waiting().all(|port| on_clock(port) == Some(true))
    }

    /// After a restore: sampling entry `entry` is placed again as the snapshot listed it ([`TimerQueue::samplings`]).
    pub(crate) fn restore_sample(&mut self, (entry, at, edge, fresh): Placed, slot: SlotId) {
        self.clocked |= edge.is_some();
        self.place_sample(entry, (at, edge, fresh), slot);
    }

    /// The `(time, order)` key of the earliest entry: the owner's agenda entry of the instance.
    #[inline]
    pub(crate) fn next_key(&mut self) -> Option<(Instant, u64)> {
        self.queue.next_key()
    }

    /// Removes the earliest entry due at or before `now` and returns it with its time: an output's next change (none
    /// is placed for it until a collect places another), a sampling, or a trigger's change.
    pub(crate) fn take_due(&mut self, now: Instant) -> Option<(Instant, Due)> {
        let (at, due) = self.queue.pop_due(now)?;
        match due {
            Due::Output(port) => *element(&mut self.outputs, port) = None,
            Due::Sample(sampling) => {
                let fresh = self.samples[sampling.entry].take().and_then(|s| s.fresh);
                return Some((at, Due::Sample(Sampling { fresh, ..sampling })));
            }
            Due::Timeline(index) => self.taken(index, at),
        }
        Some((at, due))
    }
}

/// A placed sampling entry as a snapshot lists it: the entry, its instant, its edge on its sampling clock, and its
/// latch (`None` before the delivery of its instant; else whether its reaction runs).
pub(crate) type Placed = (usize, Instant, Option<u64>, Option<bool>);

/// A placed sampling entry: its event, instant, edge on its sampling clock (none on the root clock), and latch
/// (`None` before the delivery of its instant; then whether its port's reactions run).
#[derive(Clone, Copy, Debug)]
struct Scheduled {
    handle: EventHandle,
    at: Instant,
    edge: Option<u64>,
    fresh: Option<bool>,
}

/// A sampling entry of a [`TimerQueue`] ([`Due::Sample`]): its index, its input port (flat), which of the port's
/// input's reactions in source order it runs, and, as [`TimerQueue::take_due`] took it, its latch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Sampling {
    /// The entry's index.
    pub(crate) entry: usize,
    /// The flat input port.
    pub(crate) port: usize,
    /// The reaction among the input's `#[on]` methods in source order.
    pub(crate) reaction: usize,
    /// `None` for a sampling taken before the delivery of its instant, which makes the delivery; else whether its
    /// reaction runs.
    pub(crate) fresh: Option<bool>,
}

/// The sampling entries of a model's input ports: per flat port its first entry, then the count of entries, and
/// per entry its place among the `#[on]` methods in source order.
#[derive(Debug, Default)]
struct Entries {
    first: Box<[usize]>,
    places: Box<[Place]>,
}

impl Entries {
    /// The entries of the ports of inputs whose reactions sit at the places `reactions` (one list per input, with its
    /// count of ports).
    fn new(reactions: &[(Vec<Place>, usize)]) -> Self {
        let (mut first, mut places) = (Vec::new(), Vec::new());
        for (input, ports) in reactions {
            for _ in 0..*ports {
                first.push(places.len());
                places.extend_from_slice(input);
            }
        }
        first.push(places.len());
        Self {
            first: first.into(),
            places: places.into(),
        }
    }

    /// The number of flat input ports.
    fn ports(&self) -> usize {
        self.first.len().saturating_sub(1)
    }

    /// The entries of flat port `port`.
    fn of(&self, port: usize) -> std::ops::Range<usize> {
        self.first[port]..self.first[port + 1]
    }

    /// The flat port of entry `entry`, and its reaction among those of the port's input.
    fn port_of(&self, entry: usize) -> (usize, usize) {
        let port = self.first.partition_point(|&first| first <= entry) - 1;
        (port, entry - self.first[port])
    }
}

/// The placed next change of an output port: its entry and its instant.
#[derive(Clone, Copy, Debug)]
struct NextChange {
    handle: EventHandle,
    at: Instant,
}

/// The keys of the entries the machine-wide order counter orders start here ([`after_triggers`]), above every
/// trigger's [`key`].
const COUNTED: u64 = 1 << 63;

/// The tie-break key of an entry the machine-wide order counter orders (a probe wakeup),
/// `order` its counter value.
///
/// After every trigger match of its instant, among such entries in counter order.
#[must_use]
pub const fn after_triggers(order: u64) -> u64 {
    COUNTED | order
}

/// The bit of a [`key`] of a slot that does not master the bus, so the slots that master it come first.
const NOT_MASTER: u64 = 1 << 62;

/// The tie-break key of `entry` of the model in instance `slot`, which masters the bus if `master` (model.md "The
/// order of actions in one instant": the bus accesses first): entries at one instant run first for the slots that
/// master the bus, then for the others, each group in slot order; one model's triggers in method order, then its
/// outputs' next changes in port order (a trigger action at that instant that changes the output takes the change
/// out before it is popped), whatever history placed them, so a split run and a restored run give the same order.
/// State-derived; below [`after_triggers`] for every slot. Unique for slot indices below 2^30 (the two top bits
/// hold the master flag and [`after_triggers`]'s mark), as each trigger and output has at most one placed entry.
#[inline]
pub(crate) fn key(slot: SlotId, entry: LineEntry, master: bool) -> u64 {
    (u64::from(slot.index()) << 32 | u64::from(entry.0)) & !(COUNTED | NOT_MASTER)
        | u64::from(!master) << 62
}

/// Entry `index` of `list`, which grows to hold it.
fn element<T: Default>(list: &mut Vec<T>, index: usize) -> &mut T {
    if list.len() <= index {
        list.resize_with(index + 1, T::default);
    }
    &mut list[index]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_order_masters_first_then_by_slot_trigger_and_output_before_counted_entries() {
        let (a, b, top) = (SlotId::new(1), SlotId::new(2), SlotId::new(u32::MAX));
        let trigger = |position| LineEntry::timeline(place(position));
        let output = LineEntry::output;
        let (last_place, last_output) = (usize::from(PLACES - 1), (1 << 30) - 1);
        let other = |slot, entry| key(slot, entry, false);
        // The masters in slot order, then the others in slot order (a master of a higher slot before a lower slot
        // that is no master, for every slot index); one model's actions in method order, the inputs without a
        // reaction last, then its outputs in port order; every slot's before the counted entries, which follow in
        // counter order.
        let ascending = [
            key(a, trigger(0), true),
            key(a, output(last_output), true),
            key(b, trigger(0), true),
            key(top, output(last_output), true),
            other(SlotId::new(0), trigger(0)),
            other(a, trigger(0)),
            other(a, trigger(1)),
            other(a, trigger(last_place)),
            other(a, LineEntry::reaction(AFTER_REACTIONS, 0)),
            other(a, LineEntry::reaction(AFTER_REACTIONS, u16::MAX)),
            other(a, output(0)),
            other(a, output(1)),
            other(a, output(last_output)),
            other(b, trigger(0)),
            other(top, output(last_output)),
            after_triggers(0),
            after_triggers(1),
        ];
        for (i, pair) in ascending.windows(2).enumerate() {
            assert!(pair[0] < pair[1], "key {i} before the next");
        }
        assert!(
            ascending[..15].iter().all(|k| k & COUNTED == 0),
            "no slot's key is counted"
        );
    }

    /// A snapshot's samplings fit a queue only as its own: entries in ascending order and in range, each of a port
    /// that samples, with an edge exactly on a clock, and waiting ports that sample on a clock.
    #[test]
    fn samplings_fit_only_in_order_in_range_and_of_ports_that_sample_so() {
        let at = Instant::from_ps(10);
        // Port 0 on the root clock (entry 0), port 1 on a clock (entries 1 and 2), port 2 never samples (entry 3).
        let reactions = vec![
            (places(&[0]), 1),
            (places(&[1, 3]), 1),
            (vec![AFTER_REACTIONS], 1),
        ];
        let q = TimerQueue::of_model(false, (reactions, Vec::new()));
        let on_clock = |port: usize| [Some(false), Some(true), None].get(port).copied().flatten();
        let root = |entry| (entry, at, None, None);
        let clocked = |entry| (entry, at, Some(1), None);
        let fits = |placed: Vec<Placed>, waiting: &[usize]| {
            q.fits(&crate::SampledInputs::of((placed, waiting)), on_clock)
        };
        assert!(fits(Vec::new(), &[]), "none");
        assert!(
            fits(vec![root(0), clocked(1), clocked(2)], &[1]),
            "the queue's own"
        );
        let refused: [(&str, Vec<Placed>, &[usize]); 8] = [
            ("out of order", vec![clocked(1), root(0)], &[]),
            ("an entry twice", vec![root(0), root(0)], &[]),
            ("an entry past the last", vec![root(4)], &[]),
            ("an entry of a port that never samples", vec![root(3)], &[]),
            ("an edge on the root clock", vec![clocked(0)], &[]),
            ("no edge on a clock", vec![root(1)], &[]),
            ("a port on the root clock waits", Vec::new(), &[0]),
            ("a port that never samples waits", Vec::new(), &[2]),
        ];
        for (what, placed, waiting) in refused {
            assert!(!fits(placed, waiting), "{what}");
        }
        assert!(!fits(Vec::new(), &[9]), "no port waits");
    }

    /// An output's next change placed again at the instant it holds leaves the queue as it is; a new instant or
    /// none replaces it, and none after none changes nothing.
    #[test]
    fn a_next_change_placed_again_at_its_instant_leaves_the_queue_unchanged() {
        let (slot, ps) = (SlotId::new(1), Instant::from_ps);
        let mut q = TimerQueue::of_model(false, (Vec::new(), Vec::new()));
        let mut place = |at: Option<u64>| {
            let moved = q.place_next((0, at.map(ps)), slot);
            (moved, q.placed, q.queue.len())
        };
        assert_eq!(place(Some(5)), (true, 1, 1), "placed");
        assert_eq!(place(Some(5)), (false, 1, 1), "kept");
        assert_eq!(place(Some(6)), (true, 2, 1), "moved");
        assert_eq!(place(None), (true, 3, 0), "cancelled");
        assert_eq!(place(None), (false, 3, 0), "none after none");
        assert_eq!(place(Some(6)), (true, 4, 1), "placed again");
        assert_eq!(q.take_due(ps(6)).map(|(at, _)| at), Some(ps(6)));
        assert!(
            q.place_next((0, Some(ps(6))), slot),
            "the taken change is no longer placed"
        );
    }

    /// A port's sampling asked while one is scheduled keeps the scheduled one, every entry of it; the first sampling
    /// of the instant latches every port waiting then, and each entry left keeps the latch of its port.
    #[test]
    fn a_scheduled_sampling_stays_and_its_latch_reaches_every_entry_of_the_instant() {
        let (slot, ps) = (SlotId::new(1), Instant::from_ps);
        let mut q = TimerQueue::of_model(
            false,
            (vec![(places(&[0, 2]), 1), (places(&[1]), 1)], Vec::new()),
        );
        q.sample(0, (ps(10), None), slot);
        q.sample(0, (ps(20), None), slot);
        q.sample(1, (ps(10), None), slot);
        let instants: Vec<_> = q
            .samplings()
            .0
            .iter()
            .map(|&(entry, at, ..)| (entry, at))
            .collect();
        assert_eq!(
            instants,
            [(0, ps(10)), (1, ps(10)), (2, ps(10))],
            "the second ask kept the first"
        );
        let sampling = |entry, port, reaction, fresh| {
            Some((
                ps(10),
                Due::Sample(Sampling {
                    entry,
                    port,
                    reaction,
                    fresh,
                }),
            ))
        };
        assert_eq!(
            q.take_due(ps(10)),
            sampling(0, 0, 0, None),
            "the first latches"
        );
        let mut latched = Vec::new();
        let fresh = q.latch((0, ps(10)), |port| {
            latched.push(port);
            port == 0
        });
        assert_eq!(
            (fresh, latched),
            (true, vec![0, 1]),
            "the firing port first, then the one waiting"
        );
        assert_eq!(
            q.take_due(ps(10)),
            sampling(2, 1, 0, Some(false)),
            "in place order"
        );
        assert_eq!(
            q.take_due(ps(10)),
            sampling(1, 0, 1, Some(true)),
            "each with its port's latch"
        );
    }

    #[test]
    fn a_clock_change_moves_each_clocked_sampling_to_its_edge_and_a_stopped_clock_makes_it_wait() {
        let (slot, ps) = (SlotId::new(1), Instant::from_ps);
        let reactions = vec![
            (places(&[0]), 1),
            (places(&[1, 3]), 1),
            (places(&[2]), 1),
            (vec![AFTER_REACTIONS], 2),
        ];
        let mut q = TimerQueue::of_model(false, (reactions, Vec::new()));
        q.sample(0, (ps(10), Some(1)), slot);
        q.sample(1, (ps(20), Some(2)), slot);
        q.sample(2, (ps(30), Some(3)), slot);
        q.sample(4, (ps(40), None), slot);
        // Port 0's edge stays, port 1's comes later (both its entries, one per reaction), port 2's clock stopped;
        // port 3 has none, port 4 is on the root clock, whose edges never move.
        let now = [Some(ps(10)), Some(ps(25)), None];
        let mut asked = Vec::new();
        q.move_clocked(
            |port, edge| {
                asked.push((port, edge));
                now[port]
            },
            slot,
        );
        assert_eq!(asked, [(0, 1), (1, 2), (2, 3)]);
        let (placed, waiting) = q.samplings();
        assert_eq!(
            placed,
            [
                (0, ps(10), Some(1), None),
                (1, ps(25), Some(2), None),
                (2, ps(25), Some(2), None),
                (5, ps(40), None, None)
            ]
        );
        assert_eq!(waiting, [2]);
        assert_eq!(
            q.take_due(ps(40)).map(|(at, _)| at),
            Some(ps(10)),
            "port 0 kept its place"
        );
        assert_eq!(
            q.take_due(ps(40)).map(|(at, _)| at),
            Some(ps(25)),
            "port 1 moved"
        );
        let second = q.take_due(ps(40));
        assert!(
            matches!(second, Some((at, Due::Sample(s))) if at == ps(25) && (s.port, s.reaction) == (1, 1)),
            "and its second entry, for its second reaction"
        );
    }

    #[test]
    fn a_place_below_the_place_of_the_inputs_without_a_reaction_is_kept() {
        let last = usize::from(PLACES - 1);
        assert_eq!(place(last), Place(PLACES - 1));
        assert!(
            LineEntry::reaction(place(last), u16::MAX).0
                < LineEntry::reaction(AFTER_REACTIONS, 0).0,
            "the inputs without a reaction come after every reaction"
        );
        assert!(
            AFTER_REACTIONS.bits() < TIMELINE,
            "the place bits stay below the timeline tag"
        );
    }

    #[test]
    #[should_panic(expected = "fewer than 16 383 `#[on]` methods")]
    fn the_place_of_the_inputs_without_a_reaction_is_no_place_of_a_reaction() {
        let _ = place(usize::from(PLACES));
    }

    /// A model may have more than 2^16 flat input ports; the last one below 2^16 samples with the last port bits.
    #[test]
    fn the_last_sampling_port_takes_the_last_port_bits() {
        let (slot, at) = (SlotId::new(1), Instant::from_ps(10));
        let mut q = TimerQueue::of_model(false, (vec![(places(&[0]), (1 << 16) + 1)], Vec::new()));
        q.sample(usize::from(u16::MAX), (at, None), slot);
        let line = LineEntry::reaction(place(0), u16::MAX);
        assert_eq!(q.next_key(), Some((at, key(slot, line, false))));
    }

    #[test]
    #[should_panic(expected = "samples only flat input ports below 2^16")]
    fn a_sampling_of_an_input_port_past_the_port_bits_panics() {
        let mut q = TimerQueue::of_model(false, (vec![(places(&[0]), (1 << 16) + 1)], Vec::new()));
        q.sample(1 << 16, (Instant::from_ps(10), None), SlotId::new(1));
    }

    #[test]
    #[should_panic(expected = "fewer than 2^30 output ports")]
    fn an_output_port_past_the_output_bits_panics() {
        let _ = LineEntry::output(1 << 30);
    }

    /// A sampling that latched at its instant stays there when its clock moves: its entry left runs at that instant
    /// with the port's latch.
    #[test]
    fn a_clock_change_leaves_a_latched_sampling_at_its_instant() {
        let (slot, ps) = (SlotId::new(1), Instant::from_ps);
        let reactions = vec![(places(&[0, 1]), 1), (places(&[2]), 1)];
        let mut q = TimerQueue::of_model(false, (reactions, Vec::new()));
        q.sample(0, (ps(10), Some(1)), slot);
        q.sample(1, (ps(20), Some(2)), slot);
        assert!(matches!(q.take_due(ps(10)), Some((_, Due::Sample(s))) if s.reaction == 0));
        assert!(q.latch((0, ps(10)), |_| true));
        let mut asked = Vec::new();
        q.move_clocked(
            |port, edge| {
                asked.push((port, edge));
                Some(ps(30))
            },
            slot,
        );
        assert_eq!(asked, [(1, 2)], "only the unlatched sampling is asked");
        assert_eq!(
            q.samplings().0,
            [(1, ps(10), Some(1), Some(true)), (2, ps(30), Some(2), None)]
        );
        let left = q.take_due(ps(10));
        assert!(
            matches!(left, Some((at, Due::Sample(s))) if at == ps(10) && (s.reaction, s.fresh) == (1, Some(true))),
            "the entry left runs at its instant with the latch"
        );
    }

    /// Ahead of the first sampling of an instant, every port waiting then latches, in port order; ports sampled at
    /// another instant or latched already don't.
    #[test]
    fn the_ports_waiting_at_an_instant_latch_ahead_of_its_first_sampling() {
        let (slot, ps) = (SlotId::new(1), Instant::from_ps);
        let mut q = TimerQueue::of_model(false, (vec![(places(&[0]), 3)], Vec::new()));
        assert!(!q.latch_waiting(ps(10), |_| true), "an empty queue");
        q.sample(0, (ps(10), None), slot);
        q.sample(1, (ps(20), None), slot);
        q.sample(2, (ps(10), None), slot);
        assert!(!q.latch_waiting(ps(5), |_| true), "nothing at or before 5");
        let mut latched = Vec::new();
        let mut latch = |port| {
            latched.push(port);
            port == 2
        };
        assert!(q.latch_waiting(ps(10), &mut latch), "port 2 reacts");
        assert!(!q.latch_waiting(ps(10), &mut latch), "nothing waits");
        assert_eq!(latched, [0, 2]);
        assert!(
            !q.latch_waiting(ps(20), |_| false),
            "port 1 latched, unchanged"
        );
        let kept: Vec<_> = q.samplings().0.iter().map(|s| s.3).collect();
        assert_eq!(kept, [Some(false), Some(false), Some(true)]);
    }
}

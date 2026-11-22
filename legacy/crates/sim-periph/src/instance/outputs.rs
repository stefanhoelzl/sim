//! The outputs of a `#[model]` instance (ports.md "Value outputs", "Stream outputs"): each value output is a memo
//! the instance evaluates after a handler, and a receiver gets its net change per instant at the commit; each
//! stream output is handed at the commit and released after it, or, wired to nothing, released at the end of the
//! instant it pushed in, without a delivery.
//!
//! The output ports are flat: the ports of [`PortTable::outputs`] in table order (a port array's ports in index
//! order), then the stream outputs of [`PortTable::streams`]. A port's value is held twice, in the model's typed
//! store ([`ModelDef::Outputs`], one [`OutputSlot`] per value output, built once): as delivered at the last commit
//! and as evaluated last; the instance lists a port whose two differ ([`Outputs::changes`]), so a value that changes
//! and changes back in one instant is no change.
//!
//! ```text
//!  handler ──► refresh: red memo ──► ModelDef::output ──► Sink ──► OutputSlot (delivered, evaluated)
//!                                                            │
//!                                    changes ◄── differ ─────┘
//!  commit ──► evaluated becomes delivered ──► owner hands it ──► end of instant: streams released
//! ```

use std::any::Any;
use std::fmt::{self, Debug};

use sim_types::{BitSet, Instant};

use super::reads::PolledReads;
use crate::model::{ModelDef, OutputItem, OutputSink, PortTable, Stream};
use crate::request::MethodAnswer;
use crate::signal::Signal;
use crate::state::{self, StateError};
use crate::timer::TimerQueue;
use crate::track::{MemoId, Memos};
use crate::{SlotId, Timeline};

/// Where a wire takes its value: port `index` of value output `output` of the port table of `M`, carrying `V`, held
/// in `slot` of the model's output store (generated code only).
#[doc(hidden)]
pub struct ModelOutput<M: ModelDef, V> {
    /// The output's index in [`PortTable::outputs`].
    pub output: u16,
    /// The port of the output (0 for a single port).
    pub index: usize,
    /// The output's slot in the model's output store.
    pub slot: fn(&M::Outputs) -> &OutputSlot<V>,
}

impl<M: ModelDef, V> Debug for ModelOutput<M, V> {
    /// The output and its port; the slot is generated code.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelOutput")
            .field("output", &self.output)
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

impl<M: ModelDef, V> Clone for ModelOutput<M, V> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M: ModelDef, V> Copy for ModelOutput<M, V> {}

/// The slot of a value output in a model's output store ([`ModelDef::Outputs`]): per port of the output, its two
/// values from its first evaluation on, one as the last commit delivered it, the other as evaluated last (generated
/// code only).
#[doc(hidden)]
pub struct OutputSlot<V> {
    ports: Box<[Option<[V; 2]>]>,
}

impl<V> OutputSlot<V> {
    /// The slot of an output with `count` ports ([`crate::model::OutputDef::count`]), nothing evaluated.
    #[must_use]
    pub fn new(count: usize) -> Self {
        Self {
            ports: (0..count).map(|_| None).collect(),
        }
    }
}

impl<V> Debug for OutputSlot<V> {
    /// The number of ports; the values are the model's.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OutputSlot")
            .field("ports", &self.ports.len())
            .finish_non_exhaustive()
    }
}

/// Where a wire takes a stream: port `index` of stream output `stream` of the port table of `M`, read through `field`
/// with the index (generated code only).
#[doc(hidden)]
pub struct ModelStreamOutput<M, T> {
    /// The stream's index in [`PortTable::streams`].
    pub stream: u16,
    /// The port in a group of streams, 0 for a single stream.
    pub index: usize,
    /// The stream of a port.
    pub field: fn(&M, usize) -> &Stream<T>,
}

impl<M: ModelDef, T> ModelStreamOutput<M, T> {
    /// The stream it names in `model`.
    pub(crate) fn of(self, model: &M) -> &Stream<T> {
        (self.field)(model, self.index)
    }

    /// Its flat output port: after every value port, the ports of the streams before it, then its port in its group.
    pub(crate) fn flat(self) -> usize {
        let values = M::PORTS.outputs.iter().map(|def| def.count).sum::<usize>();
        let before = M::PORTS.streams.iter().take(usize::from(self.stream));
        values + before.map(|def| def.ports).sum::<usize>() + self.index
    }
}

impl<M, T> Debug for ModelStreamOutput<M, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ModelStreamOutput")
            .field("stream", &self.stream)
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

impl<M, T> Clone for ModelStreamOutput<M, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<M, T> Copy for ModelStreamOutput<M, T> {}

/// A value port: its output and index, whether it is listed as changed, which of its two values in its slot is the
/// delivered one, and whether the slot holds values evaluated since the last restore. Whether something consumes it
/// is its memo's member of [`Outputs::consumed`].
struct ValuePort {
    output: usize,
    index: usize,
    listed: bool,
    delivered: usize,
    primed: bool,
}

/// A stream port: its stream output and its port in a group, whether something consumes it, whether it is listed,
/// and the count its last commit delivered (for a stream nothing consumes, the count its last refresh saw). Whether
/// that count waits for its release at the end of the instant is its member of [`Outputs::releasing`].
#[derive(Clone, Copy, Debug)]
struct StreamPort {
    stream: usize,
    index: usize,
    consumed: bool,
    listed: bool,
    delivered: u64,
}

impl StreamPort {
    /// How many items its stream in `model` ever held.
    fn count<M: ModelDef>(&self, model: &M) -> u64 {
        let def = &M::PORTS.streams[self.stream];
        (def.count)(model, self.index)
    }
}

/// The outputs of an instance of `M`: its value ports with their memos from `base` on and their values in `store`,
/// its stream ports, and the ports listed as changed in the instant (capacities kept).
pub(super) struct Outputs<M: ModelDef> {
    values: Vec<ValuePort>,
    /// The memos of the consumed value ports (memo ids, from 0): a refresh visits only those of them that are red.
    consumed: BitSet,
    store: M::Outputs,
    streams: Vec<StreamPort>,
    /// The stream ports whose delivered count waits for its release at the end of the instant.
    releasing: BitSet,
    /// The stream ports that pushed since the last refresh, as the tracking took them
    /// ([`crate::track::Logged::take_pushed`]): a set of the stream ports, so a member is one of them.
    pushed: BitSet,
    changes: Vec<Signal>,
    base: usize,
    /// The polled inputs each watched value port reads.
    reads: PolledReads,
}

impl<M: ModelDef> Outputs<M> {
    /// The outputs of `M`'s port table, their memos from `base` on; every port consumed.
    pub(super) fn new(base: usize) -> Self {
        let table: &PortTable<M> = &M::PORTS;
        let values = (table.outputs.iter().enumerate())
            .flat_map(|(output, def)| (0..def.count).map(move |index| (output, index)))
            .map(|(output, index)| ValuePort {
                output,
                index,
                listed: false,
                delivered: 0,
                primed: false,
            });
        let values: Vec<ValuePort> = values.collect();
        let memos = base + values.len();
        let consumed = BitSet::from_fn(memos, |id| id >= base);
        // The clock output ports come after the value and stream ports (`ModelDef::CLOCK_OUTPUTS`).
        let ports = M::CLOCK_OUTPUTS.iter().flatten().max().map_or(0, |p| p + 1);
        let reads = PolledReads::new(values.len(), ports);
        let streams = (table.streams.iter().enumerate())
            .flat_map(|(stream, def)| (0..def.ports).map(move |index| (stream, index)))
            .map(|(stream, index)| StreamPort {
                stream,
                index,
                consumed: true,
                listed: false,
                delivered: 0,
            });
        let streams: Vec<StreamPort> = streams.collect();
        Self {
            values,
            consumed,
            store: M::Outputs::default(),
            releasing: BitSet::new(streams.len()),
            pushed: BitSet::new(streams.len()),
            streams,
            changes: Vec::new(),
            base,
            reads,
        }
    }

    /// The number of memos the value ports take.
    pub(super) fn memos(&self) -> usize {
        self.values.len()
    }

    /// The memos of the consumed value ports (memo ids, from 0). The memo of a port nothing consumes is never
    /// evaluated, so it stays red and isn't a member.
    pub(super) const fn consumed(&self) -> &BitSet {
        &self.consumed
    }

    /// The first word of [`Outputs::consumed`] that can hold a member: the one of the value ports' first memo.
    pub(super) const fn first_word(&self) -> usize {
        self.base / 64
    }

    /// The polled inputs the watched value outputs and clock outputs read.
    pub(super) const fn reads_mut(&mut self) -> &mut PolledReads {
        &mut self.reads
    }

    /// Where the stream ports that pushed go before a refresh ([`crate::instance::Tracked::take_pushed`]).
    pub(super) const fn pushed_mut(&mut self) -> &mut BitSet {
        &mut self.pushed
    }

    /// The cells of the joined polled inputs, which the start's joins order by.
    pub(super) fn reads_cells(&self) -> &[(u32, usize)] {
        self.reads.cells()
    }

    /// The memo of value port `port`.
    pub(super) const fn memo(&self, port: usize) -> MemoId {
        MemoId::new(self.base + port)
    }

    /// The memo of output port `port` if it is a value port.
    pub(super) fn value_memo(&self, port: usize) -> Option<MemoId> {
        (port < self.memos()).then_some(self.memo(port))
    }

    /// The flat port of `port`.
    pub(super) fn flat<V>(port: ModelOutput<M, V>) -> usize {
        let before = M::PORTS.outputs.iter().take(usize::from(port.output));
        before.map(|def| def.count).sum::<usize>() + port.index
    }

    /// Fixes whether flat port `port` is consumed (`consumed(port)`).
    pub(super) fn consume(&mut self, consumed: &mut dyn FnMut(usize) -> bool) {
        for port in 0..self.values.len() {
            self.set_consumed(port, consumed(port));
        }
        let first = self.values.len();
        for (n, stream) in self.streams.iter_mut().enumerate() {
            stream.consumed = consumed(first + n);
        }
    }

    /// Value port `port` (flat, a value port as for [`Outputs::memo`]) is consumed if `consumed` (a lazy pin's
    /// drive, ports.md "Guarantees").
    pub(super) fn set_consumed(&mut self, port: usize, consumed: bool) {
        let id = self.base + port;
        if consumed {
            self.consumed.insert(id);
        } else {
            self.consumed.remove(id);
        }
    }

    /// The values of `port` over `span` into `out` if its memo is red (a lazy pin's drive, ports.md "Guarantees"):
    /// evaluated in its memo, which holds until a cell it read changes or the value's next change after the end of
    /// `span`, with nothing listed or placed ([`Walk`]). Whether it was red.
    pub(super) fn walk_stale<V: OutputItem>(
        &mut self,
        model: &M,
        memos: &mut Memos<'_, MethodAnswer>,
        port: ModelOutput<M, V>,
        (span, out): ((Instant, Instant), &mut Vec<V>),
    ) -> bool {
        let id = MemoId::new(self.base + Self::flat(port));
        if !memos.is_red(id) {
            return false;
        }
        let which = M::PORTS.outputs[usize::from(port.output)].which;
        let mut walk = Walk { span, out };
        let store = &mut self.store;
        memos.recompute(id, || {
            model.output(which, port.index, store, &mut walk);
        });
        memos.watch_lazy();
        true
    }

    /// The values of port `index` of output `output` of `model` over `span` into `out` ([`Walk`]), evaluated into a
    /// store of its own, outside every memo: a host's read of a lazy pin, which changes nothing. Not generic over
    /// the value type: the walk's store takes it.
    pub(super) fn peek(
        model: &M,
        (output, index): (u16, usize),
        (span, out): ((Instant, Instant), &mut dyn Any),
    ) {
        let which = M::PORTS.outputs[usize::from(output)].which;
        let mut store = M::Outputs::default();
        let mut walk = Walk { span, out };
        let order = sim_types::track::order();
        sim_types::track::at(span.1, order, || {
            model.output(which, index, &mut store, &mut walk);
        });
    }

    /// The ports listed as changed in the instant.
    pub(super) fn changes(&self) -> &[Signal] {
        &self.changes
    }

    /// Whether a port is listed or a delivered stream waits for its release.
    pub(super) fn has_end_work(&self) -> bool {
        !self.changes.is_empty() || !self.releasing.is_empty()
    }

    /// The delivered value of `port`, `None` before its first evaluation since the build or the last restore.
    pub(super) fn delivered<V: OutputItem>(&self, port: ModelOutput<M, V>) -> Option<&V> {
        let value = &self.values[Self::flat(port)];
        let held = (port.slot)(&self.store).ports[port.index].as_ref();
        held.filter(|_| value.primed)
            .map(|held| &held[value.delivered])
    }

    /// The value of `port` its last evaluation gave: the listed one if it changed since the last commit, else the
    /// delivered one; `None` before its first evaluation (a join at the start reads its source's current value).
    pub(super) fn current<V: OutputItem>(&self, port: ModelOutput<M, V>) -> Option<&V> {
        let value = &self.values[Self::flat(port)];
        let held = (port.slot)(&self.store).ports[port.index].as_ref();
        let at = if value.listed {
            1 - value.delivered
        } else {
            value.delivered
        };
        held.filter(|_| value.primed).map(|held| &held[at])
    }

    /// After a handler at `now` in instance `slot`: each consumed value port whose memo is red is evaluated (only
    /// those whose memo isn't green without an expiry are visited, word by word, [`Memos::red_word`]), and,
    /// if a stream `pushed` (the framework watches their cells), each stream that pushed compared with its delivered
    /// count; a port whose value differs from the delivered one is listed, one that came back is no longer. A stream
    /// nothing consumes is never listed: the items it pushed since its last refresh wait for their release at the
    /// end of the instant, as no receiver samples them. The next change of a timeline output is placed in `timers`;
    /// whether the queue changed (its head may have moved).
    pub(super) fn refresh(
        &mut self,
        model: &M,
        (memos, timers): (&mut Memos<'_, MethodAnswer>, &mut TimerQueue),
        (now, slot, pushed): (Instant, SlotId, bool),
    ) -> bool {
        let mut moved = false;
        for w in self.first_word()..self.consumed.words().len() {
            let mut red = memos.red_word(&self.consumed, w);
            while red != 0 {
                let id = MemoId::new(w * 64 + red.trailing_zeros() as usize);
                red &= red - 1;
                let next = self.evaluate(model, memos, (id, now));
                moved |= next.is_some_and(|next| timers.place_next(next, slot));
            }
        }
        if pushed {
            self.compare_streams(model);
        }
        moved
    }

    /// The value port of memo `id` evaluated at `now` if its memo is red ([`Outputs::refresh`]): listed if its value
    /// differs from the delivered one, no longer if it came back. The next change of a timeline output, with its
    /// port.
    #[inline]
    fn evaluate(
        &mut self,
        model: &M,
        memos: &mut Memos<'_, MethodAnswer>,
        (id, now): (MemoId, Instant),
    ) -> Option<(usize, Option<Instant>)> {
        if !memos.is_red(id) {
            return None;
        }
        let port = id.index() - self.base;
        let value = &mut self.values[port];
        let (which, index) = (M::PORTS.outputs[value.output].which, value.index);
        let mut sink = Sink {
            port: value,
            index,
            now,
            changed: false,
            timeline: false,
            next: None,
        };
        memos.recompute(id, || {
            model.output(which, index, &mut self.store, &mut sink);
        });
        self.reads.check(port, memos.mask(id));
        let (changed, timeline, next) = (sink.changed, sink.timeline, sink.next);
        list(&mut self.changes, (port, &mut value.listed), changed);
        timeline.then_some((port, next))
    }

    /// Each stream that pushed ([`Outputs::pushed`]) compared with its delivered count ([`Outputs::refresh`]): no
    /// count changes without a push of its own.
    fn compare_streams(&mut self, model: &M) {
        let first = self.values.len();
        for n in &self.pushed {
            let stream = &mut self.streams[n];
            let count = stream.count(model);
            if stream.consumed {
                let changed = count != stream.delivered;
                list(&mut self.changes, (first + n, &mut stream.listed), changed);
            } else if count != stream.delivered {
                stream.delivered = count;
                self.releasing.insert(n);
            }
        }
    }

    /// The commit delivered the listed ports: each one's evaluated value becomes its delivered one, and each listed
    /// stream's count waits for its release.
    pub(super) fn commit(&mut self, model: &M) {
        let values = self.values.len();
        for signal in self.changes.drain(..) {
            let port = signal.port();
            if let Some(value) = self.values.get_mut(port) {
                value.delivered = 1 - value.delivered;
                value.listed = false;
            } else {
                let stream = &mut self.streams[port - values];
                stream.delivered = stream.count(model);
                stream.listed = false;
                self.releasing.insert(port - values);
            }
        }
    }

    /// The end of the instant: every stream the commit handed releases the items its receivers took (they keep
    /// their own copies), and every stream nothing consumes the items it pushed.
    pub(super) fn release(&mut self, model: &mut M) {
        while let Some(n) = self.releasing.next(0) {
            self.releasing.remove(n);
            let stream = &self.streams[n];
            let def = &M::PORTS.streams[stream.stream];
            (def.release)(model, stream.index, stream.delivered);
        }
    }

    /// Appends what each stream port delivered: its count at the last commit and whether its release waits (the
    /// snapshot; the stream itself is the model's field).
    pub(super) fn save(&self, out: &mut Vec<u8>) {
        for (n, stream) in self.streams.iter().enumerate() {
            let release = self.releasing.contains(n);
            out.extend_from_slice(&state::encode(&(stream.delivered, release)));
        }
    }

    /// Reads what each stream port delivered from the front of `bytes`, in port order, and takes it if `write`.
    pub(super) fn load(&mut self, bytes: &mut &[u8], write: bool) -> Result<(), StateError> {
        for (n, stream) in self.streams.iter_mut().enumerate() {
            let ((delivered, release), rest) = state::take::<(u64, bool)>(bytes)?;
            *bytes = rest;
            if write {
                stream.delivered = delivered;
                set_member(&mut self.releasing, n, release);
            }
        }
        Ok(())
    }

    /// After a restore: the values evaluate again as their first evaluation (the receivers hold what was
    /// delivered), and nothing is listed until the next refresh compares each stream with its restored delivery:
    /// every stream port counts as pushed for it.
    pub(super) fn restored(&mut self) {
        self.changes.clear();
        self.pushed.fill_with(|_| u64::MAX);
        for value in &mut self.values {
            value.primed = false;
            value.listed = false;
        }
        for stream in &mut self.streams {
            stream.listed = false;
        }
    }
}

/// Lists flat port `port` in `changes` if its value `differs` from the delivered one, or takes it out if it was
/// listed and doesn't any more; nothing while it stays as listed. Inline, as most evaluations change nothing.
#[inline]
fn list(changes: &mut Vec<Signal>, (port, was): (usize, &mut bool), differs: bool) {
    if differs == *was {
        return;
    }
    if differs {
        changes.push(Signal::new(port));
    } else {
        changes.retain(|signal| signal.port() != port);
    }
    *was = differs;
}

/// Makes `n` a member of `set` if `member`, else not.
fn set_member(set: &mut BitSet, n: usize, member: bool) {
    if member {
        set.insert(n);
    } else {
        set.remove(n);
    }
}

/// The sink of one value port's evaluation at `now`: whether the value differs from the delivered one, and the next
/// change of a timeline output.
struct Sink<'a> {
    port: &'a mut ValuePort,
    index: usize,
    now: Instant,
    changed: bool,
    timeline: bool,
    next: Option<Instant>,
}

impl OutputSink for Sink<'_> {
    fn put<V: OutputItem>(&mut self, slot: &mut OutputSlot<V>, value: V) {
        let port = &mut *self.port;
        match &mut slot.ports[self.index] {
            Some(held) if port.primed => {
                self.changed = value != held[port.delivered];
                held[1 - port.delivered] = value;
            }
            held => {
                *held = Some([value.clone(), value]);
                port.primed = true;
            }
        }
    }

    fn put_timeline<T: Timeline<Value: OutputItem>>(
        &mut self,
        slot: &mut OutputSlot<T::Value>,
        timeline: T,
    ) {
        let next = timeline.next_change(self.now);
        if let Some(at) = next {
            sim_types::track::expire(at);
        }
        (self.timeline, self.next) = (true, next);
        self.put(slot, timeline.value_at(self.now));
    }
}

/// The sink of a walk of a lazy pin's drive over `span`, from the pin's last resolution to the instant of the read
/// (ports.md "Guarantees"): `out`, a `Vec` of the value type, takes the value at the start of the span and at each
/// change of a timeline in it, and the frame's expiry the timeline's next change after it. The slot is left as it
/// is: a lazy drive delivers nothing.
struct Walk<'a> {
    span: (Instant, Instant),
    out: &'a mut dyn Any,
}

impl Walk<'_> {
    /// `value` taken.
    fn take<V: OutputItem>(&mut self, value: V) {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: walk-value-type the walk's store holds the value type of the port \
                      it walks"
        )]
        let out = self
            .out
            .downcast_mut::<Vec<V>>()
            .expect("a store of the port's value type");
        out.push(value);
    }
}

impl OutputSink for Walk<'_> {
    fn put<V: OutputItem>(&mut self, _: &mut OutputSlot<V>, value: V) {
        self.take(value);
    }

    fn put_timeline<T: Timeline<Value: OutputItem>>(
        &mut self,
        _: &mut OutputSlot<T::Value>,
        timeline: T,
    ) {
        let (mut at, now) = self.span;
        self.take(timeline.value_at(at));
        while let Some(next) = timeline.next_change(at) {
            if next > now {
                sim_types::track::expire(next);
                return;
            }
            self.take(timeline.value_at(next));
            at = next;
        }
    }
}

#[cfg(test)]
#[path = "outputs_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "stream_count_tests.rs"]
mod stream_count_tests;

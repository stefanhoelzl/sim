//! The instantiations of the run code (profiling.md "Choosing the instantiation"): the executor's slice and what it
//! calls are generic over a [`ProfileHooks`], chosen by the recorder the machine was built with
//! ([`crate::Recorder`]), the same for every slice. [`NoopHooks`] is the production code: its probes are empty and
//! their arguments free of side effects, so they compile away. [`CountingHooks`] adds to the run counters only.
//! [`RecordingHooks`] also times frames on the system's [`Frames`].
//!
//! Hook sites call the hooks without a branch: a branch on the instantiation would leave the implicit `else` of every
//! site uncovered in the profiled instantiation and the probe uncovered in the other, and coverage merges the
//! instantiations of a function by their highest count, so neither reaches 100 %.

use std::num::TryFromIntError;

use sim_engine::{EngineFrame, EngineProbe, ImageKind, SlowCall, discard_allocs, take_allocs};
use sim_host::host_ticks;
use sim_periph::Fire;
use sim_profile::{AccessClass, Component, Counter, Frames, Root, Settled, StackKey, TimerWork};
use sim_types::ActiveSet;

use crate::cache::ImageEntries;
use crate::recorder::Counts;

/// The profiler's open frames of a full recorder: what the probes of [`RecordingHooks`] work on (`None` for the other
/// recorders). A probe takes this and not the whole [`crate::system::System`], so that the routed MMIO path can probe
/// while it holds the system's parts.
pub(crate) type OpenFrames = Option<Box<Frames>>;

/// The probes of one instantiation of the run code. Every probe does nothing by default: the default is the
/// production code ([`NoopHooks`]).
pub(crate) trait ProfileHooks {
    /// Adds `n` to the run counter `counter` (the static form of [`Counts::count`]).
    #[inline]
    fn counter(counts: &Counts, counter: Counter, n: u64) {
        let _ = (counts, counter, n);
    }
    /// The `mmio` count now, where a register frame closes with the accesses admitted across it (0 where nothing
    /// times frames).
    #[inline]
    fn admitted(counts: &Counts) -> u64 {
        let _ = counts;
        0
    }
    /// Opens a frame of `key` now.
    #[inline]
    fn open(rec: &mut OpenFrames, key: StackKey) {
        let _ = (rec, key);
    }
    /// Opens a frame now of `component` for the model in `slot` with `extra` (as in [`StackKey`]), rooted at the guest
    /// PC last noted ([`ProfileHooks::root`]).
    #[inline]
    fn open_at(rec: &mut OpenFrames, component: Component, slot: u16, extra: u16) {
        let _ = (rec, component, slot, extra);
    }
    /// [`ProfileHooks::open_at`] with the parts made by `parts` (not called when not recording), for sites that must
    /// look them up.
    #[inline]
    fn open_with(rec: &mut OpenFrames, parts: impl FnOnce() -> (Component, u16, u16)) {
        let _ = (rec, parts);
    }
    /// Closes the innermost frame now.
    #[inline]
    fn close(rec: &mut OpenFrames) {
        let _ = rec;
    }
    /// Closes the innermost frame now, booking `calls` calls to its key instead of one.
    #[inline]
    fn close_counted(rec: &mut OpenFrames, calls: u64) {
        let _ = (rec, calls);
    }
    /// Notes `root` as the root of the frames opened from now on: the guest PC of the instruction that makes the slow
    /// path calls that follow, `guest:(time)` for the work of an instant.
    #[inline]
    fn root(rec: &mut OpenFrames, root: Root) {
        let _ = (rec, root);
    }
    /// Books one counted event, without a frame, to the key of `component` and the `extra` that `extra` gives (not
    /// called when not recording), rooted as the frames are ([`ProfileHooks::root`]).
    #[inline]
    fn count(rec: &mut OpenFrames, component: Component, extra: impl FnOnce() -> u16) {
        let _ = (rec, component, extra);
    }
    /// The handler frame now innermost ran the timer that `handler` gives (a trigger's index plus one, 0 for none; not
    /// called when not recording), known once it has run: the frame's key takes it.
    #[inline]
    fn timer(rec: &mut OpenFrames, handler: impl FnOnce() -> u16) {
        let _ = (rec, handler);
    }
    /// Books one count of the settle loop of the instant ([`Settled`]) for the model in the slot (0 for none) that
    /// `parts` gives with the count (not called when not recording), without a frame, rooted as the frames are.
    #[inline]
    fn settled(rec: &mut OpenFrames, parts: impl FnOnce() -> (u16, Settled)) {
        let _ = (rec, parts);
    }
    /// A probe of the engine during a run: its frames, and the run counters it carries; `images` names the register
    /// behind an access the register image served.
    #[inline]
    fn engine(
        rec: &mut OpenFrames,
        counts: &Counts,
        images: &ImageEntries,
        probe: EngineProbe<'_>,
    ) {
        let _ = (rec, counts, images, probe);
    }
    /// A core event begins: `before` (not called when not recording) reads the exceptions active now.
    #[inline]
    fn event_begin(rec: &mut OpenFrames, before: impl FnOnce() -> ActiveSet) {
        let _ = (rec, before);
    }
    /// The core event whose frame is the innermost open one, started at `root`, ended: `after` (not called when not
    /// recording) reads the exceptions active now and the PC. The frame becomes the entry or return it was
    /// ([`Frames::end_event`]). The root of the event's instant.
    #[inline]
    fn event_end(
        rec: &mut OpenFrames,
        root: Root,
        after: impl FnOnce() -> (ActiveSet, u32),
    ) -> Root {
        let _ = (rec, after);
        root
    }
}

/// The production instantiation (a recorder that is off): every probe is empty.
pub(crate) enum NoopHooks {}

impl ProfileHooks for NoopHooks {}

/// The instantiation of a counting recorder: the run counters count, nothing is timed.
pub(crate) enum CountingHooks {}

impl ProfileHooks for CountingHooks {
    #[inline]
    fn counter(counts: &Counts, counter: Counter, n: u64) {
        counts.add(counter, n);
    }

    #[inline]
    fn engine(_: &mut OpenFrames, counts: &Counts, _: &ImageEntries, probe: EngineProbe<'_>) {
        count_probe(counts, probe);
    }
}

/// The run counters an engine probe carries (profiling.md "Choosing the instantiation").
#[inline]
fn count_probe(counts: &Counts, probe: EngineProbe<'_>) {
    match probe {
        EngineProbe::Open(EngineFrame::Interpret { .. }) => counts.add(Counter::Interpreted, 1),
        EngineProbe::At { call } => {
            let counter = match call {
                SlowCall::Load => Counter::SlowLoads,
                SlowCall::Store => Counter::SlowStores,
                SlowCall::Helper => Counter::HelperCalls,
            };
            counts.add(counter, 1);
        }
        EngineProbe::Translated => counts.add(Counter::Translations, 1),
        EngineProbe::Flushed => counts.add(Counter::Flushes, 1),
        EngineProbe::Ran { dispatched } => counts.add(Counter::Blocks, dispatched),
        EngineProbe::Formed(stats) => {
            for (counter, n) in Counter::REGION.into_iter().zip(stats.counts()) {
                counts.add(counter, n);
            }
        }
        EngineProbe::Open(_)
        | EngineProbe::Close(_)
        | EngineProbe::Served { .. }
        | EngineProbe::ImageServed { .. } => {}
    }
}

/// The instantiation of a full recorder: the run counters count and the probes time frames on the system's [`Frames`].
pub(crate) enum RecordingHooks {}

impl ProfileHooks for RecordingHooks {
    #[inline]
    fn counter(counts: &Counts, counter: Counter, n: u64) {
        counts.add(counter, n);
    }

    #[inline]
    fn admitted(counts: &Counts) -> u64 {
        counts.get(Counter::Mmio)
    }

    #[inline]
    fn open(rec: &mut OpenFrames, key: StackKey) {
        if let Some(frames) = rec.as_deref_mut() {
            attribute_allocs(frames);
            frames.open(key, host_ticks());
        }
    }

    #[inline]
    fn open_at(rec: &mut OpenFrames, component: Component, slot: u16, extra: u16) {
        if let Some(frames) = rec.as_deref_mut() {
            attribute_allocs(frames);
            let key = StackKey {
                slot,
                extra,
                ..key(frames.root(), component)
            };
            frames.open(key, host_ticks());
        }
    }

    #[inline]
    fn open_with(rec: &mut OpenFrames, parts: impl FnOnce() -> (Component, u16, u16)) {
        if rec.is_some() {
            let (component, slot, extra) = parts();
            Self::open_at(rec, component, slot, extra);
        }
    }

    #[expect(
        clippy::inline_always,
        reason = "s3_timer callgrind, gate profile: LLVM keeps `close` (no argument to fold) out of line, costing the \
                  call and the saving of five registers on each of its 44 k calls per 100 timer events"
    )]
    #[inline(always)]
    fn close(rec: &mut OpenFrames) {
        Self::close_counted(rec, 1);
    }

    #[expect(clippy::inline_always, reason = "as `close`")]
    #[inline(always)]
    fn close_counted(rec: &mut OpenFrames, calls: u64) {
        if let Some(frames) = rec.as_deref_mut() {
            attribute_allocs(frames);
            frames.close_counted(host_ticks(), calls);
            discard_allocs();
        }
    }

    #[inline]
    fn root(rec: &mut OpenFrames, root: Root) {
        if let Some(frames) = rec.as_deref_mut() {
            frames.set_root(root);
        }
    }

    #[inline]
    fn count(rec: &mut OpenFrames, component: Component, extra: impl FnOnce() -> u16) {
        if let Some(frames) = rec.as_deref_mut() {
            frames.count(component, (0, extra()), 1);
        }
    }

    #[inline]
    fn timer(rec: &mut OpenFrames, handler: impl FnOnce() -> u16) {
        if let Some(frames) = rec.as_deref_mut() {
            frames.set_handler(handler());
        }
    }

    #[inline]
    fn settled(rec: &mut OpenFrames, parts: impl FnOnce() -> (u16, Settled)) {
        if let Some(frames) = rec.as_deref_mut() {
            let (slot, count) = parts();
            frames.count(Component::Settle, (slot, count.extra()), 1);
        }
    }

    /// The slow call's root is the PC its `SlowCall` site set (profiling.md "Roots"); an access the register image
    /// served is rooted there too (no `At` precedes it) and counts for its register (profiling.md "Image-served
    /// accesses").
    #[inline]
    fn engine(
        rec: &mut OpenFrames,
        counts: &Counts,
        images: &ImageEntries,
        probe: EngineProbe<'_>,
    ) {
        count_probe(counts, probe);
        match probe {
            EngineProbe::Open(frame) => RecordingHooks::open(rec, engine_key(frame)),
            EngineProbe::Close(_) => RecordingHooks::close(rec),
            EngineProbe::At { .. } => RecordingHooks::root(rec, Root::Pc(counts.slow_pc())),
            EngineProbe::Served { store, code } => {
                RecordingHooks::count(rec, Component::Access, || served_extra(store, code));
            }
            EngineProbe::ImageServed {
                mapping,
                slot,
                kind,
            } => {
                RecordingHooks::root(rec, Root::Pc(counts.slow_pc()));
                if let (Some(frames), Some((owner, index))) =
                    (rec.as_deref_mut(), images.register_of(mapping, slot))
                {
                    let store = kind == ImageKind::Store;
                    let extra = StackKey::register_extra(slot_key(index), store);
                    frames.count(Component::Mmio, (slot_key(owner), extra), 1);
                }
            }
            EngineProbe::Translated
            | EngineProbe::Flushed
            | EngineProbe::Ran { .. }
            | EngineProbe::Formed(_) => {}
        }
    }

    #[inline]
    fn event_begin(rec: &mut OpenFrames, before: impl FnOnce() -> ActiveSet) {
        if let Some(frames) = rec.as_deref_mut() {
            frames.begin_event(before());
        }
    }

    #[inline]
    fn event_end(
        rec: &mut OpenFrames,
        root: Root,
        after: impl FnOnce() -> (ActiveSet, u32),
    ) -> Root {
        match rec.as_deref_mut() {
            Some(frames) => {
                let (active, pc) = after();
                frames.end_event(root, active, pc)
            }
            None => root,
        }
    }
}

/// Gives the innermost open frame the heap allocations this thread made since the last probe (A-heap-peak,
/// profiling.md "Frames and the host clock"): each probe is a frame boundary, so they happened while that frame was
/// innermost.
#[inline]
fn attribute_allocs(frames: &mut Frames) {
    let allocs = take_allocs();
    frames.add_allocs(allocs.count, allocs.bytes);
}

/// The key of a frame that has only a root and a component.
pub(crate) const fn key(root: Root, component: Component) -> StackKey {
    StackKey {
        root,
        exception: 0,
        component,
        slot: 0,
        handler: 0,
        extra: 0,
    }
}

/// The number a profile key gives `index`: the slot of a model (a `usize` or a place's short target's `u32`), the
/// index of one of its registers or ports, or a trigger's index plus one.
pub(crate) fn slot_key<I>(index: I) -> u16
where
    u16: TryFrom<I, Error = TryFromIntError>,
{
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: profile-key-u16 a built machine has at most `Row::LAST` slots, a \
                  register index lies below its image slot, and a model's ports and triggers are fields of its struct"
    )]
    u16::try_from(index).expect("an index a profile key names fits a u16")
}

/// The `handler` of a timer frame for what the firing ran: the trigger's index plus one, 0 for the framework's own.
pub(crate) fn timer_handler(fire: Fire) -> u16 {
    match fire {
        Fire::Trigger(index) => slot_key(index + 1),
        Fire::Nothing | Fire::Framework => 0,
    }
}

/// The key of the frame around `System::plan` (the agenda's part of a slice): time-driven work.
pub(crate) const fn plan_key() -> StackKey {
    StackKey {
        extra: TimerWork::Plan.extra(),
        ..key(Root::Time, Component::Timers)
    }
}

/// The parts of the frame of a handler of the model in `slot` that the machine started (a timer entry).
pub(crate) fn handler_parts(slot: usize) -> (Component, u16, u16) {
    (Component::Handler, slot_key(slot), 0)
}

/// The `extra` of the `access` key of an access the engine's slow path served itself (a store if `store`): into a code
/// page if `code`, else across a border.
fn served_extra(store: bool, code: bool) -> u16 {
    let class = if code {
        AccessClass::Code
    } else {
        AccessClass::Crossing
    };
    StackKey::access_extra(store, class)
}

/// The key of an engine frame: the block's start PC as its root.
fn engine_key(frame: EngineFrame) -> StackKey {
    match frame {
        EngineFrame::Interpret { pc } => key(Root::Pc(pc), Component::Interp),
        EngineFrame::Translate { pc } | EngineFrame::Install { pc } => {
            key(Root::Pc(pc), Component::Translate)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_profile::Transition;

    #[test]
    fn probes_without_a_window_do_nothing() {
        let mut none: OpenFrames = None;
        RecordingHooks::open_at(&mut none, Component::Helper, 0, 0);
        RecordingHooks::root(&mut none, Root::Pc(0x0800_0004));
        RecordingHooks::close_counted(&mut none, 0);
        assert!(none.is_none());
    }

    /// The timer's handler is made only for a window that is open, and the innermost frame takes it (one closure
    /// type: one instantiation covers both).
    #[test]
    fn the_timer_handler_is_made_only_while_recording() {
        let mut made = 0;
        let mut handler = || {
            made += 1;
            3
        };
        let mut none: OpenFrames = None;
        NoopHooks::timer(&mut none, &mut handler);
        RecordingHooks::timer(&mut none, &mut handler);
        assert!(none.is_none());
        let mut rec: OpenFrames = Some(Box::new(Frames::new()));
        RecordingHooks::root(&mut rec, Root::Time);
        RecordingHooks::open_at(&mut rec, Component::Handler, 2, 0);
        RecordingHooks::timer(&mut rec, &mut handler);
        RecordingHooks::close(&mut rec);
        assert_eq!(made, 1, "made once, for the open window");
        let at = StackKey {
            slot: 2,
            handler: 3,
            ..key(Root::Time, Component::Handler)
        };
        assert_eq!(rec.unwrap().aggregate().get(&at).map(|v| v.calls), Some(1));
    }

    /// A core event of `P` that enters exception 16 with the PC at its handler, in `rec`: the root of its instant
    /// and how often the readers of the core ran (one closure type per `P`: one instantiation covers both).
    fn entry<P: ProfileHooks>(rec: &mut OpenFrames) -> (Root, u32) {
        let reads = std::cell::Cell::new(0);
        let root = Root::Pc(0x0800_0400);
        P::event_begin(rec, || {
            reads.set(reads.get() + 1);
            ActiveSet::default()
        });
        P::open(rec, key(root, Component::Nvic));
        let instant = P::event_end(rec, root, || {
            reads.set(reads.get() + 1);
            let mut words = [0; 16];
            words[0] = 1 << 16;
            (ActiveSet::from_words(words), 0x0800_0060)
        });
        P::close(rec);
        (instant, reads.get())
    }

    #[test]
    fn the_event_hooks_read_the_core_only_for_a_window_that_is_open() {
        let root = Root::Pc(0x0800_0400);
        assert_eq!(entry::<NoopHooks>(&mut None), (root, 0));
        assert_eq!(entry::<RecordingHooks>(&mut None), (root, 0));
        let mut rec: OpenFrames = Some(Box::new(Frames::new()));
        assert_eq!(
            entry::<RecordingHooks>(&mut rec),
            (Root::Pc(0x0800_0060), 2)
        );
        let frames = rec.as_deref().unwrap();
        let entered = StackKey {
            root: Root::Pc(0x0800_0060),
            exception: 16,
            extra: Transition::Entry.extra(),
            ..key(root, Component::Nvic)
        };
        assert_eq!(frames.aggregate().get(&entered).map(|v| v.calls), Some(1));
    }

    /// The parts of a frame are made only for a window that is open (one closure type: one instantiation covers both).
    #[test]
    fn the_parts_of_a_frame_are_made_only_while_recording() {
        let mut made = 0;
        let mut parts = || {
            made += 1;
            (Component::Mmio, 2, 5)
        };
        let mut rec: OpenFrames = None;
        RecordingHooks::open_with(&mut rec, &mut parts);
        let mut rec: OpenFrames = Some(Box::new(Frames::new()));
        RecordingHooks::root(&mut rec, Root::Pc(4));
        RecordingHooks::open_with(&mut rec, &mut parts);
        RecordingHooks::close(&mut rec);
        assert_eq!(made, 1);
        let frames = rec.unwrap();
        let at = StackKey {
            slot: 2,
            extra: 5,
            ..key(Root::Pc(4), Component::Mmio)
        };
        assert_eq!(frames.aggregate().get(&at).unwrap().calls, 1);
    }

    #[test]
    fn a_frame_opened_at_the_pc_noted_is_rooted_there() {
        let mut rec: OpenFrames = Some(Box::new(Frames::new()));
        RecordingHooks::root(&mut rec, Root::Pc(0x0800_0004));
        RecordingHooks::open_at(&mut rec, Component::Helper, 0, 0);
        RecordingHooks::close_counted(&mut rec, 3);
        let frames = rec.unwrap();
        let values = frames
            .aggregate()
            .get(&key(Root::Pc(0x0800_0004), Component::Helper))
            .unwrap();
        assert_eq!(values.calls, 3);
    }

    /// A timer frame takes the trigger's index plus one; what the framework delivered (or nothing) has none.
    #[test]
    fn a_timer_frame_names_its_trigger_by_index_plus_one() {
        assert_eq!(timer_handler(Fire::Trigger(0)), 1);
        assert_eq!(timer_handler(Fire::Trigger(4)), 5);
        assert_eq!(timer_handler(Fire::Trigger(65_534)), u16::MAX);
        assert_eq!(timer_handler(Fire::Framework), 0);
        assert_eq!(timer_handler(Fire::Nothing), 0);
    }

    /// A timer entry of any model, the core's included, is a handler frame of its slot.
    #[test]
    fn a_timer_entry_is_a_handler_frame_of_its_slot() {
        assert_eq!(handler_parts(0), (Component::Handler, 0, 0));
        assert_eq!(handler_parts(5), (Component::Handler, 5, 0));
        assert_eq!(handler_parts(65_535).1, u16::MAX);
    }

    /// An index a profile key cannot number is a bug of sim, never a key shared with another index: the conversion
    /// panics instead of giving the largest key.
    #[test]
    #[should_panic(expected = "an index a profile key names fits a u16")]
    fn an_index_past_a_key_panics() {
        slot_key(65_536_usize);
    }

    /// A place's short target's `u32` slot takes the same conversion: past a key, it panics instead of giving the
    /// largest key.
    #[test]
    #[should_panic(expected = "an index a profile key names fits a u16")]
    fn a_route_slot_past_a_key_panics() {
        slot_key(65_536_u32);
    }

    /// The largest number a key holds converts from either width.
    #[test]
    fn the_largest_key_converts_from_either_width() {
        assert_eq!(slot_key(65_535_usize), u16::MAX);
        assert_eq!(slot_key(65_535_u32), u16::MAX);
    }

    /// The settle loop's counts are keyed by model and kind and rooted as the frames are (`guest:(time)` inside an
    /// instant); without a window they do nothing and make no parts (one closure type per `P`: one instantiation
    /// covers both).
    #[test]
    fn the_settle_loop_counts_without_a_frame_rooted_where_the_frames_are() {
        fn settle<P: ProfileHooks>(rec: &mut OpenFrames, parts: (u16, Settled), made: &mut u32) {
            P::settled(rec, || {
                *made += 1;
                parts
            });
        }
        let mut made = 0;
        let mut rec: OpenFrames = Some(Box::new(Frames::new()));
        RecordingHooks::root(&mut rec, Root::Time);
        settle::<RecordingHooks>(&mut rec, (0, Settled::Round), &mut made);
        settle::<RecordingHooks>(&mut rec, (5, Settled::Commit { port: 1 }), &mut made);
        settle::<RecordingHooks>(&mut rec, (5, Settled::Commit { port: 1 }), &mut made);
        let mut none: OpenFrames = None;
        settle::<NoopHooks>(&mut none, (5, Settled::Round), &mut made);
        settle::<RecordingHooks>(&mut none, (5, Settled::Round), &mut made);
        NoopHooks::root(&mut none, Root::Time);
        assert!(none.is_none());
        assert_eq!(made, 3, "parts made only for the open window");
        let frames = rec.unwrap();
        let calls = |slot, count: Settled| {
            let at = StackKey {
                slot,
                extra: count.extra(),
                ..key(Root::Time, Component::Settle)
            };
            frames.aggregate().get(&at).map(|v| v.calls)
        };
        assert_eq!(calls(0, Settled::Round), Some(1));
        assert_eq!(calls(5, Settled::Commit { port: 1 }), Some(2));
        assert_eq!(calls(5, Settled::Round), None);
        assert_eq!(frames.probes(), 0, "counted, not timed");
    }

    /// The counts of a full recorder whose last slow call's site set `pc` (as the code before the call does).
    fn at_pc(pc: u32) -> Counts {
        let (counts, hooks, _) = crate::Recorder::full().start();
        let unit = sim_engine::Unit { id: 1, start: pc };
        let mut actions = sim_engine::Actions::default();
        hooks.at(
            sim_engine::Site::SlowCall {
                unit,
                pc,
                kind: SlowCall::Load,
            },
            &mut actions,
        );
        // one action, `Set(slow_pc, pc)` (the full code hook at a slow call)
        assert_eq!(sim_engine::testing::run_actions(&actions), 1);
        counts
    }

    /// A slow call's probe: the frames the call opens are rooted at the PC its site set (profiling.md "Roots"), and it
    /// counts as its slow path; the production instantiation does nothing.
    #[test]
    fn a_slow_path_call_roots_its_frames_at_its_instruction() {
        let counts = at_pc(0x0800_0012);
        let mut rec: OpenFrames = Some(Box::new(Frames::new()));
        let call = EngineProbe::At {
            call: SlowCall::Load,
        };
        RecordingHooks::engine(&mut rec, &counts, &ImageEntries::default(), call);
        RecordingHooks::open_at(&mut rec, Component::Mmio, 0, 0);
        RecordingHooks::close(&mut rec);
        let frames = rec.unwrap();
        let at = key(Root::Pc(0x0800_0012), Component::Mmio);
        assert_eq!(frames.aggregate().get(&at).unwrap().calls, 1);
        let mut none: OpenFrames = None;
        NoopHooks::engine(&mut none, &counts, &ImageEntries::default(), call);
        assert!(none.is_none());
        assert_eq!(
            counts.get(Counter::SlowLoads),
            1,
            "the recording one counts it once"
        );
    }

    /// PROF1-6-each-hook (probes): each engine probe counts in its counter in the counting and the recording
    /// instantiation alike, a region attempt in each of its counters; the production one counts nothing.
    #[test]
    fn each_engine_probe_counts_in_its_counter() {
        let mut stats = sim_engine::LoopRegionStats::default();
        (stats.attempts, stats.missed_headers) = (1, 2);
        let probes = [
            (
                EngineProbe::Open(EngineFrame::Interpret { pc: 4 }),
                Counter::Interpreted,
                1,
            ),
            (
                EngineProbe::At {
                    call: SlowCall::Store,
                },
                Counter::SlowStores,
                1,
            ),
            (
                EngineProbe::At {
                    call: SlowCall::Helper,
                },
                Counter::HelperCalls,
                1,
            ),
            (EngineProbe::Translated, Counter::Translations, 1),
            (EngineProbe::Flushed, Counter::Flushes, 1),
            (EngineProbe::Ran { dispatched: 9 }, Counter::Blocks, 9),
            (EngineProbe::Formed(&stats), Counter::RegionAttempts, 1),
            (EngineProbe::Formed(&stats), Counter::RegionMissedHeaders, 2),
        ];
        for (probe, counter, n) in probes {
            let (counting, recording, off) = (Counts::counting(), at_pc(0), Counts::counting());
            CountingHooks::engine(&mut None, &counting, &ImageEntries::default(), probe);
            RecordingHooks::engine(&mut None, &recording, &ImageEntries::default(), probe);
            NoopHooks::engine(&mut None, &off, &ImageEntries::default(), probe);
            assert_eq!(counting.get(counter), n, "{probe:?}");
            assert_eq!(recording.get(counter), n, "{probe:?}");
            assert_eq!(
                off.run_counts(),
                sim_profile::RunCounts::default(),
                "{probe:?}"
            );
        }
        let quiet = Counts::counting();
        for probe in [
            EngineProbe::Close(EngineFrame::Install { pc: 4 }),
            EngineProbe::Served {
                store: true,
                code: false,
            },
        ] {
            CountingHooks::engine(&mut None, &quiet, &ImageEntries::default(), probe);
        }
        assert_eq!(quiet.run_counts(), sim_profile::RunCounts::default());
        CountingHooks::counter(&quiet, Counter::Commits, 2);
        NoopHooks::counter(&quiet, Counter::Commits, 5);
        assert_eq!(
            (quiet.get(Counter::Commits), CountingHooks::admitted(&quiet)),
            (2, 0)
        );
    }

    /// The engine says what its slow path served itself; the recording instantiation books it at the PC announced
    /// before, and no frame: the key's calls are the accesses (profiling.md "MMIO and slow-path reasons").
    #[test]
    fn what_the_slow_path_served_is_counted_by_its_reason_at_the_noted_pc() {
        let counts = at_pc(0x0800_0020);
        let mut rec: OpenFrames = Some(Box::new(Frames::new()));
        RecordingHooks::engine(
            &mut rec,
            &counts,
            &ImageEntries::default(),
            EngineProbe::At {
                call: SlowCall::Load,
            },
        );
        for (store, code) in [(false, false), (true, false), (true, true), (true, true)] {
            RecordingHooks::engine(
                &mut rec,
                &counts,
                &ImageEntries::default(),
                EngineProbe::Served { store, code },
            );
        }
        let mut none: OpenFrames = None;
        NoopHooks::engine(
            &mut none,
            &counts,
            &ImageEntries::default(),
            EngineProbe::Served {
                store: true,
                code: true,
            },
        );
        RecordingHooks::engine(
            &mut none,
            &counts,
            &ImageEntries::default(),
            EngineProbe::Served {
                store: true,
                code: true,
            },
        );
        assert!(none.is_none());
        let frames = rec.unwrap();
        let calls = |store, class| {
            let at = StackKey {
                extra: StackKey::access_extra(store, class),
                ..key(Root::Pc(0x0800_0020), Component::Access)
            };
            frames.aggregate().get(&at).map(|v| (v.host_ticks, v.calls))
        };
        assert_eq!(calls(false, AccessClass::Crossing), Some((0, 1)));
        assert_eq!(calls(true, AccessClass::Crossing), Some((0, 1)));
        assert_eq!(calls(true, AccessClass::Code), Some((0, 2)));
        assert_eq!(calls(false, AccessClass::Code), None);
        assert_eq!(frames.probes(), 0, "counted, not timed");
    }

    #[test]
    fn engine_frames_are_rooted_at_their_block() {
        let keys = [
            EngineFrame::Interpret { pc: 4 },
            EngineFrame::Translate { pc: 8 },
            EngineFrame::Install { pc: 12 },
        ]
        .map(engine_key);
        assert_eq!(
            keys,
            [
                key(Root::Pc(4), Component::Interp),
                key(Root::Pc(8), Component::Translate),
                key(Root::Pc(12), Component::Translate),
            ]
        );
    }
}

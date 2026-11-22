//! The recorder's open frames (profiling.md "Frames and the host clock"): a stack of at most [`DEPTH`] frames, each a key and its start
//! tick. Closing a frame adds its self time (elapsed minus its children) and one call to its key, so the nesting of
//! the probes is the pseudo-stack. The ticks come from the caller's host clock.

use sim_types::ActiveSet;

use crate::key::{Aggregate, Component, PackedKey, Root, StackKey, Transition, Values};

/// How deep frames nest. A frame opened deeper is not recorded: its time stays with the innermost recorded one.
pub const DEPTH: usize = 8;

/// Probe pairs [`Frames::calibrate`] times.
const PAIRS: u64 = 10_000;

/// An open frame.
#[derive(Clone, Copy, Default, Debug)]
struct Open {
    key: PackedKey,
    start: u64,
    /// Ticks of the closed frames inside it.
    children: u64,
    /// Heap allocation calls and bytes made while it was the innermost frame.
    alloc_calls: u64,
    alloc_bytes: u64,
}

/// The open frames over the aggregate their closed ones add to.
#[derive(Clone, Debug)]
pub struct Frames {
    /// The first [`DEPTH`] open frames, innermost last (entries from `depth` on are stale).
    open: [Open; DEPTH],
    /// Frames open: the recorded ones and the ones opened beyond [`DEPTH`], which stay unrecorded.
    depth: usize,
    aggregate: Aggregate,
    probes: u64,
    /// The root of the frames opened now (profiling.md "Roots"): the guest PC of the last slow path, `guest:(time)` inside
    /// an instant of time-driven work, `idle` while the machine waits.
    root: Root,
    /// The exception active now (0 = thread mode): the innermost one in `entered`, the `exception` of every frame
    /// opened now.
    exception: u16,
    /// The exceptions active before the core event now under way ([`Frames::begin_event`]).
    before: ActiveSet,
    /// The exceptions entered and not yet returned from, oldest first, each with the vector target it was entered
    /// at (the root of its return, profiling.md "Roots"). An exception that was active when the window opened has no
    /// entry: its return is rooted at the PC the core event started at.
    entered: Vec<(u16, u32)>,
}

/// The exception number of a member of an [`ActiveSet`] (all fit: the set covers 512).
fn number(member: usize) -> u16 {
    u16::try_from(member).unwrap_or_default()
}

/// The key of the `nvic` frame of `transition` of exception `n`, rooted at `root`.
fn transition_key(root: Root, n: u16, transition: Transition) -> StackKey {
    StackKey {
        root,
        exception: n,
        component: Component::Nvic,
        slot: 0,
        handler: 0,
        extra: transition.extra(),
    }
}

/// The host ticks of one probe pair (an open and a close), measured by [`Frames::calibrate`]; frame times are not
/// corrected by it, it estimates the profiling overhead.
///
/// See profiling.md "Frames and the host clock".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct PairCost {
    /// Ticks of [`PAIRS`] pairs.
    ticks: u64,
}

impl PairCost {
    /// The ticks `pairs` probe pairs cost (saturating).
    #[must_use]
    pub fn ticks(self, pairs: u64) -> u64 {
        let ticks = u128::from(pairs) * u128::from(self.ticks) / u128::from(PAIRS);
        u64::try_from(ticks).unwrap_or(u64::MAX)
    }
}

impl Default for Frames {
    fn default() -> Frames {
        Frames::new()
    }
}

impl Frames {
    /// No frame open, nothing recorded.
    #[must_use]
    pub fn new() -> Frames {
        Frames {
            open: [Open::default(); DEPTH],
            depth: 0,
            aggregate: Aggregate::default(),
            probes: 0,
            root: Root::Pc(0),
            exception: 0,
            before: ActiveSet::default(),
            entered: Vec::with_capacity(16),
        }
    }

    /// Opens a frame of `key` at tick `now`, in the exception active now (the `exception` of `key` is replaced).
    #[inline]
    pub fn open(&mut self, key: StackKey, now: u64) {
        let key = StackKey {
            exception: self.exception,
            ..key
        };
        if let Some(frame) = self.open.get_mut(self.depth) {
            *frame = Open {
                key: key.pack(),
                start: now,
                children: 0,
                alloc_calls: 0,
                alloc_bytes: 0,
            };
        }
        self.depth += 1;
    }

    /// Adds `calls` heap allocation calls of `bytes` bytes to the innermost recorded open frame: what the thread
    /// allocated since the last probe belongs to the frame that was innermost then. With no frame
    /// open they have no key and are dropped.
    #[inline]
    pub fn add_allocs(&mut self, calls: u64, bytes: u64) {
        // The innermost recorded frame; none (index `usize::MAX`) at depth 0.
        if let Some(frame) = self.open.get_mut(self.depth.min(DEPTH).wrapping_sub(1)) {
            frame.alloc_calls = frame.alloc_calls.saturating_add(calls);
            frame.alloc_bytes = frame.alloc_bytes.saturating_add(bytes);
        }
    }

    /// Closes the innermost open frame at tick `now`: its key gets its self time and one call, the frame around it
    /// the elapsed time as its children's.
    ///
    /// # Panics
    /// In debug builds, if no frame is open (unbalanced probes).
    #[inline]
    pub fn close(&mut self, now: u64) {
        self.close_counted(now, 1);
    }

    /// [`Frames::close`] that books `calls` calls to the key instead of one: the count of a frame that only
    /// sometimes does what it stands for (an MMIO access the gate refused is no access, profiling.md "MMIO and slow-path reasons").
    ///
    /// # Panics
    /// In debug builds, if no frame is open (unbalanced probes).
    #[inline]
    pub fn close_counted(&mut self, now: u64, calls: u64) {
        self.probes += 1;
        match self.depth.checked_sub(1) {
            Some(depth) => {
                self.depth = depth;
                self.record(depth, now, calls);
            }
            // invariant-not-enforced: profiling-frames-balanced every close matches an open frame
            None => debug_assert!(false, "a profiling frame closed that was not open"),
        }
    }

    /// Adds the frame that was open at `depth` (closed at tick `now`) to its key and to the frame around it.
    #[inline]
    fn record(&mut self, depth: usize, now: u64, calls: u64) {
        // A frame opened beyond DEPTH has no entry: its time stays with the innermost recorded one.
        let Some(&f) = self.open.get(depth) else {
            return;
        };
        let elapsed = now.saturating_sub(f.start);
        let values = Values {
            host_ticks: elapsed.saturating_sub(f.children),
            calls,
            alloc_calls: f.alloc_calls,
            alloc_bytes: f.alloc_bytes,
            ..Values::default()
        };
        self.aggregate.add_packed(f.key, values);
        // The frame around it is `depth - 1`, none (index `usize::MAX`) at depth 0.
        if let Some(outer) = self.open.get_mut(depth.wrapping_sub(1)) {
            outer.children = outer.children.saturating_add(elapsed);
        }
    }

    /// Notes the exceptions active before a core event, which the open `nvic` frame is about to time. An exception
    /// that became inactive outside an event (a write to `SHCSR`) is no longer entered: it leaves the entered ones,
    /// so that the `exception` label follows the set.
    #[inline]
    pub fn begin_event(&mut self, before: ActiveSet) {
        self.before = before;
        self.entered.retain(|&(n, _)| before.contains(n));
        self.exception = self.entered.last().map_or(0, |&(n, _)| n);
    }

    /// The core event whose time the innermost open frame (an `nvic` frame opened at `root`) measures left `after`
    /// active, with the PC at `pc`. An exception that became active was entered, with `pc` the vector target; one
    /// that became inactive was returned from. Both in one event is a tail-chain. The frame becomes the one
    /// transition that took the event's time (the last: the entry of a tail-chain), rooted at its exception's vector
    /// target; the others are counted. Returns the root of the event's instant.
    pub fn end_event(&mut self, root: Root, after: ActiveSet, pc: u32) -> Root {
        let before = std::mem::replace(&mut self.before, after);
        let (left, entered) = (before.minus(&after), after.minus(&before));
        let kind = if left.iter().next().is_some() {
            Transition::Tailchain
        } else {
            Transition::Entry
        };
        let mut timed = None;
        for n in &left {
            let n = number(n);
            let target = self.leave(n).map_or(root, Root::Pc);
            self.book(&mut timed, transition_key(target, n, Transition::Return));
        }
        for n in &entered {
            let n = number(n);
            self.entered.push((n, pc));
            self.book(&mut timed, transition_key(Root::Pc(pc), n, kind));
        }
        self.exception = self.entered.last().map_or(0, |&(n, _)| n);
        let Some(key) = timed else {
            return root;
        };
        if let Some(frame) = self.open.get_mut(self.depth.wrapping_sub(1)) {
            frame.key = key.pack();
        }
        key.root
    }

    /// `key` is the transition that takes the event's time; the one before it (if any) only counts.
    fn book(&mut self, timed: &mut Option<StackKey>, key: StackKey) {
        if let Some(counted) = timed.replace(key) {
            let one = Values {
                calls: 1,
                ..Values::default()
            };
            self.aggregate.add(counted, one);
        }
    }

    /// Takes exception `n` off the entered ones; the vector target it was entered at.
    fn leave(&mut self, n: u16) -> Option<u32> {
        let at = self.entered.iter().position(|&(m, _)| m == n)?;
        Some(self.entered.remove(at).1)
    }

    /// Books `calls` counted events of `component`, `slot` and `extra` to the key rooted where frames are rooted now, in
    /// the exception active now, without a frame (no time): the slow accesses' reasons (profiling.md "MMIO and slow-path
    /// reasons"), the rounds of the settle loop.
    #[inline]
    pub fn count(&mut self, component: Component, (slot, extra): (u16, u16), calls: u64) {
        let key = StackKey {
            root: self.root,
            exception: self.exception,
            component,
            slot,
            handler: 0,
            extra,
        };
        let values = Values {
            calls,
            ..Values::default()
        };
        self.aggregate.add(key, values);
    }

    /// Sets the `handler` of the key of the innermost open frame: which of a model's handlers ran is known only when
    /// it has run (the timer that fired). Does nothing if no frame is open or the innermost is unrecorded.
    #[inline]
    pub fn set_handler(&mut self, handler: u16) {
        if let Some(frame) = self.open.get_mut(self.depth.wrapping_sub(1)) {
            frame.key = StackKey {
                handler,
                ..frame.key.unpack()
            }
            .pack();
        }
    }

    /// Notes the root of the frames opened from now on: the PC of the instruction at a slow path, `guest:(time)` for the
    /// work of an instant, `idle` for a wait.
    #[inline]
    pub fn set_root(&mut self, root: Root) {
        self.root = root;
    }

    /// The root of a frame opened now: the last one noted.
    #[inline]
    #[must_use]
    pub fn root(&self) -> Root {
        self.root
    }

    /// How many frames are open.
    #[must_use]
    pub fn depth(&self) -> usize {
        self.depth
    }

    /// What the closed frames added up to.
    #[must_use]
    pub fn aggregate(&self) -> &Aggregate {
        &self.aggregate
    }

    /// The probe pairs so far (closed frames, recorded or not).
    #[must_use]
    pub fn probes(&self) -> u64 {
        self.probes
    }

    /// Times empty probe pairs on a scratch stack with `clock`, the host clock of the probes (profiling.md "Frames and the host clock"
    /// "Overhead").
    #[must_use]
    pub fn calibrate(clock: &dyn Fn() -> u64) -> PairCost {
        let key = StackKey {
            root: Root::Time,
            exception: 0,
            component: Component::Reconcile,
            slot: 0,
            handler: 0,
            extra: 0,
        };
        let mut scratch = Frames::new();
        let start = clock();
        for _ in 0..PAIRS {
            scratch.open(key, clock());
            scratch.close(clock());
        }
        let ticks = clock().saturating_sub(start);
        std::hint::black_box(&scratch);
        PairCost { ticks }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    fn key(component: Component) -> StackKey {
        StackKey {
            root: Root::Pc(0x0800_0400),
            exception: 0,
            component,
            slot: 0,
            handler: 0,
            extra: 0,
        }
    }

    fn ticks_and_calls(f: &Frames, component: Component) -> Option<(u64, u64)> {
        let v = f.aggregate().get(&key(component))?;
        Some((v.host_ticks, v.calls))
    }

    #[test]
    fn a_closed_frame_adds_its_self_time_and_its_parent_the_rest() {
        let mut f = Frames::default();
        f.open(key(Component::Jit), 100);
        f.open(key(Component::Interp), 110);
        f.close(130);
        f.open(key(Component::Interp), 140);
        f.close(145);
        assert_eq!(f.depth(), 1);
        f.close(200);
        assert_eq!(ticks_and_calls(&f, Component::Interp), Some((25, 2)));
        assert_eq!(ticks_and_calls(&f, Component::Jit), Some((75, 1)));
        assert_eq!((f.depth(), f.probes()), (0, 3));
        f.open(key(Component::Jit), 300);
        f.close(250);
        assert_eq!(
            ticks_and_calls(&f, Component::Jit),
            Some((75, 2)),
            "a clock going back adds nothing"
        );
    }

    #[test]
    fn a_count_books_calls_at_the_noted_pc_without_a_frame_or_time() {
        let mut f = Frames::new();
        f.set_root(Root::Pc(0x0800_0400));
        f.count(Component::Access, (0, 6), 2);
        f.count(Component::Access, (0, 6), 3);
        f.count(Component::Access, (0, 7), 1);
        let at = |extra| StackKey {
            extra,
            ..key(Component::Access)
        };
        let calls = |extra| {
            f.aggregate()
                .get(&at(extra))
                .map(|v| (v.host_ticks, v.calls))
        };
        assert_eq!(calls(6), Some((0, 5)));
        assert_eq!(calls(7), Some((0, 1)));
        assert_eq!((f.depth(), f.probes()), (0, 0));
    }

    #[test]
    fn a_counted_close_books_the_given_calls_and_the_time_either_way() {
        let mut f = Frames::new();
        f.open(key(Component::Model), 10);
        f.close_counted(25, 0);
        f.open(key(Component::Model), 30);
        f.close_counted(40, 1);
        assert_eq!(ticks_and_calls(&f, Component::Model), Some((25, 1)));
        assert_eq!(f.probes(), 2);
    }

    #[test]
    fn the_handler_of_the_innermost_frame_is_set_once_it_is_known() {
        let mut f = Frames::new();
        f.set_handler(7);
        assert_eq!(f.depth(), 0, "no frame: nothing to set");
        f.open(key(Component::Handler), 0);
        f.open(key(Component::Mmio), 5);
        f.close(8);
        f.set_handler(3);
        f.close(10);
        let at = StackKey {
            handler: 3,
            ..key(Component::Handler)
        };
        assert_eq!(
            f.aggregate().get(&at).map(|v| (v.host_ticks, v.calls)),
            Some((7, 1))
        );
        assert_eq!(
            f.aggregate().get(&key(Component::Mmio)).map(|v| v.calls),
            Some(1)
        );
    }

    #[test]
    fn the_root_is_the_pc_last_noted() {
        let mut f = Frames::new();
        assert_eq!(f.root(), Root::Pc(0));
        f.set_root(Root::Pc(0x0800_0123));
        assert_eq!(f.root(), Root::Pc(0x0800_0123));
        f.set_root(Root::Time);
        assert_eq!(f.root(), Root::Time);
    }

    #[test]
    fn a_count_keeps_the_slot_of_the_model_it_counts_for() {
        let mut f = Frames::new();
        f.set_root(Root::Time);
        f.count(Component::Settle, (3, 2), 1);
        f.count(Component::Settle, (4, 2), 1);
        let at = |slot| StackKey {
            slot,
            extra: 2,
            root: Root::Time,
            ..key(Component::Settle)
        };
        assert_eq!(f.aggregate().get(&at(3)).map(|v| v.calls), Some(1));
        assert_eq!(f.aggregate().get(&at(4)).map(|v| v.calls), Some(1));
    }

    #[test]
    fn frames_deeper_than_the_cap_stay_with_the_innermost_recorded_one() {
        let mut f = Frames::new();
        for i in 0..DEPTH {
            f.open(key(Component::Jit), i as u64);
        }
        f.open(key(Component::Mmio), 10);
        f.open(key(Component::Mmio), 11);
        assert_eq!(f.depth(), DEPTH + 2);
        f.close(20);
        f.close(21);
        f.close(30);
        assert_eq!(ticks_and_calls(&f, Component::Mmio), None);
        assert_eq!(ticks_and_calls(&f, Component::Jit), Some((30 - 7, 1)));
        assert_eq!((f.depth(), f.probes()), (DEPTH - 1, 3));
        assert!(format!("{f:?}").contains("Frames"));
    }

    fn allocs(f: &Frames, component: Component) -> Option<(u64, u64)> {
        let v = f.aggregate().get(&key(component))?;
        Some((v.alloc_calls, v.alloc_bytes))
    }

    #[test]
    fn allocations_belong_to_the_innermost_open_frame_at_the_time() {
        let mut f = Frames::new();
        f.add_allocs(9, 900);
        f.open(key(Component::Jit), 0);
        f.add_allocs(1, 10);
        f.open(key(Component::Interp), 1);
        f.add_allocs(2, 20);
        f.close(2);
        f.add_allocs(4, 40);
        f.close(3);
        assert_eq!(allocs(&f, Component::Mmio), None, "no such frame");
        assert_eq!(allocs(&f, Component::Interp), Some((2, 20)));
        assert_eq!(allocs(&f, Component::Jit), Some((5, 50)), "self only");
        f.add_allocs(1, 1);
        f.open(key(Component::Jit), 4);
        f.close(5);
        assert_eq!(
            allocs(&f, Component::Jit),
            Some((5, 50)),
            "none while no frame was open"
        );
    }

    #[test]
    fn allocations_beyond_the_cap_stay_with_the_innermost_recorded_frame() {
        let mut f = Frames::new();
        for i in 0..=DEPTH {
            f.open(key(Component::Jit), i as u64);
        }
        f.add_allocs(3, 30);
        for t in 0..=DEPTH {
            f.close(100 + t as u64);
        }
        assert_eq!(allocs(&f, Component::Jit), Some((3, 30)));
    }

    /// The exceptions `numbers` as a set.
    fn active(numbers: &[usize]) -> ActiveSet {
        let mut words = [0_u32; 16];
        for &n in numbers {
            words[n / 32] |= 1 << (n % 32);
        }
        ActiveSet::from_words(words)
    }

    /// A core event from the exceptions `before` to `after`, with the PC at `pc` afterwards, that takes 10 ticks
    /// (an `nvic` frame at the root of [`key`]); the root its instant gets.
    fn event(f: &mut Frames, before: &[usize], after: &[usize], pc: u32) -> Root {
        f.begin_event(active(before));
        f.open(key(Component::Nvic), 0);
        let root = f.end_event(key(Component::Nvic).root, active(after), pc);
        f.close(10);
        root
    }

    /// The `nvic` key of `transition` of exception `n`, rooted at `pc`.
    fn nvic(pc: u32, n: u16, transition: Transition) -> StackKey {
        StackKey {
            root: Root::Pc(pc),
            exception: n,
            extra: transition.extra(),
            ..key(Component::Nvic)
        }
    }

    fn at(f: &Frames, key: StackKey) -> Option<(u64, u64)> {
        let v = f.aggregate().get(&key)?;
        Some((v.host_ticks, v.calls))
    }

    #[test]
    fn an_entry_is_rooted_at_the_vector_target_and_labels_the_frames_until_the_return() {
        let mut f = Frames::new();
        let root = event(&mut f, &[], &[61], 0x0800_0200);
        assert_eq!(root, Root::Pc(0x0800_0200));
        assert_eq!(
            at(&f, nvic(0x0800_0200, 61, Transition::Entry)),
            Some((10, 1))
        );
        f.open(key(Component::Jit), 10);
        f.close(15);
        let jit = StackKey {
            exception: 61,
            ..key(Component::Jit)
        };
        assert_eq!(at(&f, jit), Some((5, 1)), "the handler's frames carry it");
        // The return is rooted at the target kept for it; what follows is thread mode again.
        let root = event(&mut f, &[61], &[], 0x0800_0410);
        assert_eq!(root, Root::Pc(0x0800_0200));
        assert_eq!(
            at(&f, nvic(0x0800_0200, 61, Transition::Return)),
            Some((10, 1))
        );
        f.open(key(Component::Jit), 30);
        f.close(31);
        assert_eq!(at(&f, key(Component::Jit)), Some((1, 1)));
    }

    #[test]
    fn a_preempting_exception_nests_and_each_return_goes_to_its_own_target() {
        let mut f = Frames::new();
        let mmio = |f: &mut Frames| {
            f.open(key(Component::Mmio), 0);
            f.close(1);
        };
        let mmio_in = |n| StackKey {
            exception: n,
            ..key(Component::Mmio)
        };
        event(&mut f, &[], &[16], 0x0800_0060);
        event(&mut f, &[16], &[16, 17], 0x0800_007a);
        mmio(&mut f);
        assert_eq!(at(&f, mmio_in(17)), Some((1, 1)), "the innermost exception");
        assert_eq!(
            at(&f, nvic(0x0800_007a, 17, Transition::Entry)),
            Some((10, 1))
        );
        event(&mut f, &[16, 17], &[16], 0x0800_0062);
        mmio(&mut f);
        assert_eq!(at(&f, mmio_in(16)), Some((1, 1)), "back in the preempted");
        assert_eq!(
            at(&f, nvic(0x0800_007a, 17, Transition::Return)),
            Some((10, 1))
        );
        event(&mut f, &[16], &[], 0x0800_0300);
        assert_eq!(
            at(&f, nvic(0x0800_0060, 16, Transition::Return)),
            Some((10, 1))
        );
        mmio(&mut f);
        assert_eq!(at(&f, mmio_in(0)), Some((1, 1)), "thread mode");
    }

    #[test]
    fn a_tail_chain_gives_its_time_to_the_entry_and_counts_the_return() {
        let mut f = Frames::new();
        event(&mut f, &[], &[16], 0x0800_0060);
        let root = event(&mut f, &[16], &[17], 0x0800_007a);
        assert_eq!(root, Root::Pc(0x0800_007a), "the entry's root");
        assert_eq!(
            at(&f, nvic(0x0800_007a, 17, Transition::Tailchain)),
            Some((10, 1))
        );
        assert_eq!(
            at(&f, nvic(0x0800_0060, 16, Transition::Return)),
            Some((0, 1))
        );
        assert_eq!(f.aggregate().entries().len(), 3);
    }

    #[test]
    fn an_exception_cleared_outside_an_event_is_forgotten_with_its_label() {
        let mut f = Frames::new();
        event(&mut f, &[], &[16], 0x0800_0060);
        event(&mut f, &[16], &[16, 17], 0x0800_007a);
        // A write to SHCSR clears 17 between events: the next event begins with {16}.
        let root = event(&mut f, &[16], &[16], 0x0800_0064);
        assert_eq!(root, key(Component::Nvic).root);
        f.open(key(Component::Mmio), 0);
        f.close(1);
        let mmio = StackKey {
            exception: 16,
            ..key(Component::Mmio)
        };
        assert_eq!(at(&f, mmio), Some((1, 1)), "back in 16, not in 17");
        // 16 still returns at its own target.
        event(&mut f, &[16], &[], 0x0800_0300);
        assert_eq!(
            at(&f, nvic(0x0800_0060, 16, Transition::Return)),
            Some((10, 1))
        );
    }

    #[test]
    fn an_exception_active_when_the_window_opened_returns_at_the_events_own_root() {
        let mut f = Frames::new();
        let root = event(&mut f, &[16], &[], 0x0800_0300);
        assert_eq!(root, key(Component::Nvic).root);
        let unknown = nvic(0x0800_0400, 16, Transition::Return);
        assert_eq!(at(&f, unknown), Some((10, 1)));
    }

    #[test]
    fn an_event_that_changes_no_exception_keeps_its_root_and_the_exception_it_ran_in() {
        let mut f = Frames::new();
        let root = event(&mut f, &[], &[], 0x0800_0404);
        assert_eq!(root, key(Component::Nvic).root);
        assert_eq!(at(&f, key(Component::Nvic)), Some((10, 1)));
        event(&mut f, &[], &[16], 0x0800_0060);
        let root = event(&mut f, &[16], &[16], 0x0800_0064);
        assert_eq!(root, key(Component::Nvic).root);
        let inside = StackKey {
            exception: 16,
            ..key(Component::Nvic)
        };
        assert_eq!(at(&f, inside), Some((10, 1)));
    }

    #[test]
    fn several_changes_in_one_event_are_counted_and_the_last_takes_the_time() {
        let mut f = Frames::new();
        event(&mut f, &[], &[16, 17], 0x0800_0060);
        let entry = |n| nvic(0x0800_0060, n, Transition::Entry);
        assert_eq!(at(&f, entry(16)), Some((0, 1)));
        assert_eq!(at(&f, entry(17)), Some((10, 1)));
        event(&mut f, &[16, 17], &[], 0x0800_0300);
        let back = |n| nvic(0x0800_0060, n, Transition::Return);
        assert_eq!(at(&f, back(16)), Some((0, 1)));
        assert_eq!(at(&f, back(17)), Some((10, 1)));
    }

    #[test]
    fn an_event_frame_beyond_the_cap_is_not_retagged() {
        let mut f = Frames::new();
        for _ in 0..DEPTH {
            f.open(key(Component::Jit), 0);
        }
        f.begin_event(active(&[]));
        f.open(key(Component::Nvic), 0);
        let root = f.end_event(Root::Idle, active(&[16]), 0x0800_0060);
        assert_eq!(root, Root::Pc(0x0800_0060));
        f.close(1);
        for _ in 0..DEPTH {
            f.close(1);
        }
        assert_eq!(at(&f, key(Component::Jit)).map(|(_, calls)| calls), Some(8));
        assert_eq!(at(&f, nvic(0x0800_0060, 16, Transition::Entry)), None);
    }

    #[test]
    #[should_panic(expected = "not open")]
    fn an_unbalanced_close_is_a_debug_assertion() {
        Frames::new().close(1);
    }

    #[test]
    fn the_calibration_times_its_pairs_with_the_given_clock() {
        let now = Cell::new(0);
        let clock = || {
            now.set(now.get() + 3);
            now.get()
        };
        let cost = Frames::calibrate(&clock);
        // Each pair reads the clock twice, and the window once more at its end.
        assert_eq!(
            cost,
            PairCost {
                ticks: 3 * (2 * PAIRS + 1)
            }
        );
        assert_eq!(cost.ticks(PAIRS), cost.ticks);
        assert_eq!(cost.ticks(1), 6);
        assert_eq!(PairCost { ticks: u64::MAX }.ticks(u64::MAX), u64::MAX);
    }
}

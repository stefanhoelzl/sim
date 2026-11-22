//! The counting global allocator: the system allocator behind a mode word. A binary installs
//! [`CountingAlloc`] as its `#[global_allocator]`; while the mode is off (the default) every allocation costs one
//! relaxed load on top of the system allocator.
//!
//! Two independent modes, both off until a caller turns them on:
//! - **counting** ([`set_counting`]): live heap bytes and their peak ([`heap_peak`]), the deterministic memory
//!   figure of the speed check (it does not depend on the allocator's layout or the binary's path, unlike the RSS);
//! - **attribution** ([`set_attribution`]): allocation calls and bytes of this thread, collected in a thread-local
//!   tally that the profiler drains at each frame boundary ([`take_allocs`], profiling.md "Heap allocations"), so they belong to
//!   the frame that was innermost when they happened.
//!
//! The tally is a `const`-initialized thread-local of a `Copy` type: it needs no lazy initialization and no
//! destructor, so touching it from inside the allocator cannot allocate or fail.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::sync::atomic::{AtomicI64, AtomicU32, Ordering::Relaxed};

/// Mode bit: track live bytes and their peak.
const COUNT: u32 = 1;
/// Mode unit of each open user of the tally (above the [`COUNT`] bit).
const ATTRIBUTE: u32 = 2;

static MODE: AtomicU32 = AtomicU32::new(0);
/// Live bytes since counting was turned on. Signed: a block allocated before that and freed after it makes it
/// dip below zero; [`heap_peak`] never reports less than 0.
static LIVE: AtomicI64 = AtomicI64::new(0);
static PEAK: AtomicI64 = AtomicI64::new(0);

/// Allocation calls and the bytes they requested (a reallocation counts as one call of its new size).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Allocs {
    /// Allocation calls.
    pub count: u64,
    /// Bytes requested.
    pub bytes: u64,
}

thread_local! {
    /// This thread's allocations since the last [`take_allocs`], while attribution is on.
    static PENDING: Cell<Allocs> = const { Cell::new(Allocs { count: 0, bytes: 0 }) };
    /// The users of the tally that opened on this thread: only a thread with an open user tallies, so the windows of
    /// machines on other threads (other tests of one process) do not change what this thread's tally holds.
    static OPEN: Cell<u32> = const { Cell::new(0) };
}

/// The system allocator with the two modes of this module. Install it with
/// `#[global_allocator] static ALLOC: CountingAlloc = CountingAlloc;`.
#[derive(Clone, Copy, Debug)]
pub struct CountingAlloc;

/// Turns live/peak counting on or off. Turning it on starts a new count from zero.
pub fn set_counting(on: bool) {
    if on {
        LIVE.store(0, Relaxed);
        PEAK.store(0, Relaxed);
        MODE.fetch_or(COUNT, Relaxed);
    } else {
        MODE.fetch_and(!COUNT, Relaxed);
    }
}

/// Opens (`true`) or closes (`false`) one user of the calling thread's tally.
///
/// A thread tallies while it has a user open; the users of other threads do not make it tally. Every `false` pairs
/// with an earlier `true` on the same thread (a window is started, run and stopped on one thread; closed on another
/// it leaves the first thread tallying, which only costs it the bookkeeping). Opening discards what this thread
/// tallied before.
pub fn set_attribution(on: bool) {
    if on {
        discard_allocs();
        OPEN.with(|open| open.set(open.get().saturating_add(1)));
        MODE.fetch_add(ATTRIBUTE, Relaxed);
    } else {
        OPEN.with(|open| open.set(open.get().saturating_sub(1)));
        MODE.fetch_sub(ATTRIBUTE, Relaxed);
    }
}

/// The most heap bytes live at once since [`set_counting`] turned counting on (0 if it never did).
#[must_use]
pub fn heap_peak() -> u64 {
    u64::try_from(PEAK.load(Relaxed)).unwrap_or(0)
}

/// Forgets this thread's tally: what the caller allocated for its own bookkeeping belongs to no one.
pub fn discard_allocs() {
    PENDING.with(|tally| tally.set(Allocs::default()));
}

/// This thread's allocations since the last call (or since attribution was turned on), and resets the tally.
#[must_use]
pub fn take_allocs() -> Allocs {
    PENDING.with(Cell::take)
}

/// Bytes as a signed delta (saturating, for sizes beyond `i64::MAX`, which no allocation reaches).
fn signed(bytes: usize) -> i64 {
    i64::try_from(bytes).unwrap_or(i64::MAX)
}

/// Books `bytes` more live bytes (a negative number frees) and raises the peak.
fn book(delta: i64) {
    let live = LIVE.fetch_add(delta, Relaxed).saturating_add(delta);
    PEAK.fetch_max(live, Relaxed);
}

/// The bookkeeping of an allocation of `new` bytes that replaces one of `old` (0 for a fresh allocation).
#[inline(never)]
fn booked(mode: u32, old: usize, new: usize) {
    if mode & COUNT != 0 {
        book(signed(new).saturating_sub(signed(old)));
    }
    if mode & !COUNT != 0 && OPEN.with(Cell::get) > 0 {
        PENDING.with(|tally| {
            let t = tally.get();
            tally.set(Allocs {
                count: t.count.saturating_add(1),
                bytes: t
                    .bytes
                    .saturating_add(u64::try_from(new).unwrap_or(u64::MAX)),
            });
        });
    }
}

/// The bookkeeping of a free of `size` bytes.
#[inline(never)]
fn freed(mode: u32, size: usize) {
    if mode & COUNT != 0 {
        book(-signed(size));
    }
}

// SAFETY: every method forwards to `System`, which upholds the `GlobalAlloc` contract, with the caller's layout and
// pointers unchanged; the bookkeeping touches only atomics and a const thread-local without destructor, so it
// neither allocates nor unwinds.
unsafe impl GlobalAlloc for CountingAlloc {
    #[inline]
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let mode = MODE.load(Relaxed);
        if mode != 0 {
            booked(mode, 0, layout.size());
        }
        // SAFETY: the caller's contract for `alloc` (non-zero size) is passed on unchanged.
        unsafe { System.alloc(layout) }
    }

    #[inline]
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let mode = MODE.load(Relaxed);
        if mode != 0 {
            booked(mode, 0, layout.size());
        }
        // SAFETY: the caller's contract for `alloc_zeroed` is passed on unchanged.
        unsafe { System.alloc_zeroed(layout) }
    }

    #[inline]
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        let mode = MODE.load(Relaxed);
        if mode != 0 {
            freed(mode, layout.size());
        }
        // SAFETY: `ptr` was allocated here with `layout` (the caller's contract), and `System` allocated it.
        unsafe { System.dealloc(ptr, layout) }
    }

    #[inline]
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let mode = MODE.load(Relaxed);
        if mode != 0 {
            booked(mode, layout.size(), new_size);
        }
        // SAFETY: `ptr` was allocated here with `layout` and `new_size` is valid (the caller's contract for
        // `realloc`); `System` allocated `ptr`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, MutexGuard};

    use super::*;

    /// The modes are process-wide: a test holds this lock and starts from everything off (nextest runs a test per
    /// process anyway; `cargo test` runs them in threads).
    fn exclusive() -> MutexGuard<'static, ()> {
        static LOCK: Mutex<()> = Mutex::new(());
        let guard = LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        MODE.store(0, Relaxed);
        LIVE.store(0, Relaxed);
        PEAK.store(0, Relaxed);
        OPEN.with(|open| open.set(0));
        discard_allocs();
        guard
    }

    fn layout(size: usize) -> Layout {
        Layout::from_size_align(size, 8).unwrap()
    }

    /// One allocation and its free through the counting allocator.
    fn alloc_free(size: usize) {
        // SAFETY: a non-zero size; the pointer is freed with the layout it was allocated with.
        unsafe {
            let p = CountingAlloc.alloc(layout(size));
            assert!(!p.is_null());
            CountingAlloc.dealloc(p, layout(size));
        }
    }

    #[test]
    fn nothing_is_recorded_while_the_modes_are_off() {
        let _x = exclusive();
        alloc_free(1000);
        assert_eq!((heap_peak(), take_allocs()), (0, Allocs::default()));
    }

    #[test]
    #[expect(
        clippy::semicolon_outside_block,
        reason = "conflicts with semicolon_if_nothing_returned on the unit-valued unsafe block"
    )]
    fn counting_tracks_the_live_bytes_and_keeps_their_peak() {
        let _x = exclusive();
        set_counting(true);
        // SAFETY: non-zero sizes, layouts match the pointers, every block freed once.
        unsafe {
            let a = CountingAlloc.alloc(layout(100));
            let z = CountingAlloc.alloc_zeroed(layout(100));
            assert_eq!(*z, 0);
            assert_eq!(heap_peak(), 200);
            let a = CountingAlloc.realloc(a, layout(100), 300);
            assert_eq!(heap_peak(), 400, "grown by the difference");
            let a = CountingAlloc.realloc(a, layout(300), 50);
            CountingAlloc.dealloc(a, layout(50));
            CountingAlloc.dealloc(z, layout(100));
        }
        alloc_free(10);
        assert_eq!(heap_peak(), 400, "the peak stays");
        assert_eq!(
            take_allocs(),
            Allocs::default(),
            "counting tallies no calls"
        );
        set_counting(false);
        alloc_free(1 << 20);
        assert_eq!(heap_peak(), 400, "off: the figure stays");
        set_counting(true);
        assert_eq!(heap_peak(), 0, "a new count starts at zero");
    }

    #[test]
    #[expect(
        clippy::semicolon_outside_block,
        reason = "conflicts with semicolon_if_nothing_returned on the unit-valued unsafe block"
    )]
    fn a_block_from_before_counting_never_makes_a_negative_peak() {
        let _x = exclusive();
        // SAFETY: a non-zero size, freed once with its layout.
        unsafe {
            let p = CountingAlloc.alloc(layout(64));
            set_counting(true);
            CountingAlloc.dealloc(p, layout(64));
        }
        assert_eq!(heap_peak(), 0);
        assert_eq!(signed(usize::MAX), i64::MAX);
    }

    #[test]
    fn attribution_tallies_calls_and_bytes_until_taken() {
        let _x = exclusive();
        set_attribution(true);
        alloc_free(10);
        alloc_free(20);
        assert_eq!(
            take_allocs(),
            Allocs {
                count: 2,
                bytes: 30
            }
        );
        assert_eq!(take_allocs(), Allocs::default(), "taking resets");
        assert_eq!(heap_peak(), 0, "independent of counting");
        alloc_free(10);
        set_attribution(true);
        assert_eq!(take_allocs(), Allocs::default(), "opening discards");
        alloc_free(8);
        discard_allocs();
        assert_eq!(take_allocs(), Allocs::default());
        let full = Allocs {
            count: u64::MAX,
            bytes: u64::MAX,
        };
        PENDING.with(|t| t.set(full));
        alloc_free(8);
        assert_eq!(take_allocs(), full, "saturates");
    }

    #[test]
    fn a_window_on_another_thread_does_not_make_this_thread_tally() {
        use std::sync::mpsc::channel;
        let _x = exclusive();
        let (opened_tx, opened) = channel();
        let (release, released) = channel::<()>();
        let tallied = std::thread::scope(|s| {
            let other = s.spawn(move || {
                set_attribution(true);
                opened_tx.send(()).unwrap();
                released.recv().unwrap();
                alloc_free(16);
                let tallied = take_allocs();
                set_attribution(false);
                tallied
            });
            opened.recv().unwrap();
            alloc_free(8);
            assert_eq!(take_allocs(), Allocs::default(), "no user open here");
            release.send(()).unwrap();
            other.join().unwrap()
        });
        assert_eq!(
            tallied,
            Allocs {
                count: 1,
                bytes: 16
            }
        );
        alloc_free(8);
        assert_eq!(take_allocs(), Allocs::default(), "all closed");
    }

    #[test]
    fn a_user_closed_on_another_thread_leaves_the_first_one_tallying() {
        let _x = exclusive();
        set_attribution(true);
        std::thread::scope(|s| s.spawn(|| set_attribution(false)).join().unwrap());
        assert_eq!(MODE.load(Relaxed), 0, "the process-wide count is balanced");
        alloc_free(8);
        assert_eq!(take_allocs(), Allocs::default(), "mode off: no bookkeeping");
        MODE.fetch_add(ATTRIBUTE, Relaxed);
        alloc_free(8);
        assert_eq!(take_allocs().count, 1, "the opening thread still tallies");
    }

    #[test]
    fn the_tally_stays_on_until_every_user_is_done() {
        let _x = exclusive();
        set_attribution(true);
        set_attribution(true);
        set_attribution(false);
        alloc_free(8);
        assert_eq!(take_allocs().count, 1);
        set_attribution(false);
        alloc_free(8);
        assert_eq!(take_allocs(), Allocs::default());
    }
}

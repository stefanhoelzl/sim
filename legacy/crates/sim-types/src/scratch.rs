//! Per-thread scratch buffers for the work areas of a translation.
//!
//! The work areas (builder check tables, optimization passes, plan,
//! interpreter program) are taken from a thread-local slot, used, cleared and put back, so that translating a
//! block allocates only what stays (the block, its plan, its program) and keeps no state between blocks.
//!
//! A scratch value never outlives its use: it is taken for one translation step and recycled when the step is
//! done, which clears it and shrinks buffers that grew beyond [`KEEP`] elements (one huge block does not pin its
//! memory for the thread's lifetime). A slot that is in use (a nested use) hands out a new, empty value; a panic
//! while a value is taken loses it. Not to be used from a thread-local destructor.

use std::cell::Cell;
use std::thread::LocalKey;

/// Elements a recycled buffer keeps room for; larger buffers shrink to this.
pub const KEEP: usize = 1 << 12;

/// The work area of one translation step.
pub trait Scratch: Default {
    /// Clears the area for the next use, keeping the capacity of buffers up to [`KEEP`] elements.
    fn recycle(&mut self);
}

/// A thread-local slot of one kind of scratch (`thread_local! { static SLOT: ScratchSlot<T> = ... }`).
pub type ScratchSlot<S> = Cell<S>;

/// The scratch of `slot`, or a new one if it is in use.
#[must_use]
pub fn take<S: Scratch>(slot: &'static LocalKey<ScratchSlot<S>>) -> S {
    slot.with(Cell::take)
}

/// Recycles `scratch` and puts it back into `slot`.
pub fn give<S: Scratch>(slot: &'static LocalKey<ScratchSlot<S>>, mut scratch: S) {
    scratch.recycle();
    slot.with(|cell| cell.set(scratch));
}

/// Runs `f` on the scratch of `slot`, recycled afterwards.
pub fn with<S: Scratch, R>(
    slot: &'static LocalKey<ScratchSlot<S>>,
    f: impl FnOnce(&mut S) -> R,
) -> R {
    let mut scratch = take(slot);
    let r = f(&mut scratch);
    give(slot, scratch);
    r
}

/// Empties `buf`; shrinks it to [`KEEP`] elements if it grew beyond.
pub fn recycle<T>(buf: &mut Vec<T>) {
    buf.clear();
    buf.shrink_to(KEEP);
}

/// The elements of `buf` in a new buffer of exactly their number (nothing allocated if there are none); `buf` is
/// left empty with its capacity.
#[must_use]
pub fn exact<T>(buf: &mut Vec<T>) -> Vec<T> {
    let mut out = Vec::with_capacity(buf.len());
    out.append(buf);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Area {
        buf: Vec<u32>,
    }

    impl Scratch for Area {
        fn recycle(&mut self) {
            recycle(&mut self.buf);
        }
    }

    thread_local! {
        static AREA: ScratchSlot<Area> = Cell::default();
    }

    #[test]
    fn capacity_is_kept_up_to_the_bound() {
        with(&AREA, |a| a.buf.extend(0..100));
        let a = take(&AREA);
        assert_eq!(a.buf, Vec::<u32>::new());
        assert!(a.buf.capacity() >= 100);
        give(&AREA, a);
    }

    #[test]
    fn a_huge_buffer_shrinks_to_the_bound() {
        with(&AREA, |a| a.buf.resize(10 * KEEP, 0));
        let capacity = take(&AREA).buf.capacity();
        assert!(capacity > 0);
        assert!(capacity <= KEEP);
    }

    #[test]
    fn nested_use_gets_a_new_area() {
        with(&AREA, |outer| {
            outer.buf.push(1);
            with(&AREA, |inner| {
                assert_eq!(inner.buf, Vec::<u32>::new());
                inner.buf.push(2);
            });
            assert_eq!(outer.buf, [1]);
        });
    }

    #[test]
    fn exact_moves_the_elements() {
        let mut buf = Vec::with_capacity(10);
        buf.extend([1, 2, 3]);
        let out = exact(&mut buf);
        assert_eq!((out.as_slice(), out.capacity()), ([1, 2, 3].as_slice(), 3));
        assert!(buf.is_empty() && buf.capacity() == 10);
        assert_eq!(exact(&mut buf).capacity(), 0);
    }
}

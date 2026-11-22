//! Exclusively owned heap buffers accessed only through raw pointers.

use std::ptr::NonNull;

use region::{Allocation, Protection};

/// A buffer of `T` (a leaked `Box<[T]>`, or an anonymous mapping, [`RawBuf::zeroed`]) that `RawBuf` itself never
/// accesses through Rust references after creation.
///
/// Generated code reads and writes these bytes through raw pointers while Rust code holds `&mut` to the
/// owning structure; keeping every access raw means no reference ever asserts uniqueness over the bytes.
/// [`ZeroedSlice`] is the one wrapper that forms slices, over a buffer no generated code sees. Rust code reads and
/// writes single elements only through a [`RawArray`], whose index type keeps every access in bounds.
pub(super) struct RawBuf<T> {
    ptr: NonNull<T>,
    len: usize,
    /// The anonymous mapping `ptr` points into ([`RawBuf::zeroed`]); `None`: `ptr` is a leaked `Box<[T]>`.
    map: Option<Allocation>,
}

/// Element types of a zeroed mapping: their alignment is at most a page (a mapping is page aligned, and every
/// supported host has pages of at least 4096 bytes), and all-zero bytes are a valid value (`Zeroable`). Sealed: only
/// these types, so the invariant holds by construction.
mod zero_elem {
    pub(crate) trait ZeroElem: bytemuck::Zeroable + Copy {}
    impl ZeroElem for u8 {}
    impl ZeroElem for u32 {}
    impl ZeroElem for u64 {}
    impl ZeroElem for usize {}
    /// A region's host allocation unit: 4 KiB, aligned to 4 KiB, at most a page of every supported host.
    impl ZeroElem for super::super::memory::Unit {}
}
use zero_elem::ZeroElem;

impl<T: Copy> RawBuf<T> {
    /// Takes ownership of `items`.
    pub(super) fn new(items: Box<[T]>) -> Self {
        let len = items.len();
        #[expect(
            clippy::disallowed_methods,
            reason = "no leak: the buffer owns the allocation, and its drop gives it back (`Box::from_raw`)"
        )]
        let ptr = NonNull::from(Box::leak(items)).cast::<T>();
        Self {
            ptr,
            len,
            map: None,
        }
    }

    /// `len` copies of `value`.
    pub(super) fn filled(value: T, len: usize) -> Self {
        Self::new(vec![value; len].into_boxed_slice())
    }

    /// Pointer to the first element (valid for `len` elements while `self` lives).
    pub(super) const fn as_ptr(&self) -> *mut T {
        self.ptr.as_ptr()
    }

    /// The number of elements.
    pub(super) const fn len(&self) -> usize {
        self.len
    }

    /// Pointer to the first byte.
    #[cfg(test)]
    pub(super) const fn byte_ptr(&self) -> *mut u8 {
        self.ptr.as_ptr().cast()
    }

    /// Sets every element to `value`.
    pub(super) fn fill(&mut self, value: T) {
        for i in 0..self.len {
            // SAFETY: `i < len`, the allocation holds `len` elements and lives as long as `self`; `&mut self` makes
            // the access exclusive.
            unsafe { self.ptr.as_ptr().add(i).write(value) }
        }
    }
}

impl<T: ZeroElem> RawBuf<T> {
    /// `len` (at least one) zeros in a fresh anonymous mapping: the OS hands out its pages zeroed at their first
    /// touch, so nothing is written here and untouched pages cost nothing. Not from the heap: `calloc` clears
    /// reused heap memory, which a block freed by an earlier buffer of the same size would be.
    ///
    /// # Panics
    /// If the address space is exhausted or `len * size_of::<T>()` overflows (as an allocation failure of `Box`
    /// aborts), or `len` is zero.
    pub(super) fn zeroed(len: usize) -> Self {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: host-resources the runtime's tables have constant sizes, a region at most 4 GiB"
        )]
        let bytes = len
            .checked_mul(size_of::<T>())
            .expect("address space for a zeroed buffer");
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: host-resources mapping fails only on exhaustion"
        )]
        let mut map = region::alloc(bytes, Protection::READ_WRITE)
            .expect("address space for a zeroed buffer");
        // SAFETY: a successful mapping is never at address 0. It is page aligned (so aligned for `T`: `ZeroElem` types are aligned at most a page), holds
        // at least `len` elements (`bytes` did not overflow), all initialized: the OS zero-fills fresh pages (Linux/macOS: anonymous mmap;
        // Windows: VirtualAlloc MEM_COMMIT is zero-initialized, region 3.0.2 os/windows.rs) and zero bits are a
        // valid `T` (`ZeroElem: Zeroable`) (what `RawArray::get` and generated code reading through `as_ptr` rely on). It lives in `map`, as
        // long as `self`, and is unmapped when `map` drops.
        let ptr = unsafe { NonNull::new_unchecked(map.as_mut_ptr::<T>()) };
        Self {
            ptr,
            len,
            map: Some(map),
        }
    }
}

impl<T> Drop for RawBuf<T> {
    fn drop(&mut self) {
        if self.map.is_some() {
            return; // the mapping unmaps itself
        }
        let slice = std::ptr::slice_from_raw_parts_mut(self.ptr.as_ptr(), self.len);
        // SAFETY: without a mapping, `ptr`/`len` come from `Box::leak` of a `Box<[T]>` in `new` and are released
        // only here.
        drop(unsafe { Box::from_raw(slice) });
    }
}

/// An index below `2^BITS`, so in bounds of every [`RawArray`] of `BITS`: made only by masking.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Bounded<const BITS: u32>(usize);

impl<const BITS: u32> Bounded<BITS> {
    /// Index 0.
    pub(super) const FIRST: Self = Self(0);

    /// The low `BITS` bits of `i` (callers pass indices below `2^BITS`, which the mask leaves as they are).
    pub(super) const fn masked(i: usize) -> Self {
        Self(i & ((1 << BITS) - 1))
    }

    /// The index.
    pub(super) const fn get(self) -> usize {
        self.0
    }
}

impl Bounded<16> {
    /// `i`, below `2^16` by its type.
    pub(super) const fn of_u16(i: u16) -> Self {
        Self(i as usize)
    }
}

/// `2^BITS` elements of `T` in a [`RawBuf`]: every [`Bounded<BITS>`] is in bounds, so an access needs no check.
pub(super) struct RawArray<T, const BITS: u32>(RawBuf<T>);

impl<T: Copy, const BITS: u32> RawArray<T, BITS> {
    /// The number of elements.
    pub(super) const LEN: usize = 1 << BITS;

    /// `2^BITS` copies of `value`.
    pub(super) fn filled(value: T) -> Self {
        Self(RawBuf::filled(value, Self::LEN))
    }

    /// Pointer to the first element (valid for [`Self::LEN`] elements while `self` lives).
    pub(super) const fn as_ptr(&self) -> *mut T {
        self.0.as_ptr()
    }

    /// Element `i`.
    pub(super) fn get(&self, i: Bounded<BITS>) -> T {
        // SAFETY: `i < 2^BITS` (`Bounded`), the length; the buffer holds that many initialized elements and lives as
        // long as `self`.
        unsafe { self.0.as_ptr().add(i.get()).read() }
    }

    /// Sets element `i` through a shared reference: for a buffer that only one thread accesses besides generated
    /// code (`RawBuf` is not `Sync`), which is suspended meanwhile; no reference to the bytes exists.
    pub(super) fn put(&self, i: Bounded<BITS>, value: T) {
        // SAFETY: as in `get`; this thread is the only one accessing the bytes (not `Sync`) and generated code is
        // not running concurrently.
        unsafe { self.0.as_ptr().add(i.get()).write(value) }
    }

    /// Sets element `i`.
    pub(super) fn set(&mut self, i: Bounded<BITS>, value: T) {
        self.put(i, value);
    }

    /// Sets every element to `value`.
    pub(super) fn fill(&mut self, value: T) {
        self.0.fill(value);
    }
}

impl<T: ZeroElem, const BITS: u32> RawArray<T, BITS> {
    /// `2^BITS` zeros in a fresh anonymous mapping ([`RawBuf::zeroed`]).
    pub(super) fn zeroed() -> Self {
        Self(RawBuf::zeroed(Self::LEN))
    }
}

/// `len` zeroed `T`s as a slice, in a fresh anonymous mapping ([`RawBuf::zeroed`]): large tables of Rust code that
/// start all zero (the interpreter's value slots, the direct block arrays); generated code never gets the pointer, so
/// plain slice access is fine.
pub(crate) struct ZeroedSlice<T>(RawBuf<T>);

impl<T: ZeroElem> ZeroedSlice<T> {
    /// `len` (at least one) zeros.
    pub(crate) fn zeroed(len: usize) -> Self {
        Self(RawBuf::zeroed(len))
    }
}

impl<T: ZeroElem> std::ops::Deref for ZeroedSlice<T> {
    type Target = [T];

    fn deref(&self) -> &[T] {
        // SAFETY: the buffer holds `len` initialized `T`s that live as long as `self`; only this wrapper accesses them
        // (no generated code gets the pointer), and `&self` allows shared access only.
        unsafe { std::slice::from_raw_parts(self.0.as_ptr(), self.0.len()) }
    }
}

impl<T: ZeroElem> std::ops::DerefMut for ZeroedSlice<T> {
    fn deref_mut(&mut self) -> &mut [T] {
        // SAFETY: as in `deref`; `&mut self` makes the access exclusive.
        unsafe { std::slice::from_raw_parts_mut(self.0.as_ptr(), self.0.len()) }
    }
}

// SAFETY: `RawBuf` owns its allocation (a `Box<[T]>` or an anonymous mapping) exclusively, like `Box<[T]>`; moving it to another thread moves that
// ownership. It is not `Sync`: shared access from two threads is never needed.
unsafe impl<T: Send> Send for RawBuf<T> {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn elements_and_bytes() {
        let mut b = RawArray::<u32, 2>::filled(0);
        b.set(Bounded::masked(1), 0x1122_3344);
        assert_eq!(b.get(Bounded::masked(1)), 0x1122_3344);
        assert_eq!(b.as_ptr().cast::<u8>(), b.0.byte_ptr());
        assert_eq!((RawArray::<u32, 2>::LEN, b.0.len()), (4, 4));
    }

    #[test]
    fn zeroed_slice_starts_zero_and_keeps_writes() {
        let mut v = ZeroedSlice::<u64>::zeroed(4);
        assert!(v.iter().all(|&x| x == 0) && v.len() == 4);
        v[3] = 7;
        assert_eq!(v[3], 7);
    }

    #[test]
    fn zeroed_reads_zero_everywhere() {
        let mut b = RawArray::<u32, 2>::zeroed();
        assert_eq!((0..4).map(|i| b.get(Bounded::masked(i))).max(), Some(0));
        b.set(Bounded::masked(3), 9);
        assert_eq!(b.get(Bounded::masked(3)), 9);
    }

    #[test]
    fn fill_sets_every_element() {
        let mut b = RawArray::<u64, 3>::filled(1);
        b.fill(7);
        assert!((0..8).all(|i| b.get(Bounded::masked(i)) == 7));
    }

    /// A bounded index keeps the low bits only, so it is below the array length whatever it was made from.
    #[test]
    fn a_bounded_index_is_below_its_bound() {
        assert_eq!(Bounded::<4>::masked(0x13).get(), 3);
        assert_eq!(Bounded::<4>::masked(15).get(), 15);
        assert_eq!(Bounded::<0>::masked(5), Bounded::FIRST);
        assert_eq!(Bounded::of_u16(u16::MAX).get(), 0xFFFF);
    }
}

//! The bus's route: the target of an address by a page table of a chip's windows, one per chip type, and one more of its
//! own for a bus whose interceptors configured a range (specs/architecture/route.md, "The page table").
//!
//! The table has an entry per 1 KB page of the 32-bit space, its route: 0 for no window, `1 + i` for the target `i` of
//! the description, whose window holds the whole page, and [`SHARED`] for a page that a window edge splits, which the
//! comparison tree of `tree.rs` routes. A route reaches its target through a table of functions, one per route
//! ([`Arms`]): the bus's own visitors here, the engine's helpers by a tail call of its own table.
//!
//! ```text
//!  find ──► top[addr >> 10] ──► Arms::<C, V>::ALL[route](visit): 0 ──► Visit::none; 1 + i ──► Visit::leaf::<i>
//!                                                                   SHARED ──► the tree (out of line)
//!  Table::of::<C>() ──► built once per chip type, under the registry's lock, kept to the process's end
//!  Table::mark ──► the bus's own table, built at its first range, an entry's bit MARK for each page a range touches
//! ```

use core::any::TypeId;
use core::marker::PhantomData;
use std::cell::Cell;
use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use memmap2::MmapMut;

use super::intercept::Places;
use super::{AddressRange, All, Chip, MAX_TARGETS, Target, Width, tree};

mod unmapped;

/// The bits of an address inside its page: a page is 1 KB.
const PAGE: u32 = 10;
/// The pages of the 32-bit space.
const PAGES: usize = 1 << (32 - PAGE);
/// The route of a page that a window edge splits: the tree's.
pub const SHARED: usize = MAX_TARGETS + 1;
/// The rows of a table of functions by route, a power of two past [`SHARED`], so that a route masked to it needs no
/// bounds check.
pub const ROUTES: usize = 1 << 10;

// compile-time: every route, a target's and SHARED, fits a table of functions, and the mark above it an entry.
const _: () = assert!(SHARED < ROUTES && 2 * ROUTES <= 1 << 16);

/// An entry: a `u16`, little-endian: the route, and [`MARK`] above it.
type Entry = [u8; 2];
/// The mark of a page that an interceptor's range touches: an entry of [`ROUTES`] or more.
const MARK: u16 = 1 << ROUTES.trailing_zeros();
/// The table: an entry per page.
type Top = [Entry; PAGES];
/// The page table that a bus routes by ([`Bus::routes`](super::Bus::routes)), as the engine's helpers read it. A crate
/// interface.
#[doc(hidden)]
pub type Routes = Top;

/// The route of `addr` in `routes`: 0 for no window, `1 + i` for the target `i` of the chip's description, whose window
/// holds the address's whole page, [`SHARED`] for a page that a window edge splits; [`ROUTES`] more on a page that a range
/// of an interceptor touches, whose access takes the general path. The one reading of a table: the bus's and the engine's
/// helpers'. A crate interface.
#[doc(hidden)]
#[inline]
#[must_use]
pub fn route_in(routes: &Routes, addr: u32) -> usize {
    route_of(routes[(addr >> PAGE) as usize])
}

/// The page table of a bus: its chip type's, and from its first range on one of its own, with the marks.
pub(super) struct Table {
    /// The chip type's table, in an anonymous mapping that lives to the process's end, zero where no window is; no page
    /// is marked in it.
    top: &'static Top,
    /// What a bus reads whose chip lists an interceptor.
    held: Held,
    /// Writes the routes of the chip's windows into a table that is zero.
    fill: fn(&mut Top),
    /// The interceptor of each slot of the chip's agenda, [`All::INTERCEPTORS`]'s.
    interceptors: &'static [u16; MAX_TARGETS],
    /// The chip's targets, on a chip that lists an interceptor.
    places: Option<&'static Places>,
}

/// The bytes of the table that a bus reads: the chip type's, or a mapping of the bus's own, which goes with it.
///
/// Both are an address and a length, at the same place in either, so that an access of the bus's own reads them without
/// asking which it is. The length is a value, which [`Table::held`] compares: safe code gets no reference of a fixed
/// size that lives as long as its owner (specs/architecture/route.md, "Decisions"). The engine's helpers compare none:
/// they hold the reference that it returns as a pointer.
enum Held {
    Type(&'static [u8]),
    Own(MmapMut),
}

/// The tables built, by chip type, and [`all_marked`]'s, by [`Held`]'s.
static TABLES: Mutex<BTreeMap<TypeId, &'static Top>> = Mutex::new(BTreeMap::new());

thread_local! {
    /// The table a thread took last, and its chip type: `TargetId::holding` on one chip takes no lock again, so that
    /// threads that ask it at once don't contend.
    static LAST: Cell<Option<(TypeId, &'static Top)>> = const { Cell::new(None) };
}

impl Table {
    /// The table of a bus of `C` with no range: the chip type's.
    pub(super) fn of<C: Chip>() -> Self {
        let top = Self::shared::<C>();
        Self {
            top,
            held: Held::Type(top.as_flattened()),
            fill: fill::<C>,
            interceptors: &All::<C>::INTERCEPTORS.of_slot,
            places: All::<C>::INTERCEPTED,
        }
    }

    /// The table of the chip type `C`, built at the first call in the process for `C` and kept to its end.
    ///
    /// The thread's last table where it is `C`'s; else the registry's, under its lock. The registry inserts a table
    /// only once it is built, so a build that panicked left it as it was, and a poisoned lock is taken as it is.
    fn shared<C: Chip>() -> &'static Top {
        let _ = <All<C> as tree::List>::KEYS;
        let id = TypeId::of::<C>();
        if let Some((last, top)) = LAST.get()
            && last == id
        {
            return top;
        }
        let mut tables = TABLES.lock().unwrap_or_else(PoisonError::into_inner);
        let top = *tables.entry(id).or_insert_with(built::<C>);
        // #[gamma::skip(stmt.delete_call, reason = "a cache: the registry answers the same table, under its lock")]
        // #[gamma::skip(option.some_to_none, reason = "a cache: the registry answers the same table, under its lock")]
        LAST.set(Some((id, top)));
        top
    }

    /// The table of a bus of the same chip type with no range.
    pub(super) const fn unmarked(&self) -> Self {
        Self {
            top: self.top,
            held: Held::Type(self.top.as_flattened()),
            fill: self.fill,
            interceptors: self.interceptors,
            places: self.places,
        }
    }

    /// The route of `addr` in the chip type's table: 0 for no window, `1 + i` for the target `i`, [`SHARED`] for a page
    /// a window edge splits. What a bus reads whose chip lists no interceptor: one load.
    #[inline]
    pub(super) fn plain(&self, addr: u32) -> usize {
        route_in(self.top, addr) & (ROUTES - 1)
    }

    /// The route of `addr` in the table that the bus holds, [`ROUTES`] more where the page is marked; as in [`all_marked`]
    /// where [`Table::held`] has none.
    // Measured: with a call for that table here in place of its entry, the compiler builds the bus's fetch and a catch-up's
    // `Bytes` out of line, dmabench-2d-poll +6.3 % and membench-system +0.1 %.
    #[inline]
    pub(super) fn marked(&self, addr: u32) -> usize {
        self.held()
            .map_or(MARK.into(), |routes| route_in(routes, addr))
    }

    /// The table that the bus holds, for a reader that keeps it: [`all_marked`] where [`Table::held`] has none.
    #[inline]
    pub(super) fn routes(&self) -> &Routes {
        self.held().unwrap_or_else(|| all_marked())
    }

    /// The table that the bus holds: the chip type's, or its own, whose marks a set or a release of a range changes in
    /// place. None for a mapping of another length, which nothing makes: every page then counts as marked, so that every
    /// access takes the general path.
    #[inline]
    fn held(&self) -> Option<&Routes> {
        let bytes: &[u8] = match &self.held {
            Held::Type(bytes) => bytes,
            Held::Own(map) => map,
        };
        let table = bytes.first_chunk::<{ 2 * PAGES }>();
        let table = table.filter(|table| table.len() == bytes.len())?;
        table.as_chunks::<2>().0.try_into().ok()
    }

    /// The chip's targets; none on a chip that lists no interceptor.
    pub(super) const fn places(&self) -> Option<&'static Places> {
        self.places
    }

    /// Whether the slot `slot` is that of a master with an interceptor.
    pub(super) fn intercepts(&self, slot: usize) -> bool {
        self.interceptors
            .get(slot)
            .is_some_and(|&k| k != super::NO_MODEL)
    }

    /// Marks the pages `first` to `past` of a range ([`touched`]), in a table of the bus's own, which the first range makes.
    pub(super) fn mark(&mut self, pages: (u64, u64)) {
        if let Held::Type(_) = self.held {
            let mut map = mapped();
            (self.fill)(top_of(&mut map));
            self.held = Held::Own(map);
        }
        for entry in self.pages(pages) {
            *entry = (u16::from_le_bytes(*entry) | MARK).to_le_bytes();
        }
    }

    /// Takes the marks of the pages `first` to `past` away.
    pub(super) fn unmark(&mut self, pages: (u64, u64)) {
        for entry in self.pages(pages) {
            *entry = (u16::from_le_bytes(*entry) & !MARK).to_le_bytes();
        }
    }

    /// The entries of the pages `first` to `past` in the bus's own table, those of the space; none in the chip type's, which no bus
    /// changes.
    fn pages(&mut self, (first, past): (u64, u64)) -> impl Iterator<Item = &mut Entry> {
        let entries = match &mut self.held {
            Held::Type(_) => &mut [],
            Held::Own(map) => map.as_chunks_mut::<2>().0,
        };
        entries
            .iter_mut()
            .take(page_index(past))
            .skip(page_index(first))
    }
}

/// The pages that `range` touches: the first, and past the last.
pub(super) const fn touched(range: &AddressRange) -> (u64, u64) {
    (range.start >> PAGE, range.end.div_ceil(1 << PAGE))
}

/// The table whose every page is marked, with no window: what a bus reads whose own mapping has another length than a
/// table's ([`Table::held`]), built where one does, which is never, and kept as a chip type's is.
// Inline though cold: in the crate's own object code it moves the units that the compiler splits it into, and a catch-up's
// `Bytes` are no longer inlined (measured: dmabench-2d-poll +6.0 %; FAILED_APPROACHES.md, "A small function more in `sim`").
#[cold]
#[inline]
fn all_marked() -> &'static Top {
    let mut tables = TABLES.lock().unwrap_or_else(PoisonError::into_inner);
    tables.entry(TypeId::of::<Held>()).or_insert_with(|| {
        let top = top_of(leaked(mapped()));
        top.fill(MARK.to_le_bytes());
        top
    })
}

/// The value of an entry.
#[inline]
fn route_of(entry: Entry) -> usize {
    usize::from(u16::from_le_bytes(entry))
}

// Measured: with this function and the two after it in the crate's own object code, link-time optimization stops
// inlining dynasmrt's `write_value` (FAILED_APPROACHES.md, "A `VecAssembler::finalize` instantiated with each engine"),
// and CoreMark's window rises by 0.28 %; inline, they are built where a chip's table is.
/// The mapping of a table, zero; a failed one aborts, as a failed allocation does ([`unmapped::aborted`]).
#[inline]
fn mapped() -> MmapMut {
    MmapMut::map_anon(size_of::<Top>())
        .ok()
        .unwrap_or_else(unmapped::aborted)
}

/// The table in the bytes of a mapping of its size.
#[inline]
fn top_of(bytes: &mut [u8]) -> &mut Top {
    let entries = bytes.as_chunks_mut::<2>().0;
    entries.try_into().ok().unwrap_or_else(unmapped::aborted)
}

/// The bytes of `map`, kept to the process's end.
#[inline]
fn leaked(map: MmapMut) -> &'static mut [u8] {
    #[expect(
        clippy::disallowed_methods,
        reason = "one table per chip type, kept to the process's end: every bus of the type and TargetId::holding \
                  read it, so it has no owner to drop it (specs/architecture/route.md, \"The page table\")"
    )]
    let map: &'static mut MmapMut = Box::leak(Box::new(map));
    map
}

/// The table of `C`, in a mapping of its own that nothing frees.
fn built<C: Chip>() -> &'static Top {
    let top = top_of(leaked(mapped()));
    fill::<C>(top);
    top
}

/// Writes the routes of `C` into `top`, which is zero: each window's whole pages its route, each page a window edge
/// splits [`SHARED`]. A window's end is clamped to 2^32, as its reach is.
fn fill<C: Chip>(top: &mut Top) {
    let shared = u16::try_from(SHARED).unwrap_or(u16::MAX).to_le_bytes();
    let windows = (1_u16..)
        .zip(C::TARGETS)
        // #[gamma::skip(literal.int_increment, reason = "a size is a multiple of 4, which the description's checks enforce, so 0 or at least 4")]
        .filter(|(_, target)| target.shape.size > 0);
    for (route, target) in windows {
        let (start, end) = edges(target);
        let (first, past) = (start.div_ceil(1 << PAGE), end >> PAGE);
        for page in top
            .iter_mut()
            .take(page_index(past))
            .skip(page_index(first))
        {
            *page = route.to_le_bytes();
        }
        for edge in [start, end]
            .into_iter()
            .filter(|edge| edge % (1 << PAGE) != 0)
        {
            // An edge that is no multiple of a page lies below 2^32, clamped, so its page is below 2^22: the mask only
            // bounds the index by its type.
            top[page_index(edge >> PAGE) & (PAGES - 1)] = shared;
        }
    }
}

/// The first byte of `target`'s window and the byte past its last, clamped to 2^32, as its reach is.
const fn edges<S>(target: &Target<S>) -> (u64, u64) {
    let start = target.base as u64;
    let end = start + target.shape.size as u64;
    (start, if end < 1 << 32 { end } else { 1 << 32 })
}

/// The index of a page, at most 2^22, which fits a usize.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a page at most 2^22 fits a usize"
)]
const fn page_index(page: u64) -> usize {
    page as usize
}

/// What a route does with its target.
pub(super) trait Visit<C: Chip>: Sized {
    /// The answer.
    type Out;
    /// The arm of the target `I` of the description.
    fn leaf<const I: usize>(self) -> Self::Out;
    /// No window.
    fn none(self) -> Self::Out;
    /// The address and the width of the access, which the tree's window check takes on a shared page.
    fn access(&self) -> (u32, Width);

    /// A shared page: the tree's leaf of the last window whose base is at or below the address, where its window holds
    /// the access; else none.
    #[cold]
    #[inline(never)]
    fn shared(self) -> Self::Out {
        tree::find::<All<C>, _>(self.access().0, ByTree::<C, Self>(self, PhantomData))
    }
}

/// The arm of the target `I` of the chip `C` for the visitor `V`.
struct Arm<C, V, const I: usize>(PhantomData<(C, V)>);

impl<C: Chip, V: Visit<C>, const I: usize> Arm<C, V, I> {
    /// The target's leaf for `I` below the description's length, else none: picked by the compiler, so that no leaf of
    /// a target past the description is built.
    const LEAF: fn(V) -> V::Out = if I < C::TARGETS.len() {
        V::leaf::<I>
    } else {
        V::none
    };
}

/// Whether a window edge of the chip `C` splits a page: where none does, no route is `SHARED`, and the tree isn't built.
struct Split<C>(PhantomData<C>);

impl<C: Chip> Split<C> {
    const ANY: bool = {
        let mut any = false;
        let mut k = 0;
        while k < C::TARGETS.len() {
            let (start, end) = edges(&C::TARGETS[k]);
            any |= start < end && (start % (1 << PAGE) != 0 || end % (1 << PAGE) != 0);
            k += 1;
        }
        any
    };
}

/// The functions of a visitor `V` by route.
pub(super) struct Arms<C, V>(PhantomData<(C, V)>);

/// The arms of the targets `0` to `511` as an array, by the literals of [`targets!`](crate::targets!).
macro_rules! leaves {
    ($chip:ty, $visitor:ty; $($n:literal)*) => {
        [$(Arm::<$chip, $visitor, $n>::LEAF),*]
    };
}

impl<C: Chip, V: Visit<C>> Arms<C, V> {
    /// The function of each route: none for 0 and past [`SHARED`], the leaf of the target `i` for `1 + i`, the tree for
    /// [`SHARED`] on a chip with a split page.
    const ALL: [fn(V) -> V::Out; ROUTES] = {
        crate::by_route!(
            fn(V) -> V::Out;
            crate::targets!(leaves!(C, V)),
            V::none,
            if Split::<C>::ANY { V::shared } else { V::none }
        )
    };
}

/// The leaf of the target of `C` whose window holds the page of `route`, marked or not, visited by `visit`, through the
/// function of its route; [`Visit::none`] where no window holds it, the tree on a shared page. A page whose route names
/// a window lies wholly in it (`page-in-window`).
#[inline]
pub(super) fn find<C: Chip, V: Visit<C>>(route: usize, visit: V) -> V::Out {
    (Arms::<C, V>::ALL[route & (ROUTES - 1)])(visit)
}

/// The tree's visitor of a shared page: the leaf of the window it finds, where the window holds the access.
struct ByTree<C, V>(V, PhantomData<C>);

impl<C: Chip, V: Visit<C>> tree::Visit for ByTree<C, V> {
    type Out = V::Out;

    fn leaf<N: tree::Span>(self) -> Self::Out {
        let index = <N::Of as tree::List>::KEYS.indices[N::LO] as usize;
        let target = &C::TARGETS[index];
        let (addr, width) = self.0.access();
        let window = super::Window {
            base: target.base,
            size: target.shape.size,
        };
        match window.offset(addr, width) {
            Some(_) => (Arms::<C, V>::ALL[1 + index])(self.0),
            None => self.0.none(),
        }
    }
}

/// The rows of a table by route, of the element type `$ty`: `$gap` for the route 0 and past [`SHARED`], the target `k`'s of
/// `$targets` for `1 + k`, `$shared` for [`SHARED`]; the bus's visitors' tables here and the engine's helpers'. A
/// macro, so that only the compiler runs it, in a constant.
#[doc(hidden)]
#[macro_export]
macro_rules! by_route {
    ($ty:ty; $targets:expr, $gap:expr, $shared:expr) => {{
        let targets: [$ty; $crate::memory::MAX_TARGETS] = $targets;
        let mut all: [$ty; $crate::memory::ROUTES] = [$gap; $crate::memory::ROUTES];
        let mut k = 0;
        while k < $crate::memory::MAX_TARGETS {
            all[1 + k] = targets[k];
            k += 1;
        }
        all[$crate::memory::SHARED] = $shared;
        all
    }};
}

/// The literals `0` to `511`, one per target a description may have, passed to the macro `$m` after its own tokens:
/// the arms of a table of functions by route, here and in the engine.
#[doc(hidden)]
#[macro_export]
macro_rules! targets {
    ($m:ident!($($args:tt)*)) => {
        $m!($($args)*;
            0 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21 22 23 24 25 26 27 28 29 30 31 32 33 34 35 36 37 38 39
            40 41 42 43 44 45 46 47 48 49 50 51 52 53 54 55 56 57 58 59 60 61 62 63 64 65 66 67 68 69 70 71 72 73 74 75
            76 77 78 79 80 81 82 83 84 85 86 87 88 89 90 91 92 93 94 95 96 97 98 99 100 101 102 103 104 105 106 107 108
            109 110 111 112 113 114 115 116 117 118 119 120 121 122 123 124 125 126 127 128 129 130 131 132 133 134 135
            136 137 138 139 140 141 142 143 144 145 146 147 148 149 150 151 152 153 154 155 156 157 158 159 160 161 162
            163 164 165 166 167 168 169 170 171 172 173 174 175 176 177 178 179 180 181 182 183 184 185 186 187 188 189
            190 191 192 193 194 195 196 197 198 199 200 201 202 203 204 205 206 207 208 209 210 211 212 213 214 215 216
            217 218 219 220 221 222 223 224 225 226 227 228 229 230 231 232 233 234 235 236 237 238 239 240 241 242 243
            244 245 246 247 248 249 250 251 252 253 254 255 256 257 258 259 260 261 262 263 264 265 266 267 268 269 270
            271 272 273 274 275 276 277 278 279 280 281 282 283 284 285 286 287 288 289 290 291 292 293 294 295 296 297
            298 299 300 301 302 303 304 305 306 307 308 309 310 311 312 313 314 315 316 317 318 319 320 321 322 323 324
            325 326 327 328 329 330 331 332 333 334 335 336 337 338 339 340 341 342 343 344 345 346 347 348 349 350 351
            352 353 354 355 356 357 358 359 360 361 362 363 364 365 366 367 368 369 370 371 372 373 374 375 376 377 378
            379 380 381 382 383 384 385 386 387 388 389 390 391 392 393 394 395 396 397 398 399 400 401 402 403 404 405
            406 407 408 409 410 411 412 413 414 415 416 417 418 419 420 421 422 423 424 425 426 427 428 429 430 431 432
            433 434 435 436 437 438 439 440 441 442 443 444 445 446 447 448 449 450 451 452 453 454 455 456 457 458 459
            460 461 462 463 464 465 466 467 468 469 470 471 472 473 474 475 476 477 478 479 480 481 482 483 484 485 486
            487 488 489 490 491 492 493 494 495 496 497 498 499 500 501 502 503 504 505 506 507 508 509 510 511)
    };
}

#[cfg(test)]
mod tests {
    use super::super::intercept::Ranges;
    use super::super::intercept::tests::{IDLE, silent};
    use super::super::{
        Access, AddressRange, Bus, BusFault, CallbackRange, Chip, Interceptor, Master, MemoryView,
        Shape, Target, TargetId, Transfer, View, Width,
    };
    use super::{Held, ROUTES, Table};
    use crate::time::Instant;

    /// A page of 1 KB whose read answers 7 and whose write stores nothing, by its callbacks: its window holds its page whole.
    struct Word;

    impl MemoryView for Word {
        const SIZE: u32 = 0x400;
        const BACKED: u32 = 0;
        const RANGES: &'static [CallbackRange] = &[CallbackRange {
            start: 0,
            end: 0x400,
            read: true,
            write: true,
        }];

        fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
            Ok(7)
        }

        fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
            Ok(())
        }
    }

    /// The page at 0x400.
    const WORD: Target<()> = Target {
        base: 0x400,
        shape: Shape::of::<Word>(),
        read: |(), view, access| super::super::read(&mut Word, view, access),
        write: |(), view, access, value| super::super::write(&mut Word, view, access, value),
    };

    /// The chip of the buses' test.
    struct Buses;

    impl Chip for Buses {
        type State = ();
        const TARGETS: &'static [Target<()>] = &[WORD];
    }

    /// The chip of the threads' test, which no other test makes a bus of.
    struct Threads;

    impl Chip for Threads {
        type State = ();
        const TARGETS: &'static [Target<()>] = &[WORD];
    }

    /// The chip of the cache's test, its page at 0x800, beside [`Buses`]' at 0x400.
    struct Moved;

    impl Chip for Moved {
        type State = ();
        const TARGETS: &'static [Target<()>] = &[Target {
            base: 0x800,
            ..WORD
        }];
    }

    /// The thread's last table is its chip type's: on one thread, `holding` of one chip, of another of other windows,
    /// and of the first again each answer by their own windows.
    #[test]
    fn the_last_table_of_a_thread_is_kept_by_its_chip_type() {
        let id = |held: Option<TargetId>| held.map(usize::from);
        for _ in 0..2 {
            assert_eq!(
                (
                    id(TargetId::holding::<Buses>(0x400)),
                    id(TargetId::holding::<Buses>(0x800))
                ),
                (Some(0), None)
            );
            assert_eq!(
                (
                    id(TargetId::holding::<Moved>(0x400)),
                    id(TargetId::holding::<Moved>(0x800))
                ),
                (None, Some(0))
            );
        }
    }

    /// Once per chip type: two buses of one chip and a clone of one share one table, by address.
    #[test]
    fn two_buses_of_a_chip_and_a_clone_share_one_table() {
        let (one, two) = (Bus::<Buses>::new(()), Bus::<Buses>::new(()));
        let mut clone = one.clone();
        let word = Transfer::new(0x400, Width::W32).expect("an aligned word");
        let at = || Instant::from_ps(0);
        assert_eq!(
            (clone.read(word, at), clone.write(word, 1, at)),
            (Ok((7, None)), Ok(None))
        );
        assert!(core::ptr::eq(one.agenda.table.top, two.agenda.table.top));
        assert!(core::ptr::eq(one.agenda.table.top, clone.agenda.table.top));
    }

    /// Two threads that make the first bus of a chip type at once share one table, by address.
    #[test]
    fn two_threads_at_the_first_bus_of_a_chip_type_share_one_table() {
        let tops = std::thread::scope(|scope| {
            let threads = [(); 2]
                .map(|()| scope.spawn(|| Bus::<Threads>::new(()).agenda.table.top.as_ptr().addr()));
            threads.map(|thread| thread.join().ok())
        });
        assert!(tops[0].is_some());
        assert_eq!(tops[0], tops[1]);
    }

    /// The chip of the marks' tests: its page's master, slot 0, has an interceptor, and that of the page after it has
    /// none.
    struct Listed;

    impl Chip for Listed {
        type State = ();
        const TARGETS: &'static [Target<()>] = &[
            WORD,
            Target {
                base: 0x800,
                ..WORD
            },
        ];
        const MASTERS: &'static [Master<()>] = &[
            IDLE,
            Master {
                target: 0x800,
                ..IDLE
            },
        ];
        const INTERCEPTORS: &'static [Interceptor<()>] = &[silent(0x400)];
    }

    /// The range `start` to `end`, of writes.
    const fn writes(start: u64, end: u64) -> AddressRange {
        AddressRange {
            start,
            end,
            read: false,
            write: true,
        }
    }

    /// The routes of the first four pages and of the last in what a bus with `table` reads.
    fn routes(table: &Table) -> [usize; 5] {
        [0, 0x400, 0x800, 0xC00, 0xFFFF_FFFF].map(|addr| table.marked(addr))
    }

    /// Whether `table` is of the bus's own.
    const fn is_own(table: &Table) -> bool {
        matches!(table.held, Held::Own(_))
    }

    /// A bus reads the chip type's table until its first range, then one of its own with the same routes, marked where
    /// the range touches a page; the type's takes no mark.
    #[test]
    fn a_bus_has_a_table_of_its_own_from_its_first_range_on() {
        let (mut table, mut ranges) = (Table::of::<Listed>(), Ranges::default());
        table.unmark((0, 4));
        assert_eq!((is_own(&table), routes(&table)), (false, [0, 1, 2, 0, 0]));
        assert!(ranges.add(&mut table, (0, writes(0x7FC, 0x804))));
        let marked = [0, ROUTES + 1, ROUTES + 2, 0, 0];
        assert_eq!((is_own(&table), routes(&table)), (true, marked));
        assert_eq!((table.plain(0x400), table.plain(0x800)), (1, 2));
        assert_eq!(routes(&Table::of::<Listed>()), [0, 1, 2, 0, 0]);
    }

    /// A release leaves the marks of the pages that another range touches; a range past the space marks to its end; and
    /// a clone's table, built from the ranges, has the same marks.
    #[test]
    fn the_marks_are_the_ranges() {
        let (mut table, mut ranges) = (Table::of::<Listed>(), Ranges::default());
        for range in [
            writes(0x7FC, 0x804),
            writes(0xFFFF_FFFC, u64::MAX),
            writes(0x800, 0x801),
        ] {
            assert!(ranges.add(&mut table, (0, range)));
        }
        ranges.remove(&mut table, (0, writes(0x7FC, 0x804)));
        let mut own = table.unmarked();
        assert_eq!(routes(&own), [0, 1, 2, 0, 0]);
        ranges.mark(&mut own);
        let marked = [0, 1, ROUTES + 2, 0, ROUTES];
        assert_eq!([routes(&table), routes(&own)], [marked; 2]);
    }

    /// Two ranges that end at the last addresses of 64 bits, past the space: the release of one leaves the other's marks.
    #[test]
    fn a_release_leaves_the_marks_of_a_range_far_past_the_space() {
        let (mut table, mut ranges) = (Table::of::<Listed>(), Ranges::default());
        let far = [writes(0x800, u64::MAX), writes(0x800, u64::MAX - 1)];
        for range in far {
            assert!(ranges.add(&mut table, (0, range)));
        }
        let marked = [0, 1, ROUTES + 2, ROUTES, ROUTES];
        ranges.remove(&mut table, (0, far[0]));
        assert_eq!(routes(&table), marked);
        ranges.remove(&mut table, (0, far[1]));
        assert_eq!(routes(&table), [0, 1, 2, 0, 0]);
    }

    /// A slot of no interceptor, or of none at all, sets no range, as a release build's bus does where a debug build
    /// panics; nor does an empty range.
    #[test]
    fn a_table_takes_a_range_of_an_interceptor_alone() {
        let (mut table, mut ranges) = (Table::of::<Listed>(), Ranges::default());
        assert!(!ranges.add(&mut table, (1, writes(0, 4))));
        assert!(!ranges.add(&mut table, (usize::MAX, writes(0, 4))));
        assert!(ranges.add(&mut table, (0, writes(4, 4))));
        assert!(!ranges.stand() && !is_own(&table));
    }

    /// A mapping of another length than the table's, which nothing makes, marks every page, so that every access takes the
    /// general path.
    #[test]
    fn a_mapping_of_another_length_marks_every_page() {
        for len in [2, size_of::<super::Top>() - 2, size_of::<super::Top>() + 2] {
            let mut table = Table::of::<Listed>();
            table.held = Held::Own(super::MmapMut::map_anon(len).expect("the mapping"));
            let read = [0, 0x400, 0xFFFF_FFFF].map(|addr| super::route_in(table.routes(), addr));
            assert_eq!(
                (routes(&table), read),
                ([ROUTES; 5], [ROUTES; 3]),
                "{len} bytes"
            );
        }
    }
}

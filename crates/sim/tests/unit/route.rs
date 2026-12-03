//! The route of an access (specs/planned/memory-access/slow-path.md, "The route tests"): on descriptions made for each
//! case, each access around a window's ends and the 16 MB boundaries reaches the one window that holds every byte of it,
//! as a linear scan of the description finds it, or is a bus fault. Each target has functions of its own, which record
//! its index, so that a wrong target shows.

use sim::memory::{
    AccessKind, Fault, FaultKind, Pieces, ReadResponse, Soc, Target, Width, WriteResponse,
};
use sim::time::Instant;
use sim_test_support::routes::{accesses, expected};

/// The instant of the tests' accesses.
const AT: Instant = Instant::from_ps(5);

/// What the targets saw: each access's target, offset, and width, and a write's value.
type Seen = Vec<(u32, u32, Width, Option<u32>)>;

/// The target `INDEX` of a description, `size` bytes at `base`, which records the accesses it sees. A read answers its
/// index.
const fn target<const INDEX: u32>(base: u32, size: u32) -> Target<Seen> {
    Target {
        base,
        size,
        peek: None,
        read: |seen, access| {
            seen.push((INDEX, access.offset(), access.width(), None));
            Ok(ReadResponse::new(INDEX))
        },
        write: |seen, access, value| {
            seen.push((INDEX, access.offset(), access.width(), Some(value)));
            Ok(WriteResponse::new())
        },
    }
}

/// One window in 16 MB, which meets no end of them.
const ONE: &[Target<Seen>] = &[target::<0>(0x2000_1000, 0x100)];

/// Three windows in the same 16 MB, apart.
const SEVERAL: &[Target<Seen>] = &[
    target::<0>(0x2000_0000, 0x100),
    target::<1>(0x2000_1000, 0x200),
    target::<2>(0x20FF_FF00, 0x80),
];

/// One window across a boundary of 16 MB.
const ACROSS: &[Target<Seen>] = &[target::<0>(0x20FF_FF00, 0x200)];

/// One window over many 16 MB, from inside its first to inside its last.
const OVER_MANY: &[Target<Seen>] = &[target::<0>(0x2080_0000, 0x0400_0000)];

/// Two adjacent windows in the same 16 MB.
const ADJACENT: &[Target<Seen>] = &[
    target::<0>(0x2000_0000, 0x100),
    target::<1>(0x2000_0100, 0x100),
];

/// Two adjacent windows with a boundary of 16 MB between them.
const AT_A_BOUNDARY: &[Target<Seen>] = &[
    target::<0>(0x20FF_FF00, 0x100),
    target::<1>(0x2100_0000, 0x100),
];

/// The top of memory: a window whose end is 2^32.
const TOP: &[Target<Seen>] = &[target::<0>(0xFFFF_FF00, 0x100)];

/// An empty window alone.
const EMPTY: &[Target<Seen>] = &[target::<0>(0x2000_0000, 0)];

/// An empty window before another, at its base, and one after it, at its end.
const EMPTY_BESIDE: &[Target<Seen>] = &[
    target::<0>(0x2000_0000, 0),
    target::<1>(0x2000_0000, 0x100),
    target::<2>(0x2000_0100, 0),
];

/// No window.
const NONE: &[Target<Seen>] = &[];

/// Window `INDEX` of [`MANY`].
const fn crowded<const INDEX: u32>() -> Target<Seen> {
    if INDEX < 253 {
        target::<INDEX>(0x2000_0000 + INDEX * 0x1_0000, 0x10)
    } else {
        target::<INDEX>((0x30 + INDEX - 253) << 24, 0x10)
    }
}

/// The windows of sixteen indices from `$first`.
macro_rules! sixteen {
    ($first:literal) => {
        [
            crowded::<{ $first }>(),
            crowded::<{ $first + 1 }>(),
            crowded::<{ $first + 2 }>(),
            crowded::<{ $first + 3 }>(),
            crowded::<{ $first + 4 }>(),
            crowded::<{ $first + 5 }>(),
            crowded::<{ $first + 6 }>(),
            crowded::<{ $first + 7 }>(),
            crowded::<{ $first + 8 }>(),
            crowded::<{ $first + 9 }>(),
            crowded::<{ $first + 10 }>(),
            crowded::<{ $first + 11 }>(),
            crowded::<{ $first + 12 }>(),
            crowded::<{ $first + 13 }>(),
            crowded::<{ $first + 14 }>(),
            crowded::<{ $first + 15 }>(),
        ]
    };
}

/// 257 windows: 253 in one 16 MB, the indices 0 to 252, and the last four, 253 to 256, alone in 16 MB each. They cross
/// the first index a slot of the route table doesn't hold, 254, and the first a `u8` truncates, 256.
const MANY: &[Target<Seen>] = &{
    let rows: [[Target<Seen>; 16]; 16] = [
        sixteen!(0x00),
        sixteen!(0x10),
        sixteen!(0x20),
        sixteen!(0x30),
        sixteen!(0x40),
        sixteen!(0x50),
        sixteen!(0x60),
        sixteen!(0x70),
        sixteen!(0x80),
        sixteen!(0x90),
        sixteen!(0xA0),
        sixteen!(0xB0),
        sixteen!(0xC0),
        sixteen!(0xD0),
        sixteen!(0xE0),
        sixteen!(0xF0),
    ];
    let mut targets = [crowded::<256>(); 257];
    let mut k = 0;
    while k < 256 {
        targets[k] = rows[k / 16][k % 16];
        k += 1;
    }
    targets
};

/// Invariants `description-sorted` and `even-ends` of the descriptions.
#[test]
fn the_descriptions_are_sorted_and_their_ends_are_even() {
    for description in [
        ONE,
        SEVERAL,
        ACROSS,
        OVER_MANY,
        ADJACENT,
        AT_A_BOUNDARY,
        TOP,
        EMPTY,
        EMPTY_BESIDE,
        NONE,
        MANY,
    ] {
        let sorted = description
            .windows(2)
            .all(|w| u64::from(w[0].base) + u64::from(w[0].size) <= u64::from(w[1].base));
        assert!(sorted);
        let even = description
            .iter()
            .all(|t| t.base.is_multiple_of(2) && t.size.is_multiple_of(2));
        assert!(even);
    }
}

/// Each access of `width` around the ends of `description`'s windows and the 16 MB boundaries, read and written: the
/// target the scan finds sees it, at the offset and with the width and the value, or none does and it is a bus fault.
fn check(description: &'static [Target<Seen>], width: Width) {
    let windows: Vec<(u32, u32)> = description.iter().map(|t| (t.base, t.size)).collect();
    let mut soc = Soc::new(description, Seen::new());
    let mask = u32::MAX >> (32 - 8 * width.bytes());
    let mut held = 0;
    for (addr, _) in accesses(&windows).filter(|&(_, bytes)| bytes == width.bytes()) {
        let pieces = Pieces::split(addr, width);
        let fault = |access| Fault {
            kind: FaultKind::Bus,
            addr,
            access,
        };
        let route = expected(&windows, addr, width.bytes())
            .map(|(index, offset)| (u32::try_from(index).unwrap(), offset));
        let read = route.map(|(index, _)| index & mask);
        let written = route.map(|_| ());
        assert_eq!(soc.read(pieces, AT), read.ok_or(fault(AccessKind::Read)));
        assert_eq!(
            soc.write(pieces, addr & mask, AT),
            written.ok_or(fault(AccessKind::Write))
        );
        let seen = core::mem::take(soc.state_mut::<Seen>().unwrap());
        let both = route.map(|(index, offset)| {
            [None, Some(addr & mask)].map(|value| (index, offset, width, value))
        });
        assert_eq!(
            seen,
            both.into_iter().flatten().collect::<Seen>(),
            "{addr:#x}"
        );
        held += usize::from(route.is_some());
    }
    // At least the first and the last access of each window that holds a byte.
    let full = windows.iter().filter(|w| w.1 > 0).count();
    assert!(held >= 2 * full, "{held}");
}

sim_test_support::test_each!(check; [
    one = crate::route::ONE,
    several = crate::route::SEVERAL,
    across = crate::route::ACROSS,
    over_many = crate::route::OVER_MANY,
    adjacent = crate::route::ADJACENT,
    at_a_boundary = crate::route::AT_A_BOUNDARY,
    top = crate::route::TOP,
    empty = crate::route::EMPTY,
    empty_beside = crate::route::EMPTY_BESIDE,
    none = crate::route::NONE,
    many = crate::route::MANY,
]; [
    byte = sim::memory::Width::W8,
    halfword = sim::memory::Width::W16,
    word = sim::memory::Width::W32,
]);

/// A clone takes the same routes; chips of equal windows and states are equal, and of other windows not.
#[test]
fn a_clone_takes_the_same_routes_and_the_windows_are_compared() {
    let soc = Soc::new(SEVERAL, Seen::new());
    let mut clone = soc.clone();
    assert_eq!(clone, soc);
    let word = |addr| Pieces::split(addr, Width::W32);
    assert_eq!(clone.read(word(0x2000_1000), AT), Ok(1));
    assert_eq!(clone.read(word(0x20FF_FF00), AT), Ok(2));
    assert!(clone.read(word(0x2100_0000), AT).is_err());
    assert_ne!(clone, soc);
    assert_ne!(Soc::new(ADJACENT, Seen::new()), soc);
    assert_ne!(Soc::new(EMPTY, Seen::new()), Soc::new(NONE, Seen::new()));
}

//! `sim::memory::apart_from`: whether a chip's windows lie apart from a range of addresses, the check of the core's own
//! registers (specs/architecture/interrupts.md, "The core's own registers"). Each case is worked out by hand from the
//! chip below.

use sim::memory::{Chip, Shape, Target, apart_from};
use sim_model_bench::memory::Ram;

/// The target of the empty model or of 8 bytes at `base`.
const fn target<const LEN: u32>(base: u32) -> Target<()> {
    Target {
        base,
        shape: Shape::of::<Ram<LEN>>(),
        read: |(), view, access| sim::memory::read(&mut Ram::<LEN>, view, access),
        write: |(), view, access, value| sim::memory::write(&mut Ram::<LEN>, view, access, value),
    }
}

/// An 8-byte window at 0x100, an empty one at 0x200, and an 8-byte one that ends the space.
struct Three;

impl Chip for Three {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[
        target::<8>(0x100),
        target::<0>(0x200),
        target::<8>(0xFFFF_FFF8),
    ];
}

/// A range that ends where a window begins or begins where one ends is apart from it; one that shares a byte with it,
/// holds it, or lies inside it isn't. An empty window and an empty range share no byte with anything.
#[test]
fn a_chip_s_windows_are_apart_from_a_range_that_shares_no_byte_with_them() {
    for (range, apart) in [
        (0xF0..0x100, true),
        (0xF0..0x101, false),
        (0x107..0x110, false),
        (0x108..0x110, true),
        (0x102..0x104, false),
        (0..0x1000, false),
        (0x1F0..0x210, true),
        (0x104..0x104, true),
        (0xFFFF_FFF0..0xFFFF_FFF8, true),
        (0xFFFF_FFF0..0xFFFF_FFF9, false),
        (0xFFFF_FFFE..0xFFFF_FFFF, false),
    ] {
        assert_eq!(apart_from::<Three>(&range), apart, "{range:#x?}");
    }
}

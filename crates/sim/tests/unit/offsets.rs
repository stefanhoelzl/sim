//! The offset of an access in its target's window (specs/architecture/memory.md, "A transfer at its target"): by the
//! address's low bits where the window is a power of two bytes at a multiple of it, by a subtraction in every other;
//! each access of the route's scan finds its window, at the offset that a scan of the windows finds.

use sim::memory::{Access, BusFault, CallbackRange, MemoryView, Shape, Target, View};

/// A window of `SIZE` bytes; the scan takes its shape alone.
struct Window<const SIZE: u32>;

impl<const SIZE: u32> MemoryView for Window<SIZE> {
    const SIZE: u32 = SIZE;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: SIZE,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Err(BusFault::new())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The window of `SIZE` bytes at `base`.
const fn window<const SIZE: u32>(base: u32) -> Target<()> {
    Target {
        base,
        shape: Shape::of::<Window<SIZE>>(),
        read: |(), view, access| sim::memory::read(&mut Window::<SIZE>, view, access),
        write: |(), view, access, value| {
            sim::memory::write(&mut Window::<SIZE>, view, access, value)
        },
    }
}

/// A power of two bytes at no multiple of it, over whole pages: the low bits of its base are 0x400.
const AT_NO_MULTIPLE: &[Target<()>] = &[window::<0x800>(0x2000_0400)];

/// The same with both edges inside a page.
const AT_NO_MULTIPLE_OF_A_PAGE: &[Target<()>] = &[window::<0x400>(0x2000_0200)];

/// A power of two bytes at a multiple of one byte less, 255, and not of it.
const AT_A_MULTIPLE_OF_ONE_LESS: &[Target<()>] = &[window::<0x100>(0x03FC)];

/// A power of two bytes at a multiple of it, on one page with a window before it, one after it, and a gap.
const ON_A_SHARED_PAGE: &[Target<()>] = &[
    window::<0x80>(0x4000_0000),
    window::<0x100>(0x4000_0100),
    window::<0x40>(0x4000_0200),
];

/// No power of two bytes, at a multiple of it, and at base 0, which is a multiple of every size.
const NO_POWER_OF_TWO: &[Target<()>] = &[window::<0xC00>(0), window::<0x600>(0x0C00)];

/// The largest window at a multiple of it, the upper half of the space, and a word.
const HALF_AND_WORD: &[Target<()>] =
    &[window::<4>(0x7FFF_FFFC), window::<0x8000_0000>(0x8000_0000)];

sim_test_support::test_routes!(
    a_power_of_two_at_no_multiple_of_it = AT_NO_MULTIPLE,
    a_page_s_bytes_at_no_multiple_of_a_page = AT_NO_MULTIPLE_OF_A_PAGE,
    a_power_of_two_at_a_multiple_of_one_byte_less = AT_A_MULTIPLE_OF_ONE_LESS,
    a_power_of_two_on_a_shared_page = ON_A_SHARED_PAGE,
    no_power_of_two_at_a_multiple = NO_POWER_OF_TWO,
    half_of_the_space_and_a_word = HALF_AND_WORD,
);

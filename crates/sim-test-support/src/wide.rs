//! The chip `Wide` of the tests of the chip's access: ten targets, whose windows reach every way the route leads an
//! access.
//!
//! Each target is a RAM that records what it sees (specs/planned/memory-access/chip-type.md, "Coverage"). Targets 0 to
//! 7 are alone in their 16 MB each; target 8 crosses a boundary of 16 MB, alone in the first and beside target 9 in the
//! second, so that two windows share that 16 MB; no window holds the addresses from `0x1000_0000` on, nor the gaps beside
//! the windows. Each window's base and size are multiples of 4, and the windows are sorted and apart.
//!
//! The crate takes no dependency on `sim`: [`wide_chip!`](crate::wide_chip) defines the chip against the caller's.

/// The window of each target, `(base, size)`, by its index.
///
/// # Examples
///
/// ```
/// use sim_test_support::wide::WINDOWS;
///
/// assert_eq!(WINDOWS.len(), 10);
/// assert!(WINDOWS.windows(2).all(|w| u64::from(w[0].0) + u64::from(w[0].1) < u64::from(w[1].0)));
/// assert_eq!(WINDOWS[8].0 >> 24, 0x08);
/// assert_eq!(WINDOWS[9].0 >> 24, 0x09);
/// ```
pub const WINDOWS: [(u32, u32); 10] = [
    (0x0000_0000, 0x100),
    (0x0100_0100, 0x100),
    (0x0200_0200, 0x100),
    (0x0300_0300, 0x100),
    (0x0400_0400, 0x100),
    (0x0500_0500, 0x100),
    (0x0600_0600, 0x100),
    (0x0700_0700, 0x100),
    (0x08FF_FF00, 0x200),
    (0x0900_0200, 0x100),
];

/// The byte at `offset` of target `index`'s RAM as [`wide_chip!`](crate::wide_chip)'s `Wide::new` fills it: another
/// value at each offset of a target, and at one offset in each target.
///
/// # Examples
///
/// ```
/// use sim_test_support::wide::byte;
///
/// assert_eq!((byte(0, 0), byte(0, 1), byte(1, 0), byte(9, 0xFF)), (0x00, 0x01, 0x10, 0x6F));
/// ```
#[must_use]
pub const fn byte(index: usize, offset: u32) -> u8 {
    index.to_le_bytes()[0].wrapping_mul(0x10) ^ offset.to_le_bytes()[0]
}

/// The chip `Wide`, defined against the caller's `sim`: the type `Wide`, its own state, whose `new` fills each RAM by
/// [`byte`] to its window's size, and the chip of the description `Wide::TARGETS`.
///
/// The state holds a RAM per target, `rams`, each executable, and `seen`: each access a target saw, as its index, the
/// access, and a write's value, before its RAM answers it.
///
/// ```text
/// sim_test_support::wide_chip!();
/// let soc = Bus::<Wide>::new(Wide::new());
/// ```
///
/// [`byte`]: crate::wide::byte
#[macro_export]
macro_rules! wide_chip {
    () => {
        /// What a target of `Wide` saw: its index, the access, and a write's value.
        type WideSeen = (usize, ::sim::memory::Access, ::core::option::Option<u32>);

        /// The state of the chip `Wide` (`sim_test_support::wide`): a RAM per target, and what the targets saw.
        #[derive(Clone, Debug, PartialEq, Eq)]
        struct Wide {
            rams: [::sim_model_bench::memory::Ram; 10],
            seen: ::std::vec::Vec<WideSeen>,
        }

        impl Wide {
            /// Each RAM of its window's size, filled by `sim_test_support::wide::byte`; nothing seen.
            fn new() -> Self {
                Self {
                    rams: ::core::array::from_fn(|index| {
                        let size = $crate::wide::WINDOWS[index].1;
                        let bytes = (0..size).map(|offset| $crate::wide::byte(index, offset));
                        ::sim_model_bench::memory::Ram::new(bytes.collect())
                    }),
                    seen: ::std::vec::Vec::new(),
                }
            }
        }

        /// Target `INDEX` of `Wide`, a constant: a `const fn` would run only in the compiler.
        struct WideTarget<const INDEX: usize>;

        impl<const INDEX: usize> WideTarget<INDEX> {
            const TARGET: ::sim::memory::Target<Wide> = ::sim::memory::Target {
                base: $crate::wide::WINDOWS[INDEX].0,
                size: $crate::wide::WINDOWS[INDEX].1,
                peek: Some(|wide, offset, width| {
                    ::sim::memory::Peek::peek(&wide.rams[INDEX], offset, width)
                }),
                read: |wide, access| {
                    wide.seen.push((INDEX, access, None));
                    ::sim::memory::MemoryMapped::read(&mut wide.rams[INDEX], access)
                },
                write: |wide, access, value| {
                    wide.seen.push((INDEX, access, Some(value)));
                    ::sim::memory::MemoryMapped::write(&mut wide.rams[INDEX], access, value)
                },
            };
        }

        /// The chip `Wide`, its own state.
        impl ::sim::memory::Chip for Wide {
            type State = Self;
            const TARGETS: &'static [::sim::memory::Target<Self>] = &[
                WideTarget::<0>::TARGET,
                WideTarget::<1>::TARGET,
                WideTarget::<2>::TARGET,
                WideTarget::<3>::TARGET,
                WideTarget::<4>::TARGET,
                WideTarget::<5>::TARGET,
                WideTarget::<6>::TARGET,
                WideTarget::<7>::TARGET,
                WideTarget::<8>::TARGET,
                WideTarget::<9>::TARGET,
            ];
        }
    };
}

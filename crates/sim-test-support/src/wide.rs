//! The chip `Wide` of the tests of the chip's access: ten targets, whose windows reach every way the route leads an
//! access.
//!
//! Each target is a view that records what it sees (specs/architecture/memory.md, "Coverage of generic code"). Targets
//! 0 to 7 are alone in their 16 MB each; target 8 crosses a boundary of 16 MB, alone in the first and beside target 9
//! in the second, so that two windows share that 16 MB; no window holds the addresses from `0x1000_0000` on, nor the
//! gaps beside the windows. Each window's base and size are multiples of 4, and the windows are sorted and apart.
//!
//! A fetch reads no bytes in a range with a read callback, so code can't run on `Wide`. The chip `WideCode`
//! ([`wide_code_chip!`](crate::wide_code_chip)) has the same windows and bytes, each target a plain RAM that records
//! nothing, for the tests that run code on them.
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

/// The byte at `offset` of target `index` as [`wide_chip!`](crate::wide_chip)'s `Wide::bus` fills it: another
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

/// The chip `Wide`, defined against the caller's `sim`: the type `Wide`, its own state, and the chip `Wide::TARGETS`.
///
/// `Wide::bus()` is the bus of a fresh state, each target's bytes filled by [`byte`] to its window's size. Each target is a model `Seeing<'_, INDEX>` over its window, every byte backed and one callback range both ways over
/// the window, whose callbacks record the access in the state's `seen`, as its index, the access, and a write's value,
/// then read or write the bytes through the view, as a plain access would.
///
/// ```text
/// sim_test_support::wide_chip!();
/// let soc = Wide::bus();
/// ```
///
/// [`byte`]: crate::wide::byte
#[macro_export]
macro_rules! wide_chip {
    () => {
        /// What a target of `Wide` saw: its index, the access, and a write's value.
        type WideSeen = (
            usize,
            ::sim::memory::Access<'static>,
            ::core::option::Option<u32>,
        );

        /// The state of the chip `Wide` (`sim_test_support::wide`): what the targets saw.
        #[derive(Clone, Debug, PartialEq, Eq)]
        struct Wide {
            seen: ::std::vec::Vec<WideSeen>,
        }

        impl Wide {
            /// The bus of a fresh `Wide`: each target's bytes filled by `sim_test_support::wide::byte`; nothing seen.
            fn bus() -> ::sim::memory::Bus<Self> {
                let mut bus = ::sim::memory::Bus::new(Self {
                    seen: ::std::vec::Vec::new(),
                });
                for (index, (base, _)) in $crate::wide::WINDOWS.into_iter().enumerate() {
                    let bytes = bus.view_mut(base).into_iter().flatten();
                    for (offset, byte) in (0..).zip(bytes) {
                        *byte = $crate::wide::byte(index, offset);
                    }
                }
                bus
            }
        }

        /// Target `INDEX`'s model: one callback range both ways over its window, whose callbacks record the access in
        /// the state's `seen`, then answer it from the bytes.
        struct Seeing<'a, const INDEX: usize>(&'a mut ::std::vec::Vec<WideSeen>);

        impl<const INDEX: usize> ::sim::memory::MemoryView for Seeing<'_, INDEX> {
            const SIZE: u32 = $crate::wide::WINDOWS[INDEX].1;
            const BACKED: u32 = Self::SIZE;
            const RANGES: &'static [::sim::memory::CallbackRange] =
                &[::sim::memory::CallbackRange {
                    start: 0,
                    end: Self::SIZE,
                    read: true,
                    write: true,
                }];

            fn read(
                &mut self,
                view: &mut ::sim::memory::View<'_>,
                _: usize,
                access: ::sim::memory::Access,
            ) -> ::core::result::Result<u32, ::sim::memory::BusFault> {
                self.0.push((
                    INDEX,
                    ::sim::memory::Access::new(
                        access.offset(),
                        access.width(),
                        access.instant().into(),
                    ),
                    None,
                ));
                view.load(access.offset(), access.width())
            }

            fn write(
                &mut self,
                view: &mut ::sim::memory::View<'_>,
                _: usize,
                access: ::sim::memory::Access,
                value: u32,
            ) -> ::core::result::Result<(), ::sim::memory::BusFault> {
                self.0.push((
                    INDEX,
                    ::sim::memory::Access::new(
                        access.offset(),
                        access.width(),
                        access.instant().into(),
                    ),
                    Some(value),
                ));
                view.store(access.offset(), access.width(), value)
            }
        }

        /// Target `INDEX` of `Wide`, a constant: a `const fn` would run only in the compiler.
        struct WideTarget<const INDEX: usize>;

        impl<const INDEX: usize> WideTarget<INDEX> {
            const TARGET: ::sim::memory::Target<Wide> = ::sim::memory::Target {
                base: $crate::wide::WINDOWS[INDEX].0,
                shape: ::sim::memory::Shape::of::<Seeing<'static, INDEX>>(),
                read: |wide, view, access| {
                    ::sim::memory::read(&mut Seeing::<INDEX>(&mut wide.seen), view, access)
                },
                write: |wide, view, access, value| {
                    ::sim::memory::write(&mut Seeing::<INDEX>(&mut wide.seen), view, access, value)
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

/// The chip `WideCode`, defined against the caller's `sim`: `Wide`'s windows as plain RAMs.
///
/// Each target is a RAM, the caller's `sim_model_bench::memory::Ram` of its window's size, with no range, so that a
/// fetch reads its bytes and code runs there; nothing is recorded.
///
/// `WideCode::bus()` is the bus of the chip, each target's bytes filled by [`byte`] as `Wide::bus` fills them.
///
/// ```text
/// sim_test_support::wide_code_chip!();
/// let soc = WideCode::bus();
/// ```
///
/// [`byte`]: crate::wide::byte
#[macro_export]
macro_rules! wide_code_chip {
    () => {
        /// The state of the chip `WideCode` (`sim_test_support::wide`): none, the bytes are the bus's.
        #[derive(Clone, Debug, PartialEq, Eq)]
        struct WideCode;

        impl WideCode {
            /// The bus of `WideCode`: each target's bytes filled by `sim_test_support::wide::byte`.
            fn bus() -> ::sim::memory::Bus<Self> {
                let mut bus = ::sim::memory::Bus::new(Self);
                for (index, (base, _)) in $crate::wide::WINDOWS.into_iter().enumerate() {
                    let bytes = bus.view_mut(base).into_iter().flatten();
                    for (offset, byte) in (0..).zip(bytes) {
                        *byte = $crate::wide::byte(index, offset);
                    }
                }
                bus
            }
        }

        /// Target `INDEX` of `WideCode`, a RAM of `N` bytes, its window's size: a constant.
        struct PlainTarget<const INDEX: usize, const N: u32>;

        impl<const INDEX: usize, const N: u32> PlainTarget<INDEX, N> {
            const TARGET: ::sim::memory::Target<WideCode> = ::sim::memory::Target {
                base: $crate::wide::WINDOWS[INDEX].0,
                shape: ::sim::memory::Shape::of::<::sim_model_bench::memory::Ram<N>>(),
                read: |_, view, access| {
                    ::sim::memory::read(&mut ::sim_model_bench::memory::Ram::<N>, view, access)
                },
                write: |_, view, access, value| {
                    ::sim::memory::write(
                        &mut ::sim_model_bench::memory::Ram::<N>,
                        view,
                        access,
                        value,
                    )
                },
            };
        }

        /// The chip `WideCode`, its own state.
        impl ::sim::memory::Chip for WideCode {
            type State = Self;
            const TARGETS: &'static [::sim::memory::Target<Self>] = &[
                PlainTarget::<0, { $crate::wide::WINDOWS[0].1 }>::TARGET,
                PlainTarget::<1, { $crate::wide::WINDOWS[1].1 }>::TARGET,
                PlainTarget::<2, { $crate::wide::WINDOWS[2].1 }>::TARGET,
                PlainTarget::<3, { $crate::wide::WINDOWS[3].1 }>::TARGET,
                PlainTarget::<4, { $crate::wide::WINDOWS[4].1 }>::TARGET,
                PlainTarget::<5, { $crate::wide::WINDOWS[5].1 }>::TARGET,
                PlainTarget::<6, { $crate::wide::WINDOWS[6].1 }>::TARGET,
                PlainTarget::<7, { $crate::wide::WINDOWS[7].1 }>::TARGET,
                PlainTarget::<8, { $crate::wide::WINDOWS[8].1 }>::TARGET,
                PlainTarget::<9, { $crate::wide::WINDOWS[9].1 }>::TARGET,
            ];
        }
    };
}

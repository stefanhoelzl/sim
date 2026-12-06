//! The route check of a chip's description (specs/planned/memory-access/slow-path.md, "The route tests").
//!
//! The accesses it makes, and the route each must take, from the windows alone, `(base, size)` each, as a linear scan
//! finds it.
//!
//! The crate takes no dependency on `sim`: [`test_routes!`](crate::test_routes) builds the recording chip against the
//! caller's.

/// The bytes of 16 MB of the address space.
const REGION: u32 = 1 << 24;

/// The naturally aligned accesses of the check, `(address, bytes)`.
///
/// They are 1, 2, and 4 bytes, each at most 4 bytes from a window's first byte, from the byte past its last, or from a
/// boundary of 16 MB.
///
/// # Examples
///
/// ```
/// use sim_test_support::routes::accesses;
///
/// let window = [(0x2000_0000, 0x100)];
/// assert!(accesses(&window).any(|a| a == (0x2000_00FE, 2)));
/// assert!(accesses(&window).any(|a| a == (0x4100_0000, 4)));
/// assert!(accesses(&window).all(|(addr, bytes)| addr % bytes == 0));
/// ```
pub fn accesses(windows: &[(u32, u32)]) -> impl Iterator<Item = (u32, u32)> {
    let mut edges: Vec<u32> = windows
        .iter()
        .flat_map(|&(base, size)| [base, base.wrapping_add(size)])
        .chain((0..=0xFF).map(|k| k * REGION))
        .collect();
    edges.sort_unstable();
    edges.dedup();
    edges.into_iter().flat_map(|edge| {
        [1, 2, 4].into_iter().flat_map(move |bytes| {
            (0..=8)
                .map(move |k| edge.wrapping_sub(4).wrapping_add(k))
                .filter(move |addr| addr % bytes == 0)
                .map(move |addr| (addr, bytes))
        })
    })
}

/// The index of the one window that holds every byte of the access of `bytes` at `addr`, and the access's offset in it.
///
/// A scan of all of them, in 64 bits; `None` where no window does.
///
/// # Examples
///
/// ```
/// use sim_test_support::routes::expected;
///
/// let windows = [(0x100, 0x10), (0xFFFF_FF00, 0x100)];
/// assert_eq!(expected(&windows, 0x10C, 4), Some((0, 0xC)));
/// assert_eq!(expected(&windows, 0x10E, 4), None);
/// assert_eq!(expected(&windows, 0xFFFF_FFFC, 4), Some((1, 0xFC)));
/// ```
#[must_use]
pub fn expected(windows: &[(u32, u32)], addr: u32, bytes: u32) -> Option<(usize, u32)> {
    let (first, past) = (u64::from(addr), u64::from(addr) + u64::from(bytes));
    windows
        .iter()
        .position(|&(base, size)| {
            let (base, size) = (u64::from(base), u64::from(size));
            base <= first && past <= base + size
        })
        .map(|index| (index, addr - windows[index].0))
}

/// A test per description, each named: every access of [`routes::accesses`](crate::routes::accesses) takes the route
/// [`routes::expected`](crate::routes::expected) finds.
///
/// The test makes them on a chip of the description's windows whose targets record what they see. A description is a
/// constant expression, a slice of the caller's `sim::memory::Target`s; its windows have bases of their own, so that
/// the offset a target saw names its window. An access no window holds is a bus fault that no target sees.
///
/// ```text
/// sim_test_support::test_routes!(each_access_reaches_its_window = CHIP);
/// ```
#[macro_export]
macro_rules! test_routes {
    ($($name:ident = $description:expr),+ $(,)?) => {
        $(
            #[test]
            fn $name() {
                use ::sim::memory::{Access, BusFault, CallbackRange, Chip, Bus, MemoryView, Target, View, Width};
                use ::sim::{AccessKind, Fault, FaultKind, Transfers};

                /// The offset and the bytes of each access the targets saw.
                type Seen = Vec<(u32, u32)>;
                /// A model that records each access in its window, all of it one callback range both ways: a read
                /// answers 0, a write stores nothing. Each recording target takes its description target's shape, so
                /// that its window is the description's; its callbacks take every access in it.
                struct Recorder<'a>(&'a mut Seen);
                impl MemoryView for Recorder<'_> {
                    const SIZE: u32 = u32::MAX & !3;
                    const BACKED: u32 = 0;
                    const RANGES: &'static [CallbackRange] =
                        &[CallbackRange { start: 0, end: u32::MAX & !3, read: true, write: true }];
                    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
                        self.0.push((access.offset(), access.width().bytes()));
                        Ok(0)
                    }
                    fn write(&mut self, _: &mut View<'_>, _: usize, access: Access, _: u32) -> Result<(), BusFault> {
                        self.0.push((access.offset(), access.width().bytes()));
                        Ok(())
                    }
                }
                const WINDOWS: [(u32, u32); $description.len()] = {
                    let mut windows = [(0, 0); $description.len()];
                    let mut k = 0;
                    while k < windows.len() {
                        windows[k] = ($description[k].base, $description[k].shape.size());
                        k += 1;
                    }
                    windows
                };
                const RECORDING: &[Target<Seen>] = &{
                    let mut targets = [Target::<Seen> {
                        base: 0,
                        shape: ::sim::memory::Shape::of::<Recorder<'static>>(),
                        read: |seen, view, access| ::sim::memory::read(&mut Recorder(seen), view, access),
                        write: |seen, view, access, value| {
                            ::sim::memory::write(&mut Recorder(seen), view, access, value)
                        },
                    }; WINDOWS.len()];
                    let mut k = 0;
                    while k < targets.len() {
                        (targets[k].base, targets[k].shape) = ($description[k].base, $description[k].shape);
                        k += 1;
                    }
                    targets
                };
                /// The chip of the recording targets.
                struct Recording;
                impl Chip for Recording {
                    type State = Seen;
                    const TARGETS: &'static [Target<Seen>] = RECORDING;
                }
                let mut soc = Bus::<Recording>::new(Seen::new());
                let at = ::sim::time::Instant::from_ps(0);
                for (addr, bytes) in $crate::routes::accesses(&WINDOWS) {
                    let width = match bytes {
                        1 => Width::W8,
                        2 => Width::W16,
                        _ => Width::W32,
                    };
                    let route = $crate::routes::expected(&WINDOWS, addr, bytes);
                    let fault = |access| Fault { kind: FaultKind::Bus, addr, access };
                    let transfers = Transfers::split(addr, width);
                    let read = transfers.read(&mut |t| soc.read(t, || at).map(|(value, _)| value));
                    let write = transfers.write(0, &mut |t, v| soc.write(t, v, || at));
                    let reads = route.map(|_| 0).ok_or(fault(AccessKind::Read));
                    let writes = route.map(|_| ()).ok_or(fault(AccessKind::Write));
                    assert_eq!((read, write), (reads, writes), "{addr:#x} {bytes}");
                    let seen = core::mem::take(soc.state_mut());
                    let twice = route.map(|(_, offset)| [(offset, bytes); 2]);
                    assert_eq!(seen, twice.into_iter().flatten().collect::<Seen>(), "{addr:#x} {bytes}");
                }
            }
        )+
    };
}

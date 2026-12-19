//! The chip's access on `Wide` (specs/planned/memory-access/chip-type.md at 53b89502d, "Tests that decide done"): ten
//! targets, which reach every way the route leads an access (`sim_test_support::wide`), through `Bus::read` and
//! `Bus::write` at each width, at both ends of each window and past them, each access with the instant its target sees;
//! and the bus's fetch, past a RAM's bytes too.

use sim::Transfers;
use sim::memory::{Access, Bus, BusFault, Chip, Shape, Width};
use sim::time::Instant;
use sim::{AccessKind, Fault, FaultKind};
use sim_model_bench::memory::{Absent, Ram};
use sim_test_support::wide::{WINDOWS, byte};

sim_test_support::wide_chip!();

/// The chip `Wide`, its bytes filled.
fn chip() -> Bus<Wide> {
    Wide::bus()
}

/// The value of `width` at `offset` of target `index`'s bytes as `Wide::bus` fills them.
fn value(index: usize, offset: u32, width: Width) -> u32 {
    (0..width.bytes()).fold(0, |value, k| {
        value | u32::from(byte(index, offset + k)) << (8 * k)
    })
}

/// The bits of a value of `width`.
fn mask(width: Width) -> u32 {
    u32::MAX >> (32 - 8 * width.bytes())
}

/// What the targets saw since the last call, taken.
fn seen(bus: &mut Bus<Wide>) -> Vec<WideSeen> {
    core::mem::take(&mut bus.state_mut().seen)
}

/// The instant of the accesses outside a window: any.
const AT: Instant = Instant::from_ps(7);

/// The access of `width` at `offset` of target `index`'s window, read, written, and read back: the target sees each at
/// its offset and its instant, a write's value masked to the width.
fn reach(bus: &mut Bus<Wide>, index: usize, offset: u32, width: Width) {
    let addr = WINDOWS[index].0 + offset;
    let transfers = Transfers::split(addr, width);
    let (read_at, write_at) = (
        Instant::from_ps(u64::from(addr)),
        Instant::from_ps(u64::from(addr) + 1),
    );
    assert_eq!(
        transfers.read(&mut |t| bus.read(t, || read_at).map(|(value, _)| value)),
        Ok(value(index, offset, width))
    );
    let written = 0x9876_5432 ^ addr;
    assert_eq!(
        transfers.write(written, &mut |t, v| bus.write(t, v, || write_at)),
        Ok(())
    );
    let access = |at| Access::new(offset, width, at);
    let both = [
        (index, access(read_at), None),
        (index, access(write_at), Some(written & mask(width))),
    ];
    assert_eq!(seen(bus), both, "{addr:#x}");
    assert_eq!(
        transfers.read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
        Ok(written & mask(width))
    );
    assert_eq!(seen(bus), [(index, access(AT), None)]);
}

/// The access of `width` at the first and at the last offset of target `index`'s window, read and written: the target
/// sees each at its offset and its instant, a write's value masked to the width; around the window, an access no target
/// sees is a bus fault.
fn check(index: usize, width: Width) {
    let (base, size) = WINDOWS[index];
    let mut bus = chip();
    for offset in [0, size - width.bytes()] {
        reach(&mut bus, index, offset, width);
    }
    for addr in [base.wrapping_sub(width.bytes()), base + size] {
        let fault = |access| Fault {
            kind: FaultKind::Bus,
            addr,
            access,
        };
        let transfers = Transfers::split(addr, width);
        assert_eq!(
            transfers.read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
            Err(fault(AccessKind::Read))
        );
        assert_eq!(
            transfers.write(0, &mut |t, v| bus.write(t, v, || AT)),
            Err(fault(AccessKind::Write))
        );
        assert_eq!(seen(&mut bus), [], "{addr:#x}");
    }
}

sim_test_support::test_each!(check; [
    target_0 = 0,
    target_1 = 1,
    target_2 = 2,
    target_3 = 3,
    target_4 = 4,
    target_5 = 5,
    target_6 = 6,
    target_7 = 7,
    target_8 = 8,
    target_9 = 9,
]; [
    byte = sim::memory::Width::W8,
    halfword = sim::memory::Width::W16,
    word = sim::memory::Width::W32,
]);

/// The windows are those of `sim_test_support::wide`, sorted and apart, their bases and sizes multiples of 4
/// (sorted and apart, checked at compile time), and each target's bytes fill its window.
#[test]
fn the_description_is_the_windows_sorted_and_even() {
    let windows: Vec<(u32, u32)> = Wide::TARGETS
        .iter()
        .map(|t| (t.base, t.shape.size()))
        .collect();
    assert_eq!(windows, WINDOWS);
    assert!(
        windows
            .windows(2)
            .all(|w| u64::from(w[0].0) + u64::from(w[0].1) <= u64::from(w[1].0))
    );
    assert!(
        windows
            .iter()
            .all(|&(base, size)| base % 4 == 0 && size % 4 == 0)
    );
    let bus = chip();
    for (base, size) in WINDOWS {
        assert_eq!(
            bus.view(base).expect("each window has a view").len(),
            size as usize
        );
    }
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): each of `Wide`'s its own
/// recorder's, and [`Fetches`]' its RAMs' and its absent model's.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let wide: Vec<Shape> = Wide::TARGETS.iter().map(|t| t.shape).collect();
    assert_eq!(
        wide,
        [
            Shape::of::<Seeing<'static, 0>>(),
            Shape::of::<Seeing<'static, 1>>(),
            Shape::of::<Seeing<'static, 2>>(),
            Shape::of::<Seeing<'static, 3>>(),
            Shape::of::<Seeing<'static, 4>>(),
            Shape::of::<Seeing<'static, 5>>(),
            Shape::of::<Seeing<'static, 6>>(),
            Shape::of::<Seeing<'static, 7>>(),
            Shape::of::<Seeing<'static, 8>>(),
            Shape::of::<Seeing<'static, 9>>()
        ]
    );
    let fetches: Vec<Shape> = Fetches::TARGETS.iter().map(|t| t.shape).collect();
    assert_eq!(
        fetches,
        [
            Shape::of::<Ram<8>>(),
            Shape::of::<Absent<8>>(),
            Shape::of::<Ram<0x10>>()
        ]
    );
}

/// No window holds the access: past the last window, the top of memory, the gap between targets 8 and 9 in one 16 MB,
/// and the bytes before target 1 in its 16 MB. A bus fault, and no target sees it.
#[test]
fn an_access_no_window_holds_is_a_bus_fault_no_target_sees() {
    let mut bus = chip();
    for addr in [0x1000_0000, 0xFFFF_FFFC, 0x0900_0100, 0x0100_00FC] {
        let fault = |access| Fault {
            kind: FaultKind::Bus,
            addr,
            access,
        };
        let transfers = Transfers::split(addr, Width::W32);
        assert_eq!(
            transfers.read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
            Err(fault(AccessKind::Read))
        );
        assert_eq!(
            transfers.write(0, &mut |t, v| bus.write(t, v, || AT)),
            Err(fault(AccessKind::Write))
        );
    }
    assert_eq!(seen(&mut bus), []);
}

/// An access the core refused has no transfer; the transfers of a split that the core stops go to their target, and
/// the core's fault comes after them.
#[test]
fn the_core_s_fault_ends_the_access_after_its_transfers() {
    let mut bus = chip();
    let base = WINDOWS[4].0;
    let word = Transfers::split(base + 1, Width::W32);
    let refused = word.until(FaultKind::Unaligned, |_| true);
    assert_eq!(refused, Err(FaultKind::Unaligned));
    let (transfers, then) = word
        .until(FaultKind::Unaligned, |a| a % 4 == 0)
        .expect("the word splits up to its first aligned address");
    assert_eq!(then, Some(FaultKind::Unaligned));
    assert_eq!(
        transfers.write(0x4433_2211, &mut |t, v| bus.write(t, v, || AT)),
        Ok(())
    );
    let byte = (4, Access::new(1, Width::W8, AT), Some(0x11));
    let half = (4, Access::new(2, Width::W16, AT), Some(0x3322));
    assert_eq!(seen(&mut bus), [byte, half]);
}

/// A chip of an executable RAM of 8 bytes at 0, the 8 bytes after it a window with no model behind it, and a second
/// RAM, executable as well, at 0x100.
struct Fetches;

impl Chip for Fetches {
    type State = ();
    const TARGETS: &'static [sim::memory::Target<()>] = &[
        sim::memory::Target {
            base: 0,
            shape: sim::memory::Shape::of::<Ram<8>>(),
            read: |(), view, access| sim::memory::read(&mut Ram::<8>, view, access),
            write: |(), view, access, value| sim::memory::write(&mut Ram::<8>, view, access, value),
        },
        sim::memory::Target {
            base: 8,
            shape: sim::memory::Shape::of::<Absent<8>>(),
            read: |(), view, access| sim::memory::read(&mut Absent::<8>, view, access),
            write: |(), view, access, value| {
                sim::memory::write(&mut Absent::<8>, view, access, value)
            },
        },
        sim::memory::Target {
            base: 0x100,
            shape: sim::memory::Shape::of::<Ram<0x10>>(),
            read: |(), view, access| sim::memory::read(&mut Ram::<0x10>, view, access),
            write: |(), view, access, value| {
                sim::memory::write(&mut Ram::<0x10>, view, access, value)
            },
        },
    ];
}

/// One bus's fetch: the content of executable memory, every RAM's, and a bus fault where no window holds the address,
/// and past a RAM's bytes, where no model is behind the window.
#[test]
fn a_fetch_reads_content_and_faults_without_window_or_bytes() {
    let mut bus = Bus::<Fetches>::new(());
    bus.view_mut(0).expect("address 0 has a view").fill(7);
    assert_eq!(bus.fetch(4, Width::W32), Ok(0x0707_0707));
    assert_eq!(bus.fetch(0x100, Width::W32), Ok(0));
    for addr in [0x50, 8] {
        assert_eq!(
            bus.fetch(addr, Width::W32),
            Err(BusFault::new()),
            "{addr:#x}"
        );
    }
}

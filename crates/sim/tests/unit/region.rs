//! The bus's region (specs/planned/memory-access/views.md at 53b89502d, "Tests that decide done"): every target's bytes
//! laid out in guest-address order, none for a target that backs none; `Bus::view` and `view_mut` at each target's
//! first and last byte and past it; a clone's region apart from the original's; and a fetch, which faults in a range
//! with a read callback and gives the bytes elsewhere.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, Transfer, View, Width,
};
use sim::time::Instant;
use sim_model_bench::memory::{Absent, Ram};

/// The instant of the tests' accesses: any.
const AT: Instant = Instant::from_ps(0);

/// A block of no bytes: one callback range both ways over its word; a read answers [`BLOCK_READ`], a write stores
/// nothing.
#[derive(Clone, Debug, PartialEq)]
struct Block;

/// What the block's read answers.
const BLOCK_READ: u32 = 0xB10C;

impl MemoryView for Block {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(BLOCK_READ)
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Ok(())
    }
}

/// Three adjacent RAMs of 8 bytes, a block of no bytes after them, an absent window of 8, and a RAM of 4 after it.
const A: u32 = 0x100;
const B: u32 = 0x108;
const C: u32 = 0x110;
const BLOCK: u32 = 0x118;
const ABSENT: u32 = 0x11C;
const D: u32 = 0x124;

/// The RAMs' windows, `(base, size)`, in guest-address order.
const RAMS: [(u32, u32); 4] = [(A, 8), (B, 8), (C, 8), (D, 4)];

/// The RAM of `N` bytes at `base`.
const fn ram<const N: u32>(base: u32) -> Target<()> {
    Target {
        base,
        shape: Shape::of::<Ram<N>>(),
        read: |(), view, access| sim::memory::read(&mut Ram::<N>, view, access),
        write: |(), view, access, value| sim::memory::write(&mut Ram::<N>, view, access, value),
    }
}

/// The chip of the region's tests.
struct Region;

impl Chip for Region {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[
        ram::<8>(A),
        ram::<8>(B),
        ram::<8>(C),
        Target {
            base: BLOCK,
            shape: Shape::of::<Block>(),
            read: |(), view, access| sim::memory::read(&mut Block, view, access),
            write: |(), view, access, value| sim::memory::write(&mut Block, view, access, value),
        },
        Target {
            base: ABSENT,
            shape: Shape::of::<Absent<8>>(),
            read: |(), view, access| sim::memory::read(&mut Absent::<8>, view, access),
            write: |(), view, access, value| {
                sim::memory::write(&mut Absent::<8>, view, access, value)
            },
        },
        ram::<4>(D),
    ];
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): the RAMs', the block's, and
/// the absent model's of the region's chip, and the mixed model's of its own.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let shapes: Vec<Shape> = Region::TARGETS.iter().map(|t| t.shape).collect();
    let eight = Shape::of::<Ram<8>>();
    assert_eq!(
        shapes,
        [
            eight,
            eight,
            eight,
            Shape::of::<Block>(),
            Shape::of::<Absent<8>>(),
            Shape::of::<Ram<4>>()
        ]
    );
    assert_eq!(OfMixed::TARGETS[0].shape, Shape::of::<Mixed>());
}

/// The word at `addr`.
fn word(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W32).expect("an aligned word transfer")
}

/// The byte at `addr`.
fn byte(addr: u32) -> Transfer {
    Transfer::new(addr, Width::W8).expect("a byte transfer")
}

/// The bus of [`Region`], each RAM's bytes the low byte of their address.
fn bus() -> Bus<Region> {
    let mut bus = Bus::<Region>::new(());
    for (base, _) in RAMS {
        for (addr, byte) in (base..).zip(bus.view_mut(base).expect("each RAM has a view")) {
            *byte = addr.to_le_bytes()[0];
        }
    }
    bus
}

/// Writes 0xEE to the last byte of the RAM `(base, size)` through `view_mut`, which a read of it gives.
fn write_last(bus: &mut Bus<Region>, (base, size): (u32, u32)) {
    bus.view_mut(base).expect("the RAM has a view")[size as usize - 1] = 0xEE;
    assert_eq!(bus.read(byte(base + size - 1), || AT), Ok((0xEE, None)));
}

/// Each RAM's bytes are its own, adjacent in guest order to the next one's: a write of the last byte of one, through
/// `view_mut` or the bus, shows in its own bytes and not in the next's; the block and the absent window hold none, and
/// the RAM after them starts where the last RAM before them ends.
#[test]
fn each_target_s_bytes_are_its_own_in_guest_order() {
    let mut bus = bus();
    let counted =
        |(base, size): (u32, u32)| (base..base + size).map(|a| a.to_le_bytes()[0]).collect();
    assert_eq!(
        RAMS.map(|(base, _)| bus.view(base).map(<[u8]>::to_vec)),
        RAMS.map(|ram| Some(counted(ram)))
    );
    for ram in RAMS {
        write_last(&mut bus, ram);
    }
    assert_eq!(bus.read(word(B), || AT), Ok((0x0B0A_0908, None)));
    assert_eq!(bus.read(word(C), || AT), Ok((0x1312_1110, None)));
    assert_eq!(bus.read(word(D), || AT), Ok((0xEE26_2524, None)));
    assert_eq!(
        bus.write(word(C + 4), 0xFFFF_FFFF, || AT)
            .map(|change| change.is_some()),
        Ok(true)
    );
    assert_eq!(bus.view(D), Some(&[0x24, 0x25, 0x26, 0xEE][..]));
    assert_eq!(bus.view(A).expect("RAM A has a view")[..2], [0x00, 0x01]);
}

/// A block of no bytes answers through its callbacks, and has no view; the absent window faults both ways, and has no
/// view either.
#[test]
fn a_target_of_no_bytes_has_no_view() {
    let mut bus = bus();
    assert_eq!(bus.read(word(BLOCK), || AT), Ok((BLOCK_READ, None)));
    assert_eq!(bus.write(word(BLOCK), 1, || AT), Ok(None));
    assert_eq!(bus.read(word(ABSENT + 4), || AT), Err(BusFault::new()));
    assert_eq!(bus.write(word(ABSENT), 1, || AT), Err(BusFault::new()));
    for addr in [BLOCK, BLOCK + 3, ABSENT, ABSENT + 7] {
        assert_eq!(bus.view(addr), None, "{addr:#x}");
        assert_eq!(bus.view_mut(addr), None, "{addr:#x}");
    }
    assert_eq!(bus.fetch(BLOCK, Width::W32), Err(BusFault::new()));
    assert_eq!(bus, self::bus());
}

/// The views of the RAM `(base, size)` at its first and its last byte: the same bytes, both ways; a write through the
/// last byte's `view_mut` to its first byte, which a read of it gives.
fn view_at_both_ends(bus: &mut Bus<Region>, (base, size): (u32, u32)) {
    let last = base + size - 1;
    let bytes = bus
        .view(base)
        .expect("the RAM's first byte has a view")
        .to_vec();
    assert_eq!(bus.view(last), Some(&bytes[..]), "{last:#x}");
    assert_eq!(bus.view_mut(base).map(|b| b.to_vec()), Some(bytes));
    bus.view_mut(last).expect("the RAM's last byte has a view")[0] = 0xA5;
    assert_eq!(bus.read(byte(base), || AT), Ok((0xA5, None)), "{base:#x}");
}

/// `Bus::view` and `view_mut` at each RAM's first and last byte give its bytes; past its last, the next window's, or none
/// where it has none or no window is; before the first, none.
#[test]
fn a_view_is_the_target_s_from_its_first_to_its_last_byte() {
    let mut bus = bus();
    for ram in RAMS {
        view_at_both_ends(&mut bus, ram);
    }
    assert_eq!(bus.view(A + 8), bus.view(B));
    assert_eq!(bus.view_mut(C + 8), None);
    assert_eq!(bus.view(D + 4), None);
    assert_eq!(bus.view_mut(D + 4), None);
    assert_eq!(bus.view(A - 1), None);
    assert_eq!(bus.view_mut(A - 1), None);
}

/// A clone's region is its own: a write to the clone, by the bus or through `view_mut`, doesn't show in the original,
/// nor a write to the original in the clone.
#[test]
fn a_clone_s_region_is_apart_from_the_original_s() {
    let mut bus = bus();
    let mut clone = bus.clone();
    clone
        .write(word(A), 0xDEAD_BEEF, || AT)
        .expect("the write to RAM A is in the window");
    clone.view_mut(D).expect("the clone's RAM D has a view")[0] = 0x77;
    assert_eq!(bus, self::bus());
    bus.view_mut(B).expect("RAM B has a view")[0] = 0x55;
    assert_eq!(clone.read(word(A), || AT), Ok((0xDEAD_BEEF, None)));
    assert_eq!(
        clone.view(B).expect("the clone's RAM B has a view")[0],
        0x08
    );
    assert_eq!(
        clone.view(D).expect("the clone's RAM D has a view")[0],
        0x77
    );
    assert_eq!(
        bus.view(A).expect("RAM A has a view")[..4],
        [0x00, 0x01, 0x02, 0x03]
    );
    assert_eq!(bus.view(D).expect("RAM D has a view")[0], 0x24);
}

/// A model of 8 bytes whose first word is a range with a read callback, answering [`COMPUTED`], and a write callback,
/// which stores the value; its second word is plain bytes.
#[derive(Clone, Debug, PartialEq)]
struct Mixed;

/// What the mixed model's read callback answers.
const COMPUTED: u32 = 0xC0DE;

impl MemoryView for Mixed {
    const SIZE: u32 = 8;
    const BACKED: u32 = 8;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 4,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(COMPUTED)
    }

    fn write(
        &mut self,
        view: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        view.store(access.offset(), access.width(), value)
    }
}

/// The chip of the mixed model at 0.
struct OfMixed;

impl Chip for OfMixed {
    type State = Mixed;
    const TARGETS: &'static [Target<Mixed>] = &[Target {
        base: 0,
        shape: Shape::of::<Mixed>(),
        read: sim::memory::read::<Mixed>,
        write: sim::memory::write::<Mixed>,
    }];
}

/// A fetch in a range with a read callback is a bus fault, though the range holds bytes, which a read doesn't give;
/// past the range, a fetch gives the bytes; and no fetch runs the callback.
#[test]
fn a_fetch_faults_in_a_read_callback_s_range_and_gives_the_bytes_elsewhere() {
    let mut bus = Bus::<OfMixed>::new(Mixed);
    bus.view_mut(0)
        .expect("the mixed target has a view at 0")
        .copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
    for (addr, width) in [(0, Width::W32), (2, Width::W16), (3, Width::W8)] {
        assert_eq!(bus.fetch(addr, width), Err(BusFault::new()), "{addr}");
    }
    assert_eq!(bus.fetch(4, Width::W32), Ok(0x0807_0605));
    assert_eq!(bus.fetch(7, Width::W8), Ok(8));
    assert_eq!(bus.read(word(0), || AT).map(|(v, _)| v), Ok(COMPUTED));
    assert_eq!(bus.read(word(4), || AT).map(|(v, _)| v), Ok(0x0807_0605));
    assert!(
        bus.write(word(0), 0x1122_3344, || AT)
            .expect("the write at 0 is in the window")
            .is_some()
    );
    assert_eq!(
        bus.view(0).expect("the mixed target has a view at 0")[..4],
        [0x44, 0x33, 0x22, 0x11]
    );
    assert_eq!(bus.fetch(0, Width::W32), Err(BusFault::new()));
}

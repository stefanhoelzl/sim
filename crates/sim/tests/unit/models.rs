//! The models and the chip (specs/architecture/memory.md, "Concepts"): the public types of an access,
//! the test chip's description, the route of each transfer, the split on a
//! recording target, the fetch, the chip's state, and its clones and equality.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, Transfer, View, Width,
};
use sim::time::Instant;
use sim::{AccessKind, Fault, FaultKind};
use sim_model_bench::memory::{Absent, Flash, Ram};

/// The instant of the tests' accesses: any, as long as it reaches the target.
const AT: Instant = Instant::from_ps(7);

/// Eight bytes that say where they are: `0x11` at 0, `0x88` at 7.
const BYTES: [u8; 8] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];

fn access(offset: u32, width: Width) -> Access<'static> {
    Access::new(offset, width, AT)
}

/// The transfers of the access of `width` at `addr`, as the bus takes them.
fn split(addr: u32, width: Width) -> sim::Transfers {
    sim::Transfers::split(addr, width)
}

#[test]
fn an_access_gives_what_it_was_made_of_and_fits_three_words() {
    let access = Access::new(0x10, Width::W16, Instant::from_ps(9));
    assert_eq!(
        (access.offset(), access.width(), access.instant().into()),
        (0x10, Width::W16, Instant::from_ps(9))
    );
    assert_eq!(size_of::<Access>(), 24);
    assert_eq!(size_of::<Result<u32, BusFault>>(), 8);
}

#[test]
fn a_bus_fault_is_a_value() {
    assert_eq!(BusFault::default(), BusFault::new());
    assert_eq!(BusFault::new().to_string(), "bus fault");
}

#[test]
fn widths_count_bytes() {
    assert_eq!(
        [Width::W8, Width::W16, Width::W32].map(Width::bytes),
        [1, 2, 4]
    );
}

/// What a recording target saw: a read's access, or a write's access and value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Read(Access<'static>),
    Write(Access<'static>, u32),
}

/// A target that records each access and faults at the offset `faults_at`. A read answers the bytes `0xA0 + offset`,
/// little-endian, with ones above its width, which the path drops.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Recorder {
    seen: Vec<Seen>,
    faults_at: Option<u32>,
}

impl Recorder {
    fn answer(&self, access: Access) -> Result<(), BusFault> {
        if self.faults_at == Some(access.offset()) {
            Err(BusFault::new())
        } else {
            Ok(())
        }
    }
}

/// One callback range both ways over its window of 16 bytes, and no bytes.
impl MemoryView for Recorder {
    const SIZE: u32 = 0x10;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: 0x10,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        self.seen.push(Seen::Read(Access::new(
            access.offset(),
            access.width(),
            access.instant().into(),
        )));
        let bytes = 0..access.width().bytes();
        let value = bytes.fold(0, |value, k| {
            value | (0xA0 + access.offset() + k) << (8 * k)
        });
        let above = u32::MAX
            .checked_shl(8 * access.width().bytes())
            .unwrap_or(0);
        self.answer(access).map(|()| value | above)
    }

    fn write(
        &mut self,
        _: &mut View<'_>,
        _: usize,
        access: Access,
        value: u32,
    ) -> Result<(), BusFault> {
        self.seen.push(Seen::Write(
            Access::new(access.offset(), access.width(), access.instant().into()),
            value,
        ));
        self.answer(access)
    }
}

/// The test chip's state: a flash at 0x100, a RAM right after it at 0x108, and a recording target at 0x200.
#[derive(Clone, Debug, PartialEq)]
struct Board {
    flash: Flash<8>,
    ram: Ram<8>,
    recorder: Recorder,
}

const FLASH: u32 = 0x100;
const RAM: u32 = 0x108;
const RECORDER: u32 = 0x200;

/// The test chip's description: the flash and the RAM executable, the recorder not.
const BOARD: &[Target<Board>] = &[
    Target {
        base: FLASH,
        shape: Shape::of::<Flash<8>>(),
        read: |b, view, access| sim::memory::read(&mut b.flash, view, access),
        write: |b, view, access, value| sim::memory::write(&mut b.flash, view, access, value),
    },
    Target {
        base: RAM,
        shape: Shape::of::<Ram<8>>(),
        read: |b, view, access| sim::memory::read(&mut b.ram, view, access),
        write: |b, view, access, value| sim::memory::write(&mut b.ram, view, access, value),
    },
    Target {
        base: RECORDER,
        shape: Shape::of::<Recorder>(),
        read: |b, view, access| sim::memory::read(&mut b.recorder, view, access),
        write: |b, view, access, value| sim::memory::write(&mut b.recorder, view, access, value),
    },
];

impl Chip for Board {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = BOARD;
}

fn board() -> Board {
    Board {
        flash: Flash,
        ram: Ram,
        recorder: Recorder::default(),
    }
}

/// The bus of `board`, the flash holding [`BYTES`].
fn bus_of(board: Board) -> Bus<Board> {
    let mut bus = Bus::new(board);
    bus.view_mut(FLASH)
        .expect("the flash has a view")
        .copy_from_slice(&BYTES);
    bus
}

fn bus() -> Bus<Board> {
    bus_of(board())
}

/// The recorder's log.
fn seen(bus: &Bus<Board>) -> &[Seen] {
    &bus.state().recorder.seen
}

fn fault(kind: FaultKind, addr: u32, access: AccessKind) -> Fault {
    Fault { kind, addr, access }
}

/// Whether the windows of `targets` are sorted by base and don't overlap, which the bus checks at compile time.
fn sorted<S>(targets: &[Target<S>]) -> bool {
    targets
        .windows(2)
        .all(|w| u64::from(w[0].base) + u64::from(w[0].shape.size()) <= u64::from(w[1].base))
}

/// Whether every window of `targets` has a base and a size that are multiples of 4.
fn even<S>(targets: &[Target<S>]) -> bool {
    targets
        .iter()
        .all(|t| t.base.is_multiple_of(4) && t.shape.size().is_multiple_of(4))
}

/// Sorted and apart, checked at compile time, of the test chips: each base and size a multiple of 4, and the lengths of
/// their RAMs and flashes.
#[test]
fn the_test_socs_descriptions_are_sorted_and_their_ends_even() {
    assert!(sorted(BOARD) && even(BOARD));
    let bus = bus();
    assert_eq!(
        [
            bus.view(FLASH).expect("the flash has a view").len(),
            bus.view(RAM).expect("RAM has a view").len()
        ]
        .map(|n| n % 2),
        [0, 0]
    );
    assert!(sorted(TOP) && even(TOP) && even(TOP_FLASH) && even(LONG_WINDOW));
    assert_eq!(
        top()
            .view(0xFFFF_FFFC)
            .expect("the RAM at the top has a view")
            .len()
            % 2,
        0
    );
    // The checks themselves: windows that overlap, or that aren't in order, aren't sorted; an odd end isn't even.
    assert!(!sorted(&[BOARD[1], BOARD[0]]));
    let overlapping = Target {
        base: RAM - 1,
        ..BOARD[1]
    };
    assert!(!sorted(&[BOARD[0], overlapping]));
    assert!(!even(&[overlapping]));
    assert!(!even(&[Target {
        shape: Shape::of::<Ram<7>>(),
        ..BOARD[1]
    }]));
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): the board's flash's, RAM's,
/// and recorder's; the top RAM's and flash's; and the long window's flash's and the absent model's after it.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let board: Vec<Shape> = BOARD.iter().map(|t| t.shape).collect();
    assert_eq!(
        board,
        [
            Shape::of::<Flash<8>>(),
            Shape::of::<Ram<8>>(),
            Shape::of::<Recorder>()
        ]
    );
    assert_eq!(
        (TOP[0].shape, TOP_FLASH[0].shape),
        (Shape::of::<Ram<4>>(), Shape::of::<Flash<4>>())
    );
    assert_eq!(
        (LONG_WINDOW[0].shape, LONG_WINDOW[1].shape),
        (Shape::of::<Flash<4>>(), Shape::of::<Absent<4>>())
    );
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(
    each_access_takes_its_route_on_the_board = BOARD,
    each_access_takes_its_route_to_the_top = TOP,
    each_access_takes_its_route_to_the_top_flash = TOP_FLASH,
    each_access_takes_its_route_to_the_long_window = LONG_WINDOW,
);

/// The route: the first and the last byte of each window.
#[test]
fn the_route_finds_each_window_from_its_first_to_its_last_byte() {
    let mut bus = bus();
    for (addr, value) in [
        (FLASH, 0x11),
        (FLASH + 7, 0x88),
        (RAM, 0),
        (RAM + 7, 0),
        (RECORDER, 0xA0),
        (RECORDER + 0xF, 0xAF),
    ] {
        assert_eq!(
            split(addr, Width::W8).read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
            Ok(value),
            "{addr:#x}"
        );
    }
    assert_eq!(
        seen(&bus),
        [
            Seen::Read(access(0, Width::W8)),
            Seen::Read(access(0xF, Width::W8))
        ]
    );
}

/// The route's misses: below, between, and above the windows, and past a window's end, each a bus fault; a transfer
/// before the one no window holds reaches its target.
#[test]
fn a_transfer_no_window_holds_is_a_bus_fault() {
    let mut bus = bus();
    let read = |bus: &mut Bus<Board>, addr, width| {
        split(addr, width).read(&mut |t| bus.read(t, || AT).map(|(value, _)| value))
    };
    for (addr, width) in [
        (0, Width::W8),
        (FLASH - 1, Width::W8),
        (FLASH - 2, Width::W32),
        (RAM + 8, Width::W8),
        (RECORDER - 1, Width::W8),
        (RECORDER + 0x10, Width::W8),
        (u32::MAX, Width::W8),
        (RAM + 7, Width::W16),
        (RECORDER + 0xE, Width::W32),
    ] {
        assert_eq!(
            read(&mut bus, addr, width),
            Err(fault(FaultKind::Bus, addr, AccessKind::Read)),
            "{addr:#x} {width:?}"
        );
        assert_eq!(
            split(addr, width).write(0, &mut |t, v| bus.write(t, v, || AT)),
            Err(fault(FaultKind::Bus, addr, AccessKind::Write)),
            "{addr:#x} {width:?}"
        );
    }
    // The first transfer of the last case, the recorder's, before its second past the window's end.
    assert_eq!(
        seen(&bus),
        [
            Seen::Read(access(0xE, Width::W16)),
            Seen::Write(access(0xE, Width::W16), 0)
        ]
    );
    bus.state_mut().recorder.seen.clear();
    assert_eq!(bus, self::bus());
}

/// An access across two adjacent windows, the flash's and the RAM's: each transfer reaches its own target, and the read
/// answers their bytes.
#[test]
fn an_access_across_two_adjacent_windows_reaches_both() {
    let mut bus = bus();
    bus.view_mut(RAM).expect("RAM has a view")[..2].copy_from_slice(&[0xAA, 0xBB]);
    assert_eq!(
        split(FLASH + 6, Width::W32).read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
        Ok(0xBBAA_8877)
    );
    assert_eq!(
        split(FLASH + 7, Width::W16).read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
        Ok(0xAA88)
    );
    assert_eq!(
        split(FLASH + 7, Width::W16).write(0x1122, &mut |t, v| bus.write(t, v, || AT)),
        Ok(())
    );
    assert_eq!(
        (
            bus.view(FLASH).expect("the flash has a view"),
            bus.view(RAM).expect("RAM has a view")[0]
        ),
        (&BYTES[..], 0x11)
    );
}

/// A RAM at the top of the address space: a window may end at 4 GiB, and nothing passes it.
const TOP: &[Target<Ram<4>>] = &[Target {
    base: 0xFFFF_FFFC,
    shape: Shape::of::<Ram<4>>(),
    read: |ram, view, access| sim::memory::read(ram, view, access),
    write: |ram, view, access, value| sim::memory::write(ram, view, access, value),
}];

/// The chip of the RAM at the top.
struct TopRam;

impl Chip for TopRam {
    type State = Ram<4>;
    const TARGETS: &'static [Target<Ram<4>>] = TOP;
}

/// The bus of the RAM at the top, holding the bytes 1 to 4.
fn top() -> Bus<TopRam> {
    let mut bus = Bus::<TopRam>::new(Ram);
    bus.view_mut(0xFFFF_FFFC)
        .expect("the RAM at the top has a view")
        .copy_from_slice(&[1, 2, 3, 4]);
    bus
}

#[test]
fn a_window_ends_at_4_gib_at_most() {
    let mut bus = top();
    let read = |bus: &mut Bus<TopRam>, addr, width| {
        split(addr, width).read(&mut |t| bus.read(t, || AT).map(|(value, _)| value))
    };
    assert_eq!(read(&mut bus, 0xFFFF_FFFC, Width::W32), Ok(0x0403_0201));
    assert_eq!(read(&mut bus, 0xFFFF_FFFF, Width::W8), Ok(4));
    assert_eq!(
        read(&mut bus, 0xFFFF_FFFE, Width::W32),
        Err(fault(FaultKind::Bus, 0xFFFF_FFFE, AccessKind::Read))
    );
}

/// Reads and writes through the chip are little-endian by width, an unaligned one in its transfers.
#[test]
fn reads_and_writes_through_the_soc_are_little_endian_by_width() {
    let mut bus = bus();
    split(RAM, Width::W32)
        .write(0x1234_5678, &mut |t, v| bus.write(t, v, || AT))
        .expect("the word write to RAM succeeds");
    split(RAM + 4, Width::W16)
        .write(0xABCD_EF01, &mut |t, v| bus.write(t, v, || AT))
        .expect("the halfword write to RAM + 4 succeeds");
    split(RAM + 7, Width::W8)
        .write(0x99, &mut |t, v| bus.write(t, v, || AT))
        .expect("the byte write to RAM + 7 succeeds");
    let read = |bus: &mut Bus<Board>, addr, width| {
        split(addr, width).read(&mut |t| bus.read(t, || AT).map(|(value, _)| value))
    };
    assert_eq!(read(&mut bus, RAM, Width::W8), Ok(0x78));
    assert_eq!(read(&mut bus, RAM, Width::W32), Ok(0x1234_5678));
    assert_eq!(read(&mut bus, RAM + 4, Width::W32), Ok(0x9900_EF01));
    split(RAM + 1, Width::W16)
        .write(0xBEEF, &mut |t, v| bus.write(t, v, || AT))
        .expect("the unaligned halfword write to RAM + 1 succeeds");
    assert_eq!(read(&mut bus, RAM, Width::W32), Ok(0x12BE_EF78));
    assert_eq!(read(&mut bus, FLASH + 1, Width::W32), Ok(0x5544_3322));
    assert_eq!(read(&mut bus, FLASH + 2, Width::W16), Ok(0x4433));
}

/// A write to the flash is the model's: it answers, so the access doesn't fault, and the bytes stay.
#[test]
fn a_write_to_the_flash_through_the_soc_is_ignored() {
    let mut bus = bus();
    assert_eq!(
        split(FLASH, Width::W32).write(0, &mut |t, v| bus.write(t, v, || AT)),
        Ok(())
    );
    assert_eq!(
        split(FLASH + 7, Width::W8).write(0, &mut |t, v| bus.write(t, v, || AT)),
        Ok(())
    );
    assert_eq!(bus, self::bus());
}

/// The transfers of an access to the recorder: their offsets and widths.
type Expected = &'static [(u32, Width)];

/// Each case of each width: an aligned access is one transfer, an unaligned one its largest naturally aligned transfers
/// in ascending address order.
const CASES: [(u32, Width, Expected); 9] = [
    (1, Width::W8, &[(1, Width::W8)]),
    (2, Width::W16, &[(2, Width::W16)]),
    (1, Width::W16, &[(1, Width::W8), (2, Width::W8)]),
    (3, Width::W16, &[(3, Width::W8), (4, Width::W8)]),
    (4, Width::W32, &[(4, Width::W32)]),
    (
        1,
        Width::W32,
        &[(1, Width::W8), (2, Width::W16), (4, Width::W8)],
    ),
    (2, Width::W32, &[(2, Width::W16), (4, Width::W16)]),
    (
        3,
        Width::W32,
        &[(3, Width::W8), (4, Width::W16), (6, Width::W8)],
    ),
    (
        5,
        Width::W32,
        &[(5, Width::W8), (6, Width::W16), (8, Width::W8)],
    ),
];

/// A read sees offsets, never addresses, and only aligned transfers, each at the access's instant; its value is the
/// transfers' bytes, little-endian, without what a transfer answers above its width.
#[test]
fn an_unaligned_read_is_split_into_aligned_transfers() {
    for (offset, width, transfers) in CASES {
        let mut bus = bus();
        let value = split(RECORDER + offset, width)
            .read(&mut |t| bus.read(t, || AT).map(|(value, _)| value));
        let bytes = 0..width.bytes();
        let expected = bytes.fold(0, |value, k| value | (0xA0 + offset + k) << (8 * k));
        assert_eq!(value, Ok(expected), "{offset} {width:?}");
        let reads: Vec<Seen> = transfers
            .iter()
            .map(|&(at, w)| Seen::Read(access(at, w)))
            .collect();
        assert_eq!(seen(&bus), reads, "{offset} {width:?}");
    }
}

/// A write gives each transfer its bytes of the value, and nothing above its width.
#[test]
fn an_unaligned_write_is_split_into_aligned_transfers() {
    for (offset, width, transfers) in CASES {
        let mut bus = bus();
        let value = 0x4433_2211;
        assert_eq!(
            split(RECORDER + offset, width).write(value, &mut |t, v| bus.write(t, v, || AT)),
            Ok(()),
            "{offset} {width:?}"
        );
        let writes: Vec<Seen> = transfers
            .iter()
            .map(|&(at, w)| {
                let shifted = value >> (8 * (at - offset));
                let mask = u32::MAX >> (32 - 8 * w.bytes());
                Seen::Write(access(at, w), shifted & mask)
            })
            .collect();
        assert_eq!(seen(&bus), writes, "{offset} {width:?}");
    }
}

/// A store with a transfer outside its target writes the transfers before it, then faults, as Armv8-M's byte
/// by byte access does [DDI0553 rB.z §E2.1.302 p.2046 lines 39-43]: the RAM's last two bytes and the recorder's
/// transfers below its end are written.
#[test]
fn a_store_with_a_transfer_outside_its_target_writes_the_transfers_before_it() {
    let mut bus = bus();
    for addr in [RAM + 6, RAM + 7, RECORDER + 0xD, RECORDER + 0xF] {
        assert_eq!(
            split(addr, Width::W32).write(u32::MAX, &mut |t, v| bus.write(t, v, || AT)),
            Err(fault(FaultKind::Bus, addr, AccessKind::Write)),
            "{addr:#x}"
        );
    }
    assert_eq!(
        bus.view(RAM).expect("RAM has a view"),
        [0, 0, 0, 0, 0, 0, 0xFF, 0xFF]
    );
    assert_eq!(
        seen(&bus),
        [
            Seen::Write(access(0xD, Width::W8), 0xFF),
            Seen::Write(access(0xE, Width::W16), 0xFFFF),
            Seen::Write(access(0xF, Width::W8), 0xFF),
        ]
    );
}

/// A target's own fault is a bus fault at the access's address; a transfer written before it stays written.
#[test]
fn a_target_s_fault_after_a_written_transfer_leaves_that_transfer() {
    let mut bus = bus();
    bus.state_mut().recorder.faults_at = Some(4);
    assert_eq!(
        split(RECORDER + 3, Width::W32).write(0x4433_2211, &mut |t, v| bus.write(t, v, || AT)),
        Err(fault(FaultKind::Bus, RECORDER + 3, AccessKind::Write))
    );
    assert_eq!(
        split(RECORDER + 2, Width::W32).read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
        Err(fault(FaultKind::Bus, RECORDER + 2, AccessKind::Read))
    );
    assert_eq!(
        seen(&bus),
        [
            Seen::Write(access(3, Width::W8), 0x11),
            Seen::Write(access(4, Width::W16), 0x3322),
            Seen::Read(access(2, Width::W16)),
            Seen::Read(access(4, Width::W16)),
        ]
    );
}

/// The bus's fetch: the flash's bytes and the RAM's; a target whose range has a read callback is not executable; a
/// miss, or a fetch across two windows, a bus fault. No fetch reaches a target's `read`.
#[test]
fn a_fetch_reads_executable_memory() {
    let bus = bus();
    assert_eq!(bus.fetch(FLASH + 4, Width::W32), Ok(0x8877_6655));
    assert_eq!(bus.fetch(FLASH + 2, Width::W16), Ok(0x4433));
    assert_eq!(bus.fetch(RAM, Width::W16), Ok(0));
    for (addr, width) in [
        (RECORDER, Width::W8),
        (0x50, Width::W32),
        (FLASH + 6, Width::W32),
    ] {
        assert_eq!(bus.fetch(addr, width), Err(BusFault::new()), "{addr:#x}");
    }
    assert_eq!(seen(&bus), [] as [Seen; 0]);
}

/// A chip's state is its own type's, read through the chip; its bytes are changed through `view_mut`.
#[test]
fn the_state_is_reached_through_the_chip() {
    let mut bus = bus();
    assert_eq!(bus.state(), &board());
    bus.view_mut(RAM).expect("RAM has a view")[0] = 5;
    assert_eq!(
        split(RAM, Width::W8).read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
        Ok(5)
    );
}

/// A clone is equal and independent; two chips of one description with other states differ.
#[test]
fn a_clone_is_equal_and_independent() {
    let mut bus = bus();
    let clone = bus.clone();
    assert_eq!(clone, bus);
    split(RAM, Width::W8)
        .write(1, &mut |t, v| bus.write(t, v, || AT))
        .expect("the byte write to RAM succeeds");
    assert_ne!(clone, bus);
    assert_eq!(clone.view(RAM).expect("the clone's RAM has a view"), [0; 8]);
    let mut other = board();
    other.recorder.faults_at = Some(0);
    assert_ne!(bus_of(other), self::bus());
    assert!(format!("{bus:?}").contains("recorder"));
}

/// [`TOP`]'s window with a flash for its state.
const TOP_FLASH: &[Target<Flash<4>>] = &[Target {
    base: 0xFFFF_FFFC,
    shape: Shape::of::<Flash<4>>(),
    read: |flash, view, access| sim::memory::read(flash, view, access),
    write: |flash, view, access, value| sim::memory::write(flash, view, access, value),
}];

/// 8 bytes from 0x100 over a flash of 4: a model owns its window, so the 4 bytes past the flash's are a window of
/// their own with no model behind it, where the fetch past the flash's bytes is a bus fault.
const LONG_WINDOW: &[Target<Flash<4>>] = &[
    Target {
        base: 0x100,
        shape: Shape::of::<Flash<4>>(),
        read: sim::memory::read::<Flash<4>>,
        write: sim::memory::write::<Flash<4>>,
    },
    Target {
        base: 0x104,
        shape: Shape::of::<Absent<4>>(),
        read: |_, view, access| sim::memory::read(&mut Absent::<4>, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Absent::<4>, view, access, value),
    },
];

/// The chip of the long window.
struct LongWindow;

impl Chip for LongWindow {
    type State = Flash<4>;
    const TARGETS: &'static [Target<Flash<4>>] = LONG_WINDOW;
}

/// The fetch past the flash's bytes is a bus fault, as a read and a write there.
#[test]
fn a_fetch_past_a_flash_s_bytes_is_a_bus_fault() {
    let mut bus = Bus::<LongWindow>::new(Flash);
    bus.view_mut(0x100)
        .expect("the flash has a view at 0x100")
        .copy_from_slice(&[1, 2, 3, 4]);
    assert_eq!(bus.fetch(0x102, Width::W16), Ok(0x0403));
    assert_eq!(bus.fetch(0x104, Width::W16), Err(BusFault::new()));
    let past = Transfer::new(0x104, Width::W16).expect("an aligned halfword transfer at 0x104");
    assert_eq!(bus.read(past, || AT), Err(BusFault::new()));
    assert_eq!(bus.write(past, 0, || AT), Err(BusFault::new()));
}

/// A clone of a target is the same target: the same window, the same calls.
#[test]
#[expect(
    clippy::clone_on_copy,
    reason = "the test of `Clone` on the targets, which are also `Copy`"
)]
fn a_cloned_target_behaves_as_the_original() {
    let target = BOARD[0];
    let copy = target.clone();
    assert_eq!((copy.base, copy.shape), (target.base, target.shape));
    let (mut ours, mut theirs) = (board(), board());
    let (mut our_bytes, mut their_bytes) = (BYTES, BYTES);
    let at = access(4, Width::W32);
    assert_eq!(
        (copy.read)(&mut ours, &mut View::of(&mut our_bytes), at),
        (target.read)(&mut theirs, &mut View::of(&mut their_bytes), at)
    );
    let half = access(0, Width::W16);
    assert_eq!(
        (copy.write)(&mut ours, &mut View::of(&mut our_bytes), half, 0),
        (target.write)(&mut theirs, &mut View::of(&mut their_bytes), half, 0)
    );
    assert_eq!(our_bytes, their_bytes);
}

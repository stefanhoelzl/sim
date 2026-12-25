//! The transfers of an access and the bus that takes them (specs/architecture/memory.md, "The core's side"):
//! `Transfers::split` and `until` at each transfer, read on a chip of the whole address space, and their equality; the
//! transfers read and written through `Bus::read` and `Bus::write` on two adjacent recording targets, each routed
//! alone, in order, until the first fault, the transfers before it taken. And one `Transfer`
//! (specs/architecture/memory.md, "Concepts"): which are naturally aligned, and `Bus::read` and `Bus::write` of one.

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, Transfer, View, Width,
};
use sim::time::Instant;
use sim::{AccessKind, Alignment, Fault, FaultKind, Transfers};

/// The instant of the tests' accesses.
const AT: Instant = Instant::from_ps(11);

/// A part of an access as the bus takes it: a transfer a target saw, or the fault that stopped the access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Transfer { addr: u32, width: Width },
    Fault(FaultKind),
}

fn transfer(addr: u32, width: Width) -> Part {
    Part::Transfer { addr, width }
}

/// The address space in two windows of half of it each, recording the address and the width of each transfer read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Everywhere {
    seen: Vec<(u32, Width)>,
}

impl Everywhere {
    fn read(&mut self, base: u32, access: Access) -> u32 {
        self.seen.push((base + access.offset(), access.width()));
        0
    }
}

const HALF: u32 = 0x8000_0000;

/// The model of the half at `BASE` over [`Everywhere`]: one callback range both ways over its window, and no bytes.
struct Half<'a, const BASE: u32>(&'a mut Everywhere);

impl<const BASE: u32> MemoryView for Half<'_, BASE> {
    const SIZE: u32 = HALF;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: HALF,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        Ok(self.0.read(BASE, access))
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Ok(())
    }
}

const EVERYWHERE: &[Target<Everywhere>] = &[
    Target {
        base: 0,
        shape: Shape::of::<Half<'static, 0>>(),
        read: |e, view, access| sim::memory::read(&mut Half::<0>(e), view, access),
        write: |e, view, access, value| sim::memory::write(&mut Half::<0>(e), view, access, value),
    },
    Target {
        base: HALF,
        shape: Shape::of::<Half<'static, HALF>>(),
        read: |e, view, access| sim::memory::read(&mut Half::<HALF>(e), view, access),
        write: |e, view, access, value| {
            sim::memory::write(&mut Half::<HALF>(e), view, access, value)
        },
    },
];

impl Chip for Everywhere {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = EVERYWHERE;
}

/// The parts of the core's `alignment` as a read takes them on [`EVERYWHERE`]: the transfers its targets saw, then the
/// core's fault, since no target faults and every transfer has one.
fn parts(alignment: Alignment) -> Vec<Part> {
    let mut bus = Bus::<Everywhere>::new(Everywhere::default());
    let then = match alignment {
        Alignment::Aligned(transfer) => bus.read(transfer, || AT).err().map(|_| FaultKind::Bus),
        Alignment::Split { transfers, then } => {
            transfers
                .read(&mut |t| bus.read(t, || AT).map(|(value, _)| value))
                .expect("every transfer reads on a bus with a window everywhere");
            then
        }
        Alignment::Refused(kind) => Some(kind),
    };
    let seen = &bus.state().seen;
    let taken = seen.iter().map(|&(addr, width)| transfer(addr, width));
    taken.chain(then.map(Part::Fault)).collect()
}

/// The core's alignment of an answer of `until`, as the architecture makes it.
fn alignment(until: Result<(Transfers, Option<FaultKind>), FaultKind>) -> Alignment {
    match until {
        Ok((transfers, then)) => Alignment::Split { transfers, then },
        Err(kind) => Alignment::Refused(kind),
    }
}

/// The split of the access of `width` at `addr`, no fault after it.
fn split(addr: u32, width: Width) -> Alignment {
    Alignment::Split {
        transfers: Transfers::split(addr, width),
        then: None,
    }
}

/// Two `Transfers` are equal when their address and their transfers are; a stop at the first is a refusal, whatever
/// widths the split it was cut from had.
#[test]
fn transfers_are_equal_when_their_parts_are() {
    let word = Transfers::split(0x101, Width::W32);
    let refused = Alignment::Refused(FaultKind::Unaligned);
    assert_eq!(
        alignment(word.until(FaultKind::Unaligned, |_| true)),
        refused
    );
    let half = Transfers::split(0x103, Width::W16);
    assert_eq!(
        alignment(half.until(FaultKind::Unaligned, |_| true)),
        refused
    );
    assert_eq!(word, Transfers::split(0x101, Width::W32));
    assert_ne!(word, Transfers::split(0x103, Width::W32));
    assert_ne!(
        split(0x101, Width::W32),
        alignment(word.until(FaultKind::Unaligned, |addr| addr >= 0x104))
    );
    assert_ne!(word, Transfers::split(0x101, Width::W16));
    assert_ne!(refused, Alignment::Refused(FaultKind::Bus));
}

/// A case of the split: the access's address and width, and its transfers' addresses and widths.
type Case = (u32, Width, &'static [(u32, Width)]);

/// Whether `until` stops at a transfer's address.
type Stop = fn(u32) -> bool;

/// Each width aligned and at each misalignment: an aligned access is one transfer; an unaligned one its largest
/// naturally aligned transfers, bytes and halfwords, in ascending address order; none is a fault.
#[test]
fn split_gives_the_largest_aligned_transfers_in_address_order() {
    let cases: [Case; 9] = [
        (0x101, Width::W8, &[(0x101, Width::W8)]),
        (0x102, Width::W16, &[(0x102, Width::W16)]),
        (0x101, Width::W16, &[(0x101, Width::W8), (0x102, Width::W8)]),
        (0x103, Width::W16, &[(0x103, Width::W8), (0x104, Width::W8)]),
        (0x104, Width::W32, &[(0x104, Width::W32)]),
        (
            0x101,
            Width::W32,
            &[(0x101, Width::W8), (0x102, Width::W16), (0x104, Width::W8)],
        ),
        (
            0x102,
            Width::W32,
            &[(0x102, Width::W16), (0x104, Width::W16)],
        ),
        (
            0x103,
            Width::W32,
            &[(0x103, Width::W8), (0x104, Width::W16), (0x106, Width::W8)],
        ),
        (
            0xFFFF_FFFF,
            Width::W32,
            &[(0xFFFF_FFFF, Width::W8), (0, Width::W16), (2, Width::W8)],
        ),
    ];
    for (addr, width, expected) in cases {
        let expected: Vec<Part> = expected.iter().map(|&(a, w)| transfer(a, w)).collect();
        assert_eq!(parts(split(addr, width)), expected, "{addr:#x} {width:?}");
    }
}

#[test]
fn refused_is_the_fault_alone() {
    for kind in [FaultKind::Unaligned, FaultKind::Bus] {
        assert_eq!(parts(Alignment::Refused(kind)), [Part::Fault(kind)]);
    }
}

/// `until` keeps the transfers before the first whose address the stop holds, at each of the three, then the fault;
/// with no such transfer, all of them and no fault.
#[test]
fn until_stops_at_the_first_transfer_its_stop_holds() {
    let word = Transfers::split(0x103, Width::W32);
    let all = [
        transfer(0x103, Width::W8),
        transfer(0x104, Width::W16),
        transfer(0x106, Width::W8),
    ];
    let fault = Part::Fault(FaultKind::Unaligned);
    let stops: [(Stop, &[Part]); 4] = [
        (|addr| addr >= 0x100, &[fault]),
        (|addr| addr >= 0x104, &[all[0], fault]),
        (|addr| addr >= 0x106, &[all[0], all[1], fault]),
        (|addr| addr >= 0x107, &all),
    ];
    for (k, (stop, expected)) in stops.into_iter().enumerate() {
        assert_eq!(
            parts(alignment(word.until(FaultKind::Unaligned, stop))),
            expected,
            "{k}"
        );
    }
    assert_eq!(
        alignment(word.until(FaultKind::Unaligned, |_| false)),
        split(0x103, Width::W32)
    );
}

/// What a recording target saw: a read's access, or a write's access and value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Read(Access<'static>),
    Write(Access<'static>, u32),
}

/// A target that records each access, and answers a bus fault at the offset `faults_at`. A read answers the bytes
/// `base + offset`, little-endian, with ones above its width, which the path drops.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Recorder {
    base: u32,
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
            value | ((self.base + access.offset() + k) & 0xFF) << (8 * k)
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

/// Two recorders, the second's window right after the first's: `LOW` at 0x200, `HIGH` at 0x210, 16 bytes each.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Pair {
    low: Recorder,
    high: Recorder,
}

const LOW: u32 = 0x200;
const HIGH: u32 = 0x210;

const PAIR: &[Target<Pair>] = &[
    Target {
        base: LOW,
        shape: Shape::of::<Recorder>(),
        read: |p, view, access| sim::memory::read(&mut p.low, view, access),
        write: |p, view, access, value| sim::memory::write(&mut p.low, view, access, value),
    },
    Target {
        base: HIGH,
        shape: Shape::of::<Recorder>(),
        read: |p, view, access| sim::memory::read(&mut p.high, view, access),
        write: |p, view, access, value| sim::memory::write(&mut p.high, view, access, value),
    },
];

impl Chip for Pair {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = PAIR;
}

fn bus() -> Bus<Pair> {
    let recorder = |base| Recorder {
        base,
        ..Recorder::default()
    };
    Bus::new(Pair {
        low: recorder(LOW),
        high: recorder(HIGH),
    })
}

fn pair(bus: &Bus<Pair>) -> &Pair {
    bus.state()
}

fn access(offset: u32, width: Width) -> Access<'static> {
    Access::new(offset, width, AT)
}

/// Sorted and apart, checked at compile time, of the test chips, the pair and the whole address space: each base and
/// size a multiple of 4.
#[test]
fn the_test_chips_descriptions_are_sorted_and_their_ends_are_even() {
    let sorted = PAIR
        .windows(2)
        .all(|w| w[0].base + w[0].shape.size() <= w[1].base);
    assert!(sorted);
    assert!(EVERYWHERE[0].base + EVERYWHERE[0].shape.size() <= EVERYWHERE[1].base);
    let windows = PAIR.iter().map(|t| (t.base, t.shape.size()));
    for (base, size) in windows.chain(EVERYWHERE.iter().map(|t| (t.base, t.shape.size()))) {
        assert_eq!((base % 4, size % 4), (0, 0));
    }
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): each half's, and each
/// recorder's of the pair.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let everywhere: Vec<Shape> = EVERYWHERE.iter().map(|t| t.shape).collect();
    assert_eq!(
        everywhere,
        [
            Shape::of::<Half<'static, 0>>(),
            Shape::of::<Half<'static, HALF>>()
        ]
    );
    let pair: Vec<Shape> = PAIR.iter().map(|t| t.shape).collect();
    assert_eq!(pair, [Shape::of::<Recorder>(); 2]);
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(
    each_access_takes_its_route_to_its_half = EVERYWHERE,
    each_access_takes_its_route_on_the_pair = PAIR,
);

/// An unaligned word across the end of the low window and the start of the high one: each transfer reaches its own
/// target, in order, and the value is their bytes, little-endian.
#[test]
fn each_transfer_is_routed_alone_to_its_own_target() {
    let mut bus = bus();
    let across = Transfers::split(HIGH - 1, Width::W32);
    assert_eq!(
        across.read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
        Ok(0x1211_100F)
    );
    assert_eq!(pair(&bus).low.seen, [Seen::Read(access(0xF, Width::W8))]);
    let high = [
        Seen::Read(access(0, Width::W16)),
        Seen::Read(access(2, Width::W8)),
    ];
    assert_eq!(pair(&bus).high.seen, high);
    let mut bus = self::bus();
    assert_eq!(
        across.write(0x4433_2211, &mut |t, v| bus.write(t, v, || AT)),
        Ok(())
    );
    assert_eq!(
        pair(&bus).low.seen,
        [Seen::Write(access(0xF, Width::W8), 0x11)]
    );
    let high = [
        Seen::Write(access(0, Width::W16), 0x3322),
        Seen::Write(access(2, Width::W8), 0x44),
    ];
    assert_eq!(pair(&bus).high.seen, high);
}

/// A transfer no window holds after one that a target took: the access stops there with a bus fault at its own address,
/// the transfer before it written, and nothing after it.
#[test]
fn a_later_transfer_s_bus_fault_leaves_the_earlier_transfers_taken() {
    let mut bus = bus();
    let past = Transfers::split(HIGH + 0xF, Width::W16);
    let fault = |access| Fault {
        kind: FaultKind::Bus,
        addr: HIGH + 0xF,
        access,
    };
    assert_eq!(
        past.write(0xBBAA, &mut |t, v| bus.write(t, v, || AT)),
        Err(fault(AccessKind::Write))
    );
    assert_eq!(
        past.read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
        Err(fault(AccessKind::Read))
    );
    assert_eq!(
        pair(&bus).high.seen,
        [
            Seen::Write(access(0xF, Width::W8), 0xAA),
            Seen::Read(access(0xF, Width::W8))
        ]
    );
}

/// A target's bus fault at the second of three transfers stops the access: the first taken, the third never.
#[test]
fn a_target_s_bus_fault_stops_the_access() {
    let mut bus = bus();
    bus.state_mut().low.faults_at = Some(4);
    let word = Transfers::split(LOW + 3, Width::W32);
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: LOW + 3,
        access: AccessKind::Write,
    };
    assert_eq!(
        word.write(0x4433_2211, &mut |t, v| bus.write(t, v, || AT)),
        Err(fault)
    );
    let seen = [
        Seen::Write(access(3, Width::W8), 0x11),
        Seen::Write(access(4, Width::W16), 0x3322),
    ];
    assert_eq!(pair(&bus).low.seen, seen);
}

/// The core's stop after a transfer: the transfer before it taken, the fault after it; a stop at the first transfer is
/// a refusal, which has none.
#[test]
fn the_core_s_fault_stops_the_access_after_the_transfers_before_it() {
    let mut bus = bus();
    let word = Transfers::split(HIGH - 2, Width::W32);
    let Alignment::Split { transfers, then } =
        alignment(word.until(FaultKind::Unaligned, |a| a >= HIGH))
    else {
        panic!("a split stopped at its second transfer");
    };
    assert_eq!(then, Some(FaultKind::Unaligned));
    assert_eq!(
        transfers.read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
        Ok(0x0F0E)
    );
    assert_eq!(
        transfers.write(0x4433_2211, &mut |t, v| bus.write(t, v, || AT)),
        Ok(())
    );
    let seen = [
        Seen::Read(access(0xE, Width::W16)),
        Seen::Write(access(0xE, Width::W16), 0x2211),
    ];
    assert_eq!(pair(&bus).low.seen, seen);
    assert_eq!(pair(&bus).high.seen, []);
    let refused =
        alignment(Transfers::split(LOW + 1, Width::W32).until(FaultKind::Unaligned, |_| true));
    assert_eq!(refused, Alignment::Refused(FaultKind::Unaligned));
}

/// A read assembles its transfers' bytes little-endian, each without what it answers above its width, at the access's
/// instant; a write gives each transfer its bytes of the value.
#[test]
fn the_value_is_the_transfers_bytes_little_endian() {
    let mut bus = bus();
    assert_eq!(
        Transfers::split(LOW + 1, Width::W32)
            .read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
        Ok(0x0403_0201)
    );
    assert_eq!(
        Transfers::split(LOW + 6, Width::W16)
            .read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
        Ok(0x0706)
    );
    assert_eq!(
        Transfers::split(LOW + 5, Width::W8)
            .read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
        Ok(0x05)
    );
    assert_eq!(
        Transfers::split(LOW + 2, Width::W32).write(0x4433_2211, &mut |t, v| bus.write(
            t,
            v,
            || AT
        )),
        Ok(())
    );
    let seen = &pair(&bus).low.seen;
    assert_eq!(
        seen[..],
        [
            Seen::Read(access(1, Width::W8)),
            Seen::Read(access(2, Width::W16)),
            Seen::Read(access(4, Width::W8)),
            Seen::Read(access(6, Width::W16)),
            Seen::Read(access(5, Width::W8)),
            Seen::Write(access(2, Width::W16), 0x2211),
            Seen::Write(access(4, Width::W16), 0x4433),
        ]
    );
}

/// An aligned access of each width: a read is what its target answers without the bits above the width, and a write
/// hands its target the value without them.
#[test]
fn a_value_above_the_width_of_a_transfer_is_masked() {
    for (width, read, written) in [
        (Width::W8, 0x04, 0xD4),
        (Width::W16, 0x0504, 0xC3D4),
        (Width::W32, 0x0706_0504, 0xA1B2_C3D4),
    ] {
        let mut bus = bus();
        let transfers = Transfers::split(LOW + 4, width);
        assert_eq!(
            transfers.read(&mut |t| bus.read(t, || AT).map(|(value, _)| value)),
            Ok(read),
            "{width:?}"
        );
        assert_eq!(
            transfers.write(0xA1B2_C3D4, &mut |t, v| bus.write(t, v, || AT)),
            Ok(()),
            "{width:?}"
        );
        let seen = [
            Seen::Read(access(4, width)),
            Seen::Write(access(4, width), written),
        ];
        assert_eq!(pair(&bus).low.seen, seen, "{width:?}");
    }
}

/// The transfer of `width` at `addr`.
fn aligned(addr: u32, width: Width) -> Transfer {
    Transfer::new(addr, width).expect("an aligned transfer")
}

/// Each width at each offset from a word boundary, at the start, in, and at the end of the address space: a transfer
/// where the offset is a multiple of the width, none elsewhere.
#[test]
fn a_transfer_is_naturally_aligned() {
    for base in [0, 0x2000_0100, 0xFFFF_FFFC] {
        for (width, offsets) in [
            (Width::W8, &[0, 1, 2, 3][..]),
            (Width::W16, &[0, 2]),
            (Width::W32, &[0]),
        ] {
            for offset in 0..4 {
                let transfer = Transfer::new(base + offset, width);
                let label = format!("{base:#x} {offset} {width:?}");
                assert_eq!(transfer.is_some(), offsets.contains(&offset), "{label}");
            }
        }
    }
    assert_eq!(aligned(4, Width::W32), aligned(4, Width::W32));
    assert_ne!(aligned(4, Width::W32), aligned(8, Width::W32));
    assert_ne!(aligned(4, Width::W32), aligned(4, Width::W16));
}

/// A transfer at the start of the first window, at its end, at the start of the one after it, and at that one's end:
/// each reaches its target, a read without what the target answers above the width, a write without the value's bits
/// above it.
#[test]
fn a_transfer_reaches_the_window_that_holds_it() {
    for (addr, width, offset, read, written) in [
        (LOW, Width::W32, 0x0, 0x0302_0100, 0xA1B2_C3D4),
        (HIGH - 1, Width::W8, 0xF, 0x0F, 0xD4),
        (HIGH, Width::W16, 0x0, 0x1110, 0xC3D4),
        (HIGH + 0xE, Width::W16, 0xE, 0x1F1E, 0xC3D4),
        (HIGH + 0xC, Width::W32, 0xC, 0x1F1E_1D1C, 0xA1B2_C3D4),
    ] {
        let mut bus = bus();
        let transfer = aligned(addr, width);
        assert_eq!(
            bus.read(transfer, || AT).map(|(value, _)| value),
            Ok(read),
            "{addr:#x}"
        );
        assert_eq!(bus.write(transfer, 0xA1B2_C3D4, || AT), Ok(None));
        let seen = [
            Seen::Read(access(offset, width)),
            Seen::Write(access(offset, width), written),
        ];
        let (low, high) = (&pair(&bus).low.seen, &pair(&bus).high.seen);
        let (here, there) = if addr < HIGH {
            (low, high)
        } else {
            (high, low)
        };
        assert_eq!(here[..], seen, "{addr:#x}");
        assert_eq!(there[..], [], "{addr:#x}");
    }
}

/// A transfer before the first window, past the last, and at the last address of all: a bus fault no target sees.
#[test]
fn a_transfer_no_window_holds_is_a_bus_fault() {
    let mut bus = bus();
    for (addr, width) in [
        (LOW - 1, Width::W8),
        (LOW - 4, Width::W32),
        (HIGH + 0x10, Width::W8),
        (HIGH + 0x10, Width::W32),
        (0, Width::W32),
        (u32::MAX, Width::W8),
    ] {
        let transfer = aligned(addr, width);
        assert_eq!(bus.read(transfer, || AT), Err(BusFault::new()));
        assert_eq!(bus.write(transfer, 0, || AT), Err(BusFault::new()));
    }
    assert_eq!(bus, self::bus());
}

/// A target's bus fault is the transfer's.
#[test]
fn a_transfer_s_target_s_bus_fault_is_the_transfer_s() {
    let mut bus = bus();
    bus.state_mut().low.faults_at = Some(4);
    let transfer = aligned(LOW + 4, Width::W16);
    assert_eq!(bus.read(transfer, || AT), Err(BusFault::new()));
    assert_eq!(bus.write(transfer, 1, || AT), Err(BusFault::new()));
    let seen = [
        Seen::Read(access(4, Width::W16)),
        Seen::Write(access(4, Width::W16), 1),
    ];
    assert_eq!(pair(&bus).low.seen, seen);
}

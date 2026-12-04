//! The parts of an access and the path that takes them (specs/planned/memory-access/helper.md, "Crate interfaces" and
//! "How it works"): `Pieces::split`, `refused`, and `until` at each part, read on a chip of the whole address space, and
//! their equality; `Soc::read` and `Soc::write` on two adjacent recording targets, each piece routed alone, in order,
//! until the first fault, the pieces before it taken. And one `Piece` (slow-path.md): which are naturally aligned, and
//! `Soc::read_piece` and `Soc::write_piece`.

use sim::memory::{
    Access, AccessKind, BusFault, Chip, ExecutableMemory, Fault, FaultKind, MemoryMapped, Piece,
    Pieces, Ram, ReadResponse, Soc, Target, Width, WriteResponse, Written,
};
use sim::time::Instant;

/// The instant of the tests' accesses.
const AT: Instant = Instant::from_ps(11);

/// A part of an access as the bus takes it: a piece a target saw, or the fault that stopped the access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Piece { addr: u32, width: Width },
    Fault(FaultKind),
}

fn piece(addr: u32, width: Width) -> Part {
    Part::Piece { addr, width }
}

/// The address space in two windows of half of it each, recording the address and the width of each piece read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Everywhere {
    seen: Vec<(u32, Width)>,
}

impl Everywhere {
    fn read(&mut self, base: u32, access: Access) -> ReadResponse {
        self.seen.push((base + access.offset(), access.width()));
        ReadResponse::new(0)
    }
}

const HALF: u32 = 0x8000_0000;

const EVERYWHERE: &[Target<Everywhere>] = &[
    Target {
        base: 0,
        size: HALF,
        peek: None,
        read: |e, access| Ok(e.read(0, access)),
        write: |_, _, _| Ok(WriteResponse::new()),
    },
    Target {
        base: HALF,
        size: HALF,
        peek: None,
        read: |e, access| Ok(e.read(HALF, access)),
        write: |_, _, _| Ok(WriteResponse::new()),
    },
];

impl Chip for Everywhere {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = EVERYWHERE;
}

/// The parts of `pieces` as a read takes them on [`EVERYWHERE`]: the pieces its targets saw, then its fault, which is
/// the core's, since no target faults and every piece has one.
fn parts(pieces: Pieces) -> Vec<Part> {
    let mut soc = Soc::<Everywhere>::new(Everywhere::default());
    let end = soc.read(pieces, AT);
    let seen = &soc.state().seen;
    let taken = seen.iter().map(|&(addr, width)| piece(addr, width));
    taken
        .chain(end.err().map(|f| Part::Fault(f.kind)))
        .collect()
}

/// Two `Pieces` are equal when their parts are: the address, the pieces, and the fault each count; a refusal is one,
/// whatever widths the split it was cut from had.
#[test]
fn pieces_are_equal_when_their_parts_are() {
    let word = Pieces::split(0x101, Width::W32);
    let refused = Pieces::refused(0x101, FaultKind::Unaligned);
    assert_eq!(word.until(FaultKind::Unaligned, |_| true), refused);
    assert_ne!(word, Pieces::split(0x103, Width::W32));
    assert_ne!(word, word.until(FaultKind::Unaligned, |addr| addr >= 0x104));
    assert_ne!(word, Pieces::split(0x101, Width::W16));
    assert_ne!(refused, Pieces::refused(0x101, FaultKind::Bus));
}

/// A case of the split: the access's address and width, and its pieces' addresses and widths.
type Case = (u32, Width, &'static [(u32, Width)]);

/// Whether `until` stops at a piece's address.
type Stop = fn(u32) -> bool;

/// Each width aligned and at each misalignment: an aligned access is one piece; an unaligned one its largest naturally
/// aligned pieces, bytes and halfwords, in ascending address order; none is a fault.
#[test]
fn split_gives_the_largest_aligned_pieces_in_address_order() {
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
        let expected: Vec<Part> = expected.iter().map(|&(a, w)| piece(a, w)).collect();
        assert_eq!(
            parts(Pieces::split(addr, width)),
            expected,
            "{addr:#x} {width:?}"
        );
    }
}

#[test]
fn refused_is_the_fault_alone() {
    for kind in [FaultKind::Unaligned, FaultKind::Bus] {
        assert_eq!(parts(Pieces::refused(0x101, kind)), [Part::Fault(kind)]);
    }
}

/// `until` keeps the pieces before the first whose address the stop holds, at each of the three, then the fault; with
/// no such piece, all of them and no fault.
#[test]
fn until_stops_at_the_first_piece_its_stop_holds() {
    let word = Pieces::split(0x103, Width::W32);
    let all = [
        piece(0x103, Width::W8),
        piece(0x104, Width::W16),
        piece(0x106, Width::W8),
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
            parts(word.until(FaultKind::Unaligned, stop)),
            expected,
            "{k}"
        );
    }
    assert_eq!(word.until(FaultKind::Unaligned, |_| false), word);
}

/// What a recording target saw: a read's access, or a write's access and value.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Seen {
    Read(Access),
    Write(Access, u32),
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

impl MemoryMapped for Recorder {
    fn read(&mut self, access: Access) -> Result<ReadResponse, BusFault> {
        self.seen.push(Seen::Read(access));
        let bytes = 0..access.width().bytes();
        let value = bytes.fold(0, |value, k| {
            value | ((self.base + access.offset() + k) & 0xFF) << (8 * k)
        });
        let above = u32::MAX
            .checked_shl(8 * access.width().bytes())
            .unwrap_or(0);
        self.answer(access)
            .map(|()| ReadResponse::new(value | above))
    }

    fn write(&mut self, access: Access, value: u32) -> Result<WriteResponse, BusFault> {
        self.seen.push(Seen::Write(access, value));
        self.answer(access).map(|()| WriteResponse::new())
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
        size: 0x10,
        peek: None,
        read: |p, access| p.low.read(access),
        write: |p, access, value| p.low.write(access, value),
    },
    Target {
        base: HIGH,
        size: 0x10,
        peek: None,
        read: |p, access| p.high.read(access),
        write: |p, access, value| p.high.write(access, value),
    },
];

impl Chip for Pair {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = PAIR;
}

fn soc() -> Soc<Pair> {
    let recorder = |base| Recorder {
        base,
        ..Recorder::default()
    };
    Soc::new(Pair {
        low: recorder(LOW),
        high: recorder(HIGH),
    })
}

fn pair(soc: &Soc<Pair>) -> &Pair {
    soc.state()
}

fn access(offset: u32, width: Width) -> Access {
    Access::new(offset, width, AT)
}

/// Invariants `description-sorted` and `even-ends` of the test chips, the pair and the whole address space.
#[test]
fn the_test_chips_descriptions_are_sorted_and_their_ends_are_even() {
    let sorted = PAIR.windows(2).all(|w| w[0].base + w[0].size <= w[1].base);
    assert!(sorted);
    assert!(EVERYWHERE[0].base + EVERYWHERE[0].size <= EVERYWHERE[1].base);
    let windows = PAIR.iter().map(|t| (t.base, t.size));
    for (base, size) in windows.chain(EVERYWHERE.iter().map(|t| (t.base, t.size))) {
        assert_eq!((base % 4, size % 4), (0, 0));
    }
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(
    each_access_takes_its_route_to_its_half = EVERYWHERE,
    each_access_takes_its_route_on_the_pair = PAIR,
);

/// An unaligned word across the end of the low window and the start of the high one: each piece reaches its own
/// target, in order, and the value is their bytes, little-endian.
#[test]
fn each_piece_is_routed_alone_to_its_own_target() {
    let mut soc = soc();
    let across = Pieces::split(HIGH - 1, Width::W32);
    assert_eq!(soc.read(across, AT), Ok(0x1211_100F));
    assert_eq!(pair(&soc).low.seen, [Seen::Read(access(0xF, Width::W8))]);
    let high = [
        Seen::Read(access(0, Width::W16)),
        Seen::Read(access(2, Width::W8)),
    ];
    assert_eq!(pair(&soc).high.seen, high);
    let mut soc = self::soc();
    assert_eq!(soc.write(across, 0x4433_2211, AT), Ok(()));
    assert_eq!(
        pair(&soc).low.seen,
        [Seen::Write(access(0xF, Width::W8), 0x11)]
    );
    let high = [
        Seen::Write(access(0, Width::W16), 0x3322),
        Seen::Write(access(2, Width::W8), 0x44),
    ];
    assert_eq!(pair(&soc).high.seen, high);
}

/// A piece no window holds after one that a target took: the access stops there with a bus fault at its own address,
/// the piece before it written, and nothing after it.
#[test]
fn a_later_piece_s_bus_fault_leaves_the_earlier_pieces_taken() {
    let mut soc = soc();
    let past = Pieces::split(HIGH + 0xF, Width::W16);
    let fault = |access| Fault {
        kind: FaultKind::Bus,
        addr: HIGH + 0xF,
        access,
    };
    assert_eq!(soc.write(past, 0xBBAA, AT), Err(fault(AccessKind::Write)));
    assert_eq!(soc.read(past, AT), Err(fault(AccessKind::Read)));
    assert_eq!(
        pair(&soc).high.seen,
        [
            Seen::Write(access(0xF, Width::W8), 0xAA),
            Seen::Read(access(0xF, Width::W8))
        ]
    );
}

/// A target's bus fault at the second of three pieces stops the access: the first taken, the third never.
#[test]
fn a_target_s_bus_fault_stops_the_access() {
    let mut soc = soc();
    soc.state_mut().low.faults_at = Some(4);
    let word = Pieces::split(LOW + 3, Width::W32);
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: LOW + 3,
        access: AccessKind::Write,
    };
    assert_eq!(soc.write(word, 0x4433_2211, AT), Err(fault));
    let seen = [
        Seen::Write(access(3, Width::W8), 0x11),
        Seen::Write(access(4, Width::W16), 0x3322),
    ];
    assert_eq!(pair(&soc).low.seen, seen);
}

/// The core's fault after a piece: the piece taken, then the fault at the access's address; refused, no target sees
/// the access.
#[test]
fn the_core_s_fault_stops_the_access_after_the_pieces_before_it() {
    let mut soc = soc();
    let stopped = Pieces::split(HIGH - 2, Width::W32).until(FaultKind::Unaligned, |a| a >= HIGH);
    let fault = |access| Fault {
        kind: FaultKind::Unaligned,
        addr: HIGH - 2,
        access,
    };
    assert_eq!(soc.read(stopped, AT), Err(fault(AccessKind::Read)));
    assert_eq!(
        soc.write(stopped, 0x4433_2211, AT),
        Err(fault(AccessKind::Write))
    );
    let seen = [
        Seen::Read(access(0xE, Width::W16)),
        Seen::Write(access(0xE, Width::W16), 0x2211),
    ];
    assert_eq!(pair(&soc).low.seen, seen);
    assert_eq!(pair(&soc).high.seen, []);
    let mut soc = self::soc();
    let refused = Pieces::refused(LOW + 1, FaultKind::Unaligned);
    let unaligned = Fault {
        kind: FaultKind::Unaligned,
        addr: LOW + 1,
        access: AccessKind::Read,
    };
    assert_eq!(soc.read(refused, AT), Err(unaligned));
    let write = Fault {
        access: AccessKind::Write,
        ..unaligned
    };
    assert_eq!(soc.write(refused, 0, AT), Err(write));
    assert_eq!(soc, self::soc());
}

/// A read assembles its pieces' bytes little-endian, each without what it answers above its width, at the access's
/// instant; a write gives each piece its bytes of the value.
#[test]
fn the_value_is_the_pieces_bytes_little_endian() {
    let mut soc = soc();
    assert_eq!(
        soc.read(Pieces::split(LOW + 1, Width::W32), AT),
        Ok(0x0403_0201)
    );
    assert_eq!(soc.read(Pieces::split(LOW + 6, Width::W16), AT), Ok(0x0706));
    assert_eq!(soc.read(Pieces::split(LOW + 5, Width::W8), AT), Ok(0x05));
    assert_eq!(
        soc.write(Pieces::split(LOW + 2, Width::W32), 0x4433_2211, AT),
        Ok(())
    );
    let seen = &pair(&soc).low.seen;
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
fn a_value_above_the_width_of_a_piece_is_masked() {
    for (width, read, written) in [
        (Width::W8, 0x04, 0xD4),
        (Width::W16, 0x0504, 0xC3D4),
        (Width::W32, 0x0706_0504, 0xA1B2_C3D4),
    ] {
        let mut soc = soc();
        let pieces = Pieces::split(LOW + 4, width);
        assert_eq!(soc.read(pieces, AT), Ok(read), "{width:?}");
        assert_eq!(soc.write(pieces, 0xA1B2_C3D4, AT), Ok(()), "{width:?}");
        let seen = [
            Seen::Read(access(4, width)),
            Seen::Write(access(4, width), written),
        ];
        assert_eq!(pair(&soc).low.seen, seen, "{width:?}");
    }
}

/// The piece of `width` at `addr`.
fn aligned(addr: u32, width: Width) -> Piece {
    Piece::new(addr, width).unwrap()
}

/// Each width at each offset from a word boundary, at the start, in, and at the end of the address space: a piece where
/// the offset is a multiple of the width, none elsewhere.
#[test]
fn a_piece_is_naturally_aligned() {
    for base in [0, 0x2000_0100, 0xFFFF_FFFC] {
        for (width, offsets) in [
            (Width::W8, &[0, 1, 2, 3][..]),
            (Width::W16, &[0, 2]),
            (Width::W32, &[0]),
        ] {
            for offset in 0..4 {
                let piece = Piece::new(base + offset, width);
                let label = format!("{base:#x} {offset} {width:?}");
                assert_eq!(piece.is_some(), offsets.contains(&offset), "{label}");
            }
        }
    }
    assert_eq!(aligned(4, Width::W32), aligned(4, Width::W32));
    assert_ne!(aligned(4, Width::W32), aligned(8, Width::W32));
    assert_ne!(aligned(4, Width::W32), aligned(4, Width::W16));
}

/// A piece at the start of the first window, at its end, at the start of the one after it, and at that one's end: each
/// reaches its target, a read without what the target answers above the width, a write without the value's bits above
/// it.
#[test]
fn a_piece_reaches_the_window_that_holds_it() {
    for (addr, width, offset, read, written) in [
        (LOW, Width::W32, 0x0, 0x0302_0100, 0xA1B2_C3D4),
        (HIGH - 1, Width::W8, 0xF, 0x0F, 0xD4),
        (HIGH, Width::W16, 0x0, 0x1110, 0xC3D4),
        (HIGH + 0xE, Width::W16, 0xE, 0x1F1E, 0xC3D4),
        (HIGH + 0xC, Width::W32, 0xC, 0x1F1E_1D1C, 0xA1B2_C3D4),
    ] {
        let mut soc = soc();
        let piece = aligned(addr, width);
        assert_eq!(soc.read_piece(piece, || AT), Ok(read), "{addr:#x}");
        assert_eq!(
            soc.write_piece(piece, 0xA1B2_C3D4, || AT),
            Ok(Written::Same)
        );
        let seen = [
            Seen::Read(access(offset, width)),
            Seen::Write(access(offset, width), written),
        ];
        let (low, high) = (&pair(&soc).low.seen, &pair(&soc).high.seen);
        let (here, there) = if addr < HIGH {
            (low, high)
        } else {
            (high, low)
        };
        assert_eq!(here[..], seen, "{addr:#x}");
        assert_eq!(there[..], [], "{addr:#x}");
    }
}

/// A piece before the first window, past the last, and at the last address of all: a bus fault no target sees.
#[test]
fn a_piece_no_window_holds_is_a_bus_fault() {
    let mut soc = soc();
    for (addr, width) in [
        (LOW - 1, Width::W8),
        (LOW - 4, Width::W32),
        (HIGH + 0x10, Width::W8),
        (HIGH + 0x10, Width::W32),
        (0, Width::W32),
        (u32::MAX, Width::W8),
    ] {
        let piece = aligned(addr, width);
        assert_eq!(soc.read_piece(piece, || AT), Err(BusFault::new()));
        assert_eq!(soc.write_piece(piece, 0, || AT), Err(BusFault::new()));
    }
    assert_eq!(soc, self::soc());
}

/// A target's bus fault is the piece's.
#[test]
fn a_piece_s_target_s_bus_fault_is_the_piece_s() {
    let mut soc = soc();
    soc.state_mut().low.faults_at = Some(4);
    let piece = aligned(LOW + 4, Width::W16);
    assert_eq!(soc.read_piece(piece, || AT), Err(BusFault::new()));
    assert_eq!(soc.write_piece(piece, 1, || AT), Err(BusFault::new()));
    let seen = [
        Seen::Read(access(4, Width::W16)),
        Seen::Write(access(4, Width::W16), 1),
    ];
    assert_eq!(pair(&soc).low.seen, seen);
}

/// Executable RAM of 8 bytes, zero.
const CODE: &[Target<Ram>] = &[Target {
    base: 0x100,
    size: 8,
    peek: Some(Ram::peek),
    read: Ram::read,
    write: Ram::write,
}];

/// The chip of the code's RAM.
struct CodeRam;

impl Chip for CodeRam {
    type State = Ram;
    const TARGETS: &'static [Target<Ram>] = CODE;
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_route_to_the_code = CODE);

/// Invariants `description-sorted` and `even-ends` of the code's RAM: one window, its ends and its bytes even.
#[test]
fn the_code_s_window_has_even_ends() {
    assert_eq!((CODE.len(), CODE[0].base % 4, CODE[0].size), (1, 0, 8));
}

/// A piece written over a marked halfword gives the chip another key only where it changes a byte of it.
#[test]
fn a_piece_written_over_a_mark_changes_the_key_for_a_changed_byte() {
    for (addr, width, value, changes) in [
        (0x102, Width::W8, 0, false),
        (0x102, Width::W16, 0xFFFF_0000, false),
        (0x100, Width::W32, 0, false),
        (0x100, Width::W16, 1, false),
        (0x104, Width::W32, 1, false),
        (0x102, Width::W8, 1, true),
        (0x103, Width::W8, 1, true),
        (0x102, Width::W16, 0x100, true),
        (0x100, Width::W32, 0x1_0000, true),
    ] {
        let mut soc = Soc::<CodeRam>::new(Ram::new(vec![0; 8]));
        soc.fetch(0x102, Width::W16).unwrap();
        let key = soc.code();
        let written = soc.write_piece(aligned(addr, width), value, || AT);
        assert_eq!(
            written.map(|_| ()),
            Ok(()),
            "{addr:#x} {width:?} {value:#x}"
        );
        let changed = soc.code() != key;
        assert_eq!(changed, changes, "{addr:#x} {width:?} {value:#x}");
        assert_eq!(soc.marked(0x102), !changes);
    }
}

//! The models and the chip (specs/planned/memory-access/models.md, helper.md): RAM and flash at each width and at their
//! ends, the public types of an access, the test chip's description, the route of each piece, the split on a recording
//! target, the fetch, the chip's state, and its clones and equality.

use sim::memory::{
    Access, AccessKind, BusFault, ExecutableMemory, Fault, FaultKind, Flash, MemoryMapped, Ram,
    ReadResponse, Soc, Target, Width, WriteResponse,
};
use sim::time::Instant;

/// The instant of the tests' accesses: any, as long as it reaches the target.
const AT: Instant = Instant::from_ps(7);

/// Eight bytes that say where they are: `0x11` at 0, `0x88` at 7.
const BYTES: [u8; 8] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];

fn access(offset: u32, width: Width) -> Access {
    Access::new(offset, width, AT)
}

/// The pieces of the access of `width` at `addr`, as the bus takes them.
fn split(addr: u32, width: Width) -> sim::memory::Pieces {
    sim::memory::Pieces::split(addr, width)
}

#[test]
fn ram_and_flash_read_each_width_little_endian_at_their_first_and_last_offset() {
    let mut ram = Ram::new(BYTES.to_vec());
    let mut flash = Flash::new(BYTES.to_vec());
    for (offset, width, value) in [
        (0, Width::W8, 0x11),
        (7, Width::W8, 0x88),
        (0, Width::W16, 0x2211),
        (6, Width::W16, 0x8877),
        (0, Width::W32, 0x4433_2211),
        (4, Width::W32, 0x8877_6655),
    ] {
        let read = Ok(ReadResponse::new(value));
        assert_eq!(ram.read(access(offset, width)), read, "{offset} {width:?}");
        assert_eq!(
            flash.read(access(offset, width)),
            read,
            "{offset} {width:?}"
        );
        assert_eq!(flash.peek(offset, width), Ok(value), "{offset} {width:?}");
    }
}

#[test]
fn an_access_past_the_bytes_of_ram_or_flash_is_a_bus_fault() {
    let mut ram = Ram::new(BYTES.to_vec());
    let mut flash = Flash::new(BYTES.to_vec());
    for (offset, width) in [
        (8, Width::W8),
        (7, Width::W16),
        (5, Width::W32),
        (8, Width::W32),
        (u32::MAX, Width::W8),
        (u32::MAX - 1, Width::W32),
    ] {
        let fault = Some(BusFault::new());
        let at = access(offset, width);
        assert_eq!(ram.read(at).err(), fault, "{offset} {width:?}");
        assert_eq!(ram.write(at, 0).err(), fault, "{offset} {width:?}");
        assert_eq!(flash.read(at).err(), fault, "{offset} {width:?}");
        assert_eq!(flash.write(at, 0).err(), fault, "{offset} {width:?}");
        assert_eq!(flash.peek(offset, width).err(), fault, "{offset} {width:?}");
    }
    assert_eq!((ram.bytes(), flash.bytes()), (&BYTES[..], &BYTES[..]));
}

#[test]
fn ram_writes_the_low_bytes_of_each_width_little_endian() {
    let mut ram = Ram::new(vec![0; 8]);
    let written = Ok(WriteResponse::new());
    assert_eq!(ram.write(access(0, Width::W32), 0x1234_5678), written);
    assert_eq!(ram.write(access(4, Width::W16), 0xABCD_EF01), written);
    assert_eq!(ram.write(access(7, Width::W8), 0x99), written);
    assert_eq!(ram.bytes(), [0x78, 0x56, 0x34, 0x12, 0x01, 0xEF, 0, 0x99]);
    ram.bytes_mut()[6] = 0x42;
    assert_eq!(
        ram.read(access(4, Width::W32)),
        Ok(ReadResponse::new(0x9942_EF01))
    );
}

/// Every width at its first and its last offset of 8 bytes: the value's low bytes, little-endian, and no other byte.
#[test]
fn ram_writes_each_width_at_its_first_and_last_offset() {
    for (offset, width, expected) in [
        (0, Width::W8, [0xD4, 0, 0, 0, 0, 0, 0, 0]),
        (7, Width::W8, [0, 0, 0, 0, 0, 0, 0, 0xD4]),
        (0, Width::W16, [0xD4, 0xC3, 0, 0, 0, 0, 0, 0]),
        (6, Width::W16, [0, 0, 0, 0, 0, 0, 0xD4, 0xC3]),
        (0, Width::W32, [0xD4, 0xC3, 0xB2, 0xA1, 0, 0, 0, 0]),
        (4, Width::W32, [0, 0, 0, 0, 0xD4, 0xC3, 0xB2, 0xA1]),
    ] {
        let mut ram = Ram::new(vec![0; 8]);
        let written = ram.write(access(offset, width), 0xA1B2_C3D4);
        assert_eq!(written, Ok(WriteResponse::new()), "{offset} {width:?}");
        assert_eq!(ram.bytes(), expected, "{offset} {width:?}");
    }
}

/// The offsets of each width in 6 bytes, which end inside a word, around its last one, and whether the bytes hold it.
const ENDS: [(u32, Width, bool); 8] = [
    (5, Width::W8, true),
    (6, Width::W8, false),
    (4, Width::W16, true),
    (5, Width::W16, false),
    (6, Width::W16, false),
    (2, Width::W32, true),
    (3, Width::W32, false),
    (4, Width::W32, false),
];

/// Past the RAM's bytes every answer is a bus fault, and no byte changes.
#[test]
fn ram_ends_at_its_last_byte() {
    for (offset, width, held) in ENDS {
        let mut ram = Ram::new(BYTES[..6].to_vec());
        let at = access(offset, width);
        let answers = [
            ram.read(at).is_ok(),
            ram.peek(offset, width).is_ok(),
            ram.write(at, 0).is_ok(),
        ];
        assert_eq!(answers, [held; 3], "{offset} {width:?}");
        assert_eq!(ram.bytes() == &BYTES[..6], !held, "{offset} {width:?}");
    }
}

/// Past the flash's bytes every answer is a bus fault.
#[test]
fn flash_ends_at_its_last_byte() {
    for (offset, width, held) in ENDS {
        let mut flash = Flash::new(BYTES[..6].to_vec());
        let at = access(offset, width);
        let answers = [
            flash.read(at).is_ok(),
            flash.peek(offset, width).is_ok(),
            flash.write(at, 0).is_ok(),
        ];
        assert_eq!(answers, [held; 3], "{offset} {width:?}");
    }
}

/// No bytes answer no access.
#[test]
fn a_ram_of_no_bytes_answers_none() {
    for width in [Width::W8, Width::W16, Width::W32] {
        let mut ram = Ram::new(Vec::new());
        assert_eq!(ram.read(access(0, width)), Err(BusFault::new()));
        assert_eq!(ram.write(access(0, width), 0), Err(BusFault::new()));
    }
}

/// A generic model of read-only memory: a write answers and leaves the bytes; what loads them is `bytes_mut`.
#[test]
fn a_write_to_flash_answers_and_keeps_its_bytes() {
    let mut flash = Flash::new(BYTES.to_vec());
    for (offset, width) in [(0, Width::W32), (6, Width::W16), (7, Width::W8)] {
        assert_eq!(
            flash.write(access(offset, width), 0),
            Ok(WriteResponse::new())
        );
    }
    assert_eq!(flash.bytes(), BYTES);
    flash.bytes_mut()[0] = 0xAA;
    assert_eq!(flash.peek(0, Width::W8), Ok(0xAA));
}

#[test]
fn an_access_gives_what_it_was_made_of_and_fits_two_registers() {
    let access = Access::new(0x10, Width::W16, Instant::from_ps(9));
    assert_eq!(
        (access.offset(), access.width(), access.instant()),
        (0x10, Width::W16, Instant::from_ps(9))
    );
    assert_eq!(size_of::<Access>(), 16);
    assert_eq!(size_of::<Result<ReadResponse, BusFault>>(), 8);
}

#[test]
fn a_response_and_a_bus_fault_are_values() {
    assert_eq!(ReadResponse::from(5), ReadResponse::new(5));
    assert_ne!(ReadResponse::new(5), ReadResponse::new(6));
    assert_eq!(WriteResponse::default(), WriteResponse::new());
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
    Read(Access),
    Write(Access, u32),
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

impl MemoryMapped for Recorder {
    fn read(&mut self, access: Access) -> Result<ReadResponse, BusFault> {
        self.seen.push(Seen::Read(access));
        let bytes = 0..access.width().bytes();
        let value = bytes.fold(0, |value, k| {
            value | (0xA0 + access.offset() + k) << (8 * k)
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

/// The test chip's state: a flash at 0x100, a RAM right after it at 0x108, and a recording target at 0x200.
#[derive(Clone, Debug, PartialEq)]
struct Board {
    flash: Flash,
    ram: Ram,
    recorder: Recorder,
}

const FLASH: u32 = 0x100;
const RAM: u32 = 0x108;
const RECORDER: u32 = 0x200;

/// The test chip's description: the flash executable, the RAM and the recorder not.
const BOARD: &[Target<Board>] = &[
    Target {
        base: FLASH,
        size: 8,
        peek: Some(|b, offset, width| b.flash.peek(offset, width)),
        read: |b, access| b.flash.read(access),
        write: |b, access, value| b.flash.write(access, value),
    },
    Target {
        base: RAM,
        size: 8,
        peek: None,
        read: |b, access| b.ram.read(access),
        write: |b, access, value| b.ram.write(access, value),
    },
    Target {
        base: RECORDER,
        size: 0x10,
        peek: None,
        read: |b, access| b.recorder.read(access),
        write: |b, access, value| b.recorder.write(access, value),
    },
];

fn board() -> Board {
    Board {
        flash: Flash::new(BYTES.to_vec()),
        ram: Ram::new(vec![0; 8]),
        recorder: Recorder::default(),
    }
}

fn soc() -> Soc {
    Soc::new(BOARD, board())
}

/// The recorder's log.
fn seen(soc: &Soc) -> &[Seen] {
    &soc.state::<Board>().unwrap().recorder.seen
}

fn fault(kind: FaultKind, addr: u32, access: AccessKind) -> Fault {
    Fault { kind, addr, access }
}

/// Whether the windows of `targets` are sorted by base and don't overlap (invariant `description-sorted`).
fn sorted<S>(targets: &[Target<S>]) -> bool {
    targets
        .windows(2)
        .all(|w| u64::from(w[0].base) + u64::from(w[0].size) <= u64::from(w[1].base))
}

/// Whether every window of `targets` has a base and a size that are multiples of 4 (invariant `even-ends`).
fn even<S>(targets: &[Target<S>]) -> bool {
    targets
        .iter()
        .all(|t| t.base.is_multiple_of(4) && t.size.is_multiple_of(4))
}

/// Invariants `description-sorted` and `even-ends` of the test chips: their windows, and the lengths of their RAMs and
/// flashes.
#[test]
fn the_test_socs_descriptions_are_sorted_and_their_ends_even() {
    assert!(sorted(BOARD) && even(BOARD));
    let board = board();
    assert_eq!(
        [board.flash.bytes().len(), board.ram.bytes().len()].map(|n| n % 2),
        [0, 0]
    );
    assert!(sorted(TOP) && even(TOP) && even(TOP_FLASH) && even(LONG_WINDOW));
    assert_eq!(top().bytes().len() % 2, 0);
    // The checks themselves: windows that overlap, or that aren't in order, aren't sorted; an odd end isn't even.
    assert!(!sorted(&[BOARD[1], BOARD[0]]));
    let overlapping = Target {
        base: RAM - 1,
        ..BOARD[1]
    };
    assert!(!sorted(&[BOARD[0], overlapping]));
    assert!(!even(&[overlapping]));
    assert!(!even(&[Target {
        size: 7,
        ..BOARD[1]
    }]));
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(
    each_access_takes_its_route_on_the_board = BOARD,
    each_access_takes_its_route_to_the_top = TOP,
    each_access_takes_its_route_to_the_top_flash = TOP_FLASH,
    each_access_takes_its_route_to_the_long_window = LONG_WINDOW,
);

/// The route: the first and the last byte of each window.
#[test]
fn the_route_finds_each_window_from_its_first_to_its_last_byte() {
    let mut soc = soc();
    for (addr, value) in [
        (FLASH, 0x11),
        (FLASH + 7, 0x88),
        (RAM, 0),
        (RAM + 7, 0),
        (RECORDER, 0xA0),
        (RECORDER + 0xF, 0xAF),
    ] {
        assert_eq!(soc.read(split(addr, Width::W8), AT), Ok(value), "{addr:#x}");
    }
    assert_eq!(
        seen(&soc),
        [
            Seen::Read(access(0, Width::W8)),
            Seen::Read(access(0xF, Width::W8))
        ]
    );
}

/// The route's misses: below, between, and above the windows, and past a window's end, each a bus fault; a piece
/// before the one no window holds reaches its target.
#[test]
fn a_piece_no_window_holds_is_a_bus_fault() {
    let mut soc = soc();
    let read = |soc: &mut Soc, addr, width| soc.read(split(addr, width), AT);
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
            read(&mut soc, addr, width),
            Err(fault(FaultKind::Bus, addr, AccessKind::Read)),
            "{addr:#x} {width:?}"
        );
        assert_eq!(
            soc.write(split(addr, width), 0, AT),
            Err(fault(FaultKind::Bus, addr, AccessKind::Write)),
            "{addr:#x} {width:?}"
        );
    }
    // The first piece of the last case, the recorder's, before its second past the window's end.
    assert_eq!(
        seen(&soc),
        [
            Seen::Read(access(0xE, Width::W16)),
            Seen::Write(access(0xE, Width::W16), 0)
        ]
    );
    soc.state_mut::<Board>().unwrap().recorder.seen.clear();
    assert_eq!(soc, self::soc());
}

/// An access across two adjacent windows, the flash's and the RAM's: each piece reaches its own target, and the read
/// answers their bytes.
#[test]
fn an_access_across_two_adjacent_windows_reaches_both() {
    let mut soc = soc();
    soc.state_mut::<Board>().unwrap().ram.bytes_mut()[..2].copy_from_slice(&[0xAA, 0xBB]);
    assert_eq!(soc.read(split(FLASH + 6, Width::W32), AT), Ok(0xBBAA_8877));
    assert_eq!(soc.read(split(FLASH + 7, Width::W16), AT), Ok(0xAA88));
    assert_eq!(soc.write(split(FLASH + 7, Width::W16), 0x1122, AT), Ok(()));
    let board = soc.state::<Board>().unwrap();
    assert_eq!(
        (board.flash.bytes(), board.ram.bytes()[0]),
        (&BYTES[..], 0x11)
    );
}

/// A RAM at the top of the address space: a window may end at 4 GiB, and nothing passes it.
const TOP: &[Target<Ram>] = &[Target {
    base: 0xFFFF_FFFC,
    size: 4,
    peek: None,
    read: Ram::read,
    write: Ram::write,
}];

fn top() -> Ram {
    Ram::new(vec![1, 2, 3, 4])
}

#[test]
fn a_window_ends_at_4_gib_at_most() {
    let mut soc = Soc::new(TOP, top());
    let read = |soc: &mut Soc, addr, width| soc.read(split(addr, width), AT);
    assert_eq!(read(&mut soc, 0xFFFF_FFFC, Width::W32), Ok(0x0403_0201));
    assert_eq!(read(&mut soc, 0xFFFF_FFFF, Width::W8), Ok(4));
    assert_eq!(
        read(&mut soc, 0xFFFF_FFFE, Width::W32),
        Err(fault(FaultKind::Bus, 0xFFFF_FFFE, AccessKind::Read))
    );
}

/// Reads and writes through the chip are little-endian by width, an unaligned one in its pieces.
#[test]
fn reads_and_writes_through_the_soc_are_little_endian_by_width() {
    let mut soc = soc();
    soc.write(split(RAM, Width::W32), 0x1234_5678, AT).unwrap();
    soc.write(split(RAM + 4, Width::W16), 0xABCD_EF01, AT)
        .unwrap();
    soc.write(split(RAM + 7, Width::W8), 0x99, AT).unwrap();
    let read = |soc: &mut Soc, addr, width| soc.read(split(addr, width), AT);
    assert_eq!(read(&mut soc, RAM, Width::W8), Ok(0x78));
    assert_eq!(read(&mut soc, RAM, Width::W32), Ok(0x1234_5678));
    assert_eq!(read(&mut soc, RAM + 4, Width::W32), Ok(0x9900_EF01));
    soc.write(split(RAM + 1, Width::W16), 0xBEEF, AT).unwrap();
    assert_eq!(read(&mut soc, RAM, Width::W32), Ok(0x12BE_EF78));
    assert_eq!(read(&mut soc, FLASH + 1, Width::W32), Ok(0x5544_3322));
    assert_eq!(read(&mut soc, FLASH + 2, Width::W16), Ok(0x4433));
}

/// A write to the flash is the model's: it answers, so the access doesn't fault, and the bytes stay.
#[test]
fn a_write_to_the_flash_through_the_soc_is_ignored() {
    let mut soc = soc();
    assert_eq!(soc.write(split(FLASH, Width::W32), 0, AT), Ok(()));
    assert_eq!(soc.write(split(FLASH + 7, Width::W8), 0, AT), Ok(()));
    assert_eq!(soc, self::soc());
}

/// The pieces of an access to the recorder: their offsets and widths.
type Pieces = &'static [(u32, Width)];

/// Each case of each width: an aligned access is one piece, an unaligned one its largest naturally aligned pieces in
/// ascending address order.
const CASES: [(u32, Width, Pieces); 9] = [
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

/// A read sees offsets, never addresses, and only aligned pieces, each at the access's instant; its value is the
/// pieces' bytes, little-endian, without what a piece answers above its width.
#[test]
fn an_unaligned_read_is_split_into_aligned_pieces() {
    for (offset, width, pieces) in CASES {
        let mut soc = soc();
        let value = soc.read(split(RECORDER + offset, width), AT);
        let bytes = 0..width.bytes();
        let expected = bytes.fold(0, |value, k| value | (0xA0 + offset + k) << (8 * k));
        assert_eq!(value, Ok(expected), "{offset} {width:?}");
        let reads: Vec<Seen> = pieces
            .iter()
            .map(|&(at, w)| Seen::Read(access(at, w)))
            .collect();
        assert_eq!(seen(&soc), reads, "{offset} {width:?}");
    }
}

/// A write gives each piece its bytes of the value, and nothing above its width.
#[test]
fn an_unaligned_write_is_split_into_aligned_pieces() {
    for (offset, width, pieces) in CASES {
        let mut soc = soc();
        let value = 0x4433_2211;
        assert_eq!(
            soc.write(split(RECORDER + offset, width), value, AT),
            Ok(()),
            "{offset} {width:?}"
        );
        let writes: Vec<Seen> = pieces
            .iter()
            .map(|&(at, w)| {
                let shifted = value >> (8 * (at - offset));
                let mask = u32::MAX >> (32 - 8 * w.bytes());
                Seen::Write(access(at, w), shifted & mask)
            })
            .collect();
        assert_eq!(seen(&soc), writes, "{offset} {width:?}");
    }
}

/// A store with a piece outside its target writes the pieces before it, then faults, as the architecture's byte by
/// byte access does [DDI0553 rB.z §E2.1.302 p.2046 lines 39-43]: the RAM's last two bytes and the recorder's pieces
/// below its end are written.
#[test]
fn a_store_with_a_piece_outside_its_target_writes_the_pieces_before_it() {
    let mut soc = soc();
    for addr in [RAM + 6, RAM + 7, RECORDER + 0xD, RECORDER + 0xF] {
        assert_eq!(
            soc.write(split(addr, Width::W32), u32::MAX, AT),
            Err(fault(FaultKind::Bus, addr, AccessKind::Write)),
            "{addr:#x}"
        );
    }
    let board = soc.state::<Board>().unwrap();
    assert_eq!(board.ram.bytes(), [0, 0, 0, 0, 0, 0, 0xFF, 0xFF]);
    assert_eq!(
        seen(&soc),
        [
            Seen::Write(access(0xD, Width::W8), 0xFF),
            Seen::Write(access(0xE, Width::W16), 0xFFFF),
            Seen::Write(access(0xF, Width::W8), 0xFF),
        ]
    );
}

/// A target's own fault is a bus fault at the access's address; a piece written before it stays written.
#[test]
fn a_target_s_fault_after_a_written_piece_leaves_that_piece() {
    let mut soc = soc();
    soc.state_mut::<Board>().unwrap().recorder.faults_at = Some(4);
    assert_eq!(
        soc.write(split(RECORDER + 3, Width::W32), 0x4433_2211, AT),
        Err(fault(FaultKind::Bus, RECORDER + 3, AccessKind::Write))
    );
    assert_eq!(
        soc.read(split(RECORDER + 2, Width::W32), AT),
        Err(fault(FaultKind::Bus, RECORDER + 2, AccessKind::Read))
    );
    assert_eq!(
        seen(&soc),
        [
            Seen::Write(access(3, Width::W8), 0x11),
            Seen::Write(access(4, Width::W16), 0x3322),
            Seen::Read(access(2, Width::W16)),
            Seen::Read(access(4, Width::W16)),
        ]
    );
}

/// The fetch peeks: the flash's bytes; a target without `peek` is not executable; a miss, or a fetch across two
/// windows, a bus fault. No fetch reaches a target's `read`.
#[test]
fn a_fetch_peeks_executable_memory() {
    let soc = soc();
    assert_eq!(soc.peek(FLASH + 4, Width::W32), Ok(0x8877_6655));
    assert_eq!(soc.peek(FLASH + 2, Width::W16), Ok(0x4433));
    for (addr, width, kind) in [
        (RAM, Width::W16, FaultKind::Bus),
        (RECORDER, Width::W8, FaultKind::Bus),
        (0x50, Width::W32, FaultKind::Bus),
        (FLASH + 6, Width::W32, FaultKind::Bus),
    ] {
        assert_eq!(
            soc.peek(addr, width),
            Err(fault(kind, addr, AccessKind::Fetch)),
            "{addr:#x}"
        );
    }
    assert_eq!(seen(&soc), [] as [Seen; 0]);
}

/// A chip's state is its own type's: another type's is none.
#[test]
fn the_state_is_reached_by_its_type_only() {
    let mut soc = soc();
    assert_eq!(soc.state::<Board>(), Some(&board()));
    assert_eq!(soc.state::<Ram>(), None);
    assert_eq!(soc.state_mut::<Ram>(), None);
    soc.state_mut::<Board>().unwrap().ram.bytes_mut()[0] = 5;
    assert_eq!(soc.read(split(RAM, Width::W8), AT), Ok(5));
}

/// A clone is equal and independent; two chips of one description with other states differ, and so do two of one
/// window with states of other types.
#[test]
fn a_clone_is_equal_and_independent() {
    let mut soc = soc();
    let clone = soc.clone();
    assert_eq!(clone, soc);
    soc.write(split(RAM, Width::W8), 1, AT).unwrap();
    assert_ne!(clone, soc);
    assert_eq!(clone.state::<Board>().unwrap().ram.bytes(), [0; 8]);
    let mut other = board();
    other.recorder.faults_at = Some(0);
    assert_ne!(Soc::new(BOARD, other), self::soc());
    assert_ne!(Soc::new(TOP, top()), self::soc());
    let flash = Soc::new(TOP_FLASH, Flash::new(vec![1, 2, 3, 4]));
    assert_ne!(Soc::new(TOP, top()), flash);
    assert!(format!("{soc:?}").contains("recorder"));
}

/// [`TOP`]'s window with a flash for its state.
const TOP_FLASH: &[Target<Flash>] = &[Target {
    base: 0xFFFF_FFFC,
    size: 4,
    peek: None,
    read: Flash::read,
    write: Flash::write,
}];

/// A window of 8 bytes over a flash of 4: the fetch past the flash's bytes reaches its `peek`, whose bus fault is the
/// fetch's.
const LONG_WINDOW: &[Target<Flash>] = &[Target {
    base: 0x100,
    size: 8,
    peek: Some(Flash::peek),
    read: Flash::read,
    write: Flash::write,
}];

#[test]
fn a_peek_s_bus_fault_is_the_fetch_s() {
    let soc = Soc::new(LONG_WINDOW, Flash::new(vec![1, 2, 3, 4]));
    assert_eq!(soc.peek(0x102, Width::W16), Ok(0x0403));
    assert_eq!(
        soc.peek(0x104, Width::W16),
        Err(fault(FaultKind::Bus, 0x104, AccessKind::Fetch))
    );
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
    assert_eq!((copy.base, copy.size), (target.base, target.size));
    let (mut ours, mut theirs) = (board(), board());
    let at = access(4, Width::W32);
    assert_eq!((copy.read)(&mut ours, at), (target.read)(&mut theirs, at));
    assert_eq!(
        (copy.peek.unwrap())(&ours, 0, Width::W16),
        (target.peek.unwrap())(&theirs, 0, Width::W16)
    );
}

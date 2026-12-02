//! The models and the chip (specs/planned/memory-access/models.md): RAM and flash at each width and at their ends, the
//! public types of an access, the test chip's description, the route, the path's alignment and split on a recording
//! target, the fetch, the chip's state, its clones and equality, and the inline seam.

use sim::RegionAccess;
use sim::memory::{
    Access, AccessKind, Align, BusFault, Code, ExecutableMemory, Fault, FaultKind, Flash, Inline,
    MemoryMapped, Ram, ReadResponse, Soc, Target, Width, WriteResponse,
};
use sim::time::Instant;

/// The instant of the tests' accesses: any, as long as it reaches the target.
const AT: Instant = Instant::from_ps(7);

/// Eight bytes that say where they are: `0x11` at 0, `0x88` at 7.
const BYTES: [u8; 8] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];

fn access(offset: u32, width: Width) -> Access {
    Access::new(offset, width, AT)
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

/// The test chip's description: the flash executable and inline, the RAM inline, the recorder neither.
const BOARD: &[Target<Board>] = &[
    Target {
        base: FLASH,
        size: 8,
        peek: Some(|b, offset, width| b.flash.peek(offset, width)),
        read: |b, access| b.flash.read(access),
        write: |b, access, value| b.flash.write(access, value),
        inline: Some(Inline {
            access: RegionAccess::ReadOnly,
            bytes: |b| b.flash.bytes_mut(),
        }),
    },
    Target {
        base: RAM,
        size: 8,
        peek: None,
        read: |b, access| b.ram.read(access),
        write: |b, access, value| b.ram.write(access, value),
        inline: Some(Inline {
            access: RegionAccess::ReadWrite,
            bytes: |b| b.ram.bytes_mut(),
        }),
    },
    Target {
        base: RECORDER,
        size: 0x10,
        peek: None,
        read: |b, access| b.recorder.read(access),
        write: |b, access, value| b.recorder.write(access, value),
        inline: None,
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

/// Invariants `description-sorted` and `window-is-bytes` of the test chip.
#[test]
fn the_test_soc_s_description_is_sorted_and_its_windows_are_its_models_bytes() {
    assert!(sorted(BOARD));
    let board = board();
    assert_eq!(BOARD[0].size as usize, board.flash.bytes().len());
    assert_eq!(BOARD[1].size as usize, board.ram.bytes().len());
    assert!(sorted(TOP));
    assert_eq!(TOP[0].size as usize, top().bytes().len());
    // The check itself: windows that overlap, or that aren't in order, aren't sorted.
    assert!(!sorted(&[BOARD[1], BOARD[0]]));
    let overlapping = Target {
        base: RAM - 1,
        ..BOARD[1]
    };
    assert!(!sorted(&[BOARD[0], overlapping]));
}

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
        assert_eq!(
            soc.read(addr, Width::W8, Align::Any, AT),
            Ok(value),
            "{addr:#x}"
        );
    }
    assert_eq!(
        seen(&soc),
        [
            Seen::Read(access(0, Width::W8)),
            Seen::Read(access(0xF, Width::W8))
        ]
    );
}

/// The route's misses: below, between, and above the windows, past a window's end, and across two adjacent windows,
/// each a bus fault that reaches no target.
#[test]
fn an_access_no_window_holds_whole_is_a_bus_fault() {
    let mut soc = soc();
    let read = |soc: &mut Soc, addr, width| soc.read(addr, width, Align::Any, AT);
    for (addr, width) in [
        (0, Width::W8),
        (FLASH - 1, Width::W8),
        (FLASH - 2, Width::W32),
        (RAM + 8, Width::W8),
        (RECORDER - 1, Width::W8),
        (RECORDER + 0x10, Width::W8),
        (u32::MAX, Width::W8),
        (FLASH + 6, Width::W32),
        (FLASH + 7, Width::W16),
        (RAM + 7, Width::W16),
        (RECORDER + 0xE, Width::W32),
    ] {
        assert_eq!(
            read(&mut soc, addr, width),
            Err(fault(FaultKind::Bus, addr, AccessKind::Read)),
            "{addr:#x} {width:?}"
        );
        assert_eq!(
            soc.write(addr, width, 0, Align::Any, AT),
            Err(fault(FaultKind::Bus, addr, AccessKind::Write)),
            "{addr:#x} {width:?}"
        );
    }
    assert_eq!(soc, self::soc());
}

/// A RAM at the top of the address space: a window may end at 4 GiB, and nothing passes it.
const TOP: &[Target<Ram>] = &[Target {
    base: 0xFFFF_FFFC,
    size: 4,
    peek: None,
    read: Ram::read,
    write: Ram::write,
    inline: None,
}];

fn top() -> Ram {
    Ram::new(vec![1, 2, 3, 4])
}

#[test]
fn a_window_ends_at_4_gib_at_most() {
    let mut soc = Soc::new(TOP, top());
    let read = |soc: &mut Soc, addr, width| soc.read(addr, width, Align::Any, AT);
    assert_eq!(read(&mut soc, 0xFFFF_FFFC, Width::W32), Ok(0x0403_0201));
    assert_eq!(read(&mut soc, 0xFFFF_FFFF, Width::W8), Ok(4));
    assert_eq!(
        read(&mut soc, 0xFFFF_FFFE, Width::W32),
        Err(fault(FaultKind::Bus, 0xFFFF_FFFE, AccessKind::Read))
    );
}

/// Reads and writes through the chip are little-endian by width; an unaligned one may cross no window's end.
#[test]
fn reads_and_writes_through_the_soc_are_little_endian_by_width() {
    let mut soc = soc();
    soc.write(RAM, Width::W32, 0x1234_5678, Align::Natural, AT)
        .unwrap();
    soc.write(RAM + 4, Width::W16, 0xABCD_EF01, Align::Natural, AT)
        .unwrap();
    soc.write(RAM + 7, Width::W8, 0x99, Align::Natural, AT)
        .unwrap();
    let read = |soc: &mut Soc, addr, width| soc.read(addr, width, Align::Any, AT);
    assert_eq!(read(&mut soc, RAM, Width::W8), Ok(0x78));
    assert_eq!(read(&mut soc, RAM, Width::W32), Ok(0x1234_5678));
    assert_eq!(read(&mut soc, RAM + 4, Width::W32), Ok(0x9900_EF01));
    soc.write(RAM + 1, Width::W16, 0xBEEF, Align::Any, AT)
        .unwrap();
    assert_eq!(read(&mut soc, RAM, Width::W32), Ok(0x12BE_EF78));
    assert_eq!(read(&mut soc, FLASH + 1, Width::W32), Ok(0x5544_3322));
    assert_eq!(read(&mut soc, FLASH + 2, Width::W16), Ok(0x4433));
}

/// A write to the flash is the model's: it answers, so the access doesn't fault, and the bytes stay.
#[test]
fn a_write_to_the_flash_through_the_soc_is_ignored() {
    let mut soc = soc();
    assert_eq!(soc.write(FLASH, Width::W32, 0, Align::Natural, AT), Ok(()));
    assert_eq!(soc.write(FLASH + 7, Width::W8, 0, Align::Any, AT), Ok(()));
    assert_eq!(soc, self::soc());
}

/// `Align::Natural` faults an unaligned access before the route: no target sees it, an unmapped one included.
#[test]
fn natural_alignment_faults_before_any_call() {
    let mut soc = soc();
    for (addr, width) in [
        (RECORDER + 1, Width::W16),
        (RECORDER + 2, Width::W32),
        (RECORDER + 3, Width::W32),
        (0x1001, Width::W16),
    ] {
        assert_eq!(
            soc.read(addr, width, Align::Natural, AT),
            Err(fault(FaultKind::Unaligned, addr, AccessKind::Read)),
            "{addr:#x}"
        );
        assert_eq!(
            soc.write(addr, width, 0, Align::Natural, AT),
            Err(fault(FaultKind::Unaligned, addr, AccessKind::Write)),
            "{addr:#x}"
        );
    }
    assert_eq!(seen(&soc), [] as [Seen; 0]);
    assert_eq!(
        soc.read(RECORDER + 1, Width::W8, Align::Natural, AT),
        Ok(0xA1)
    );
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
        let value = soc.read(RECORDER + offset, width, Align::Any, AT);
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
            soc.write(RECORDER + offset, width, value, Align::Any, AT),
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

/// A store with a piece outside the target faults before any call: the RAM keeps its bytes, the recorder sees
/// nothing.
#[test]
fn a_store_with_a_piece_outside_its_target_writes_nothing() {
    let mut soc = soc();
    for addr in [RAM + 6, RAM + 7, RECORDER + 0xD, RECORDER + 0xF] {
        assert_eq!(
            soc.write(addr, Width::W32, u32::MAX, Align::Any, AT),
            Err(fault(FaultKind::Bus, addr, AccessKind::Write)),
            "{addr:#x}"
        );
    }
    assert_eq!(soc, self::soc());
}

/// A target's own fault is a bus fault at the access's address; a piece written before it stays written.
#[test]
fn a_target_s_fault_after_a_written_piece_leaves_that_piece() {
    let mut soc = soc();
    soc.state_mut::<Board>().unwrap().recorder.faults_at = Some(4);
    assert_eq!(
        soc.write(RECORDER + 3, Width::W32, 0x4433_2211, Align::Any, AT),
        Err(fault(FaultKind::Bus, RECORDER + 3, AccessKind::Write))
    );
    assert_eq!(
        soc.read(RECORDER + 2, Width::W32, Align::Any, AT),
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
    assert_eq!(soc.fetch(FLASH + 4, Width::W32), Ok(0x8877_6655));
    assert_eq!(soc.fetch(FLASH + 2, Width::W16), Ok(0x4433));
    for (addr, width, kind) in [
        (RAM, Width::W16, FaultKind::NotExecutable),
        (RECORDER, Width::W8, FaultKind::NotExecutable),
        (0x50, Width::W32, FaultKind::Bus),
        (FLASH + 6, Width::W32, FaultKind::Bus),
    ] {
        assert_eq!(
            soc.fetch(addr, width),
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
    assert_eq!(soc.read(RAM, Width::W8, Align::Any, AT), Ok(5));
}

/// A clone is equal and independent; two chips of one description with other states differ, and so do two of one
/// window with states of other types.
#[test]
fn a_clone_is_equal_and_independent() {
    let mut soc = soc();
    let clone = soc.clone();
    assert_eq!(clone, soc);
    soc.write(RAM, Width::W8, 1, Align::Any, AT).unwrap();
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
    inline: None,
}];

/// The inline seam: each target with an `Inline`, in address order, with its base, its access, its bytes' host
/// address, and their length.
#[test]
fn the_host_regions_are_the_inline_targets_bytes() {
    let mut soc = soc();
    let regions: Vec<_> = soc.host_regions().collect();
    let board = soc.state::<Board>().unwrap();
    assert_eq!(
        regions,
        [
            (
                FLASH,
                RegionAccess::ReadOnly,
                8,
                board.flash.bytes().as_ptr().addr()
            ),
            (
                RAM,
                RegionAccess::ReadWrite,
                8,
                board.ram.bytes().as_ptr().addr()
            ),
        ]
    );
}

/// Windows of 16 bytes over models of 8 and of 32: the inline code trusts the length, so it is the smaller of the two.
const SHORT_AND_LONG: &[Target<(Ram, Ram)>] = &[
    Target {
        base: 0x1000,
        size: 0x10,
        peek: None,
        read: |s, access| s.0.read(access),
        write: |s, access, value| s.0.write(access, value),
        inline: Some(Inline {
            access: RegionAccess::ReadWrite,
            bytes: |s| s.0.bytes_mut(),
        }),
    },
    Target {
        base: 0x2000,
        size: 0x10,
        peek: None,
        read: |s, access| s.1.read(access),
        write: |s, access, value| s.1.write(access, value),
        inline: Some(Inline {
            access: RegionAccess::ReadWrite,
            bytes: |s| s.1.bytes_mut(),
        }),
    },
];

#[test]
fn an_inline_length_is_the_smaller_of_the_window_and_the_model() {
    let mut soc = Soc::new(
        SHORT_AND_LONG,
        (Ram::new(vec![0; 8]), Ram::new(vec![0; 0x20])),
    );
    let lengths: Vec<(u32, usize)> = soc
        .host_regions()
        .map(|(base, _, len, _)| (base, len))
        .collect();
    assert_eq!(lengths, [(0x1000, 8), (0x2000, 0x10)]);
}

/// A window of 8 bytes over a flash of 4: the fetch past the flash's bytes reaches its `peek`, whose bus fault is the
/// fetch's.
const LONG_WINDOW: &[Target<Flash>] = &[Target {
    base: 0x100,
    size: 8,
    peek: Some(Flash::peek),
    read: Flash::read,
    write: Flash::write,
    inline: None,
}];

#[test]
fn a_peek_s_bus_fault_is_the_fetch_s() {
    let soc = Soc::new(LONG_WINDOW, Flash::new(vec![1, 2, 3, 4]));
    assert_eq!(soc.fetch(0x102, Width::W16), Ok(0x0403));
    assert_eq!(
        soc.fetch(0x104, Width::W16),
        Err(fault(FaultKind::Bus, 0x104, AccessKind::Fetch))
    );
}

/// A clone of a target, and of its inline seam, is the same target: the same window, the same calls, the same bytes.
#[test]
#[expect(
    clippy::clone_on_copy,
    reason = "the test of `Clone` on the targets, which are also `Copy`"
)]
fn a_cloned_target_and_inline_seam_behave_as_the_original() {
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
    let inline = target.inline.unwrap();
    let seam = inline.clone();
    assert_eq!(seam.access, inline.access);
    assert_eq!((seam.bytes)(&mut ours), (inline.bytes)(&mut theirs));
}

/// A clone's host regions are the clone's bytes, not the original's; a model replaced through `state_mut` gives the
/// regions of its new bytes.
#[test]
fn a_clone_s_host_regions_are_its_own_bytes_and_a_replaced_model_s_are_its_new_ones() {
    let addrs = |soc: &mut Soc| -> Vec<usize> { soc.host_regions().map(|r| r.3).collect() };
    let mut soc = soc();
    let mut clone = soc.clone();
    let board = clone.state::<Board>().unwrap();
    let own = vec![
        board.flash.bytes().as_ptr().addr(),
        board.ram.bytes().as_ptr().addr(),
    ];
    assert_eq!(addrs(&mut clone), own);
    assert_ne!(addrs(&mut clone), addrs(&mut soc));
    clone.state_mut::<Board>().unwrap().ram = Ram::new(vec![0; 8]);
    let ram = clone.state::<Board>().unwrap().ram.bytes().as_ptr().addr();
    assert_eq!(addrs(&mut clone), [own[0], ram]);
}

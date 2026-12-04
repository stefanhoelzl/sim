//! Code in RAM (specs/planned/memory-access/code-in-ram.md): RAM's `peek`; the marks of the halfwords the translator
//! fetched, through the read-only seam `Soc::marked`; the writes that change the chip's code key and those that keep
//! it; and the key of a clone, of `state_mut`, and in equality.

use sim::memory::{
    Access, AccessKind, BusFault, Chip as ChipType, ExecutableMemory, Fault, FaultKind, Flash,
    MemoryMapped, Pieces, Ram, ReadResponse, Soc, Target, Width,
};
use sim::time::Instant;

/// The instant of the tests' accesses: any.
const AT: Instant = Instant::from_ps(3);

/// Eight bytes that say where they are: `0x11` at 0, `0x88` at 7.
const BYTES: [u8; 8] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];

/// The flash's window, executable.
const FLASH: u32 = 0x0;
/// The RAM's window, executable.
const RAM: u32 = 0x100;
/// The window of a RAM without `peek`.
const DATA: u32 = 0x200;

/// The test chip's state: a flash, a RAM, and a RAM that isn't executable, 8 bytes each.
#[derive(Clone, Debug, PartialEq)]
struct Chip {
    flash: Flash,
    ram: Ram,
    data: Ram,
}

const CHIP: &[Target<Chip>] = &[
    Target {
        base: FLASH,
        size: 8,
        peek: Some(|c, offset, width| c.flash.peek(offset, width)),
        read: |c, access| c.flash.read(access),
        write: |c, access, value| c.flash.write(access, value),
    },
    Target {
        base: RAM,
        size: 8,
        peek: Some(|c, offset, width| c.ram.peek(offset, width)),
        read: |c, access| c.ram.read(access),
        write: |c, access, value| c.ram.write(access, value),
    },
    Target {
        base: DATA,
        size: 8,
        peek: None,
        read: |c, access| c.data.read(access),
        write: |c, access, value| c.data.write(access, value),
    },
];

impl ChipType for Chip {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

/// The chip, each memory holding [`BYTES`].
fn chip() -> Soc<Chip> {
    let memory = || BYTES.to_vec();
    let state = Chip {
        flash: Flash::new(memory()),
        ram: Ram::new(memory()),
        data: Ram::new(memory()),
    };
    Soc::new(state)
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(
    each_access_takes_its_window_s_route = CHIP,
    each_access_takes_its_route_to_the_rom = ROM,
);

/// Writes `value` of `width` at `addr` and gives whether the chip's code key changed.
fn changes<C: ChipType>(soc: &mut Soc<C>, addr: u32, width: Width, value: u32) -> bool {
    let code = soc.code();
    soc.write(Pieces::split(addr, width), value, AT).unwrap();
    soc.code() != code
}

/// The addresses of the halfwords of a window of 8 bytes at `base` that are marked.
fn marked<C: ChipType>(soc: &Soc<C>, base: u32) -> Vec<u32> {
    (base..base + 8)
        .step_by(2)
        .filter(|&addr| soc.marked(addr))
        .collect()
}

#[test]
fn ram_s_peek_equals_its_read_at_each_width_at_its_first_and_last_offset() {
    let mut ram = Ram::new(BYTES.to_vec());
    for (offset, width, value) in [
        (0, Width::W8, 0x11),
        (7, Width::W8, 0x88),
        (0, Width::W16, 0x2211),
        (6, Width::W16, 0x8877),
        (0, Width::W32, 0x4433_2211),
        (4, Width::W32, 0x8877_6655),
    ] {
        assert_eq!(ram.peek(offset, width), Ok(value), "{offset} {width:?}");
        let read = ram.read(Access::new(offset, width, AT));
        assert_eq!(read, Ok(ReadResponse::new(value)), "{offset} {width:?}");
    }
    assert!(ram.peek(8, Width::W8).is_err());
    assert!(ram.peek(6, Width::W32).is_err());
}

/// The fetch marks each halfword it read, a byte its halfword; the peek reads the same and marks none.
#[test]
fn a_fetch_marks_the_halfwords_it_read_and_a_peek_none() {
    let mut soc = chip();
    assert_eq!(soc.peek(RAM + 4, Width::W32), Ok(0x8877_6655));
    assert_eq!(soc.peek(FLASH + 1, Width::W8), Ok(0x22));
    assert_eq!((marked(&soc, RAM), marked(&soc, FLASH)), (vec![], vec![]));
    assert_eq!(soc.fetch(RAM + 4, Width::W32), Ok(0x8877_6655));
    assert_eq!(soc.fetch(RAM + 1, Width::W8), Ok(0x22));
    assert_eq!(soc.fetch(FLASH + 2, Width::W16), Ok(0x4433));
    assert_eq!(marked(&soc, RAM), [RAM, RAM + 4, RAM + 6]);
    assert_eq!(marked(&soc, FLASH), [FLASH + 2]);
    // A halfword's either byte names it.
    assert!(soc.marked(RAM + 1) && soc.marked(FLASH + 3) && !soc.marked(FLASH + 1));
}

/// A fetch from a target without `peek`, outside every window, or past a model's bytes is a bus fault of a fetch, and
/// marks nothing; neither address is marked.
#[test]
fn a_fetch_that_reads_nothing_is_a_bus_fault_and_marks_nothing() {
    let mut soc = chip();
    let bus = |addr| {
        Err(Fault {
            kind: FaultKind::Bus,
            addr,
            access: AccessKind::Fetch,
        })
    };
    for (addr, width) in [
        (DATA, Width::W16),
        (0x80, Width::W16),
        (RAM + 6, Width::W32),
    ] {
        assert_eq!(soc.fetch(addr, width), bus(addr), "{addr:#x}");
        assert_eq!(soc.peek(addr, width), bus(addr), "{addr:#x}");
    }
    assert!(!soc.marked(DATA) && !soc.marked(0x80));
    assert_eq!(marked(&soc, RAM), [] as [u32; 0]);
}

/// A write to the halfwords beside a marked one, or to a target without `peek`, keeps the code key.
#[test]
fn a_write_beside_a_marked_halfword_keeps_the_key() {
    let mut soc = chip();
    soc.fetch(RAM + 2, Width::W16).unwrap();
    assert!(!changes(&mut soc, RAM + 1, Width::W8, 0));
    assert!(!changes(&mut soc, RAM + 4, Width::W16, 0));
    assert!(!changes(&mut soc, RAM, Width::W16, 0));
    assert!(!changes(&mut soc, DATA + 2, Width::W16, 0));
    assert_eq!(marked(&soc, RAM), [RAM + 2]);
}

/// A write over a mark that leaves its bytes keeps the code key and the mark.
#[test]
fn a_write_of_the_same_bytes_keeps_the_key() {
    let mut soc = chip();
    soc.fetch(RAM, Width::W32).unwrap();
    assert!(!changes(&mut soc, RAM, Width::W32, 0x4433_2211));
    assert!(!changes(&mut soc, RAM + 3, Width::W8, 0x44));
    assert_eq!(marked(&soc, RAM), [RAM, RAM + 2]);
}

/// A byte, a halfword, and a word over a mark that change its bytes change the code key, and so does each piece of an
/// unaligned word: its byte, its halfword, and its last byte, each over a mark alone.
#[test]
fn a_write_that_changes_a_marked_halfword_changes_the_key() {
    for (mark, addr, width) in [
        (RAM + 2, RAM + 3, Width::W8),
        (RAM + 2, RAM + 2, Width::W16),
        (RAM + 6, RAM + 4, Width::W32),
        (RAM, RAM + 1, Width::W32),
        (RAM + 2, RAM + 1, Width::W32),
        (RAM + 4, RAM + 1, Width::W32),
    ] {
        let mut soc = chip();
        soc.fetch(mark, Width::W16).unwrap();
        assert!(
            changes(&mut soc, addr, width, 0),
            "{mark:#x} {addr:#x} {width:?}"
        );
    }
}

/// The flash ignores a write: over a mark, it keeps its bytes, the key, and the mark.
#[test]
fn a_write_to_the_flash_over_a_mark_keeps_the_key() {
    let mut soc = chip();
    soc.fetch(FLASH, Width::W32).unwrap();
    assert!(!changes(&mut soc, FLASH, Width::W32, 0));
    assert_eq!(marked(&soc, FLASH), [FLASH, FLASH + 2]);
}

/// A change clears every mark of every target: a later write that changes a halfword marked before keeps the key; the
/// pieces after the change are written.
#[test]
fn a_change_clears_every_mark_and_every_flag() {
    let mut soc = chip();
    soc.fetch(FLASH, Width::W16).unwrap();
    soc.fetch(RAM, Width::W16).unwrap();
    soc.fetch(RAM + 4, Width::W16).unwrap();
    // An unaligned word over both marks of the RAM: its first byte changes the code, its other pieces are written.
    assert!(changes(&mut soc, RAM + 1, Width::W32, 0));
    assert_eq!((marked(&soc, RAM), marked(&soc, FLASH)), (vec![], vec![]));
    assert_eq!(soc.peek(RAM, Width::W32), Ok(0x0000_0011));
    assert_eq!(soc.peek(RAM + 4, Width::W16), Ok(0x6600));
    assert!(!changes(&mut soc, RAM + 4, Width::W16, 0x1234));
    assert!(!changes(&mut soc, RAM + 6, Width::W8, 0));
}

/// A clone and `state_mut` take a fresh key, a clone no mark and `state_mut` none left; equality ignores both.
#[test]
fn a_clone_and_state_mut_take_a_fresh_key_and_equality_ignores_it() {
    let mut soc = chip();
    soc.fetch(RAM, Width::W16).unwrap();
    let mut clone = soc.clone();
    assert_ne!(clone.code(), soc.code());
    assert_eq!(clone, soc);
    assert_eq!(
        (marked(&clone, RAM), marked(&soc, RAM)),
        (vec![], vec![RAM])
    );
    // The clone's write keeps its key: it has no mark.
    assert!(!changes(&mut clone, RAM, Width::W16, 0));
    let code = soc.code();
    soc.state_mut().ram.bytes_mut()[..2].fill(0);
    assert_ne!(soc.code(), code);
    assert_eq!(marked(&soc, RAM), [] as [u32; 0]);
    assert_eq!(clone, soc);
    assert_ne!(chip().code(), chip().code());
}

/// A memory that refuses every write: a ROM whose writes are bus faults.
const ROM: &[Target<Flash>] = &[Target {
    base: 0,
    size: 8,
    peek: Some(Flash::peek),
    read: Flash::read,
    write: |_, _, _| Err(BusFault::new()),
}];

/// The chip of the ROM.
struct Rom;

impl ChipType for Rom {
    type State = Flash;
    const TARGETS: &'static [Target<Flash>] = ROM;
}

/// A write over a mark that its target refuses is the write's bus fault, and changes no code.
#[test]
fn a_refused_write_over_a_mark_is_a_bus_fault_and_keeps_the_key() {
    let mut soc = Soc::<Rom>::new(Flash::new(BYTES.to_vec()));
    soc.fetch(0, Width::W16).unwrap();
    let code = soc.code();
    let bus = Fault {
        kind: FaultKind::Bus,
        addr: 0,
        access: AccessKind::Write,
    };
    assert_eq!(soc.write(Pieces::split(0, Width::W16), 0, AT), Err(bus));
    assert_eq!((soc.code(), soc.marked(0)), (code, true));
}

/// A RAM's window of 0x200 bytes at `base`.
const fn ram_at(base: u32) -> Target<Ram> {
    Target {
        base,
        size: 0x200,
        peek: Some(Ram::peek),
        read: Ram::read,
        write: Ram::write,
    }
}

/// A RAM's window based at 2 modulo 4, where an aligned word's offset is 2 modulo 4: the halfwords of the word at
/// offset 126, 63 and 64, would lie in two words of the marks' bits.
const AT_2_MOD_4: &[Target<Ram>] = &[ram_at(0x1000_0002)];

/// A RAM's window based at a multiple of 4.
const AT_0_MOD_4: &[Target<Ram>] = &[ram_at(0x1000_0000)];

/// The chip of the RAM based at a multiple of 4.
struct OnWords;

impl ChipType for OnWords {
    type State = Ram;
    const TARGETS: &'static [Target<Ram>] = AT_0_MOD_4;
}

/// Whether every window of `targets` has a base and a size that are multiples of 4 (invariant `even-ends`).
fn on_words<S>(targets: &[Target<S>]) -> bool {
    targets
        .iter()
        .all(|t| t.base.is_multiple_of(4) && t.size.is_multiple_of(4))
}

// The route of each access around the window's ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(each_access_takes_its_route_to_the_ram_on_words = AT_0_MOD_4);

/// Invariant `even-ends` (the human, 2026-12-04): a window based at 2 modulo 4, or of a size that is, is a description
/// error; one based at a multiple of 4, of a size that is one, isn't.
#[test]
fn a_window_based_at_2_modulo_4_breaks_even_ends() {
    assert!(!on_words(AT_2_MOD_4));
    assert!(!on_words(&[Target {
        size: 0x1FE,
        ..AT_0_MOD_4[0]
    }]));
    assert!(on_words(AT_0_MOD_4));
}

/// In a window based at a multiple of 4, a word over halfword 63 or 64, the last of a word of the marks' bits and the
/// first of the next, changes the key where it changes a marked halfword's bytes and keeps it where it changes only the
/// other's: the unaligned word at offset 126 over both, and the aligned word over each.
#[test]
fn a_word_beside_a_word_of_the_marks_changes_the_key_where_it_changes_a_marked_halfword() {
    let base = AT_0_MOD_4[0].base;
    for (mark, offset, value, changed) in [
        (128, 126, 0xFFFF_0000, true),
        (126, 126, 0x0000_FFFF, true),
        (128, 126, 0x0000_FFFF, false),
        (126, 126, 0xFFFF_0000, false),
        (126, 124, 0xFFFF_0000, true),
        (128, 128, 0x0000_FFFF, true),
    ] {
        let mut soc = Soc::<OnWords>::new(Ram::new(vec![0; 0x200]));
        soc.fetch(base + mark, Width::W16).unwrap();
        assert_eq!(
            changes(&mut soc, base + offset, Width::W32, value),
            changed,
            "{mark} {offset} {value:#x}"
        );
    }
}

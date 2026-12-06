//! Code in RAM (specs/planned/memory-access/code-in-ram.md): RAM's `peek`, the bus's peek of the content at an address,
//! a clone of a bus and its equality, and the windows the marks of the core rely on (invariant `even-ends`). The marks
//! and the key of the code are the core's: sim-engine's tests/unit/code.rs.

use sim::memory::{
    Access, Bus, BusFault, Chip as ChipType, MemoryMapped, Peek, ReadResponse, Target, Width,
};
use sim::time::Instant;
use sim_model_bench::memory::{Flash, Ram};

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
fn chip() -> Bus<Chip> {
    let memory = || BYTES.to_vec();
    let state = Chip {
        flash: Flash::new(memory()),
        ram: Ram::new(memory()),
        data: Ram::new(memory()),
    };
    Bus::new(state)
}

// The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
sim_test_support::test_routes!(
    each_access_takes_its_window_s_route = CHIP,
    each_access_takes_its_route_to_the_rom = ROM,
);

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

/// The bus's peek, its `Peek`, is the content at an address: a target's `peek` at the address's offset; a
/// target without `peek`, no window, or bytes past a model's are a bus fault.
#[test]
fn the_bus_s_peek_is_the_content_at_an_address() {
    let bus = chip();
    assert_eq!(bus.peek(RAM + 4, Width::W32), Ok(0x8877_6655));
    assert_eq!(bus.peek(FLASH + 1, Width::W8), Ok(0x22));
    assert_eq!(bus.peek(FLASH + 6, Width::W16), Ok(0x8877));
    for (addr, width) in [
        (DATA, Width::W16),
        (0x80, Width::W16),
        (RAM + 6, Width::W32),
    ] {
        assert_eq!(bus.peek(addr, width), Err(BusFault::new()), "{addr:#x}");
    }
}

/// A clone has a state of its own, equal to its original's; `state_mut` changes it, and equality compares the states.
#[test]
fn a_clone_equals_its_bus_and_state_mut_changes_the_state() {
    let mut bus = chip();
    let clone = bus.clone();
    assert_eq!(clone, bus);
    bus.state_mut().ram.bytes_mut()[..2].fill(0);
    assert_ne!(clone, bus);
    assert_eq!(bus.peek(RAM, Width::W16), Ok(0));
    assert_eq!(clone.peek(RAM, Width::W16), Ok(0x2211));
}

/// A memory that refuses every write: a ROM whose writes are bus faults.
const ROM: &[Target<Flash>] = &[Target {
    base: 0,
    size: 8,
    peek: Some(Flash::peek),
    read: Flash::read,
    write: |_, _, _| Err(BusFault::new()),
}];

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

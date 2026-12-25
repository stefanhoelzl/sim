//! Code in RAM (specs/architecture/memory.md, "Code tracking"): RAM's fetch, the bus's fetch of the content at an
//! address, a clone of a bus and its equality, and the windows the translated ranges rely on (each base and
//! size a multiple of 4). The ranges and the key of the code are `TrackedBus`'s: sim-engine's
//! tests/unit/code.rs.

use sim::memory::{Access, Bus, BusFault, Chip as ChipType, Shape, Target, View, Width};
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
/// The window of a second RAM, executable as well.
const DATA: u32 = 0x200;

/// The test chip's state: a flash and two RAMs, 8 bytes each.
#[derive(Clone, Debug, PartialEq)]
struct Chip {
    flash: Flash<8>,
    ram: Ram<8>,
    data: Ram<8>,
}

const CHIP: &[Target<Chip>] = &[
    Target {
        base: FLASH,
        shape: Shape::of::<Flash<8>>(),
        read: |c, view, access| sim::memory::read(&mut c.flash, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.flash, view, access, value),
    },
    Target {
        base: RAM,
        shape: Shape::of::<Ram<8>>(),
        read: |c, view, access| sim::memory::read(&mut c.ram, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.ram, view, access, value),
    },
    Target {
        base: DATA,
        shape: Shape::of::<Ram<8>>(),
        read: |c, view, access| sim::memory::read(&mut c.data, view, access),
        write: |c, view, access, value| sim::memory::write(&mut c.data, view, access, value),
    },
];

impl ChipType for Chip {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = CHIP;
}

/// The chip, each memory holding [`BYTES`].
fn chip() -> Bus<Chip> {
    let state = Chip {
        flash: Flash,
        ram: Ram,
        data: Ram,
    };
    let mut bus = Bus::new(state);
    for base in [FLASH, RAM, DATA] {
        bus.view_mut(base)
            .expect("each window has a view")
            .copy_from_slice(&BYTES);
    }
    bus
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(
    each_access_takes_its_window_s_route = CHIP,
    each_access_takes_its_route_to_the_rom = ROM,
);

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): the chip's flash's and two
/// RAMs', the ROM's, and each window of [`ram_at`] its RAM's.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let chip: Vec<Shape> = CHIP.iter().map(|t| t.shape).collect();
    assert_eq!(
        chip,
        [
            Shape::of::<Flash<8>>(),
            Shape::of::<Ram<8>>(),
            Shape::of::<Ram<8>>()
        ]
    );
    assert_eq!(ROM[0].shape, Shape::of::<Rom>());
    for target in [AT_0_MOD_4, AT_2_MOD_4] {
        assert_eq!(target[0].shape, Shape::of::<Ram<0x200>>());
    }
}

#[test]
fn ram_s_fetch_equals_its_read_at_each_width_at_its_first_and_last_offset() {
    let bus = chip();
    let mut bytes = BYTES;
    let mut view = View::of(&mut bytes);
    for (offset, width, value) in [
        (0, Width::W8, 0x11),
        (7, Width::W8, 0x88),
        (0, Width::W16, 0x2211),
        (6, Width::W16, 0x8877),
        (0, Width::W32, 0x4433_2211),
        (4, Width::W32, 0x8877_6655),
    ] {
        assert_eq!(
            bus.fetch(RAM + offset, width),
            Ok(value),
            "{offset} {width:?}"
        );
        let read = sim::memory::read(&mut Ram::<8>, &mut view, Access::new(offset, width, AT));
        assert_eq!(read, Ok(value), "{offset} {width:?}");
    }
    assert!(bus.fetch(RAM + 8, Width::W8).is_err());
    assert!(bus.fetch(RAM + 6, Width::W32).is_err());
}

/// The bus's fetch is the content at an address: a target's bytes at the address's offset, every RAM's; no window, or
/// bytes past a model's, are a bus fault.
#[test]
fn the_bus_s_fetch_is_the_content_at_an_address() {
    let bus = chip();
    assert_eq!(bus.fetch(RAM + 4, Width::W32), Ok(0x8877_6655));
    assert_eq!(bus.fetch(FLASH + 1, Width::W8), Ok(0x22));
    assert_eq!(bus.fetch(FLASH + 6, Width::W16), Ok(0x8877));
    assert_eq!(bus.fetch(DATA, Width::W16), Ok(0x2211));
    for (addr, width) in [(0x80, Width::W16), (RAM + 6, Width::W32)] {
        assert_eq!(bus.fetch(addr, width), Err(BusFault::new()), "{addr:#x}");
    }
}

/// A clone has a state and bytes of its own, equal to its original's; `view_mut` changes the bytes, and equality
/// compares them.
#[test]
fn a_clone_equals_its_bus_and_view_mut_changes_its_bytes() {
    let mut bus = chip();
    let clone = bus.clone();
    assert_eq!(clone, bus);
    bus.view_mut(RAM).expect("RAM has a view")[..2].fill(0);
    assert_ne!(clone, bus);
    assert_eq!(bus.fetch(RAM, Width::W16), Ok(0));
    assert_eq!(clone.fetch(RAM, Width::W16), Ok(0x2211));
}

/// A memory that refuses every write: a ROM of 8 bytes whose writes, one callback range over its window, are bus
/// faults.
#[derive(Clone, Debug, PartialEq)]
struct Rom;

impl sim::memory::MemoryView for Rom {
    const SIZE: u32 = 8;
    const BACKED: u32 = 8;
    const RANGES: &'static [sim::memory::CallbackRange] = &[sim::memory::CallbackRange {
        start: 0,
        end: 8,
        read: false,
        write: true,
    }];

    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        view.load(access.offset(), access.width())
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Err(BusFault::new())
    }
}

/// The ROM's description, its state the model.
const ROM: &[Target<Rom>] = &[Target {
    base: 0,
    shape: Shape::of::<Rom>(),
    read: sim::memory::read::<Rom>,
    write: sim::memory::write::<Rom>,
}];

/// The ROM's model: a write is a bus fault, its bytes as they were; its read callback, which no access runs, as its
/// bytes.
#[test]
fn the_rom_refuses_every_write() {
    let mut bytes = [0x11; 8];
    let mut view = View::of(&mut bytes);
    let word = Access::new(0, Width::W32, Instant::from_ps(0));
    assert_eq!(
        sim::memory::write(&mut Rom, &mut view, word, 7),
        Err(BusFault::new())
    );
    let read = sim::memory::MemoryView::read(&mut Rom, &mut view, 0, word);
    assert_eq!((read, view.bytes()), (Ok(0x1111_1111), &[0x11; 8][..]));
}

/// A RAM's window of 0x200 bytes at `base`.
const fn ram_at(base: u32) -> Target<Ram<0x200>> {
    Target {
        base,
        shape: Shape::of::<Ram<0x200>>(),
        read: |ram, view, access| sim::memory::read(ram, view, access),
        write: |ram, view, access, value| sim::memory::write(ram, view, access, value),
    }
}

/// A RAM's window based at 2 modulo 4, where an aligned word's offset is 2 modulo 4: the halfwords of the word at
/// offset 126, 63 and 64, would lie in two words of the marks' bits.
const AT_2_MOD_4: &[Target<Ram<0x200>>] = &[ram_at(0x1000_0002)];

/// A RAM's window based at a multiple of 4.
const AT_0_MOD_4: &[Target<Ram<0x200>>] = &[ram_at(0x1000_0000)];

/// Whether every window of `targets` has a base and a size that are multiples of 4.
fn on_words<S>(targets: &[Target<S>]) -> bool {
    targets
        .iter()
        .all(|t| t.base.is_multiple_of(4) && t.shape.size().is_multiple_of(4))
}

// The route of each access around the window's ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(each_access_takes_its_route_to_the_ram_on_words = AT_0_MOD_4);

/// Each base and size a multiple of 4 (the human, 2026-12-04; checked at compile time, specs/architecture/memory.md, "A
/// chip as a type"): a window based at 2 modulo 4, or of a size that is, is a description error; one based at a
/// multiple of 4, of a size that is one, isn't.
#[test]
fn a_window_based_at_2_modulo_4_is_not_on_words() {
    assert!(!on_words(AT_2_MOD_4));
    assert!(!on_words(&[Target {
        shape: Shape::of::<Ram<0x1FE>>(),
        ..AT_0_MOD_4[0]
    }]));
    assert!(on_words(AT_0_MOD_4));
}

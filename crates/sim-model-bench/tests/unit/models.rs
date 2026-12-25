//! The CPU-only machine's memories (specs/architecture/memory.md, "The memory models and the loader"), moved from sim's
//! tests with their models: RAM and flash at each width and at their ends. A model's access goes through
//! `sim::memory::read` and `write` over a view of the test's bytes, as the bus makes it; a fetch through the bus of a chip
//! of the model.

use sim::memory::{Access, Bus, BusFault, Chip, MemoryView, Shape, Target, Transfer, View, Width};
use sim::time::Instant;
use sim_model_bench::memory::{Absent, Flash, Ram};

/// The instant of the tests' accesses: any, as long as it reaches the target.
const AT: Instant = Instant::from_ps(7);

/// Eight bytes that say where they are: `0x11` at 0, `0x88` at 7.
const BYTES: [u8; 8] = [0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88];

fn access(offset: u32, width: Width) -> Access<'static> {
    Access::new(offset, width, AT)
}

/// A chip of one flash of 8 bytes at 0, whose state is the model.
#[derive(Debug)]
struct OneFlash;

impl Chip for OneFlash {
    type State = Flash<8>;
    const TARGETS: &'static [Target<Flash<8>>] = &[Target {
        base: 0,
        shape: Shape::of::<Flash<8>>(),
        read: sim::memory::read::<Flash<8>>,
        write: sim::memory::write::<Flash<8>>,
    }];
}

/// The bus of [`OneFlash`] with `bytes` in the flash.
fn flash_bus(bytes: [u8; 8]) -> Bus<OneFlash> {
    let mut bus = Bus::new(Flash);
    bus.view_mut(0)
        .expect("the flash has a view")
        .copy_from_slice(&bytes);
    bus
}

#[test]
fn ram_and_flash_read_each_width_little_endian_at_their_first_and_last_offset() {
    let (mut ram_bytes, mut flash_bytes) = (BYTES, BYTES);
    let mut ram = View::of(&mut ram_bytes);
    let mut flash = View::of(&mut flash_bytes);
    let fetched = flash_bus(BYTES);
    for (offset, width, value) in [
        (0, Width::W8, 0x11),
        (7, Width::W8, 0x88),
        (0, Width::W16, 0x2211),
        (6, Width::W16, 0x8877),
        (0, Width::W32, 0x4433_2211),
        (4, Width::W32, 0x8877_6655),
    ] {
        let read = Ok(value);
        let at = access(offset, width);
        assert_eq!(
            sim::memory::read(&mut Ram::<8>, &mut ram, at),
            read,
            "{offset} {width:?}"
        );
        assert_eq!(
            sim::memory::read(&mut Flash::<8>, &mut flash, at),
            read,
            "{offset} {width:?}"
        );
        assert_eq!(
            fetched.fetch(offset, width),
            Ok(value),
            "{offset} {width:?}"
        );
    }
}

#[test]
fn an_access_past_the_bytes_of_ram_or_flash_is_a_bus_fault() {
    let (mut ram_bytes, mut flash_bytes) = (BYTES, BYTES);
    let mut ram = View::of(&mut ram_bytes);
    let mut flash = View::of(&mut flash_bytes);
    let fetched = flash_bus(BYTES);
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
        let ram_read = sim::memory::read(&mut Ram::<8>, &mut ram, at);
        assert_eq!(ram_read.err(), fault, "{offset} {width:?}");
        let ram_write = sim::memory::write(&mut Ram::<8>, &mut ram, at, 0);
        assert_eq!(ram_write.err(), fault, "{offset} {width:?}");
        let flash_read = sim::memory::read(&mut Flash::<8>, &mut flash, at);
        assert_eq!(flash_read.err(), fault, "{offset} {width:?}");
        let flash_write = sim::memory::write(&mut Flash::<8>, &mut flash, at, 0);
        assert_eq!(flash_write.err(), fault, "{offset} {width:?}");
        assert_eq!(
            fetched.fetch(offset, width).err(),
            fault,
            "{offset} {width:?}"
        );
    }
    assert_eq!((ram.bytes(), flash.bytes()), (&BYTES[..], &BYTES[..]));
}

#[test]
fn ram_writes_the_low_bytes_of_each_width_little_endian() {
    let mut bytes = [0; 8];
    let mut ram = View::of(&mut bytes);
    let mut write = |offset, width, value| {
        sim::memory::write(&mut Ram::<8>, &mut ram, access(offset, width), value)
    };
    let written = Ok(());
    assert_eq!(write(0, Width::W32, 0x1234_5678), written);
    assert_eq!(write(4, Width::W16, 0xABCD_EF01), written);
    assert_eq!(write(7, Width::W8, 0x99), written);
    assert_eq!(ram.bytes(), [0x78, 0x56, 0x34, 0x12, 0x01, 0xEF, 0, 0x99]);
    bytes[6] = 0x42;
    let mut ram = View::of(&mut bytes);
    assert_eq!(
        sim::memory::read(&mut Ram::<8>, &mut ram, access(4, Width::W32)),
        Ok(0x9942_EF01)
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
        let mut bytes = [0; 8];
        let mut ram = View::of(&mut bytes);
        let written =
            sim::memory::write(&mut Ram::<8>, &mut ram, access(offset, width), 0xA1B2_C3D4);
        assert_eq!(written, Ok(()), "{offset} {width:?}");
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

/// Past the RAM's bytes every answer is a bus fault, and no byte changes. A fetch reads the bytes as the view loads
/// them; a RAM of 6 bytes is no chip's target, its size not a multiple of 4, so its fetch is the view's load.
#[test]
fn ram_ends_at_its_last_byte() {
    for (offset, width, held) in ENDS {
        let mut bytes: [u8; 6] = BYTES[..6]
            .try_into()
            .expect("the first 6 bytes make an array of 6");
        let mut ram = View::of(&mut bytes);
        let at = access(offset, width);
        let answers = [
            sim::memory::read(&mut Ram::<6>, &mut ram, at).is_ok(),
            ram.load(offset, width).is_ok(),
            sim::memory::write(&mut Ram::<6>, &mut ram, at, 0).is_ok(),
        ];
        assert_eq!(answers, [held; 3], "{offset} {width:?}");
        assert_eq!(ram.bytes() == &BYTES[..6], !held, "{offset} {width:?}");
    }
}

/// Past the flash's bytes every answer is a bus fault; its fetch as the RAM's.
#[test]
fn flash_ends_at_its_last_byte() {
    for (offset, width, held) in ENDS {
        let mut bytes: [u8; 6] = BYTES[..6]
            .try_into()
            .expect("the first 6 bytes make an array of 6");
        let mut flash = View::of(&mut bytes);
        let at = access(offset, width);
        let answers = [
            sim::memory::read(&mut Flash::<6>, &mut flash, at).is_ok(),
            flash.load(offset, width).is_ok(),
            sim::memory::write(&mut Flash::<6>, &mut flash, at, 0).is_ok(),
        ];
        assert_eq!(answers, [held; 3], "{offset} {width:?}");
    }
}

/// No bytes answer no access.
#[test]
fn a_ram_of_no_bytes_answers_none() {
    for width in [Width::W8, Width::W16, Width::W32] {
        let mut ram = View::of(&mut []);
        let read = sim::memory::read(&mut Ram::<0>, &mut ram, access(0, width));
        assert_eq!(read, Err(BusFault::new()));
        let written = sim::memory::write(&mut Ram::<0>, &mut ram, access(0, width), 0);
        assert_eq!(written, Err(BusFault::new()));
    }
}

/// A generic model of read-only memory: a write writes nothing, its bytes as they were; what loads them is the bus's
/// `view_mut`.
#[test]
fn a_write_to_flash_writes_nothing_and_keeps_its_bytes() {
    let mut bytes = BYTES;
    let mut flash = View::of(&mut bytes);
    for (offset, width) in [(0, Width::W32), (6, Width::W16), (7, Width::W8)] {
        assert_eq!(
            sim::memory::write(&mut Flash::<8>, &mut flash, access(offset, width), 0),
            Ok(())
        );
    }
    assert_eq!(flash.bytes(), BYTES);
    let mut bus = flash_bus(BYTES);
    bus.view_mut(0).expect("the flash has a view")[0] = 0xAA;
    assert_eq!(bus.fetch(0, Width::W8), Ok(0xAA));
}

/// A chip of one absent window of 8 bytes at 0, whose state is the model.
struct OneAbsent;

impl Chip for OneAbsent {
    type State = Absent<8>;
    const TARGETS: &'static [Target<Absent<8>>] = &[Target {
        base: 0,
        shape: Shape::of::<Absent<8>>(),
        read: sim::memory::read::<Absent<8>>,
        write: sim::memory::write::<Absent<8>>,
    }];
}

/// An absent window through the bus: a read and a write of each width at its first and last offset fault and change
/// nothing, it backs no byte (no view), and a fetch from it faults.
#[test]
fn an_absent_window_faults_both_ways_through_the_bus() {
    let mut bus = Bus::<OneAbsent>::new(Absent);
    for (offset, width) in [
        (0, Width::W8),
        (7, Width::W8),
        (0, Width::W16),
        (6, Width::W16),
        (0, Width::W32),
        (4, Width::W32),
    ] {
        let transfer = Transfer::new(offset, width).expect("the offset is aligned to its width");
        let fault = Err(BusFault::new());
        assert_eq!(bus.read(transfer, || AT), fault, "{offset} {width:?}");
        let fault = Err(BusFault::new());
        assert_eq!(bus.write(transfer, 1, || AT), fault, "{offset} {width:?}");
        assert_eq!(
            bus.fetch(offset, width),
            Err(BusFault::new()),
            "{offset} {width:?}"
        );
    }
    assert_eq!(bus, Bus::new(Absent));
    assert_eq!(bus.view(0), None);
}

/// The callbacks that no access runs, called as the trait's methods: RAM's read and write, and the flash's read, answer
/// as the bytes, as their docs say.
#[test]
fn the_callbacks_no_access_runs_answer_as_the_bytes() {
    let mut bytes = BYTES;
    let mut view = View::of(&mut bytes);
    let word = access(4, Width::W32);
    assert_eq!(
        MemoryView::read(&mut Ram::<8>, &mut view, 0, word),
        Ok(0x8877_6655)
    );
    assert_eq!(
        MemoryView::write(&mut Ram::<8>, &mut view, 0, word, 7),
        Ok(())
    );
    assert_eq!(MemoryView::read(&mut Flash::<8>, &mut view, 0, word), Ok(7));
}

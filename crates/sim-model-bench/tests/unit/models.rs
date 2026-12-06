//! The CPU-only machine's memories (specs/planned/memory-access/models.md), moved from sim's tests with their models
//! (code-tracking.md): RAM and flash at each width and at their ends.

use sim::memory::{Access, BusFault, MemoryMapped, Peek, ReadResponse, Width, WriteResponse};
use sim::time::Instant;
use sim_model_bench::memory::{Flash, Ram};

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
    let written = Ok(WriteResponse::Accepted);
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
        assert_eq!(written, Ok(WriteResponse::Accepted), "{offset} {width:?}");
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

/// A generic model of read-only memory: a write is ignored and leaves the bytes; what loads them is `bytes_mut`.
#[test]
fn a_write_to_flash_is_ignored_and_keeps_its_bytes() {
    let mut flash = Flash::new(BYTES.to_vec());
    for (offset, width) in [(0, Width::W32), (6, Width::W16), (7, Width::W8)] {
        assert_eq!(
            flash.write(access(offset, width), 0),
            Ok(WriteResponse::Ignored)
        );
    }
    assert_eq!(flash.bytes(), BYTES);
    flash.bytes_mut()[0] = 0xAA;
    assert_eq!(flash.peek(0, Width::W8), Ok(0xAA));
}

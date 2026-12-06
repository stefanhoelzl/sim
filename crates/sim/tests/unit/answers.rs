//! The bus's answer to a write (specs/planned/memory-access/code-tracking.md, "Tests that decide done"): the id of a
//! target with `peek` that accepted it, none for a target without `peek` or one that ignored it; and the target that
//! holds an address, by the bus's tree.

use sim::memory::{
    BusFault, Chip, MAX_TARGETS, MemoryMapped, Peek, Target, TargetId, Transfer, Width,
};
use sim::time::Instant;
use sim_model_bench::memory::{Flash, Ram};

/// The instant of the writes: none of the targets reads it.
const AT: Instant = Instant::from_ps(0);

/// The test chip's state: a RAM with `peek`, a RAM without, and a flash with `peek`, which ignores a write.
#[derive(Clone, Debug, PartialEq)]
struct Three {
    code: Ram,
    data: Ram,
    rom: Flash,
}

const CODE: u32 = 0x2000_0000;
const DATA: u32 = 0x2000_0100;
const ROM: u32 = 0x2000_0200;

impl Chip for Three {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: CODE,
            size: 0x10,
            peek: Some(|c, offset, width| c.code.peek(offset, width)),
            read: |c, access| c.code.read(access),
            write: |c, access, value| c.code.write(access, value),
        },
        Target {
            base: DATA,
            size: 0x10,
            peek: None,
            read: |c, access| c.data.read(access),
            write: |c, access, value| c.data.write(access, value),
        },
        Target {
            base: ROM,
            size: 0x10,
            peek: Some(|c, offset, width| c.rom.peek(offset, width)),
            read: |c, access| c.rom.read(access),
            write: |c, access, value| c.rom.write(access, value),
        },
    ];
}

/// A chip without a window.
struct Empty;

impl Chip for Empty {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[];
}

fn bus() -> sim::memory::Bus<Three> {
    sim::memory::Bus::new(Three {
        code: Ram::new(vec![0; 0x10]),
        data: Ram::new(vec![0; 0x10]),
        rom: Flash::new(vec![0; 0x10]),
    })
}

/// A write that a target with `peek` accepts answers its id, whatever the width; a target without `peek` and one that
/// ignores the write answer none; a refused write is a bus fault.
#[test]
fn a_write_answers_the_id_of_a_target_with_peek_that_accepted_it() {
    let mut bus = bus();
    for (addr, width) in [
        (CODE, Width::W32),
        (CODE + 0xE, Width::W16),
        (CODE + 3, Width::W8),
    ] {
        let transfer = Transfer::new(addr, width).unwrap();
        let id = bus.write(transfer, 0xA5A5_A5A5, || AT).unwrap();
        assert_eq!(id.map(usize::from), Some(0), "{addr:#x}");
        assert_eq!(id, TargetId::holding::<Three>(addr), "{addr:#x}");
    }
    let word = |addr| Transfer::new(addr, Width::W32).unwrap();
    assert_eq!(bus.write(word(DATA), 1, || AT), Ok(None));
    assert_eq!(bus.write(word(ROM), 1, || AT), Ok(None));
    assert_eq!(bus.write(word(ROM + 0x10), 1, || AT), Err(BusFault::new()));
    assert_eq!(bus.state().data.bytes()[0], 1);
    assert_eq!(bus.state().rom.bytes(), [0; 0x10]);
}

/// The target that holds an address is the one whose window holds its byte, by index; below, between, and past the
/// windows, and on a chip without a window, none.
#[test]
fn the_target_that_holds_an_address_is_its_window_s() {
    let holding = |addr| TargetId::holding::<Three>(addr).map(usize::from);
    for (addr, index) in [
        (CODE, Some(0)),
        (CODE + 0xF, Some(0)),
        (DATA + 4, Some(1)),
        (ROM + 0xF, Some(2)),
        (CODE - 1, None),
        (CODE + 0x10, None),
        (ROM + 0x10, None),
    ] {
        assert_eq!(holding(addr), index, "{addr:#x}");
    }
    assert_eq!(TargetId::holding::<Empty>(CODE), None);
    assert_ne!(
        TargetId::holding::<Three>(CODE),
        TargetId::holding::<Three>(DATA)
    );
}

/// The answer is one `u16`, its none and its fault in the index's niches; the limit is 512 targets.
#[test]
fn the_answer_is_one_u16_and_the_limit_512() {
    assert_eq!(size_of::<Result<Option<TargetId>, BusFault>>(), 2);
    assert_eq!(MAX_TARGETS, 512);
}

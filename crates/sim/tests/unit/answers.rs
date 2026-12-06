//! The bus's answer to a write (specs/planned/memory-access/code-tracking.md, "Tests that decide done"; views.md,
//! "Code tracking"): the id of the target whose bytes it changed, none for a target that stored nothing; and the
//! target that holds an address, by the bus's tree.

use sim::memory::{BusFault, Change, Chip, MAX_TARGETS, Shape, Target, TargetId, Transfer, Width};
use sim::time::Instant;
use sim_model_bench::memory::{Flash, Ram};

/// The instant of the writes: none of the targets reads it.
const AT: Instant = Instant::from_ps(0);

/// The test chip's state: two RAMs, and a flash, which stores nothing of a write.
#[derive(Clone, Debug, PartialEq)]
struct Three {
    code: Ram<0x10>,
    data: Ram<0x10>,
    rom: Flash<0x10>,
}

const CODE: u32 = 0x2000_0000;
const DATA: u32 = 0x2000_0100;
const ROM: u32 = 0x2000_0200;

impl Chip for Three {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: CODE,
            shape: Shape::of::<Ram<0x10>>(),
            read: |c, view, access| sim::memory::read(&mut c.code, view, access),
            write: |c, view, access, value| sim::memory::write(&mut c.code, view, access, value),
        },
        Target {
            base: DATA,
            shape: Shape::of::<Ram<0x10>>(),
            read: |c, view, access| sim::memory::read(&mut c.data, view, access),
            write: |c, view, access, value| sim::memory::write(&mut c.data, view, access, value),
        },
        Target {
            base: ROM,
            shape: Shape::of::<Flash<0x10>>(),
            read: |c, view, access| sim::memory::read(&mut c.rom, view, access),
            write: |c, view, access, value| sim::memory::write(&mut c.rom, view, access, value),
        },
    ];
}

/// Each target's shape is that of the model its functions reach (`shape-is-the-model-s`): the two RAMs' and the
/// flash's.
#[test]
fn each_target_s_shape_is_its_model_s() {
    let shapes: Vec<Shape> = Three::TARGETS.iter().map(|t| t.shape).collect();
    assert_eq!(
        shapes,
        [
            Shape::of::<Ram<0x10>>(),
            Shape::of::<Ram<0x10>>(),
            Shape::of::<Flash<0x10>>()
        ]
    );
}

/// A chip without a window.
struct Empty;

impl Chip for Empty {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[];
}

fn bus() -> sim::memory::Bus<Three> {
    sim::memory::Bus::new(Three {
        code: Ram,
        data: Ram,
        rom: Flash,
    })
}

/// A write that changes a target's bytes answers its id, whatever the width, of either RAM; one that writes nothing,
/// the flash's, answers none; a refused write is a bus fault.
#[test]
fn a_write_answers_the_id_of_the_target_whose_bytes_it_changed() {
    let mut bus = bus();
    for (addr, width) in [
        (CODE, Width::W32),
        (CODE + 0xE, Width::W16),
        (CODE + 3, Width::W8),
    ] {
        let transfer = Transfer::new(addr, width).expect("an aligned transfer in the code");
        let id = bus
            .write(transfer, 0xA5A5_A5A5, || AT)
            .expect("the write to the code is in the window")
            .map(Change::target);
        assert_eq!(id.map(usize::from), Some(0), "{addr:#x}");
        assert_eq!(id, TargetId::holding::<Three>(addr), "{addr:#x}");
    }
    let word = |addr| Transfer::new(addr, Width::W32).expect("an aligned word transfer");
    let data = bus.write(word(DATA), 1, || AT);
    assert_eq!(
        data.map(|change| change.map(Change::target)),
        Ok(TargetId::holding::<Three>(DATA))
    );
    assert_eq!(
        data.map(|change| change.map(Change::target).map(usize::from)),
        Ok(Some(1))
    );
    assert_eq!(bus.write(word(ROM), 1, || AT), Ok(None));
    assert_eq!(bus.write(word(ROM + 0x10), 1, || AT), Err(BusFault::new()));
    assert_eq!(bus.view(DATA).expect("the data target has a view")[0], 1);
    assert_eq!(bus.view(ROM).expect("the ROM has a view"), [0; 0x10]);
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

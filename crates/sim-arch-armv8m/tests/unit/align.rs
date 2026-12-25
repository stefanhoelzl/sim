//! The core's alignment with the default memory map (specs/architecture/memory.md, "The core's side"): an aligned
//! access is one piece; an unaligned one under `Natural` is refused as UNALIGNED; one under `Any` is split, its pieces
//! kept up to the first in Device memory, where it stops as UNALIGNED [DDI0553 rB.z §E2.1.419 p.2088 lines 40-47].
//! Device memory is address bits 31:29 0b010, 0b101, 0b110, and 0b111 [DDI0553 rB.z §E2.1.101 p.1960-1961]. And the
//! translator's fetch from an execute-never address [DDI0553 rB.z §E2.1.102 p.1961 lines 13-29].

use sim::CoreState;
use sim::Translate;
use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, MemoryView, Shape, Target, View, Width,
};
use sim::time::{CycleAt, Instant};
use sim::{AccessKind, Align, Alignment, Fault, FaultKind};
use sim_arch_armv8m::{Armv8m, Armv8mState, Exception, Stop};
use sim_engine::Translator;
use sim_engine::{Core, TrackedBus};
use sim_model_bench::memory::Flash;

use crate::{End, TestCore, arch};

/// A part of an access as the bus takes it: a piece a target saw, or the fault that stopped the access.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Piece { addr: u32, width: Width },
    Fault(FaultKind),
}

/// The address space in two windows of half of it each, recording the address and the width of each piece read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Everywhere {
    seen: Vec<(u32, Width)>,
}

impl Everywhere {
    fn read(&mut self, base: u32, access: Access) -> u32 {
        self.seen.push((base + access.offset(), access.width()));
        0
    }
}

const HALF: u32 = 0x8000_0000;

/// The half of the address space at `BASE` as a model over [`Everywhere`]: no bytes, one callback range both ways over
/// its window, whose read records the piece and answers 0, and whose write stores nothing.
struct Half<'a, const BASE: u32>(&'a mut Everywhere);

impl<const BASE: u32> MemoryView for Half<'_, BASE> {
    const SIZE: u32 = HALF;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange {
        start: 0,
        end: HALF,
        read: true,
        write: true,
    }];

    fn read(&mut self, _: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        Ok(self.0.read(BASE, access))
    }

    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Ok(())
    }
}

/// The target of the half at `BASE`.
const fn half<const BASE: u32>() -> Target<Everywhere> {
    Target {
        base: BASE,
        shape: Shape::of::<Half<'static, BASE>>(),
        read: |e, view, access| sim::memory::read(&mut Half::<BASE>(e), view, access),
        write: |e, view, access, value| {
            sim::memory::write(&mut Half::<BASE>(e), view, access, value)
        },
    }
}

const EVERYWHERE: &[Target<Everywhere>] = &[half::<0>(), half::<HALF>()];

/// The parts of the core's alignment of the access as a read takes them on [`EVERYWHERE`]: the pieces its targets
/// saw, then its fault, which is the core's, since no target faults and every piece has one.
fn parts(addr: u32, width: Width, align: Align) -> Vec<Part> {
    let mut soc = Bus::<Everywhere>::new(Everywhere::default());
    let at = Instant::from_ps(0);
    let end = match Armv8m::align(addr, width, align) {
        Alignment::Aligned(transfer) => soc
            .read(transfer, || at)
            .map(|(v, _)| v)
            .map_err(|_bus| FaultKind::Bus),
        Alignment::Split { transfers, then } => transfers
            .read(&mut |t| soc.read(t, || at).map(|(v, _)| v))
            .map_err(|f| f.kind)
            .and_then(|value| then.map_or(Ok(value), Err)),
        Alignment::Refused(kind) => Err(kind),
    };
    let seen = &soc.state().seen;
    let taken = seen.iter().map(|&(addr, width)| piece(addr, width));
    taken.chain(end.err().map(Part::Fault)).collect()
}

fn piece(addr: u32, width: Width) -> Part {
    Part::Piece { addr, width }
}

const UNALIGNED: Part = Part::Fault(FaultKind::Unaligned);

/// The pieces of each width at each offset from a word boundary, as the split gives them.
fn split(base: u32, offset: u32, width: Width) -> Vec<Part> {
    let addr = base + offset;
    match (width, offset) {
        (Width::W8, _) | (Width::W16, 0 | 2) | (Width::W32, 0) => vec![piece(addr, width)],
        (Width::W16, _) => vec![piece(addr, Width::W8), piece(addr + 1, Width::W8)],
        (Width::W32, 2) => vec![piece(addr, Width::W16), piece(addr + 2, Width::W16)],
        _ => vec![
            piece(addr, Width::W8),
            piece(addr + 1, Width::W16),
            piece(addr + 3, Width::W8),
        ],
    }
}

/// Each width at each offset from a word boundary of each of `bases`: the base, the offset, and the width.
fn accesses(bases: [u32; 4]) -> impl Iterator<Item = (u32, u32, Width)> {
    let widths = [Width::W8, Width::W16, Width::W32];
    bases.into_iter().flat_map(move |base| {
        (0..4).flat_map(move |offset| widths.map(|width| (base, offset, width)))
    })
}

/// In Normal memory: an aligned access is one piece under either alignment; an unaligned one is refused under
/// `Natural` and split under `Any`.
#[test]
fn each_width_at_each_offset_in_normal_memory() {
    for (base, offset, width) in accesses([0x0000_1000, 0x2000_0000, 0x6000_0000, 0x8000_0000]) {
        let addr = base + offset;
        let natural = if addr.is_multiple_of(width.bytes()) {
            vec![piece(addr, width)]
        } else {
            vec![UNALIGNED]
        };
        let label = format!("{addr:#x} {width:?}");
        assert_eq!(parts(addr, width, Align::Natural), natural, "{label}");
        assert_eq!(
            parts(addr, width, Align::Any),
            split(base, offset, width),
            "{label}"
        );
    }
}

/// In each Device range: an aligned access reaches its target, an unaligned one faults UNALIGNED before any piece,
/// under either alignment.
#[test]
fn an_unaligned_access_to_device_memory_faults_before_any_piece() {
    for (base, offset, width) in accesses([0x4000_0000, 0xA000_0000, 0xC000_0000, 0xE000_0000]) {
        let addr = base + offset;
        let expected = if addr.is_multiple_of(width.bytes()) {
            vec![piece(addr, width)]
        } else {
            vec![UNALIGNED]
        };
        for align in [Align::Natural, Align::Any] {
            let label = format!("{addr:#x} {width:?} {align:?}");
            assert_eq!(parts(addr, width, align), expected, "{label}");
        }
    }
}

/// An unaligned access from Normal into Device memory gives its pieces before the Device range, then UNALIGNED; one
/// from Device into Normal memory none.
#[test]
fn an_access_into_device_memory_stops_at_its_first_piece_there() {
    let half = |addr| piece(addr, Width::W16);
    let byte = |addr| piece(addr, Width::W8);
    for (addr, width, expected) in [
        (0x3FFF_FFFE, Width::W32, vec![half(0x3FFF_FFFE), UNALIGNED]),
        (
            0x9FFF_FFFD,
            Width::W32,
            vec![byte(0x9FFF_FFFD), half(0x9FFF_FFFE), UNALIGNED],
        ),
        (0x3FFF_FFFF, Width::W16, vec![byte(0x3FFF_FFFF), UNALIGNED]),
        (0x5FFF_FFFE, Width::W32, vec![UNALIGNED]),
        (0xFFFF_FFFF, Width::W16, vec![UNALIGNED]),
    ] {
        assert_eq!(parts(addr, width, Align::Any), expected, "{addr:#x}");
    }
}

/// One flash of 8 bytes behind every window of [`EDGES`], each window with bytes of its own: each would answer a fetch.
#[derive(Clone, Debug, PartialEq)]
struct Edges {
    code: Flash<8>,
}

/// A window of 8 bytes at `base` onto the flash.
const fn window(base: u32) -> Target<Edges> {
    Target {
        base,
        shape: Shape::of::<Flash<8>>(),
        read: |e, view, access| sim::memory::read(&mut e.code, view, access),
        write: |e, view, access, value| sim::memory::write(&mut e.code, view, access, value),
    }
}

/// Windows at the edges of the execute-never ranges, `0x4000_0000` to `0x5FFF_FFFF` and `0xA000_0000` to `0xFFFF_FFFF`
/// [DDI0553 rB.z §E2.1.102 p.1961 lines 13-29], and at the starts of the `0xC000_0000` and `0xE000_0000` ranges inside
/// them.
const EDGES: &[Target<Edges>] = &[
    window(0x3FFF_FFF8),
    window(0x4000_0000),
    window(0x5FFF_FFF8),
    window(0x6000_0000),
    window(0x9FFF_FFF8),
    window(0xA000_0000),
    window(0xC000_0000),
    window(0xE000_0000),
    window(0xFFFF_FFF8),
];

/// Sorted and apart, checked at compile time, of the test chips: the edges' windows and the two halves of the address
/// space, each base and size a multiple of 4, and the edges' flash of an even length.
#[test]
fn the_test_chips_descriptions_are_sorted_and_their_ends_are_even() {
    for chip in [
        EDGES
            .iter()
            .map(|t| (t.base, t.shape.size()))
            .collect::<Vec<_>>(),
        EVERYWHERE
            .iter()
            .map(|t| (t.base, t.shape.size()))
            .collect(),
    ] {
        let sorted = chip
            .windows(2)
            .all(|w| u64::from(w[0].0) + u64::from(w[0].1) <= u64::from(w[1].0));
        assert!(sorted, "{chip:x?}");
        assert!(
            chip.iter()
                .all(|&(base, size)| base % 4 == 0 && size % 4 == 0)
        );
    }
    let edges = core(0x6000_0000);
    assert_eq!(
        edges
            .bus()
            .view(0x6000_0000)
            .expect("the edge window has a view")
            .len()
            % 2,
        0
    );
}

impl Chip for Everywhere {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = EVERYWHERE;
}

impl Chip for Edges {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = EDGES;
}

// The route of each access around the windows' ends and the 16 MB boundaries
// (specs/architecture/route.md, "Guarantees").
sim_test_support::test_routes!(
    each_access_takes_its_half_s_route = EVERYWHERE,
    each_access_takes_its_edge_s_route = EDGES,
);

/// A core whose pc is `pc`, on the chip of [`EDGES`], its flash `MOVS r0, #1` (T1, §C2.4.119), `B .` (T2, §C2.4.19),
/// and `MOVS r0, #1` twice, so that a pc at a window's start or 6 past it runs a `MOVS`; its deadline cycle 1.
fn core(pc: u32) -> TestCore<Edges> {
    let code = [0x2001_u16, 0xE7FE, 0x2001, 0x2001];
    let code: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
    let mut bus = Bus::new(Edges { code: Flash });
    for target in EDGES {
        bus.view_mut(target.base)
            .expect("each edge target has a view")
            .copy_from_slice(&code);
    }
    let mut arch = arch();
    *arch.state_mut() = Armv8mState {
        t: 1,
        pc,
        ..Armv8mState::default()
    };
    TestCore::new((Core::new(arch), TrackedBus::new(bus)))
}

/// Runs `core` to its deadline, cycle 1, on a translator of its own.
fn run(core: &mut TestCore<Edges>) -> End {
    core.run_on(&mut Translator::new().expect("the translator builds"), 1)
}

/// A fetch at the first and the last halfwords of the execute-never ranges faults `ExecuteNever` before the route,
/// though a target whose bytes a fetch reads lies there and would answer it; its exception is IACCVIOL. Next to them, the fetch
/// reaches the target and its `MOVS` runs.
#[test]
fn a_fetch_from_an_execute_never_address_faults_whatever_target_lies_there() {
    for pc in [
        0x4000_0000,
        0x5FFF_FFFE,
        0xA000_0000,
        0xC000_0000,
        0xE000_0000,
        0xFFFF_FFF8,
    ] {
        let mut core = core(pc);
        let fault = Fault {
            kind: FaultKind::ExecuteNever,
            addr: pc,
            access: AccessKind::Fetch,
        };
        let end = run(&mut core);
        // The exception's cause recorded, MMFSR.IACCVIOL [DDI0553 rB.z §D1.2.167 p.1741], escalated to `HardFault`; the
        // chip holds no stack, so a store of its frame faults, STKERR [DDI0553 rB.z §D1.2.7 p.1468], which doesn't beat
        // the `HardFault` being entered; no vector table either, so its vector's load faults, VECTTBL, and the core locks
        // up [DDI0553 rB.z §E2.1.103 p.1962 lines 17-31].
        let lockup = CoreState::Stopped {
            stop: Stop::Lockup,
            pc: 0xEFFF_FFFE,
        };
        assert_eq!(end, lockup, "{pc:#x}");
        let iaccviol = Armv8m::exception_for(fault)
            .syndrome()
            .map(|s| 1 << s.bit | 1 << 12);
        assert_eq!(Some(core.state().cfsr), iaccviol, "{pc:#x}");
        assert_eq!((core.state().r[0], core.now()), (0, CycleAt::ZERO));
    }
    for pc in [0x3FFF_FFFE, 0x6000_0000, 0x9FFF_FFFE] {
        let mut core = core(pc);
        let end = run(&mut core);
        assert_eq!((end, core.state().r[0]), (CoreState::Running, 1), "{pc:#x}");
    }
    let fault = Fault {
        kind: FaultKind::ExecuteNever,
        addr: 0x4000_0000,
        access: AccessKind::Fetch,
    };
    assert_eq!(
        Some(Armv8m::exception_for(fault)),
        Some(Exception::InstructionAccessViolation)
    );
}

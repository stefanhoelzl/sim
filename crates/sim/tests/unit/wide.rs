//! The chip's access on `Wide` (specs/planned/memory-access/chip-type.md, "Tests that decide done"): ten targets, which
//! reach every way the route leads an access (`sim_test_support::wide`), through `Soc::read` and `Soc::write` at each
//! width, at both ends of each window and past them, past a model's bytes, and over a mark, each access with the
//! instant its target sees.

use sim::memory::{
    Access, AccessKind, Chip, Fault, FaultKind, Piece, Pieces, Ram, Soc, Width, Written,
};
use sim::time::Instant;
use sim_test_support::wide::{WINDOWS, byte};

sim_test_support::wide_chip!();

/// The chip `Wide`, its RAMs filled.
fn chip() -> Soc<Wide> {
    Soc::new(Wide::new())
}

/// The value of `width` at `offset` of target `index`'s RAM as `Wide::new` fills it.
fn value(index: usize, offset: u32, width: Width) -> u32 {
    (0..width.bytes()).fold(0, |value, k| {
        value | u32::from(byte(index, offset + k)) << (8 * k)
    })
}

/// The bits of a value of `width`.
fn mask(width: Width) -> u32 {
    u32::MAX >> (32 - 8 * width.bytes())
}

/// What the targets saw since the last call, taken; the chip's key changes with it.
fn seen(soc: &mut Soc<Wide>) -> Vec<WideSeen> {
    core::mem::take(&mut soc.state_mut().seen)
}

/// The instant of the accesses outside a window: any.
const AT: Instant = Instant::from_ps(7);

/// The access of `width` at `offset` of target `index`'s window, read, written, and read back: the target sees each at
/// its offset and its instant, a write's value masked to the width.
fn reach(soc: &mut Soc<Wide>, index: usize, offset: u32, width: Width) {
    let addr = WINDOWS[index].0 + offset;
    let pieces = Pieces::split(addr, width);
    let (read_at, write_at) = (
        Instant::from_ps(u64::from(addr)),
        Instant::from_ps(u64::from(addr) + 1),
    );
    assert_eq!(soc.read(pieces, read_at), Ok(value(index, offset, width)));
    let written = 0x9876_5432 ^ addr;
    assert_eq!(soc.write(pieces, written, write_at), Ok(()));
    let access = |at| Access::new(offset, width, at);
    let both = [
        (index, access(read_at), None),
        (index, access(write_at), Some(written & mask(width))),
    ];
    assert_eq!(seen(soc), both, "{addr:#x}");
    assert_eq!(soc.read(pieces, AT), Ok(written & mask(width)));
    assert_eq!(seen(soc), [(index, access(AT), None)]);
}

/// The access of `width` at the first and at the last offset of target `index`'s window, read and written: the target
/// sees each at its offset and its instant, a write's value masked to the width; around the window, an access no target
/// sees is a bus fault.
fn check(index: usize, width: Width) {
    let (base, size) = WINDOWS[index];
    let mut soc = chip();
    for offset in [0, size - width.bytes()] {
        reach(&mut soc, index, offset, width);
    }
    for addr in [base.wrapping_sub(width.bytes()), base + size] {
        let fault = |access| Fault {
            kind: FaultKind::Bus,
            addr,
            access,
        };
        let pieces = Pieces::split(addr, width);
        assert_eq!(soc.read(pieces, AT), Err(fault(AccessKind::Read)));
        assert_eq!(soc.write(pieces, 0, AT), Err(fault(AccessKind::Write)));
        assert_eq!(seen(&mut soc), [], "{addr:#x}");
    }
}

sim_test_support::test_each!(check; [
    target_0 = 0,
    target_1 = 1,
    target_2 = 2,
    target_3 = 3,
    target_4 = 4,
    target_5 = 5,
    target_6 = 6,
    target_7 = 7,
    target_8 = 8,
    target_9 = 9,
]; [
    byte = sim::memory::Width::W8,
    halfword = sim::memory::Width::W16,
    word = sim::memory::Width::W32,
]);

/// The windows are those of `sim_test_support::wide`, sorted and apart, their bases and sizes multiples of 4
/// (invariants `description-sorted` and `even-ends`), and each RAM fills its window.
#[test]
fn the_description_is_the_windows_sorted_and_even() {
    let windows: Vec<(u32, u32)> = Wide::TARGETS.iter().map(|t| (t.base, t.size)).collect();
    assert_eq!(windows, WINDOWS);
    assert!(
        windows
            .windows(2)
            .all(|w| u64::from(w[0].0) + u64::from(w[0].1) <= u64::from(w[1].0))
    );
    assert!(
        windows
            .iter()
            .all(|&(base, size)| base % 4 == 0 && size % 4 == 0)
    );
    let wide = Wide::new();
    for (ram, (_, size)) in wide.rams.iter().zip(WINDOWS) {
        assert_eq!(ram.bytes().len(), size as usize);
    }
}

/// No window holds the access: past the last window, the top of memory, the gap the bisection finds between targets 8
/// and 9, and the bytes before target 1 in its 16 MB. A bus fault, and no target sees it.
#[test]
fn an_access_no_window_holds_is_a_bus_fault_no_target_sees() {
    let mut soc = chip();
    for addr in [0x1000_0000, 0xFFFF_FFFC, 0x0900_0100, 0x0100_00FC] {
        let fault = |access| Fault {
            kind: FaultKind::Bus,
            addr,
            access,
        };
        let pieces = Pieces::split(addr, Width::W32);
        assert_eq!(soc.read(pieces, AT), Err(fault(AccessKind::Read)));
        assert_eq!(soc.write(pieces, 0, AT), Err(fault(AccessKind::Write)));
    }
    assert_eq!(seen(&mut soc), []);
}

/// A RAM shorter than its window: its target sees an access past its bytes and answers a bus fault; below them it
/// answers.
#[test]
fn a_model_shorter_than_its_window_faults_past_its_bytes() {
    for (index, (base, size)) in WINDOWS.into_iter().enumerate() {
        let mut wide = Wide::new();
        wide.rams[index] = Ram::new(vec![0; (size / 2) as usize]);
        let mut soc = Soc::<Wide>::new(wide);
        let past = base + size / 2;
        let fault = Fault {
            kind: FaultKind::Bus,
            addr: past,
            access: AccessKind::Read,
        };
        assert_eq!(soc.read(Pieces::split(past - 4, Width::W32), AT), Ok(0));
        assert_eq!(soc.read(Pieces::split(past, Width::W32), AT), Err(fault));
        let access = |offset| (index, Access::new(offset, Width::W32, AT), None);
        assert_eq!(seen(&mut soc), [access(size / 2 - 4), access(size / 2)]);
    }
}

/// Over a halfword the translator fetched, in each target: a write that leaves its bytes as they are keeps the chip's
/// key, as one beside it does; one that changes them takes a fresh key and clears the mark.
#[test]
fn a_write_that_changes_a_marked_halfword_changes_the_key_in_each_target() {
    for (index, (base, _)) in WINDOWS.into_iter().enumerate() {
        let mut soc = chip();
        let addr = base + 0x10;
        let halfword = value(index, 0x10, Width::W16);
        assert_eq!(soc.fetch(addr, Width::W16), Ok(halfword));
        let code = soc.code();
        let mut write = |addr, width, value| {
            soc.write(Pieces::split(addr, width), value, AT).unwrap();
            soc.code()
        };
        assert_eq!(write(addr, Width::W16, halfword), code, "{index}");
        assert_eq!(write(addr + 1, Width::W8, halfword >> 8), code, "{index}");
        assert_eq!(write(addr + 2, Width::W16, !halfword), code, "{index}");
        assert_ne!(write(addr + 1, Width::W8, !halfword >> 8), code, "{index}");
        assert!(!soc.marked(addr));
        let state = soc.state();
        assert_eq!(
            state.rams[index].bytes()[0x11],
            !(halfword >> 8).to_le_bytes()[0]
        );
    }
}

/// An access the core refused is its fault, after the pieces before it: none reaches a target for a refusal, and the
/// pieces of a split that the core stops go to their target first.
#[test]
fn the_core_s_fault_ends_the_access_after_its_pieces() {
    let mut soc = chip();
    let base = WINDOWS[4].0;
    let fault = |access| Fault {
        kind: FaultKind::Unaligned,
        addr: base + 1,
        access,
    };
    let refused = Pieces::refused(base + 1, FaultKind::Unaligned);
    assert_eq!(soc.read(refused, AT), Err(fault(AccessKind::Read)));
    assert_eq!(soc.write(refused, 0, AT), Err(fault(AccessKind::Write)));
    assert_eq!(seen(&mut soc), []);
    let stopped = Pieces::split(base + 1, Width::W32).until(FaultKind::Unaligned, |a| a % 4 == 0);
    assert_eq!(
        soc.write(stopped, 0x4433_2211, AT),
        Err(fault(AccessKind::Write))
    );
    let byte = (4, Access::new(1, Width::W8, AT), Some(0x11));
    let half = (4, Access::new(2, Width::W16, AT), Some(0x3322));
    assert_eq!(seen(&mut soc), [byte, half]);
}

/// A write over a marked halfword that its target refuses, past the RAM's bytes, is the write's bus fault, and the
/// chip keeps its key and its mark.
#[test]
fn a_refused_write_over_a_mark_is_a_bus_fault_and_keeps_the_key() {
    let mut wide = Wide::new();
    wide.rams[5] = Ram::new(vec![0; 0x82]);
    let mut soc = Soc::<Wide>::new(wide);
    let addr = WINDOWS[5].0 + 0x80;
    assert_eq!(soc.fetch(addr, Width::W16), Ok(0));
    let code = soc.code();
    let bus = Fault {
        kind: FaultKind::Bus,
        addr,
        access: AccessKind::Write,
    };
    assert_eq!(soc.write(Pieces::split(addr, Width::W32), 1, AT), Err(bus));
    assert_eq!((soc.code(), soc.marked(addr)), (code, true));
}

/// `Soc::write_piece` answers what the write did to the code, in each target, by each way the route takes there: the
/// same bytes over a mark and other bytes beside it keep the code, other bytes over it change it.
#[test]
fn a_piece_s_write_answers_whether_it_changed_the_code_in_each_target() {
    for (index, (base, _)) in WINDOWS.into_iter().enumerate() {
        let mut soc = chip();
        let addr = base + 0x10;
        let halfword = value(index, 0x10, Width::W16);
        assert_eq!(soc.fetch(addr, Width::W16), Ok(halfword));
        let mut write = |addr, value| {
            let piece = Piece::new(addr, Width::W16).unwrap();
            soc.write_piece(piece, value, || AT)
        };
        assert_eq!(write(addr, halfword), Ok(Written::Same), "{index}");
        assert_eq!(write(addr + 2, !halfword), Ok(Written::Same), "{index}");
        assert_eq!(write(addr, !halfword), Ok(Written::CodeChanged), "{index}");
        assert_eq!(write(addr, halfword), Ok(Written::Same), "{index}");
    }
}

/// A chip of an executable RAM of 8 bytes in a window of 16 at 0, and a RAM that isn't executable at 0x100.
struct Peeks;

impl Chip for Peeks {
    type State = (Ram, Ram);
    const TARGETS: &'static [sim::memory::Target<(Ram, Ram)>] = &[
        sim::memory::Target {
            base: 0,
            size: 0x10,
            peek: Some(|rams, offset, width| {
                sim::memory::ExecutableMemory::peek(&rams.0, offset, width)
            }),
            read: |rams, access| sim::memory::MemoryMapped::read(&mut rams.0, access),
            write: |rams, access, value| {
                sim::memory::MemoryMapped::write(&mut rams.0, access, value)
            },
        },
        sim::memory::Target {
            base: 0x100,
            size: 0x10,
            peek: None,
            read: |rams, access| sim::memory::MemoryMapped::read(&mut rams.1, access),
            write: |rams, access, value| {
                sim::memory::MemoryMapped::write(&mut rams.1, access, value)
            },
        },
    ];
}

/// One chip's peek: the content of executable memory, and the fetch's bus fault where no window holds the address,
/// where the target has no `peek`, and where its `peek` answers a bus fault past its bytes.
#[test]
fn a_peek_reads_content_and_faults_without_window_peek_or_bytes() {
    let soc = Soc::<Peeks>::new((Ram::new(vec![7; 8]), Ram::new(vec![0; 0x10])));
    assert_eq!(soc.peek(4, Width::W32), Ok(0x0707_0707));
    for addr in [0x50, 0x100, 8] {
        let fault = Fault {
            kind: FaultKind::Bus,
            addr,
            access: AccessKind::Fetch,
        };
        assert_eq!(soc.peek(addr, Width::W32), Err(fault), "{addr:#x}");
    }
}

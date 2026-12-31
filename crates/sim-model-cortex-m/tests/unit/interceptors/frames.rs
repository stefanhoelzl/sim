//! An exception's frame whose own words start the copy, a pinned limit (specs/architecture/agenda.md, "Limits"): a
//! frame's access doesn't end its run, so what the handler does in the same run comes before the units, which wake after
//! the run, and the limits in the context are those from before the range. A plain access sees the bytes from before the
//! units, lazy as eager. An access that takes the helper anyway, such as an unaligned one of a small range, finds the
//! range, and the lazy units due move before it; the eager ones move after the run. Only a stack pointer in a
//! peripheral's window gets there.
//!
//! The encodings follow DDI0553 rB.z, each at its instruction.

use sim_model_cortex_m::CortexM;

use super::acts::Place;
use super::{Board, Copier, Copy, FIRST, LARGE, OTHER, SMALL, Toy, datum, differ, machine, wait};
use crate::agenda::mov32;

/// The cycles that a run takes.
const END: u64 = 300;

/// The machine of a frame over the first copier's registers, `nops` before `act` in its handler: R0 at `COUNT` starts
/// the copy, and R1 at `STATUS` wakes it.
fn made(act: &[u16], nops: usize, lazy: bool) -> CortexM<Board> {
    let copy = Place::Small.copy();
    let idle = Copy {
        from: OTHER + 0x200,
        to: OTHER + 0x300,
        ..copy
    };
    let mut toy = Toy::new([Copier::new(copy, lazy), Copier::new(idle, lazy)]);
    toy.opens = true;
    let program = [
        &mov32(4, FIRST)[..],
        &mov32(5, copy.to),
        &mov32(6, 0x5A5A_A5A5),
        // MOVS r0 to r3, #0 (T1, §C2.4.119); SVC #0 (T1, §C2.4.250).
        &[0x2000, 0x2100, 0x2200, 0x2300, 0xDF00],
        &wait(30),
    ];
    let handler = [&vec![0xBF00; nops][..], act, &[0xBF00; 8], &[0x4770]].concat();
    machine(toy, FIRST + 32, &program.concat(), &handler)
}

/// The machines of `act`, lazy and eager, after their runs in slices of `slice` cycles, and whether they differed.
fn ran(act: &[u16], nops: usize, slice: u64) -> ([CortexM<Board>; 2], bool) {
    let mut machines = [true, false].map(|lazy| made(act, nops, lazy));
    let [lazy, eager] = &mut machines;
    let differs = differ((lazy, eager), slice, END).is_some();
    assert!(lazy.bus().state().called() > 0, "the frame starts the copy");
    (machines, differs)
}

/// `LDR.W r7, [r5, #4]` (T3, §C2.4.78), a plain load that the run's limits leave to the generated code: the bytes from
/// before the units, lazy as eager.
#[test]
fn a_plain_load_after_the_frame_is_as_eager() {
    for nops in (0..40).step_by(3) {
        let ([lazy, _], differs) = ran(&[0xF8D5, 0x7004], nops, END);
        assert!(!differs, "{nops} NOPs");
        assert_eq!(lazy.state().r[7], datum(SMALL, 1), "{nops} NOPs");
    }
}

/// `LDR.W r7, [r5, #6]` (T3, §C2.4.78), unaligned in a small range, so by the helper, 40 cycles into the copy: it sees the
/// lazy units 2 and 3, as on hardware, and the bytes from before the eager ones.
#[test]
fn an_unaligned_load_after_the_frame_sees_the_lazy_units_and_not_the_eager_ones() {
    let ([lazy, eager], differs) = ran(&[0xF8D5, 0x7006], 40, END);
    assert!(differs);
    let across = |base| datum(base, 1) >> 16 | datum(base, 2) << 16;
    assert_eq!(
        (lazy.state().r[7], eager.state().r[7]),
        (across(OTHER), across(SMALL))
    );
}

/// The word at `offset` of the small RAM.
fn small(core: &CortexM<Board>, offset: usize) -> u32 {
    let bytes = core.bus().view(SMALL).expect("the RAM has bytes");
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().expect("four bytes"))
}

/// `STR.W r6, [r5, #6]` (T3, §C2.4.224), 40 cycles into the copy, over units 2 and 3, due by then: the lazy units move
/// before it, so that it stays, as on hardware; the eager ones after the run, over it.
#[test]
fn an_unaligned_store_after_the_frame_comes_after_the_lazy_units_and_before_the_eager_ones() {
    let act = [0xF8C5, 0x6006];
    let ([lazy, eager], differs) = ran(&act, 40, END);
    assert!(differs);
    let input = |k| datum(OTHER, k);
    let stored = [
        input(1) & 0xFFFF | 0xA5A5_0000,
        input(2) & 0xFFFF_0000 | 0x5A5A,
    ];
    assert_eq!([small(&lazy, 4), small(&lazy, 8)], stored);
    assert_eq!([small(&eager, 4), small(&eager, 8)], [input(1), input(2)]);
}

/// The same load and store in slices of one cycle, whose runs end before each unit's instant: lazy as eager.
#[test]
fn an_unaligned_access_after_the_frame_in_a_later_run_is_as_eager() {
    for act in [[0xF8D5, 0x7006], [0xF8C5, 0x6006]] {
        for nops in [0, 7, 40] {
            assert!(!ran(&act, nops, 1).1, "{act:04x?}, {nops} NOPs");
        }
    }
}

/// The registers lie right before the large RAM, where the frame's other words go.
#[test]
fn the_frame_lies_over_the_registers_and_the_large_ram() {
    assert_eq!(FIRST + 16, LARGE);
}

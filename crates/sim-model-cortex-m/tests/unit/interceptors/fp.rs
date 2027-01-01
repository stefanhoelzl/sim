//! An FP context over a copy's output or its input (specs/architecture/access-site.md, "The limits of a chip that lists an
//! interceptor"): the lazy save's stores, an entry's, and a return's loads move 17 words in place, and where one of them
//! lies in a range of its direction, whichever, the units due move before it, as the eager ones do. The RAM is the one that the code
//! tests at the site.
//!
//! The encodings follow DDI0553 rB.z, each at its instruction.

use sim_model_cortex_m::CortexM;

use super::{Board, Copier, Copy, FIRST, LARGE, OTHER, START, Toy, differ, machine, wait};
use crate::agenda::{imm, mov32, str};

/// CPACR and FPCCR [DDI0553 rB.z §D1.2.14 p.1483, §D1.2.100 p.1633]; FPCCR's ASPEN and LSPEN.
pub(super) const CPACR: u32 = 0xE000_ED88;
pub(super) const FPCCR: u32 = 0xE000_EF34;
pub(super) const ASPEN: u32 = 1 << 31;
pub(super) const LSPEN: u32 = 1 << 30;

/// The FP context's words, S0 to S15 and FPSCR, in the frame of the entry; the stack pointer before it.
const CONTEXT: u32 = LARGE + 0x120;
const STACK: u32 = CONTEXT - 0x20 + 0x68;

/// The cycles that a run takes.
const END: u64 = 400;

/// The store of `value` at `addr`: MOVW and MOVT of each, and STR.
pub(super) fn poke(addr: u32, value: u32) -> Vec<u16> {
    [&mov32(2, addr)[..], &mov32(3, value), &[str(3, 2, 0)]].concat()
}

/// A copy of 3 units from `from` to `to`.
const fn copy(from: u32, to: u32) -> Copy {
    Copy {
        from,
        to,
        units: 3,
        every: 9,
    }
}

/// The machine of an entry with an FP context, FPCCR `fpccr`, `delay` NOPs after the start of `copy`: the handler makes an
/// FP instruction, and returns.
fn made((fpccr, copy, delay): (u32, Copy, usize), lazy: bool) -> CortexM<Board> {
    let idle = Copy {
        from: OTHER + 0x200,
        to: OTHER + 0x300,
        ..copy
    };
    let toy = Toy::new([Copier::new(copy, lazy), Copier::new(idle, lazy)]);
    let program = [
        &poke(CPACR, 0xF << 20)[..],
        &poke(FPCCR, fpccr),
        // VMOV.F32 s0, #1.0 (T2, §C2.4.349).
        &[0xEEB7, 0x0A00],
        &mov32(4, STACK),
        // MOV sp, r4 (T1, §C2.4.120).
        &[0x46A5],
        &mov32(2, FIRST),
        // MOVS r3, #1 (T1, §C2.4.119), a delay of a cycle.
        &[0x2301, str(3, 2, imm(START))],
        &vec![0xBF00; delay],
        // SVC #0 (T1, §C2.4.250).
        &[0xDF00],
        &wait(30),
    ];
    // VMOV.F32 s1, #2.0; BX lr (T1, §C2.4.29).
    let handler = [&[0xEEF0, 0x0A00][..], &[0xBF00; 8], &[0x4770]].concat();
    machine(toy, LARGE + 0x400, &program.concat(), &handler)
}

/// Checks that the machines of `case`, lazy and eager, run alike in slices of `slice` cycles, and that the copy ends.
fn check(case: (u32, Copy, usize), slice: u64) {
    let [mut lazy, mut eager] = [true, false].map(|lazy| made(case, lazy));
    let differs = differ((&mut lazy, &mut eager), slice, END);
    assert_eq!(differs, None, "{case:x?} in slices of {slice}");
    assert_eq!(lazy.bus().state().copiers[0].moved, 3, "{case:x?}");
}

/// The machines of a context saved lazily, or stored by its entry where `stored`, beside `copy`, its units before,
/// between, and after the stores and the loads, one delay each `step` cycles: in one run, and in slices of a cycle.
fn beside(stored: bool, copy: Copy, step: usize) {
    let fpccr = if stored { ASPEN } else { ASPEN | LSPEN };
    for delay in (0..28).step_by(step) {
        check((fpccr, copy, delay), END);
        check((fpccr, copy, delay), 1);
    }
}

/// [`beside`] a copy whose first unit goes to the word `k` of the context.
fn each_delay(stored: bool, k: u32) {
    beside(stored, copy(OTHER, CONTEXT + 4 * k), 4);
}

/// [`beside`] a copy whose first unit comes from the word `k` of the context: a range of writes alone, over which the
/// stores wait for the units due, which read what lay there, and the loads don't.
fn each_delay_of_an_input(stored: bool, k: u32) {
    beside(stored, copy(CONTEXT + 4 * k, OTHER), 7);
}

// A context saved lazily, and one that its entry stores, each loaded by the return, with the copy's output at each end
// of the context, in its middle, at its last word alone, and behind it: lazy as eager.
sim_test_support::test_each!(each_delay; [saved = false, stored = true]; [
    from_the_first_word = 0, from_the_eighth = 7, from_the_fifteenth = 14, at_the_last = 16, behind = 17
]);
sim_test_support::test_each!(each_delay_of_an_input; [input_saved = false, input_stored = true]; [
    from_the_first_word = 0, from_the_eighth = 7, at_the_last = 16
]);

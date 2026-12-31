//! Two interceptors beside a core: the ranges of both in one memory, and in two; the lower one released while the higher
//! stands, and the other way; and one store that meets both, in the chip's order.
//!
//! The encodings follow DDI0553 rB.z, each at its instruction.

use sim_model_cortex_m::CortexM;

use super::{
    Board, Copier, Copy, LARGE, OTHER, SECOND, SMALL, Toy, cycle, datum, differ, machine, wait,
};
use crate::agenda::mov32;

/// The copies of the two copiers, the first's shorter: it ends, and its ranges go, while the second's stand.
#[derive(Clone, Copy, Debug)]
struct Pair {
    first: (u32, u32),
    second: (u32, u32),
}

/// In one memory, the first copy's output below the second's or above it, each input above its output; the second in a
/// small RAM; and both reading one input.
const BELOW: Pair = Pair {
    first: (LARGE + 0x4800, LARGE + 0x4000),
    second: (LARGE + 0x5800, LARGE + 0x5000),
};
const ABOVE: Pair = Pair {
    first: BELOW.second,
    second: BELOW.first,
};
const APART: Pair = Pair {
    first: BELOW.first,
    second: (OTHER, SMALL),
};
const SHARED: Pair = Pair {
    first: (LARGE + 0x5800, LARGE + 0x4000),
    second: (LARGE + 0x5800, SMALL),
};

/// The program: r4 holds the second copier's registers, the first's 16 bytes on; r5 and r6 the outputs, r7 and r8 the
/// inputs. It starts both, waits `nops` cycles, then loads and stores a word of each output, one between them, and one
/// of each input, twice, the second time past the first copy's end.
fn program(pair: Pair, nops: usize) -> Vec<u16> {
    let accesses = [
        // LDR.W r0, [r5, #4]; ADDS r2, r2, r0; LDR.W r0, [r6, #4]; ADDS; STR.W r2, [r5, #0x14]; STR.W r2, [r6, #0x14].
        &[0xF8D5, 0x0004, 0x1812, 0xF8D6, 0x0004, 0x1812][..],
        &[0xF8C5, 0x2014, 0xF8C6, 0x2014],
        // STRB.W r2, [r7, #0x1D]; STRH.W r2, [r8, #0x1E]; STR.W r2, [r5, #0x100]; LDR.W r0, [r5, #0x100]; ADDS.
        &[0xF887, 0x201D, 0xF8A8, 0x201E],
        &[0xF8C5, 0x2100, 0xF8D5, 0x0100, 0x1812],
    ];
    let accesses = accesses.concat();
    [
        &mov32(4, SECOND)[..],
        &mov32(5, pair.first.1),
        &mov32(6, pair.second.1),
        &mov32(7, pair.first.0),
        &mov32(8, pair.second.0),
        // MOVS r3, #0; STR r3, [r4, #0x1C]; STR r3, [r4, #0xC].
        &[0x2300, 0x61E3, 0x60E3],
        &vec![0xBF00; nops],
        &accesses,
        &[0xBF00; 30],
        &accesses,
        &wait(40),
    ]
    .concat()
}

fn made(pair: Pair, program: &[u16], lazy: bool) -> CortexM<Board> {
    let copier = |(from, to), units, every| {
        let copy = Copy {
            from,
            to,
            units,
            every,
        };
        Copier::new(copy, lazy)
    };
    let toy = Toy::new([copier(pair.first, 8, 4), copier(pair.second, 16, 7)]);
    machine(toy, LARGE + 0x8000, program, &[0x4770])
}

/// The cycles of a run.
const END: u64 = 400;

fn check(pair: Pair, slice: u64) {
    for nops in [0, 1, 2, 3, 9, 14, 20, 25, 33, 60] {
        let program = program(pair, nops);
        let [mut lazy, mut eager] = [true, false].map(|lazy| made(pair, &program, lazy));
        let at = differ((&mut lazy, &mut eager), slice, END);
        assert_eq!(at, None, "{nops} NOPs: the first cycle that differs");
        let called = lazy.bus().state().copiers.map(|copier| copier.called > 0);
        assert_eq!((called, eager.stop().is_some()), ([true; 2], true));
    }
}

mod lazy_as_eager {
    use super::check;

    sim_test_support::test_each!(check; [
        the_first_to_end_below = crate::interceptors::two::BELOW,
        the_first_to_end_above = crate::interceptors::two::ABOVE,
        in_two_memories = crate::interceptors::two::APART,
        of_one_input = crate::interceptors::two::SHARED,
    ]; [whole = 400, at_every_seventh_cycle = 7, at_every_cycle = 1]);
}

/// A store of the input that both copies read calls both, the second copier's first, as the chip lists them; the return
/// to host code then calls each once more. A store beside it calls none.
#[test]
fn one_store_meets_both_in_the_chip_s_order() {
    for (offset, expected) in [(0x1C, &[1, 0, 1, 0][..]), (0x100, &[1, 0])] {
        let store = [
            &mov32(4, SECOND)[..],
            &mov32(7, SHARED.first.0),
            &[0x2300, 0x61E3, 0x60E3],
            &[0xBF00; 10],
            // STR.W r3, [r7, #offset] (T3, §C2.4.224).
            &[0xF8C7, 0x3000 | offset],
            &wait(40),
        ];
        let mut core = made(SHARED, &store.concat(), true);
        // The store's cycle: the first at whose end the pc lies past it.
        let after = super::PROGRAM + 2 * (4 + 4 + 3 + 10 + 2);
        let mut at = 0;
        while core.state().pc != after - 4 {
            at += 1;
            core.run_until(cycle(at));
            assert!(at < 200, "the program reaches the store");
        }
        core.drive(|toy| toy.order = Some(vec![]));
        while core.state().pc != after {
            at += 1;
            core.run_until(cycle(at));
        }
        let order = core.bus().state().order.clone();
        // A return to host code at a cycle inside the store's instruction calls both once more.
        let order = order.expect("the test asked for it");
        assert_eq!(order, expected, "at {offset:#x}");
    }
}

/// The pairs' data are each their own, so that a unit moved from the wrong copy shows.
#[test]
fn the_inputs_differ() {
    let firsts = [BELOW.first.0, BELOW.second.0, APART.second.0].map(|base| datum(base, 1));
    assert!(firsts[0] != firsts[1] && firsts[1] != firsts[2] && firsts[0] != firsts[2]);
}

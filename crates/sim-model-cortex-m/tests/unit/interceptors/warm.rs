//! Runtime hygiene (specs/architecture/coding-guidelines.md, "Runtime hygiene"): once warm, a run whose ranges changed
//! writes the context's limits, and neither the sets, the releases, nor the runs between allocate, flush, or compile a
//! block.

use sim_engine::__private::stats;
use sim_model_cortex_m::__private::translator;
use sim_model_cortex_m::CortexM;
use sim_test_support::allocations;

use super::acts::Place;
use super::{Board, Copier, FIRST, LARGE, Toy, cycle, machine};
use crate::agenda::mov32;

/// A loop that starts a lazy copy, touches its output and its input, and waits for its end: in slices of a prime number
/// of cycles, whose returns fall anywhere in it.
fn check(place: Place) {
    let copy = place.copy();
    let setup = [
        mov32(4, FIRST),
        mov32(5, copy.to),
        mov32(6, copy.from),
        mov32(3, 0),
    ];
    // loop: STR r3, [r4, #START]; LDR r0, [r5, #8]; STR r0, [r6, #0x30]; STR r0, [r5, #0x20]; MOVS r1, #30;
    // SUBS r1, #1; BNE; B loop.
    let looped = [
        0x60E3, 0x68A8, 0x6330, 0x6228, 0x211E, 0x3901, 0xD1FD, 0xE7F7,
    ];
    let program = [&setup.concat()[..], &looped].concat();
    let toy = Toy::new([Copier::new(copy, true); 2]);
    let mut core = machine(toy, LARGE + 0x8000, &program, &[0x4770]);
    let mut at = 0;
    let mut slices = |core: &mut CortexM<Board>| {
        for _ in 0..400 {
            at += 37;
            core.run_until(cycle(at));
        }
    };
    let did = |core: &CortexM<Board>| {
        let stats = stats(translator(core));
        (stats.blocks, stats.flushes)
    };
    slices(&mut core);
    let (before, called) = (did(&core), core.bus().state().called());
    assert_eq!(allocations(|| slices(&mut core)), 0);
    assert_eq!(did(&core), before, "the blocks compiled and the flushes");
    assert!(core.bus().state().called() > called + 200, "the copies ran");
}

mod sets_and_releases_allocate_flush_and_compile_nothing {
    use super::check;

    sim_test_support::test_each!(check; [
        in_a_memory = crate::interceptors::acts::Place::Middle,
        in_small_ranges = crate::interceptors::acts::Place::Small,
        out_of_the_flash = crate::interceptors::acts::Place::Flash,
    ]);
}

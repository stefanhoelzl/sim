//! Code in a RAM of a chip that lists an interceptor, and no range at all: a store served into translated code would run
//! stale code (`write-below-code`, specs/architecture/access-site.md). The limits lie in the context, where a lowering
//! writes them in the middle of a run, for the blocks compiled before it.
//!
//! The encodings follow DDI0553 rB.z, each at its instruction.

use super::{Copier, Copy, FIRST, LARGE, OTHER, SMALL, Toy, cycle, machine, wait};
use crate::agenda::mov32;

/// `MOVS r0, #n; BX lr` (T1, §C2.4.119, .27) as one word.
const fn answers(n: u32) -> u32 {
    0x4770_2000 | n
}

/// The cycles after which a program is cut once: none, and each cycle until past its end, so that some run finds the
/// words of the run before it and lowers a limit in its middle.
const CUTS: core::ops::Range<u64> = 0..80;

/// R0 and R3 at the halt of `program`, cut at the cycle `cut`, whose copiers never start: r5 the code's address, r7 the
/// same in Thumb state, r6 the first code, and r8 the second.
fn answer(program: &[u16], at: u32, cut: u64) -> (u32, u32) {
    let copy = Copy {
        from: LARGE,
        to: OTHER,
        units: 1,
        every: 1,
    };
    let toy = Toy::new([Copier::new(copy, true); 2]);
    let setup = [
        mov32(4, FIRST),
        mov32(5, at),
        mov32(7, at | 1),
        mov32(6, answers(1)),
        mov32(8, answers(2)),
    ];
    let program = [&setup.concat()[..], program, &wait(1)].concat();
    let mut core = machine(toy, LARGE + 0x8000, &program, &[0x4770]);
    core.run_until(cycle(cut));
    core.run_until(cycle(400));
    assert!(core.stop().is_some(), "a halt");
    assert_eq!(core.bus().state().called(), 0, "no range");
    (core.state().r[0], core.state().r[3])
}

/// One block stores into the RAM twice, once before the code there is translated and once after: `STR r6, [r5]` (T1,
/// §C2.4.224), a loop back to it that stores r8 in the second turn, and `BLX r7` (T1, §C2.4.26) between. The second store
/// changes the code.
fn stores_over_code_translated_since(code: u32) {
    // again: STR r6, [r5]; BLX r7; ADDS r3, r3, r0; CMP r6, r8 (T2); MOV r6, r8 (T1); BNE again.
    let program = [0x602E, 0x47B8, 0x181B, 0x4546, 0x4646, 0xD1F9];
    for cut in CUTS {
        assert_eq!(
            answer(&program, code, cut),
            (2, 1 + 2),
            "{code:#x}, cut at {cut}"
        );
    }
}

#[test]
fn a_store_s_block_sees_the_code_translated_after_it_in_a_memory() {
    stores_over_code_translated_since(LARGE + 0x4000);
}

#[test]
fn a_store_s_block_sees_the_code_translated_after_it_in_a_small_range() {
    stores_over_code_translated_since(SMALL + 0x40);
}

/// The first `SVC` compiles the exception block, its frame below the stack; then the code is called; then the second
/// frame's first word, r0, lies over the code's first: the next call runs what the frame wrote.
#[test]
fn a_frame_changes_the_code_translated_after_the_exception_block() {
    let code = LARGE + 0x4000;
    let program = [
        // STR r6, [r5]; SVC #0 (T1, §C2.4.250); BLX r7; ADDS r3, r3, r0.
        &[0x602E, 0xDF00, 0x47B8, 0x181B][..],
        // The stack pointer 32 bytes past the code: MOV sp, r1 (T1, §C2.4.120).
        &mov32(1, code + 32),
        // MOV r0, r8; SVC #0; BLX r7; ADDS r3, r3, r0.
        &[0x468D, 0x4640, 0xDF00, 0x47B8, 0x181B],
    ];
    for cut in CUTS {
        assert_eq!(
            answer(&program.concat(), code, cut),
            (2, 1 + 2),
            "cut at {cut}"
        );
    }
}

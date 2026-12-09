//! The invariant `no-jump-into-a-patch` over the instructions of little code: the native shifts and multiplications and the
//! short encodings (specs/planned/lean-code/less-code.md), beside each other and beside those that jump.

use sim::BlockOut;

use super::{
    B_SELF, COSTS, FIRST, LAST, OUTSIDE, isa, layout, local_names, patched_wrongly, write,
    write_stepping,
};
use crate::Resolution;

/// The native forms, short instructions, and instructions with a jump.
const FORMS: [&[u16]; 26] = [
    // LSLS r0, r1, #1; LSRS r0, r0, #31; ASRS r1, r2, #1; MOVS.W r8, r1, ASR #3.
    &[0x0048],
    &[0x0FC0],
    &[0x1051],
    &[0xEA5F, 0x08E1],
    // ADD.W r0, r1, r2, LSL #3; AND.W r0, r0, r2, LSR #3; TST.W r0, r1, LSL #3.
    &[0xEB01, 0x00C2],
    &[0xEA00, 0x00D2],
    &[0xEA10, 0x0FC1],
    // MUL.W r0, r0, r1; MULS r0, r1, r0; MLA and MLS r2, r3, r4, r5.
    &[0xFB00, 0xF001],
    &[0x4348],
    &[0xFB03, 0x5204],
    &[0xFB03, 0x5214],
    // MOV r0, r1; MOVS r0, #1; NOP; ADDS r0, #1; CMP r0, #0; ADCS r1, r0.
    &[0x4608],
    &[0x2001],
    &[0xBF00],
    &[0x3001],
    &[0x2800],
    &[0x4141],
    // LDR r1, [r2]; STREX r2, r0, [r3]; UDIV r0, r1, r2; LSLS r0, r1 (by a register); SSAT r0, #8, r1.
    &[0x6811],
    &[0xE843, 0x0200],
    &[0xFBB1, 0xF0F2],
    &[0x4088],
    &[0xF301, 0x0007],
    // The encoder's short forms (minimal-encodings.md): ADD.W r0, r1, #4 (`lea esi, [rdi + 4]`, 3 bytes); ADD r0, r1
    // (`lea esi, [rsi + rdi]`, 3 bytes); LDR r0, [r1, r2] (`lea eax, [rdi + r8]`); STR r0, [r1] (`mov eax, edi`, 2 bytes).
    &[0xF101, 0x0004],
    &[0x4408],
    &[0x5888],
    &[0x6008],
];

/// No jump lands inside a patch of the block or the stepping version of `FORMS[first]` followed by each form, in and out
/// of an IT block: some jump and some boundary are seen, since `FORMS` holds instructions with a jump.
fn check_first_form(first: usize) {
    let names = local_names();
    let isa = isa(COSTS[2], |_| Resolution::Execute);
    let mut seen = [0, 0];
    let mut out = BlockOut::new(layout());
    for second in FORMS {
        for word in [OUTSIDE, FIRST, LAST] {
            // MOVS r0, #1, which writes no code; CMP r0, #0, which kills every flag.
            let code = [FORMS[first], second, &[0x2001, 0x2800, B_SELF][..]].concat();
            for writes in [write, write_stepping] {
                writes(&isa, &code, word, &mut out);
                let wrong = patched_wrongly(&mut out, &names, &mut seen);
                assert_eq!(wrong, None, "{code:04x?} at {word:#x}");
                assert!(out.finish().is_ok());
            }
        }
    }
    assert!(seen.iter().all(|&n| n > 0), "{seen:?}");
}

mod no_jump_lands_inside_the_patch_of_a_boundary_of_little_code {
    use super::check_first_form;

    // Each form of `FORMS` first, as `udiv`.
    sim_test_support::test_each!(check_first_form; [
        lsls_1 = 0, lsrs_31 = 1, asrs_1 = 2, movs_w_asr = 3, add_w_lsl = 4, and_w_lsr = 5, tst_w_lsl = 6,
        mul_w = 7, muls = 8, mla = 9, mls = 10, mov = 11, movs = 12, nop = 13, adds = 14, cmp = 15,
        adcs = 16, ldr = 17, strex = 18, udiv = 19, lsls_register = 20, ssat = 21, add_w_imm = 22,
        add_register = 23, ldr_register = 24, str = 25,
    ]);
}

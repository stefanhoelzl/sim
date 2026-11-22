//! The decoder through the front-end: encodings that are undefined or UNPREDICTABLE (they decode as `Undefined`
//! and translate to a trap, see the decoder's module documentation) and the few valid forms the vectors do not
//! reach. Encodings follow DDI0553 rB.z §C2.

use sim_ir::Terminator;
use sim_isa_thumb::Trap;

use crate::blocks::cpu;
use crate::cpu::{Outcome, exec, translate_at};

/// Each encoding (one or two halfwords) translates to the undefined-instruction trap.
fn assert_undefined(encodings: &[&[u16]]) {
    for code in encodings {
        assert_eq!(
            translate_at(&cpu(code), 1).block.exit(),
            Terminator::Trap(Trap::Undefined.id()),
            "{code:x?}"
        );
    }
}

#[test]
fn halfword_store_and_byte_load_with_register_offset() {
    // STRH r0, [r1, r2]; LDRB r3, [r1, r2] (C2.2.4).
    let mut c = cpu(&[0x5288, 0x5C8B]);
    c.regs[..3].copy_from_slice(&[0xAABB_CCDD, 0x2000_0100, 8]);
    assert_eq!(exec(&mut c, 1).0, Outcome::Completed);
    let stored: Vec<u8> = (0x2000_0107..0x2000_010B).map(|a| c.byte(a)).collect();
    assert_eq!(stored, [0, 0xDD, 0xCC, 0]);
    assert_eq!(exec(&mut c, 1).0, Outcome::Completed);
    assert_eq!(c.regs[3], 0xDD);
}

#[test]
fn unallocated_16_bit_miscellaneous_encodings_are_undefined() {
    // 1011 op: 0111 and 1000 are unallocated; REV opc 10 (C2.2.9).
    assert_undefined(&[&[0xB700], &[0xB800], &[0xBA80]]);
}

#[test]
fn it_with_always_as_first_condition_has_only_the_single_instruction_mask() {
    // IT AL with mask 1000 is `IT`; with a longer block (mask 1100) it is CONSTRAINED UNPREDICTABLE (C2.4.66).
    let mut c = cpu(&[0xBFE8]);
    assert_eq!(exec(&mut c, 1).0, Outcome::Completed);
    assert_eq!(c.it, 0xE8);
    assert_undefined(&[&[0xBFEC]]);
}

#[test]
fn branch_with_exchange_to_a_label_and_unallocated_system_instructions_are_undefined() {
    // BLX (immediate) needs Arm state; miscellaneous system opc 0000 is unallocated (C2.3.4.2).
    assert_undefined(&[&[0xF000, 0xC000], &[0xF3BF, 0x8F00]]);
}

#[test]
fn the_unallocated_part_of_the_load_store_and_multiply_space_is_undefined() {
    assert_undefined(&[&[0xF900, 0]]);
}

#[test]
fn ldm_and_stm_without_increment_or_decrement_are_undefined() {
    // P:U = 00 and 11 are the SRS and RFE encodings, which the M profile does not have (C2.3.5).
    assert_undefined(&[&[0xE800, 0], &[0xE980, 0]]);
}

#[test]
fn exclusive_and_acquire_release_forms_with_unallocated_sizes_are_undefined() {
    // STREX family (hw1 0xE8C0): op3 = 00, or size 11; LDREX family (hw1 0xE8D0): op3 = 00 with word size, or
    // size 11.
    assert_undefined(&[
        &[0xE8C1, 0x0000],
        &[0xE8C1, 0x0030],
        &[0xE8D1, 0x0020],
        &[0xE8D1, 0x0030],
    ]);
}

#[test]
fn single_stores_and_loads_with_unallocated_sizes_or_addressing_are_undefined() {
    // Size 11 (hw1[6:5]); a store with hw2[11] = 0 and an offset form that is neither register nor immediate;
    // a sign-extending word load.
    assert_undefined(&[
        &[0xF861, 0x0000],
        &[0xF841, 0x0100],
        &[0xF871, 0x0000],
        &[0xF951, 0x0000],
    ]);
}

#[test]
fn a_byte_load_into_pc_is_a_hint_unless_it_writes_back() {
    // PLD (register) is a NOP: no access, nothing changes; with writeback (`[Rn, #imm]!`) it is UNPREDICTABLE.
    let mut c = cpu(&[0xF811, 0xF000]);
    let before = c.regs;
    assert_eq!(exec(&mut c, 1).0, Outcome::Completed);
    assert_eq!((c.kinds.len(), c.regs[..15] == before[..15]), (0, true));
    assert_undefined(&[&[0xF811, 0xFF00]]);
}

#[test]
fn multiplies_with_reserved_bits_or_operation_codes_are_undefined() {
    // hw2[7:6] must be 00; op2 = 10 has no 32-bit-result multiply; long multiply op2 = 0001 is unallocated.
    assert_undefined(&[&[0xFB01, 0xF040], &[0xFB01, 0xF020], &[0xFB81, 0x0010]]);
}

#[test]
fn data_processing_with_unallocated_operation_codes_is_undefined() {
    // Shifted register and modified immediate op = 0101; plain immediate op = 00001 (C2.3.5, C2.3.6).
    assert_undefined(&[&[0xEAA1, 0x0000], &[0xF0A1, 0x0000], &[0xF211, 0x0000]]);
}

#[test]
fn data_processing_register_needs_ones_in_hw2_and_an_allocated_operation() {
    // hw2[15:12] must be 1111; register shift with op2 != 0000; extend with op1 = 011x; parallel add/subtract with
    // op = 011 or with op2 = 11; miscellaneous with (op1, op2) = (10, 01) (C2.3.8).
    assert_undefined(&[
        &[0xFA01, 0x0000],
        &[0xFA01, 0xF010],
        &[0xFA6F, 0xF080],
        &[0xFAB1, 0xF000],
        &[0xFA81, 0xF030],
        &[0xFAA1, 0xF090],
    ]);
}

#[test]
fn an_extend_without_addend_may_name_pc_but_one_with_an_addend_may_not_name_sp() {
    // SXTH r0, r0 is the form of SXTAH with Rn = PC; SXTAH r0, sp, r0 is UNPREDICTABLE.
    let mut c = cpu(&[0xFA0F, 0xF080]);
    c.regs[0] = 0x1234_8765;
    assert_eq!(exec(&mut c, 1).0, Outcome::Completed);
    assert_eq!(c.regs[0], 0xFFFF_8765);
    assert_undefined(&[&[0xFA0D, 0xF080]]);
}

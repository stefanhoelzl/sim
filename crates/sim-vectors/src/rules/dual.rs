//! The rulings of the dual loads and stores: a word of P 0 and W 0 with sz 11 is UNDEFINSTR [DDI0553 rB.z
//! §C2.3.2.2.2-3 p.506-507], an unaligned one of the others UNALIGNED; the first ruling whose case it is wins.
//! Also the limit of STM T1, whose line the rulings' list touched: its UNPREDICTABLE words.

use super::*;
use crate::format::XPSR_T;
use crate::oracle::layout;

/// A state with the base R2 at `offset` in the data window, the condition of no IT block or a failed one.
fn state(offset: u32, skipped: bool) -> State {
    let mut regs = [layout::DATA + 1; 16];
    regs[2] = layout::DATA + offset;
    State {
        regs,
        xpsr: if skipped { XPSR_T | 0b10 << 10 } else { XPSR_T },
        msp: 0,
        psp: 0,
        primask: 0,
        faultmask: 0,
        basepri: 0,
        control: 0,
        mem: Vec::new(),
        exclusive: None,
    }
}

fn ruled(instruction: &str, word: u32, s: &State) -> Option<Exception> {
    let rule = rule(instruction, "T1").unwrap();
    rule.ruling(word, s).map(|r| r.exception.clone())
}

#[test]
fn a_dual_word_of_p_0_w_0_and_sz_11_is_undefined_where_its_condition_passes() {
    for (instruction, hw1) in [("LDRD (immediate)", 0xE8D2), ("STRD (immediate)", 0xE8C2)] {
        // Bits 7:4 of the second halfword: sz is bits 5:4.
        for op in 0..16u32 {
            let word = hw1 << 16 | 0x0100 | op << 4 | 0xF;
            for offset in 0..4 {
                let expected = (op & 3 == 3).then_some(Exception::UndefInstr);
                assert_eq!(
                    ruled(instruction, word, &state(offset, false)),
                    expected,
                    "{word:08x} {offset}"
                );
                assert_eq!(
                    ruled(instruction, word, &state(offset, true)),
                    None,
                    "{word:08x} skipped"
                );
            }
        }
    }
}

/// P 1 or W 1 is a dual access: UNALIGNED where the base isn't a multiple of 4, whatever its offset's bits.
#[test]
fn a_dual_access_keeps_its_alignment_ruling() {
    for word in [0xE9D2_017F_u32, 0xE8F2_0130, 0xE9F2_01FF] {
        for offset in 0..4 {
            let expected = (offset != 0).then_some(Exception::Unaligned);
            assert_eq!(
                ruled("LDRD (immediate)", word, &state(offset, false)),
                expected,
                "{word:08x}"
            );
        }
    }
    let reason = rule("LDRD (immediate)", "T1")
        .and_then(|r| r.ruling(0xE8D2_017F, &state(0, false)))
        .map(|r| r.reason)
        .unwrap();
    assert!(reason.contains("§C2.3.2.2"), "{reason}");
}

/// STM T1 with writeback is UNPREDICTABLE for an empty list and where Rn is in the list but not its lowest register
/// [DDI0553 rB.z §C2.4.222].
#[test]
fn stm_t1_is_unpredictable_for_an_empty_list_and_rn_not_lowest() {
    let stm = rule("STM, STMIA, STMEA", "T1").unwrap();
    // (Rn, list, UNPREDICTABLE)
    for (n, list, unpredictable) in [
        (1, 0b0000_0000, true),
        (1, 0b0000_0011, true),
        (0, 0b0000_0011, false),
        (2, 0b0000_0011, false),
        (3, 0b0000_1000, false),
        (3, 0b1000_1000, false),
        (7, 0b1000_0001, true),
    ] {
        let word = 0xC000 | n << 8 | list;
        let found = (stm.unpredictable)(Fields::new(word, stm.pattern));
        assert_eq!(found, unpredictable, "n {n} list {list:08b}");
    }
}

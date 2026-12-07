//! The limit of STM T1: its UNPREDICTABLE words.

use super::*;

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
        let found = stm.forbids(stm.fields_of(word));
        assert_eq!(found, unpredictable, "n {n} list {list:08b}");
    }
}

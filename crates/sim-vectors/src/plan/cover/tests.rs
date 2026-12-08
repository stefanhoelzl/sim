//! The covering refuses a word that doesn't hold a row's levels: its pinned columns' and the columns its row shows.

use super::*;
use crate::plan::Column;
use crate::plan::typed::at;

/// LDR (immediate) T3 (`f8d0` | Rn, Rt 0, imm12 4) based on R1 and on SP [DDI0553 rB.z §C2.4.78 p.667]: an offset of
/// the base holds where the base is a register of its own, not SP, which the stack window aligns (`Column::Offset`).
fn plan_and_words() -> (Plan, usize, u32, u32) {
    let plan = Plan::new(at("LDR (immediate)", "T3"));
    let offset = plan
        .columns
        .iter()
        .position(|&c| c == Column::Offset)
        .expect("the column is in the plan");
    (plan, offset, 0xF8D1_0004, 0xF8DD_0004)
}

/// A word holds a pinned level of a column only where it shows it.
#[test]
fn a_word_that_drops_a_pinned_level_is_refused() {
    let (plan, offset, r1, sp) = plan_and_words();
    let cover = Cover::new(&plan);
    let mut pins = vec![None; plan.counts.len()];
    pins[offset] = Some(1);
    assert!(cover.holds_pins(r1, &pins));
    assert!(!cover.holds_pins(sp, &pins));
}

/// A word holds a row only where it shows each level the row shows of the other columns.
#[test]
fn a_word_that_drops_a_rows_level_is_refused() {
    let (plan, offset, r1, sp) = plan_and_words();
    let cover = Cover::new(&plan);
    let mut sets = vec![0; plan.counts.len()];
    sets[offset] = 1 << 1;
    let row = TreeRow {
        levels: vec![0; plan.counts.len()],
        sets,
        word: r1,
        held: Vec::new(),
        effect: None,
        classes: Vec::new(),
        own: false,
        rotations: Vec::new(),
    };
    assert!(cover.holds_row(&row, r1));
    assert!(!cover.holds_row(&row, sp));
}

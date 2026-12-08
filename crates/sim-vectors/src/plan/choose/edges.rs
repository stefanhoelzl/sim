//! An edge two boundaries find is an edge once.

use crate::plan::Plan;
use crate::plan::typed::at;

/// IT of AL (firstcond 1110) stands with a mask of one bit and is UNPREDICTABLE with more [DDI0553 rB.z §C2.4.66
/// p.644]: of the masks 1 to 15, 2, 4, and 8 stand next to an UNPREDICTABLE one, 4 and 8 on both sides, each an edge
/// once.
#[test]
fn an_edge_between_two_unpredictable_values_is_one_edge() {
    let plan = Plan::new(at("IT", "T1"));
    let mask = plan
        .slots
        .iter()
        .position(|s| s.name == "mask")
        .expect("the item is in the list");
    let firstcond = plan
        .slots
        .iter()
        .position(|s| s.name == "firstcond")
        .expect("the column is in the plan");
    let word = plan.slots[firstcond].bits.deposit(0b1110);
    let mut edges = plan.edges(&plan.slots[mask].chooser, word);
    let count = edges.len();
    edges.sort_unstable();
    assert_eq!(edges, [2, 4, 8]);
    assert_eq!(count, 3);
}

//! An architecture's alignment as the transfers the engine's cold paths take
//! (specs/planned/memory-access/code-tracking.md at 53b89502d, "Changes by the author"): an aligned access is one
//! transfer, a split its transfers and the fault after them, a refusal its fault.

use sim::memory::{Transfer, Width};
use sim::{Alignment, FaultKind, Transfers};

#[test]
fn an_alignment_is_its_transfers_and_the_fault_after_them_or_its_refusal() {
    let word = Transfer::new(0x1000, Width::W32).expect("an aligned word transfer at 0x1000");
    assert_eq!(
        Alignment::Aligned(word).transfers(),
        Ok((Transfers::split(0x1000, Width::W32), None))
    );
    let split = Transfers::split(0x1001, Width::W32);
    let then = Some(FaultKind::Unaligned);
    assert_eq!(
        Alignment::Split {
            transfers: split,
            then
        }
        .transfers(),
        Ok((split, then))
    );
    assert_eq!(
        Alignment::Refused(FaultKind::Unaligned).transfers(),
        Err(FaultKind::Unaligned)
    );
}

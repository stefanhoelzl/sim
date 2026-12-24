//! The seam that sets the core's state, `CortexM::state_mut`: what a test writes through it is what the next run reads.

use crate::{BKPT, ENTRY, at, core};

/// `ADDS r0, r1, r2` (T1 [DDI0553 rB.z §C2.4.7]) adds the two registers written between the reset and the run; from the
/// pc written, past an `ADDS r0, #1` (T2) at the entry.
#[test]
fn a_run_reads_the_registers_written_through_the_seam() {
    let mut core = core(&[0x3001, 0x1888, BKPT]);
    let state = core.state_mut();
    (state.r[1], state.r[2], state.pc) = (3, 4, ENTRY + 2);
    core.run_until(at(100));
    assert_eq!((core.state().r[0], core.state().pc), (7, ENTRY + 4));
}

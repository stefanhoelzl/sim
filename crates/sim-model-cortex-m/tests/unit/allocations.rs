//! Runtime hygiene (coding-guidelines.md, "Runtime hygiene"; specs/architecture/translator.md, "Compiling allocates
//! nothing"):
//! once its blocks are compiled, a core's runs until an instant, its stops there, its halts at a breakpoint, and its
//! resumes allocate nothing, measured with `sim_test_support::allocations`.

use sim_arch_armv8m::Stop as Reason;
use sim_test_support::allocations;

use crate::{BKPT, ENTRY, at, core};

/// `adds r0, #1` (T2, §C2.4.5); `lsls r1, r0, #28` (T1, §C2.4.84); `bne` back to the `adds` (T1, §C2.4.19, -8); `bkpt`;
/// `b` back to the `adds` (T2, -12): a halt every 16 loops.
const HALT_EVERY_16: [u16; 5] = [0x3001, 0x0701, 0xD1FC, BKPT, 0xE7FA];

#[test]
fn runs_until_an_instant_halts_and_resumes_allocate_nothing() {
    let mut core = core(&HALT_EVERY_16);
    for _ in 0..2 {
        core.run_until(at(1_000));
        assert_eq!(core.stop().map(|s| s.reason), Some(Reason::Halted));
        assert_eq!(core.resume(ENTRY + 8), Ok(()));
    }
    let (mut halts, mut deadlines) = (0, 0);
    let counted = allocations(|| {
        for _ in 0..200 {
            core.run_until(at(core.cycles().get() + 10));
            if core.stop().is_some() {
                halts += 1;
                let resumed = core.resume(core.state().pc + 2);
                assert_eq!(resumed, Ok(()));
            } else {
                deadlines += 1;
            }
        }
    });
    assert!(halts > 0 && deadlines > 0, "{halts} {deadlines}");
    assert_eq!(counted, 0);
}

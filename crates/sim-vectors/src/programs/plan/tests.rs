//! What the plan's constants are made of.

use super::*;

/// A claim's end is BKPT 0 or a sleep, with its log; VECTPENDING stands at bits 20:12.
#[test]
fn a_claim_has_its_end_and_its_log() {
    let log = &[Is(1), InThread(0)];
    let [ended, slept] = [claim, asleep].map(|make| make(log));
    assert_eq!((ended.end, ended.log), (End::Bkpt(0), &log[..]));
    assert_eq!((slept.end, slept.log), (End::Sleep, &log[..]));
    assert_eq!([PENDSV, IRQ125].map(pending), [0xE000, 0x8_D000]);
}

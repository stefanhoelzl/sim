//! Stack limit checks end to end (specs/architecture/fp-and-stack-limit.md "Stack limits", "Guarantees"): the first
//! non-zero `MSPLIM` write is a translation configuration change (the next run flushes the code cache and translates
//! with the checks), an SP write below the limit raises STKOF without writing SP, and a zero limit changes nothing.

use sim_cortex_m::CortexM;

use crate::support::*;

/// `CFSR.UFSR.STKOF` [DDI0553 rB.z §D1.2.270 p.1897-1899].
const STKOF_BIT: u32 = 1 << 20;
/// `HFSR.FORCED`: the disabled `UsageFault` escalates to `HardFault`.
const FORCED: u32 = 1 << 30;

fn sp(r: &Testbed) -> u32 {
    r.m.core::<CortexM>().unwrap().registers().r[13]
}

#[test]
fn a_non_zero_limit_flushes_the_code_and_an_sp_write_below_it_raises_stkof() {
    let mut r = counted_testbed(STKOF, sim_machine::EngineConfig::default());
    r.m.run_for(us(2)).unwrap();
    assert_eq!(
        r.m.profiler().counts()[sim_profile::Counter::Flushes],
        1,
        "the first non-zero MSPLIM changed the translation configuration"
    );
    assert_eq!(r.word(CFSR_AT) & STKOF_BIT, STKOF_BIT, "UFSR.STKOF");
    assert_eq!(
        r.word(HFSR_AT) & FORCED,
        FORCED,
        "UsageFault disabled: escalated"
    );
    assert_eq!(r.word(A), 0, "the instruction after the SUB did not run");
    assert_eq!(
        sp(&r),
        0x2001_0000 - 0x20,
        "SUB SP did not write SP: the HardFault frame is below the initial SP"
    );
}

#[test]
fn a_zero_limit_changes_no_translation_and_faults_nothing() {
    let mut r = counted_testbed(STKOF_ZERO, sim_machine::EngineConfig::default());
    r.m.run_for(us(2)).unwrap();
    assert_eq!(r.m.profiler().counts()[sim_profile::Counter::Flushes], 0);
    assert_eq!(r.word(CFSR_AT), 0);
    assert_eq!(r.word(A), 1, "the SUB completed");
    assert_eq!(sp(&r), 0x2001_0000 - 0x200);
}

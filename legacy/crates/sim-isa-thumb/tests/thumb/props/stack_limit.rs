//! The stack limit check against its definition (fp-and-stack-limit.md "Stack limits"): for every SP-writing form and any
//! limit (a multiple of 8), the instruction raises STKOF exactly when the checked value (the new SP, or the
//! lower of the old and new SP for a writeback form) is below the limit; otherwise it completes with the new SP.

use proptest::prelude::*;

use crate::cpu::{Outcome, step};
use crate::stack_limit::{STKOF, forms, limited};

/// A limit: anywhere, or within 64 bytes of `around`.
fn limit(around: u32) -> impl Strategy<Value = u32> {
    prop_oneof![
        any::<u32>(),
        (around.wrapping_sub(64)..around.wrapping_add(64)),
    ]
    .prop_map(|v| v & !7)
}

proptest! {
    #![proptest_config(ProptestConfig {
        cases: crate::cases::cases(2_000),
        failure_persistence: None,
        ..ProptestConfig::default()
    })]

    #[test]
    fn an_sp_write_faults_exactly_below_the_limit(form in 0..forms().len(), l in limit(crate::stack_limit::SP)) {
        let forms = forms();
        let f = &forms[form];
        let mut cpu = limited(f, l);
        let before = cpu.clone();
        let outcome = step(&mut cpu);
        if f.checked < l {
            prop_assert_eq!(outcome, STKOF, "{}", f.name);
            prop_assert_eq!(cpu.regs, before.regs, "{}: nothing written", f.name);
            prop_assert_eq!(cpu.mem, before.mem, "{}: nothing stored", f.name);
        } else {
            prop_assert_eq!(outcome, Outcome::Completed, "{}", f.name);
            prop_assert_eq!(cpu.regs[13], f.new_sp, "{}", f.name);
        }
    }
}

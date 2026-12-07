//! The room a `BlockOut` reserves is a block's of the cap of any instance: a fresh one writes it without an allocation
//! (coding-guidelines.md, "Runtime hygiene").

use sim_test_support::allocations;

use super::super::{BlockKey, BlockOut, CODE, Instance, Translate, layout, ram_only};
use super::{OUTSIDE, halfwords, isa, samples, space};
use crate::Resolution;
use crate::translate::decode;

/// MRS or MSR (T1, §C2.4.125, §C2.4.126) of the form `[hw1, hw2]` (MRS r1, or MSR from r1 with one mask) with every
/// `SYSm`: the instructions whose code depends most on a field.
fn special([hw1, form]: [u16; 2]) -> impl Iterator<Item = (String, Instance)> {
    (0..256_u16).filter_map(move |sysm| {
        let hw2 = form | sysm;
        let name = format!("{hw1:04x} {hw2:04x}");
        decode(hw1, hw2).ok().map(|instance| (name, instance))
    })
}

/// A fresh `BlockOut` writes 48 of each of `instances` without an allocation. (One whose instance ends the block writes it
/// once.)
fn check_no_allocation(instances: &[(String, Instance)]) {
    for layout in [layout(), ram_only()] {
        let isa = isa(|_| 1, |_| Resolution::Execute);
        let mut out = BlockOut::new(layout);
        for (name, instance) in instances {
            let space = space(&halfwords(instance).repeat(48));
            let key = BlockKey {
                pc: CODE,
                word: OUTSIDE,
            };
            let counted = allocations(|| {
                out.clear();
                let written = isa.translate(&space, key, &mut out);
                assert!(written.is_ok() && out.finish().is_ok());
            });
            assert_eq!(counted, 0, "{name}");
        }
    }
}

/// A block of the cap of any sample of `encoding` allocates nothing.
pub(in crate::translate::tests) fn check_encoding(encoding: &str) {
    let samples: Vec<(String, Instance)> = samples(encoding).collect();
    check_no_allocation(&samples);
}

/// A block of the cap of any MRS or MSR of the form `form` with each `SYSm` allocates nothing.
fn check_special(form: [u16; 2]) {
    check_no_allocation(&special(form).collect::<Vec<_>>());
}

/// A test per form, MRS and MSR with each mask, every `SYSm` each: since a reserved `SYSm` and an MSR of another mask
/// decode (hw-oracle feature 4), one test of all of them passes the unit tests' 300 ms of CPU under coverage.
mod a_block_of_the_cap_of_any_special_register_access_allocates_nothing {
    use super::check_special;

    sim_test_support::test_each!(check_special; [
        mrs = [0xF3EF, 0x8100],
        msr_mask_01 = [0xF381, 0x8400],
        msr_mask_10 = [0xF381, 0x8800],
        msr_mask_11 = [0xF381, 0x8C00],
    ]);
}

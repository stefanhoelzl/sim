//! The room a `BlockOut` reserves is a block's of the cap of any instance: a fresh one writes it without an allocation
//! (coding-guidelines.md, "Runtime hygiene").

use sim_test_alloc::allocations;

use super::super::{BlockKey, BlockOut, CODE, Instance, Translate, layout, ram_only};
use super::{OUTSIDE, halfwords, isa, samples, space};
use crate::Resolution;
use crate::translate::decode;

/// MRS and MSR (T1, §C2.4.125, §C2.4.126) of every `SYSm`, MSR with each mask: the instructions whose code depends most on
/// a field.
fn special() -> impl Iterator<Item = (String, Instance)> {
    (0..256_u16)
        .flat_map(|sysm| {
            let msr = [0x8400, 0x8800, 0x8C00].map(|mask| [0xF381, mask | sysm]);
            msr.into_iter().chain([[0xF3EF, 0x8100 | sysm]])
        })
        .filter_map(|[hw1, hw2]| {
            let name = format!("{hw1:04x} {hw2:04x}");
            decode(hw1, hw2).ok().map(|instance| (name, instance))
        })
}

/// A fresh `BlockOut` writes 48 of any one instance without an allocation. (One whose instance ends the block writes it
/// once.)
#[test]
fn a_block_of_the_cap_of_any_instance_allocates_nothing() {
    for layout in [layout(), ram_only()] {
        let isa = isa(|_| 1, |_| Resolution::Execute);
        let mut out = BlockOut::new(layout);
        for (name, instance) in samples().chain(special()) {
            let space = space(&halfwords(&instance).repeat(48));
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

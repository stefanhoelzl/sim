//! Every instruction of the bench `CoreMark` build (tests/data/coremark-s1.txt) decodes and translates; only
//! `UDF` traps as UNDEFINED.

use sim_ir::Terminator;
use sim_isa_thumb::{ItState, Trap};

use crate::cpu::translate;

const FIXTURE: &str = include_str!("../data/coremark-s1.txt");

#[test]
fn every_coremark_instruction_translates() {
    let mut count = 0;
    for line in FIXTURE.lines().filter(|l| !l.starts_with('#')) {
        let mut cols = line.split('\t');
        let (insn, it, text) = (
            cols.next().unwrap_or(""),
            cols.next().unwrap_or(""),
            cols.next().unwrap_or(""),
        );
        let hws: Vec<u16> = insn
            .split(' ')
            .map(|h| u16::from_str_radix(h, 16).expect("halfword"))
            .collect();
        let it = ItState::new(u8::from_str_radix(it, 16).expect("itstate"));
        let mut fetch = |a: u32| hws.get(a as usize / 2).copied();
        let t = translate(&mut fetch, 0, it, 1).unwrap_or_else(|e| panic!("{line}: {e:?}"));
        assert_eq!(t.len as usize, 2 * hws.len(), "{line}");
        let undefined = t.block.exit() == Terminator::Trap(Trap::Undefined.id());
        assert_eq!(undefined, text.starts_with("udf"), "{line}");
        count += 1;
    }
    assert!(count > 1500, "{count} encodings");
}

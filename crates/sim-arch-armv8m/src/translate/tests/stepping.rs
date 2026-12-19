//! The stepping version's own cases in `Armv8m::write_block` (specs/architecture/exceptions.md, "The stepping
//! version"): the version of a block entered with EPSR.T 0, its INVSTATE, has its first boundary too; and a version
//! whose first fetch faults gives the fault, as the block does.

use sim::{AccessKind, BlockKey, BlockOut, Fault, FaultKind, Translate as _};

use super::{CODE, Recorder, arch, code_only, layout};

/// NOP (T1, §C2.4.128).
const NOP: u16 = 0xBF00;

#[test]
fn the_version_of_an_invstate_block_checks_the_deadline_at_its_start() {
    let space = code_only(&NOP.to_le_bytes());
    let mut out = BlockOut::new(layout());
    let key = BlockKey { pc: CODE, word: 0 };
    arch()
        .translate_stepping(&mut Recorder::new(&space), key, &mut out)
        .expect("the INVSTATE version translates");
    let words: Vec<(u32, u32)> = out.boundaries().iter().map(|b| (b.pc, b.word)).collect();
    assert_eq!(words, [(CODE, 0)]);
    assert!(out.finish().is_ok());
}

#[test]
fn a_block_and_its_version_whose_first_fetch_faults_give_the_fault() {
    // An execute-never address, of the Peripheral region [DDI0553 rB.z §E2.1.48 p.1942].
    let space = code_only(&NOP.to_le_bytes());
    let pc = 0x4000_0000;
    let key = BlockKey { pc, word: 1 << 8 };
    let fault = Fault {
        kind: FaultKind::ExecuteNever,
        addr: pc,
        access: AccessKind::Fetch,
    };
    let mut out = BlockOut::new(layout());
    let arch = arch();
    let block = arch.translate(&mut Recorder::new(&space), key, &mut out);
    out.clear();
    let version = arch.translate_stepping(&mut Recorder::new(&space), key, &mut out);
    assert_eq!((block, version), (Err(fault), Err(fault)));
}

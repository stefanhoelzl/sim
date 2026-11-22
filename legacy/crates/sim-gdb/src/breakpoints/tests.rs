use super::*;
use crate::tests::{Fake, fails_on_every_fault};

const CODE: u32 = 0x2000_0100;

/// A target with code at [`CODE`] and stale comparators, and the breakpoints attached to it.
fn attached(num_code: u32) -> (Fake, Breakpoints) {
    let mut t = Fake::new();
    t.num_code = num_code;
    t.comps = [0xFFFF_FFFF; 8];
    for i in 0..16 {
        t.put(CODE + 2 * i, &(0x4600 + i).to_le_bytes()[..2]);
    }
    let mut b = Breakpoints::default();
    b.attach(&mut t).unwrap();
    (t, b)
}

#[test]
fn attaching_counts_and_clears_the_comparators_and_enables_the_fpb() {
    let (t, b) = attached(8);
    assert_eq!(b.comparators, 8);
    assert_eq!(t.comps, [0; 8]);
    assert!(t.fp_enable);
    let (t, b) = attached(0x14);
    assert_eq!(b.comparators, 0x14, "NUM_CODE [14:12]:[7:4]");
    assert_eq!(t.comps, [0; 8]);
    let (t, b) = attached(2);
    assert_eq!(b.comparators, 2);
    assert_eq!(t.comps[2..], [0xFFFF_FFFF; 6], "only the implemented ones");
}

#[test]
fn breakpoints_take_free_comparators_first() {
    let (mut t, mut b) = attached(2);
    b.insert(&mut t, CODE + 1, true).unwrap();
    b.insert(&mut t, CODE + 4, false).unwrap();
    assert_eq!(
        t.comps[..2],
        [CODE | 1, (CODE + 4) | 1],
        "BPADDR | BE, bit 0 of the address ignored"
    );
    b.insert(&mut t, CODE, true).unwrap();
    assert_eq!(
        t.comps[..2],
        [CODE | 1, (CODE + 4) | 1],
        "a set breakpoint stays"
    );
    assert_eq!(
        b.insert(&mut t, CODE + 8, true),
        Err(InsertError::NoComparator)
    );
    b.remove(&mut t, CODE).unwrap();
    assert_eq!(t.comps[..2], [0, (CODE + 4) | 1]);
    b.insert(&mut t, CODE + 8, true).unwrap();
    assert_eq!(t.comps[0], (CODE + 8) | 1, "the freed comparator is reused");
}

#[test]
fn a_software_breakpoint_falls_back_to_bkpt_and_restores_the_code() {
    let (mut t, mut b) = attached(1);
    b.insert(&mut t, CODE, false).unwrap();
    b.insert(&mut t, CODE + 6, false).unwrap();
    assert_eq!(t.get(CODE + 6, 2), [0x00, 0xBE], "BKPT #0");
    assert_eq!(
        t.get(CODE, 2),
        [0x00, 0x46],
        "on the comparator, not in memory"
    );
    b.remove(&mut t, CODE + 7).unwrap();
    assert_eq!(t.get(CODE + 6, 2), [0x03, 0x46]);
    b.remove(&mut t, CODE + 6).unwrap();
    assert_eq!(
        t.get(CODE + 6, 2),
        [0x03, 0x46],
        "removing a removed one changes nothing"
    );
}

#[test]
fn a_bkpt_write_that_does_not_take_is_a_fault() {
    let (mut t, mut b) = attached(0);
    t.rom = Some(CODE);
    assert_eq!(
        b.insert(&mut t, CODE, false),
        Err(InsertError::Memory(MemFault {
            addr: Addr::new(CODE)
        }))
    );
    b.clear(&mut t).unwrap();
    assert_eq!(t.get(CODE, 2), [0x00, 0x46], "nothing was set");
}

#[test]
fn clearing_removes_every_breakpoint() {
    let (mut t, mut b) = attached(1);
    b.insert(&mut t, CODE, true).unwrap();
    b.insert(&mut t, CODE + 2, false).unwrap();
    b.clear(&mut t).unwrap();
    assert_eq!(t.comps[0], 0);
    assert_eq!(t.get(CODE + 2, 2), [0x01, 0x46]);
    assert!(b.set.is_empty());
}

#[test]
fn every_fault_of_the_access_port_is_reported() {
    fails_on_every_fault(Fake::new, |t| Breakpoints::default().attach(t));
    let set = |soft: bool| {
        move |t: &mut Fake| {
            let mut b = Breakpoints {
                comparators: usize::from(!soft),
                ..Breakpoints::default()
            };
            b.insert(t, CODE, false)?;
            b.remove(t, CODE)?;
            b.insert(t, CODE, false)?;
            b.clear(t).map_err(InsertError::from)
        }
    };
    fails_on_every_fault(Fake::new, set(true));
    fails_on_every_fault(Fake::new, set(false));
}

use super::*;
use crate::tests::{Fake, fails_on_every_fault};

/// The size of the `g` data: 17 core words, msp, psp, four mask bytes, two limits, 16 doubles, FPSCR.
const ALL: usize = 17 * 4 + 2 * 4 + 4 + 2 * 4 + 16 * 8 + 4;

fn core() -> Fake {
    let mut t = Fake::new();
    for sel in 0..=0x21 {
        t.regs.insert(sel, 0x1000 + u32::from(sel));
    }
    t.regs.insert(SPECIAL, 0x0302_0100);
    for s in 0..32 {
        t.regs.insert(0x40 + s, 0x5000 + u32::from(s));
    }
    t
}

#[test]
fn the_rows_name_their_selection_and_type() {
    let w = word("r1", "int", 1);
    assert_eq!((w.name, w.ty, w.source), ("r1", "int", Source::Word(1)));
    let s = special("control", 3);
    assert_eq!((s.ty, s.source), ("int", Source::Special(3)));
    let d = double("d2", 2);
    assert_eq!(
        (d.ty, d.source),
        ("ieee_double", Source::Double(0x44)),
        "s4, s5"
    );
}

#[test]
fn the_description_numbers_the_registers_in_feature_order() {
    let xml = description();
    let names: Vec<&str> = xml
        .split("<reg name=\"")
        .skip(1)
        .map(|r| &r[..r.find('"').unwrap()])
        .collect();
    assert_eq!(names.len(), 42);
    assert_eq!(&names[..2], ["r0", "r1"]);
    assert_eq!(&names[13..17], ["sp", "lr", "pc", "xpsr"]);
    assert_eq!(
        &names[17..25],
        [
            "msp",
            "psp",
            "primask",
            "basepri",
            "faultmask",
            "control",
            "msplim",
            "psplim"
        ]
    );
    assert_eq!((names[25], names[40], names[41]), ("d0", "d15", "fpscr"));
}

#[test]
fn the_description_names_the_arm_features_and_register_types() {
    let xml = description();
    assert!(
        xml.starts_with("<?xml version=\"1.0\"?>\n<!DOCTYPE target SYSTEM \"gdb-target.dtd\">")
    );
    assert!(xml.contains("<architecture>arm</architecture>"));
    let features: Vec<usize> = [
        "org.gnu.gdb.arm.m-profile",
        "org.gnu.gdb.arm.m-system",
        "org.gnu.gdb.arm.vfp",
    ]
    .iter()
    .map(|f| xml.find(&format!("<feature name=\"{f}\">")).unwrap())
    .collect();
    assert!(features.is_sorted(), "{features:?}");
    assert!(xml.contains("<reg name=\"pc\" bitsize=\"32\" type=\"code_ptr\"/>"));
    assert!(xml.contains("<reg name=\"control\" bitsize=\"8\" type=\"int\"/>"));
    assert!(xml.contains("<reg name=\"d15\" bitsize=\"64\" type=\"ieee_double\"/>"));
    assert!(xml.ends_with("</feature>\n</target>\n"));
}

#[test]
fn registers_read_through_dcrsr_by_their_selection() {
    let mut t = core();
    assert_eq!(
        read_register(&mut t, 0).unwrap(),
        Some(0x1000_u32.to_le_bytes().to_vec())
    );
    assert_eq!(
        read_register(&mut t, PC).unwrap(),
        Some(0x100F_u32.to_le_bytes().to_vec())
    );
    assert_eq!(
        read_register(&mut t, 16).unwrap(),
        Some(0x1010_u32.to_le_bytes().to_vec()),
        "xpsr"
    );
    assert_eq!(
        read_register(&mut t, 18).unwrap(),
        Some(0x1012_u32.to_le_bytes().to_vec()),
        "psp"
    );
    assert_eq!(read_register(&mut t, 20).unwrap(), Some(vec![1]), "basepri");
    assert_eq!(
        read_register(&mut t, 24).unwrap(),
        Some(0x101F_u32.to_le_bytes().to_vec()),
        "psplim"
    );
    let d1 = [0x5002_u32.to_le_bytes(), 0x5003_u32.to_le_bytes()].concat();
    assert_eq!(read_register(&mut t, 26).unwrap(), Some(d1), "d1 = s3:s2");
    assert_eq!(
        read_register(&mut t, 41).unwrap(),
        Some(0x1021_u32.to_le_bytes().to_vec()),
        "fpscr"
    );
    assert_eq!(read_register(&mut t, 42).unwrap(), None);
}

#[test]
fn registers_write_through_dcrdr_and_a_mask_byte_keeps_the_others() {
    let mut t = core();
    assert!(write_register(&mut t, 3, &0xCAFE_u32.to_le_bytes()).unwrap());
    assert_eq!(t.reg(3), 0xCAFE);
    assert!(write_register(&mut t, 22, &[0x02]).unwrap(), "control");
    assert_eq!(t.reg(SPECIAL), 0x0202_0100);
    assert!(write_register(&mut t, 40, &0x1122_3344_5566_7788_u64.to_le_bytes()).unwrap());
    assert_eq!(
        (t.reg(0x5E), t.reg(0x5F)),
        (0x5566_7788, 0x1122_3344),
        "d15 = s31:s30"
    );
    assert!(!write_register(&mut t, 3, &[1, 2]).unwrap(), "wrong size");
    assert!(
        !write_register(&mut t, 42, &[0; 4]).unwrap(),
        "no such register"
    );
}

#[test]
fn the_whole_set_reads_and_writes_in_order() {
    let mut t = core();
    let all = read_all(&mut t).unwrap();
    assert_eq!(all.len(), ALL);
    assert_eq!(all[..4], 0x1000_u32.to_le_bytes());
    assert_eq!(
        all[76..80],
        [0, 1, 2, 3],
        "primask, basepri, faultmask, control"
    );
    assert_eq!(all[ALL - 4..], 0x1021_u32.to_le_bytes());
    let mut new = all.clone();
    new[0] = 0xEE;
    new[79] = 0x01;
    let mut u = core();
    assert!(write_all(&mut u, &new).unwrap());
    assert_eq!(read_all(&mut u).unwrap(), new);
    assert!(!write_all(&mut u, &new[1..]).unwrap(), "short");
}

#[test]
fn every_fault_of_the_access_port_is_reported() {
    for n in [0, 20, 26] {
        fails_on_every_fault(core, |t| read_register(t, n));
        fails_on_every_fault(core, |t| {
            write_register(t, n, &read_register(&mut core(), n).unwrap().unwrap())
        });
    }
    fails_on_every_fault(core, |t| read_all(t));
    fails_on_every_fault(core, |t| write_all(t, &read_all(&mut core()).unwrap()));
}

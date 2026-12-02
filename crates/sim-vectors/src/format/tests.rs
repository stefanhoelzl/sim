use super::*;

/// A state with R13 the main stack pointer.
fn state(n: u32) -> State {
    let mut regs = [n; 16];
    regs[13] = 0x1030_0800;
    State {
        regs,
        xpsr: XPSR_T,
        msp: 0x1030_0800,
        psp: 0x1030_0400,
        primask: 1,
        faultmask: 0,
        basepri: 0x20,
        control: 1,
        mem: vec![],
        exclusive: None,
    }
}

#[test]
fn instructions_are_halfwords_in_hex_the_first_first_and_little_endian_in_memory() {
    let wide = Insn::Wide(0xf102, 0x0301);
    assert_eq!(wide.to_string(), "f102 0301");
    assert_eq!(wide.bytes(), [0x02, 0xf1, 0x01, 0x03]);
    assert_eq!(wide.size(), 4);
    let narrow = Insn::Narrow(0x4408);
    assert_eq!(
        (narrow.to_string(), narrow.bytes(), narrow.size()),
        ("4408".into(), vec![0x08, 0x44], 2)
    );
    assert_eq!("f102 0301".parse(), Ok(wide));
    assert_eq!("4408".parse(), Ok(narrow));
    for bad in [
        "",
        "1 2 3",
        "f10 0301",
        "f102 03011",
        "g102",
        "4408 0000 0000",
    ] {
        assert_eq!(
            bad.parse::<Insn>(),
            Err(FormatError::Insn(bad.into())),
            "{bad}"
        );
    }
}

#[test]
fn hex_round_trips_and_rejects_odd_lengths_and_other_characters() {
    assert_eq!(to_hex(&[0x00, 0xab, 0x10]), "00ab10");
    assert_eq!(from_hex("00ab10"), Ok(vec![0x00, 0xab, 0x10]));
    assert_eq!(from_hex(""), Ok(vec![]));
    assert_eq!(from_hex("abc"), Err(FormatError::Hex("abc".into())));
    assert_eq!(from_hex("zz"), Err(FormatError::Hex("zz".into())));
    assert_eq!(from_hex("az"), Err(FormatError::Hex("az".into())));
}

#[test]
fn changed_runs_reports_only_the_bytes_that_changed() {
    let block = |addr, data: &[u8]| Block {
        addr,
        data: data.to_vec(),
    };
    let before = [block(0x100, &[1, 2, 3, 4, 5]), block(0x200, &[0, 0])];
    let after = [block(0x100, &[1, 9, 9, 4, 7]), block(0x200, &[0, 0])];
    assert_eq!(
        changed_runs(&before, &after),
        vec![block(0x101, &[9, 9]), block(0x104, &[7])]
    );
    assert_eq!(changed_runs(&before, &before), vec![]);
}

#[test]
fn a_block_knows_its_extent() {
    let b = Block {
        addr: 0x100,
        data: vec![0; 8],
    };
    assert_eq!(b.end(), 0x108);
    assert!(b.contains(0x100, 8) && b.contains(0x104, 4));
    assert!(!b.contains(0xff, 2) && !b.contains(0x105, 4));
    let top = Block {
        addr: u32::MAX,
        data: vec![0],
    };
    assert_eq!(top.end(), 1 << 32);
}

#[test]
fn a_disagreement_record_serializes_each_oracles_outcome() {
    let d = Disagreement {
        id: "adr-T1-1".into(),
        class: "ADR".into(),
        encoding: "T1".into(),
        insn: Insn::Narrow(0xa000),
        initial: state(3),
        outcomes: BTreeMap::from([
            (
                "qemu".to_owned(),
                Outcome::Exception(Exception::Other("x".into())),
            ),
            ("unicorn".to_owned(), Outcome::Exception(Exception::Svc)),
        ]),
    };
    let text = serde_json::to_string(&d).unwrap();
    assert!(text.contains(
        "\"qemu\":{\"exception\":{\"other\":\"x\"}},\"unicorn\":{\"exception\":\"svc\"}"
    ));
    assert_eq!(serde_json::from_str::<Disagreement>(&text).unwrap(), d);
    let pretty = d.to_json().unwrap();
    assert!(pretty.contains("\n  \"class\": "), "{pretty}");
    assert_eq!(serde_json::from_str::<Disagreement>(&pretty).unwrap(), d);
}

#[test]
fn a_value_json_cannot_hold_is_an_error_not_an_empty_text() {
    let keyed_by_pairs = BTreeMap::from([((1u8, 2u8), 3u8)]);
    let json = |m: &BTreeMap<(u8, u8), u8>| serde_json::to_string(m).map_err(FormatError::from);
    assert!(matches!(json(&keyed_by_pairs), Err(FormatError::Json(_))));
    assert_eq!(json(&BTreeMap::<(u8, u8), u8>::new()), Ok("{}".to_owned()));
}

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

fn vector(n: u32) -> Vector {
    let initial = state(n);
    let outcome = if n == 0 {
        Outcome::Exception(Exception::UndefInstr)
    } else {
        Outcome::Final(Box::new(Final {
            regs: initial.regs,
            xpsr: initial.xpsr,
            msp: initial.msp,
            psp: initial.psp,
            primask: 0,
            faultmask: 0,
            basepri: 0,
            control: 0,
            writes: vec![Block {
                addr: 0x1020_0000,
                data: vec![0xab],
            }],
        }))
    };
    Vector {
        name: format!("adr/{n:04} T1 a000"),
        encoding: "T1".into(),
        insn: Insn::Narrow(0xa000),
        initial,
        outcome,
        ruled: None,
    }
}

fn file(tests: Vec<Vector>) -> VectorFile {
    VectorFile {
        format: FORMAT,
        class: "ADR".into(),
        isa: ISA.into(),
        seed: 7,
        oracles: vec!["unicorn".into(), "qemu".into()],
        tests,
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
fn a_file_is_its_header_and_one_vector_per_line_and_reads_back() {
    let f = file(vec![vector(0), vector(1)]);
    let text = f.to_json().unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 4, "{text}");
    assert!(
        lines[0].starts_with("{\"format\":3,\"class\":\"ADR\","),
        "{}",
        lines[0]
    );
    assert!(lines[0].ends_with("\"tests\":["), "{}", lines[0]);
    assert!(lines[1].starts_with("{\"name\":\"adr/0000 T1 a000\",") && lines[1].ends_with("},"));
    assert!(lines[2].contains("\"writes\":[{\"addr\":270532608,\"data\":\"ab\"}]"));
    assert_eq!(lines[3], "]}");
    assert!(text.ends_with('\n'));
    assert_eq!(VectorFile::parse(&text), Ok(f));
    let empty = file(vec![]);
    assert_eq!(VectorFile::parse(&empty.to_json().unwrap()), Ok(empty));
}

#[test]
fn a_rule_set_outcome_names_its_rule_and_the_others_outcomes_and_reads_back() {
    let plain = vector(0);
    assert!(!json(&plain).unwrap().contains("ruled"), "absent, not null");
    let ruled = Vector {
        outcome: Outcome::Exception(Exception::Bkpt),
        ruled: Some(Ruled {
            rule: "BKPT T1: why".into(),
            others: BTreeMap::from([(
                "qemu".to_owned(),
                Outcome::Exception(Exception::Other("forced".into())),
            )]),
        }),
        ..plain
    };
    let text = json(&ruled).unwrap();
    assert!(
        text.ends_with(
            "\"outcome\":{\"exception\":\"bkpt\"},\"ruled\":{\"rule\":\"BKPT T1: why\",\
             \"others\":{\"qemu\":{\"exception\":{\"other\":\"forced\"}}}}}"
        ),
        "{text}"
    );
    let f = file(vec![ruled]);
    assert_eq!(VectorFile::parse(&f.to_json().unwrap()), Ok(f));
}

#[test]
fn a_state_carries_both_stack_pointers_and_the_special_registers() {
    let text = file(vec![vector(1)]).to_json().unwrap();
    for field in [
        "\"msp\":271583232",
        "\"psp\":271582208",
        "\"primask\":1",
        "\"faultmask\":0",
        "\"basepri\":32",
        "\"control\":1",
    ] {
        assert!(text.contains(field), "{field}: {text}");
    }
    // No memory, no monitor: the fields are left out.
    assert!(!text.contains("\"mem\"") && !text.contains("\"exclusive\""));
}

#[test]
fn r13_is_the_stack_pointer_control_selects() {
    let mut process = vector(1);
    process.initial.control = SPSEL;
    let text = file(vec![process.clone()]).to_json().unwrap();
    assert_eq!(
        VectorFile::parse(&text),
        Err(FormatError::StackPointer("adr/0001 T1 a000".into()))
    );
    process.initial.regs[13] = process.initial.psp;
    let ok = file(vec![process]);
    assert_eq!(VectorFile::parse(&ok.to_json().unwrap()), Ok(ok));
    let mut main = vector(2);
    main.initial.regs[13] = main.initial.psp;
    assert!(VectorFile::parse(&file(vec![main]).to_json().unwrap()).is_err());
}

#[test]
fn another_format_or_malformed_json_is_an_error() {
    let mut old = file(vec![]);
    old.format = 1;
    assert_eq!(
        VectorFile::parse(&old.to_json().unwrap()),
        Err(FormatError::Version(1))
    );
    assert!(matches!(VectorFile::parse("{"), Err(FormatError::Json(_))));
    let bad_insn = file(vec![vector(1)])
        .to_json()
        .unwrap()
        .replace("\"a000\"", "\"a0\"");
    assert!(matches!(VectorFile::parse(&bad_insn), Err(FormatError::Json(e)) if e.contains("a0")));
    let bad_hex = file(vec![vector(1)])
        .to_json()
        .unwrap()
        .replace("\"ab\"", "\"a\"");
    assert!(matches!(VectorFile::parse(&bad_hex), Err(FormatError::Json(e)) if e.contains("hex")));
}

#[test]
fn an_instruction_or_a_blocks_data_that_isnt_a_string_is_an_error() {
    let text = file(vec![vector(1)]).to_json().unwrap();
    for bad in [text.replace("\"a000\"", "5"), text.replace("\"ab\"", "5")] {
        assert!(matches!(VectorFile::parse(&bad), Err(FormatError::Json(_))));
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
        id: "adr-s1-T1-1".into(),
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
    assert!(matches!(json(&keyed_by_pairs), Err(FormatError::Json(_))));
    assert_eq!(json(&BTreeMap::<(u8, u8), u8>::new()), Ok("{}".to_owned()));
}

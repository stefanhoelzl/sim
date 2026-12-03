//! The tests of format A: a header line, then a line a vector, read and written back byte for byte.

use super::*;

/// A file of three vectors: a completion with writes and a monitor, an exception, and a ruled outcome whose other
/// oracle completed.
const TEXT: &str = "\
A|ADD (immediate)|armv8m.main+dsp|unicorn qemu
T3 0c5|f102 0301|0 1 2 3 4 5 6 7 8 9 a b c 10300ff0 e 10102000|1000000 10300ff0 10300c00 0 0 20 0|10200000:78563412 10200010:00ff|10200000:4|r3=2 xpsr=81000000 w=10200001:aa w=10200010:01
T3 0c5+n=3,m:80000000|f102 0301|0 0 0 0 0 0 0 0 0 0 0 0 0 10300c00 0 10102002|1000000 10300ff0 10300c00 1 0 0 3|||!undef_instr
T1 unaligned1|e9c2 0101|0 0 10200001 0 0 0 0 0 0 0 0 0 0 10300ff0 0 10102004|1000000 10300ff0 10300c00 0 0 0 0|10200000:0000000000000000||!unaligned|STRD (immediate) T1: DDI0553 rB.z §B7.6 p.228 RCWNS|unicorn=pc=10102010 w=10200001:01
";

#[test]
fn a_file_is_read_and_written_back_byte_for_byte() {
    let file = VectorFile::parse(TEXT).unwrap();
    assert_eq!(file.to_text().unwrap(), TEXT);
    assert_eq!(file.class, "ADD (immediate)");
    assert_eq!(file.oracles, ["unicorn", "qemu"]);
    assert_eq!(file.tests.len(), 3);
}

#[test]
fn a_line_has_the_complete_inputs() {
    let file = VectorFile::parse(TEXT).unwrap();
    let v = &file.tests[0];
    assert_eq!((v.encoding.as_str(), v.name.as_str()), ("T3", "0c5"));
    assert_eq!(v.insn, Insn::Wide(0xF102, 0x0301));
    let s = &v.initial;
    assert_eq!(s.regs[1], 1);
    assert_eq!(s.regs[13], 0x1030_0FF0);
    assert_eq!(s.regs[15], 0x1010_2000);
    assert_eq!(
        (
            s.xpsr,
            s.msp,
            s.psp,
            s.primask,
            s.faultmask,
            s.basepri,
            s.control
        ),
        (0x0100_0000, 0x1030_0FF0, 0x1030_0C00, 0, 0, 0x20, 0)
    );
}

#[test]
fn a_line_has_its_memory_and_monitor() {
    let file = VectorFile::parse(TEXT).unwrap();
    let s = &file.tests[0].initial;
    assert_eq!(
        s.mem,
        [
            Block {
                addr: 0x1020_0000,
                data: vec![0x78, 0x56, 0x34, 0x12]
            },
            Block {
                addr: 0x1020_0010,
                data: vec![0, 0xFF]
            }
        ]
    );
    assert_eq!(
        s.exclusive,
        Some(Exclusive {
            addr: 0x1020_0000,
            size: 4
        })
    );
    assert_eq!(file.tests[1].initial.exclusive, None);
    assert_eq!(file.tests[1].initial.mem, []);
}

/// The outcome names only what differs from the input: the other registers keep their values, the pc moves on by the
/// instruction's length.
#[test]
fn an_outcome_names_only_what_changed() {
    let file = VectorFile::parse(TEXT).unwrap();
    let end = completion(&file.tests[0].outcome).unwrap();
    let mut regs = file.tests[0].initial.regs;
    regs[3] = 2;
    regs[15] += 4;
    assert_eq!(end.regs, regs);
    assert_eq!(end.xpsr, 0x8100_0000);
    assert_eq!((end.msp, end.basepri), (0x1030_0FF0, 0x20));
    assert_eq!(
        end.writes,
        [
            Block {
                addr: 0x1020_0001,
                data: vec![0xAA]
            },
            Block {
                addr: 0x1020_0010,
                data: vec![1]
            }
        ]
    );
    assert_eq!(
        file.tests[1].outcome,
        Outcome::Exception(Exception::UndefInstr)
    );
    assert_eq!(completion(&file.tests[1].outcome), None);
}

/// The final state of `o`, none for an exception.
fn completion(o: &Outcome) -> Option<&Final> {
    match o {
        Outcome::Final(end) => Some(end),
        Outcome::Exception(_) => None,
    }
}

#[test]
fn a_ruled_outcome_has_its_rule_and_the_others_outcomes() {
    let file = VectorFile::parse(TEXT).unwrap();
    let v = &file.tests[2];
    assert_eq!(v.outcome, Outcome::Exception(Exception::Unaligned));
    let ruled = v.ruled.as_ref().unwrap();
    assert!(ruled.rule.starts_with("STRD (immediate) T1: "));
    let other = completion(&ruled.others["unicorn"]).unwrap();
    assert_eq!(other.regs[15], 0x1010_2010);
    assert_eq!(other.regs[2], 0x1020_0001);
    assert_eq!(other.writes.len(), 1);
    assert!(file.tests[0].ruled.is_none());
}

/// Every kind of exception, an empty file, and a final state whose every field changed.
#[test]
fn every_outcome_is_written_and_read_back() {
    let mut file = VectorFile::parse(TEXT).unwrap();
    let kinds = [
        Exception::UndefInstr,
        Exception::InvState,
        Exception::InvPc,
        Exception::NoCp,
        Exception::Unaligned,
        Exception::DivByZero,
        Exception::StackOverflow,
        Exception::BusFault,
        Exception::MemManage,
        Exception::SecureFault,
        Exception::Svc,
        Exception::Bkpt,
        Exception::Other("lockup".into()),
    ];
    let template = file.tests[1].clone();
    file.tests = kinds
        .iter()
        .map(|k| Vector {
            outcome: Outcome::Exception(k.clone()),
            ..template.clone()
        })
        .collect();
    let initial = &template.initial;
    let mut regs = initial.regs.map(|r| !r);
    regs[13] = initial.psp + 4;
    file.tests.push(Vector {
        outcome: Outcome::Final(Box::new(Final {
            regs,
            xpsr: 0xF80F_0000 | XPSR_T,
            msp: initial.msp - 8,
            psp: initial.psp + 4,
            primask: 1,
            faultmask: 1,
            basepri: 0x80,
            control: 2,
            writes: Vec::new(),
        })),
        ..template.clone()
    });
    let text = file.to_text().unwrap();
    assert_eq!(VectorFile::parse(&text).unwrap(), file);
    assert_eq!(VectorFile::parse(&text).unwrap().to_text().unwrap(), text);
    file.tests.clear();
    let empty = file.to_text().unwrap();
    assert_eq!(empty, "A|ADD (immediate)|armv8m.main+dsp|unicorn qemu\n");
    assert_eq!(VectorFile::parse(&empty).unwrap(), file);
}

/// Each malformed field is an error with its line's number and why.
#[test]
fn a_malformed_line_is_an_error_with_its_number() {
    let lines: Vec<&str> = TEXT.lines().collect();
    let with = |n: usize, line: &str| {
        let mut l = lines.clone();
        l[n] = line;
        format!("{}\n", l.join("\n"))
    };
    let field = |n: usize, f: usize, value: &str| {
        let mut parts: Vec<&str> = lines[n].split('|').collect();
        parts[f] = value;
        with(n, &parts.join("|"))
    };
    let ruled: Vec<&str> = lines[3].split('|').collect();
    for (text, line, why) in [
        (with(1, "T3 0c5|f102 0301"), 2, "2 fields"),
        (field(1, 0, "T3"), 2, "no encoding and row"),
        (field(1, 1, "f10"), 2, "f10"),
        (field(1, 2, "0 1 2"), 2, "3 numbers, not 16"),
        (
            field(2, 2, "0 0 0 0 0 0 0 0 0 0 0 0 0 10300c00 0 1010200g"),
            3,
            "\"1010200g\"",
        ),
        (field(1, 3, "1000000 10300ff0"), 2, "2 numbers, not 7"),
        (field(1, 4, "10200000"), 2, "no address"),
        (field(1, 4, "10200000:785"), 2, "785"),
        (field(1, 4, "1020000g:00"), 2, "\"1020000g\""),
        (field(1, 5, "10200000:x"), 2, "\"x\""),
        (field(1, 5, "10200000"), 2, "no size"),
        (field(1, 5, "1020000g:4"), 2, "\"1020000g\""),
        (field(1, 6, "r16=1"), 2, "no such register"),
        (field(1, 6, "r15=1"), 2, "no such register"),
        (field(1, 6, "q=1"), 2, "no such register"),
        (field(1, 6, "r3=2 r3=3"), 2, "r3 named twice"),
        (field(1, 6, "r3"), 2, "\"r3\": no value"),
        (field(1, 6, "r3=g"), 2, "\"g\""),
        (field(1, 6, "r3=2 r+3=5"), 2, "\"r+3=5\": no such register"),
        (field(1, 6, "r03=5"), 2, "\"r03=5\": no such register"),
        (field(1, 6, "r3=+2"), 2, "\"+2\": not lower-case hex"),
        (field(1, 6, "r3=A"), 2, "\"A\": not lower-case hex"),
        (field(1, 6, "r3=100000000"), 2, "too large"),
        (field(1, 6, "w=1020000g:00"), 2, "\"1020000g\""),
        (field(2, 6, "!lockup"), 3, "no exception \"lockup\""),
        (field(3, 8, "unicorn"), 4, "no oracle"),
        (field(3, 8, "unicorn=r3"), 4, "\"r3\": no value"),
        (
            with(3, &ruled[..8].join("|")),
            4,
            "a rule without the others' outcomes",
        ),
    ] {
        let (n, message) = line_error(VectorFile::parse(&text).unwrap_err());
        assert_eq!(n, line, "{text}");
        assert!(message.contains(why), "{message}");
    }
}

/// A first line that isn't format A's header is an error of the header.
#[test]
fn a_file_without_the_header_is_an_error() {
    assert_eq!(
        VectorFile::parse("{\"format\":2}").unwrap_err(),
        FormatError::Header("{\"format\":2}".into())
    );
    for header in [
        "B|ADD (immediate)|armv8m.main+dsp|a",
        "A|ADD (immediate)|armv7m|a",
    ] {
        let text = TEXT.replacen(TEXT.lines().next().unwrap(), header, 1);
        let (n, message) = line_error(VectorFile::parse(&text).unwrap_err());
        assert_eq!(
            (n, message),
            (0, FormatError::Header(header.into()).to_string())
        );
    }
}

/// The number and the message of a line's error, 0 and the message of another.
fn line_error(e: FormatError) -> (usize, String) {
    match e {
        FormatError::Line(n, text) => (n, text),
        other => (0, other.to_string()),
    }
}

/// R13 is the stack pointer CONTROL.SPSEL selects: a line where it isn't is an error, as format 3's was.
#[test]
fn a_line_whose_r13_isnt_the_selected_stack_pointer_is_an_error() {
    let text = TEXT.replacen(
        "|1000000 10300ff0 10300c00 0 0 20 0|",
        "|1000000 10300ff0 10300c00 0 0 20 2|",
        1,
    );
    let (n, message) = line_error(VectorFile::parse(&text).unwrap_err());
    assert_eq!(n, 2);
    assert!(message.contains("CONTROL.SPSEL"), "{message}");
}

/// A value the format can't hold: a text with the separator or a line break, in each field that holds a text.
#[test]
fn a_text_with_a_separator_cant_be_written() {
    let file = VectorFile::parse(TEXT).unwrap();
    let other = Outcome::Exception(Exception::Other("a|b".into()));
    let changes: [(&str, Edit<'_>); 7] = [
        ("a|b", &|f| f.tests[1].outcome = other.clone()),
        ("a\nb", &|f| f.class = "a\nb".into()),
        ("a|b qemu", &|f| f.oracles[0] = "a|b".into()),
        ("a|b", &|f| f.tests[0].encoding = "a|b".into()),
        ("a\rb", &|f| f.tests[0].name = "a\rb".into()),
        ("a|b", &|f| {
            f.tests[2].ruled.as_mut().unwrap().rule = "a|b".into();
        }),
        ("a|b", &|f| {
            let others = &mut f.tests[2].ruled.as_mut().unwrap().others;
            others.insert("a|b".into(), Outcome::Exception(Exception::UndefInstr));
        }),
    ];
    for (text, edit) in changes {
        let mut edited = file.clone();
        edit(&mut edited);
        assert_eq!(edited.to_text(), Err(FormatError::Text(text.into())));
    }
    let mut last = file;
    last.tests[2]
        .ruled
        .as_mut()
        .unwrap()
        .others
        .insert("qemu".into(), other);
    assert_eq!(last.to_text(), Err(FormatError::Text("a|b".into())));
}

/// A change to a file.
type Edit<'a> = &'a dyn Fn(&mut VectorFile);

/// A disagreement record's JSON reads back: an instruction as its text, a block's bytes as hex; other JSON is an error.
#[test]
fn a_records_instruction_and_bytes_read_back() {
    let block = Block {
        addr: 0x1020_0000,
        data: vec![0x12, 0xAB],
    };
    let text = serde_json::to_string(&block).unwrap();
    assert_eq!(text, "{\"addr\":270532608,\"data\":\"12ab\"}");
    assert_eq!(serde_json::from_str::<Block>(&text).unwrap(), block);
    for bad in ["{\"addr\":1,\"data\":5}", "{\"addr\":1,\"data\":\"1g\"}"] {
        assert!(serde_json::from_str::<Block>(bad).is_err(), "{bad}");
    }
    assert_eq!(
        serde_json::from_str::<Insn>("\"f102 0301\"").unwrap(),
        Insn::Wide(0xF102, 0x0301)
    );
    assert!(serde_json::from_str::<Insn>("5").is_err());
}

/// The special registers an outcome names.
#[test]
fn an_outcome_names_each_special_register() {
    let changes = "xpsr=1 msp=2 psp=3 primask=1 faultmask=1 basepri=40 control=3";
    let text = TEXT.replacen("xpsr=81000000", changes, 1);
    assert_ne!(text, TEXT);
    let file = VectorFile::parse(&text).unwrap();
    let end = completion(&file.tests[0].outcome).unwrap();
    assert_eq!((end.xpsr, end.msp, end.psp), (1, 2, 3));
    assert_eq!((end.primask, end.faultmask), (1, 1));
    assert_eq!((end.basepri, end.control), (0x40, 3));
}

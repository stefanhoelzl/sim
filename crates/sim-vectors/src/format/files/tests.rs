//! The four files, each kind of line read and written back byte for byte, and their errors.

use super::*;
use crate::format::{Exception, Memory};
use crate::oracle::layout;

/// Four inputs: a completion's with a monitor and masks of its own, a pattern for SP, a branch target's, and a store's.
const INPUTS: &str = "\
I|ADD (immediate)|armv8m.main+dsp
T3 0c5|f102 0301|0 1 2 3 4 5 6 7 8 9 a b c 28003840 e 2000a5ac|1000000 28003840 28003984 1 0 20 0|w78563412|28001a58:4
T3 0c6|f102 0301|0 0 0 0 0 0 0 0 0 0 0 0 0 28003984 0 2000a5ae|1000000 28003840 28003984 0 1 0 3|f2/sp|
T1 it-run-last|1c01|0 0 0 0 0 0 0 0 0 0 0 0 0 28003840 0 20002000|1001800 28003840 28003984 0 0 0 0|t3|
T2 e01 a|1c01|0 0 0 0 0 0 0 0 0 0 0 0 0 28003840 0 20002002|1000000 28003840 28003984 0 0 0 0|s|
";

/// Their results on Unicorn: a completion with writes and its masked run, an exception, a completion with no change
/// but the pc, and one that moved the pc.
const RESULTS: &str = "\
R|ADD (immediate)|unicorn
T3 0c5|r3=2 xpsr=81000000 faultmask=1 basepri=40 control=1 w=28000001:aa|r3=2 primask=0|r28001a58:4 w28000001:1
T3 0c6|!undef_instr|-|
T1 it-run-last||-|
T2 e01 a|pc=20000000|-|r20001000:4
";

/// The expected lines: an outcome with the case's masks, a ruled one, and two without an outcome.
const EXPECTED: &str = "\
E|ADD (immediate)|unicorn qemu
T3 0c5|1 0|r3=2 primask=0||
T3 0c6|0 0|!undef_instr|ADD (immediate) T3: a rule|unicorn=r1=5
T1 it-run-last|-disagree
T2 e01 a|-unpredictable
";

/// The disagreements: the ruled case and the one that disagrees.
const DISAGREEMENTS: &str = "\
D|ADD (immediate)
T3 0c6|qemu=!undef_instr|unicorn=r1=5
T1 it-run-last|qemu=!other:ipsr=3 cfsr=0x1|unicorn=
";

fn inputs() -> InputFile {
    InputFile::parse(INPUTS).unwrap()
}

#[test]
fn each_file_is_read_and_written_back_byte_for_byte() {
    let i = inputs();
    assert_eq!(i.to_text().unwrap(), INPUTS);
    let r = ResultFile::parse(RESULTS, &i).unwrap();
    assert_eq!(r.to_text(&i).unwrap(), RESULTS);
    let e = ExpectedFile::parse(EXPECTED, &i).unwrap();
    assert_eq!(e.to_text(&i).unwrap(), EXPECTED);
    let d = DisagreementFile::parse(DISAGREEMENTS, &i).unwrap();
    assert_eq!(d.to_text(&i).unwrap(), DISAGREEMENTS);
    assert_eq!(
        (i.class.as_str(), r.oracle.as_str(), e.oracles.clone()),
        (
            "ADD (immediate)",
            "unicorn",
            vec!["unicorn".to_owned(), "qemu".into()]
        )
    );
}

#[test]
fn an_input_has_its_id_state_masks_and_pattern() {
    let i = inputs();
    let first = &i.inputs[0];
    assert_eq!(
        (first.id(), first.insn),
        ("T3 0c5".into(), Insn::Wide(0xF102, 0x0301))
    );
    assert_eq!(
        (first.state.regs[13], first.state.basepri),
        (0x2800_3840, 0x20)
    );
    assert_eq!(first.masks(), (1, 0));
    assert_eq!(
        first.state.exclusive.map(|e| (e.addr, e.size)),
        Some((0x2800_1A58, 4))
    );
    let second = &i.inputs[1];
    assert_eq!(
        second.pattern,
        Pattern {
            memory: Memory::Function(2),
            sp: true
        }
    );
    assert_eq!((second.masks(), second.state.exclusive), ((0, 1), None));
    assert_eq!(i.inputs[3].id(), "T2 e01 a");
    assert_eq!(
        i.find("T1 it-run-last").map(|i| i.insn),
        Some(Insn::Narrow(0x1C01))
    );
    assert!(i.find("T1 none").is_none());
}

/// The three regions around the pc, filled by the pattern, the instruction at the pc, the masks given.
#[test]
fn an_inputs_filled_state_has_its_regions_and_its_instruction() {
    let i = inputs();
    let input = &i.inputs[0];
    let s = input.filled((0, 0));
    assert_eq!((s.primask, s.faultmask, s.regs), (0, 0, input.state.regs));
    let spans: Vec<(u32, usize)> = s.mem.iter().map(|b| (b.addr, b.data.len())).collect();
    let pc = 0x2000_A5AC;
    assert_eq!(
        spans,
        [
            (pc - 0x1010, 0x2030),
            (layout::DATA, layout::DATA_SIZE as usize),
            (layout::STACK, layout::STACK_SIZE as usize)
        ]
    );
    let code = &s.mem[0].data;
    assert_eq!(&code[0x1010..0x1014], &[0x02, 0xF1, 0x01, 0x03]);
    assert_eq!(&code[0x1014..0x1018], &[0x12, 0x34, 0x56, 0x78]);
    assert_eq!(&s.mem[1].data[..4], &[0x12, 0x34, 0x56, 0x78]);
    assert_eq!(input.filled((1, 0)).primask, 1);
}

#[test]
fn a_result_has_both_outcomes_and_the_accesses() {
    let i = inputs();
    let r = ResultFile::parse(RESULTS, &i).unwrap();
    let first = &r.results[0];
    let Outcome::Final(plain) = &first.plain else {
        panic!("a completion")
    };
    assert_eq!(
        (plain.primask, plain.regs[3], plain.writes.len()),
        (0, 2, 1)
    );
    let Some(Outcome::Final(masked)) = &first.masked else {
        panic!("the masked run")
    };
    assert_eq!((masked.primask, masked.regs[3]), (0, 2));
    let read = Access {
        addr: 0x2800_1A58,
        size: 4,
        write: false,
    };
    let write = Access {
        addr: 0x2800_0001,
        size: 1,
        write: true,
    };
    assert_eq!(first.accesses, [read, write]);
    assert_eq!(
        r.results[1].plain,
        Outcome::Exception(Exception::UndefInstr)
    );
    assert_eq!(
        (r.results[1].masked.clone(), r.results[1].accesses.len()),
        (None, 0)
    );
}

#[test]
fn an_expected_line_has_its_masks_outcome_rule_or_reason() {
    let i = inputs();
    let e = ExpectedFile::parse(EXPECTED, &i).unwrap();
    let Expected::Outcome(first) = &e.lines[0].expected else {
        panic!("an outcome")
    };
    assert_eq!((first.masks, first.ruled.clone()), ((1, 0), None));
    let Outcome::Final(end) = &first.outcome else {
        panic!("a completion")
    };
    assert_eq!((end.primask, end.regs[3]), (0, 2));
    let Expected::Outcome(ruled) = &e.lines[1].expected else {
        panic!("an outcome")
    };
    let rule = ruled.ruled.as_ref().unwrap();
    assert_eq!(rule.rule, "ADD (immediate) T3: a rule");
    assert_eq!(rule.others.keys().collect::<Vec<_>>(), ["unicorn"]);
    assert_eq!(e.lines[2].expected, Expected::Skipped(Reason::Disagree));
    assert_eq!(
        e.lines[3].expected,
        Expected::Skipped(Reason::Unpredictable)
    );
    for reason in Reason::ALL {
        let text = EXPECTED.replacen("-disagree", &format!("-{}", reason.name()), 1);
        let file = ExpectedFile::parse(&text, &i).unwrap();
        assert_eq!(file.lines[2].expected, Expected::Skipped(reason));
        assert_eq!(file.to_text(&i).unwrap(), text);
    }
}

#[test]
fn a_disagreement_has_each_oracles_outcome() {
    let i = inputs();
    let d = DisagreementFile::parse(DISAGREEMENTS, &i).unwrap();
    assert_eq!(d.lines.len(), 2);
    let (id, outcomes) = &d.lines[1];
    assert_eq!(id, "T1 it-run-last");
    assert_eq!(
        outcomes["qemu"],
        Outcome::Exception(Exception::Other("ipsr=3 cfsr=0x1".into()))
    );
    assert!(matches!(&outcomes["unicorn"], Outcome::Final(end) if end.regs[15] == 0x2000_2002));
}

/// The kind of the error of `r`: `header`, `inputs`, `line <n>`, `text`, or `ok`.
fn kind<T>(r: Result<T, FormatError>) -> String {
    match r {
        Ok(_) => "ok".into(),
        Err(FormatError::Header(..)) => "header".into(),
        Err(FormatError::Inputs(_)) => "inputs".into(),
        Err(FormatError::Line(n, _)) => format!("line {n}"),
        Err(FormatError::Text(_)) => "text".into(),
        Err(e) => e.to_string(),
    }
}

/// An inputs file with another header, a line that isn't an input, or an id twice is an error.
#[test]
fn an_inputs_file_that_isnt_one_is_an_error() {
    let cases = [
        (INPUTS.replacen("I|", "R|", 1), "header"),
        (INPUTS.replacen("|armv8m.main+dsp", "|armv7m", 1), "header"),
        (INPUTS.replacen("|armv8m.main+dsp", "", 1), "header"),
        (INPUTS.replacen("T2 e01 a", "T3 0c5", 1), "line 5"),
        (INPUTS.replacen("|w78563412|", "|q|", 1), "line 2"),
        (INPUTS.replacen("T3 0c6|", "T30c6|", 1), "line 3"),
        (INPUTS.replacen("|f2/sp|", "|f2/sp", 1), "line 3"),
        (INPUTS.replacen("|1c01|", "|1c0|", 1), "line 4"),
        (INPUTS.replacen("0 1 0 3|", "0 1 0 1|", 1), "line 3"),
        (INPUTS.replacen("|28001a58:4", "|28001a58", 1), "line 2"),
        (INPUTS.replacen("|28001a58:4", "|28001a58:x", 1), "line 2"),
        (INPUTS.replacen("|28001a58:4", "|2800xa58:4", 1), "line 2"),
        (INPUTS.replacen("|0 1 2 3 4", "|0 1 2 3", 1), "line 2"),
        (
            INPUTS.replacen("|1000000 28003840", "|1000000 2800384x", 1),
            "line 2",
        ),
    ];
    for (bad, want) in cases {
        assert_eq!(kind(InputFile::parse(&bad)), want, "{bad}");
    }
}

/// A results file of another header or class, of lines that aren't one for each input in their order, or with a line
/// that isn't a result is an error.
#[test]
fn a_results_file_that_isnt_its_inputs_is_an_error() {
    let cases = [
        (String::new(), "header"),
        (
            RESULTS.replacen("T1 it-run-last|", "T1 it-run|", 1),
            "inputs",
        ),
        (
            RESULTS.replacen("T2 e01 a|pc=20000000|-|r20001000:4\n", "", 1),
            "inputs",
        ),
        (RESULTS.replacen("R|ADD (immediate)", "R|ADR", 1), "inputs"),
        (RESULTS.replacen("|-|\n", "|\n", 1), "line 3"),
        (RESULTS.replacen("r3=2 xpsr", "r3=x xpsr", 1), "line 2"),
        (RESULTS.replacen("r3=2 primask=0", "r3=x", 1), "line 2"),
        (RESULTS.replacen("w28000001:1", "x28000001:1", 1), "line 2"),
        (RESULTS.replacen("w28000001:1", "w28000001", 1), "line 2"),
        (RESULTS.replacen("w28000001:1", "w28000001:z", 1), "line 2"),
        (
            RESULTS.replacen("w=28000001:aa", "w=28000001aa", 1),
            "line 2",
        ),
        (
            RESULTS.replacen("w=28000001:aa", "w=28000001:a", 1),
            "line 2",
        ),
        (
            RESULTS.replacen("w=28000001:aa", "w=2800000x:aa", 1),
            "line 2",
        ),
        (RESULTS.replacen("!undef_instr", "!nosuch", 1), "line 3"),
        (RESULTS.replacen("r3=2 primask=0", "r3=2 r3=5", 1), "line 2"),
        (RESULTS.replacen("r3=2 primask=0", "r15=2", 1), "line 2"),
        (RESULTS.replacen("r28001a58:4", "rzz:4", 1), "line 2"),
    ];
    let i = inputs();
    for (bad, want) in cases {
        assert_eq!(kind(ResultFile::parse(&bad, &i)), want, "{bad}");
    }
}

/// An expected file of another header or class, or with a line that isn't an expected one, is an error.
#[test]
fn an_expected_file_that_isnt_its_inputs_is_an_error() {
    let cases = [
        ("E|ADD (immediate)".to_owned(), "header"),
        (EXPECTED.replacen("E|ADD (immediate)", "E|ADR", 1), "inputs"),
        (
            EXPECTED.replacen("T1 it-run-last|", "T1 it-run|", 1),
            "inputs",
        ),
        (EXPECTED.replacen("-disagree", "-disagree|x", 1), "line 4"),
        (EXPECTED.replacen("-disagree", "-other", 1), "line 4"),
        (EXPECTED.replacen("-disagree", "disagree", 1), "line 4"),
        (EXPECTED.replacen("|1 0|", "|1|", 1), "line 2"),
        (EXPECTED.replacen("primask=0||", "primask=0|", 1), "line 2"),
        (
            EXPECTED.replacen("primask=0||", "primask=0||x=1", 1),
            "line 2",
        ),
        (EXPECTED.replacen("|unicorn=r1=5", "|", 1), "line 3"),
        (EXPECTED.replacen("|unicorn=r1=5", "", 1), "line 3"),
        (EXPECTED.replacen("unicorn=r1=5", "unicorn", 1), "line 3"),
        (
            EXPECTED.replacen("unicorn=r1=5", "unicorn=r1=5|unicorn=r1=6", 1),
            "line 3",
        ),
        (
            EXPECTED.replacen("unicorn=r1=5", "unicorn=r1=q", 1),
            "line 3",
        ),
        (EXPECTED.replacen("|r3=2 primask=0|", "|r3=q|", 1), "line 2"),
    ];
    let i = inputs();
    for (bad, want) in cases {
        assert_eq!(kind(ExpectedFile::parse(&bad, &i)), want, "{bad}");
    }
}

/// A disagreements file of another header or class, an id no input has, or a line without its outcomes is an error.
#[test]
fn a_disagreements_file_that_isnt_its_inputs_is_an_error() {
    let cases = [
        ("D|a|b".to_owned(), "header"),
        (
            DISAGREEMENTS.replacen("D|ADD (immediate)", "D|ADR", 1),
            "inputs",
        ),
        (
            DISAGREEMENTS.replacen("T1 it-run-last|", "T1 none|", 1),
            "line 3",
        ),
        (
            DISAGREEMENTS.replacen("|qemu=!undef_instr|unicorn=r1=5", "", 1),
            "line 2",
        ),
        (
            DISAGREEMENTS.replacen("unicorn=r1=5", "unicorn=r1", 1),
            "line 2",
        ),
    ];
    let i = inputs();
    for (bad, want) in cases {
        assert_eq!(kind(DisagreementFile::parse(&bad, &i)), want, "{bad}");
    }
}

/// An inputs file can't be written with a separator or a line break in a text.
#[test]
fn an_inputs_file_cant_hold_a_separator() {
    let mut bad = inputs();
    bad.inputs[0].row = "a|b".into();
    assert_eq!(kind(bad.to_text()), "text");
    bad.inputs[0].row = "0c5".into();
    bad.class = "a\nb".into();
    assert_eq!(kind(bad.to_text()), "text");
}

/// A change of a file, and the kind of error it makes its writing.
type Change<'a, T> = (&'a dyn Fn(&mut T), &'a str);

/// A results file can't be written with a separator in an outcome or its oracle's name, nor with lines or a class
/// other than its inputs'.
#[test]
fn a_results_file_cant_hold_a_separator_or_other_lines() {
    let inputs = inputs();
    let other = Outcome::Exception(Exception::Other("a|b".into()));
    let changes: [Change<'_, ResultFile>; 5] = [
        (&|r| r.results[1].plain = other.clone(), "text"),
        (&|r| r.results[0].masked = Some(other.clone()), "text"),
        (&|r| r.oracle = "a|b".into(), "text"),
        (&|r| drop(r.results.pop()), "inputs"),
        (&|r| r.class = "ADR".into(), "inputs"),
    ];
    for (change, want) in changes {
        let mut r = ResultFile::parse(RESULTS, &inputs).unwrap();
        change(&mut r);
        assert_eq!(kind(r.to_text(&inputs)), want);
    }
}

/// The ruled outcome of the expected file's second line.
fn ruled(e: &mut ExpectedFile) -> &mut Ruled {
    let Expected::Outcome(outcome) = &mut e.lines[1].expected else {
        panic!("an outcome")
    };
    outcome.ruled.as_mut().unwrap()
}

/// An expected file can't be written with a separator in a rule, an oracle's name, or an outcome, nor with lines or
/// a class other than its inputs'.
#[test]
fn an_expected_file_cant_hold_a_separator_or_other_lines() {
    let inputs = inputs();
    let other = Outcome::Exception(Exception::Other("|".into()));
    let changes: [Change<'_, ExpectedFile>; 7] = [
        (&|e| ruled(e).rule = "a|rule".into(), "text"),
        (
            &|e| {
                ruled(e).others =
                    BTreeMap::from([("uni|corn".to_owned(), Outcome::Exception(Exception::Svc))]);
            },
            "text",
        ),
        (
            &|e| ruled(e).others = BTreeMap::from([("unicorn".to_owned(), other.clone())]),
            "text",
        ),
        (
            &|e| {
                e.lines[0].expected = Expected::Outcome(ExpectedOutcome {
                    masks: (0, 0),
                    outcome: other.clone(),
                    ruled: None,
                });
            },
            "text",
        ),
        (&|e| e.lines[0].id = "T3 0c4".into(), "inputs"),
        (&|e| e.oracles = vec!["a|b".into()], "text"),
        (&|e| e.class = "ADR".into(), "inputs"),
    ];
    for (change, want) in changes {
        let mut e = ExpectedFile::parse(EXPECTED, &inputs).unwrap();
        change(&mut e);
        assert_eq!(kind(e.to_text(&inputs)), want);
    }
}

/// The disagreements of inputs whose class has a separator can't be written: the header can't hold it.
#[test]
fn a_disagreements_header_cant_hold_a_separator() {
    let mut odd = inputs();
    odd.class = "a|b".into();
    let d = DisagreementFile {
        class: "a|b".into(),
        lines: Vec::new(),
    };
    assert_eq!(kind(d.to_text(&odd)), "text");
}

/// A disagreements file can't be written with a separator in an oracle's name or an outcome, nor with an id no input
/// has or another class.
#[test]
fn a_disagreements_file_cant_hold_a_separator_or_other_lines() {
    let inputs = inputs();
    let other = Outcome::Exception(Exception::Other("|".into()));
    let changes: [Change<'_, DisagreementFile>; 4] = [
        (
            &|d| {
                d.lines[0].1 =
                    BTreeMap::from([("q|emu".to_owned(), Outcome::Exception(Exception::Svc))]);
            },
            "text",
        ),
        (
            &|d| d.lines[0].1 = BTreeMap::from([("qemu".to_owned(), other.clone())]),
            "text",
        ),
        (&|d| d.lines[0].0 = "T3 none".into(), "inputs"),
        (&|d| d.class = "ADR".into(), "inputs"),
    ];
    for (change, want) in changes {
        let mut d = DisagreementFile::parse(DISAGREEMENTS, &inputs).unwrap();
        change(&mut d);
        assert_eq!(kind(d.to_text(&inputs)), want);
    }
}

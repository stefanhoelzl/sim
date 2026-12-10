//! The three files, each kind of line read and written back byte for byte, and their errors.

use alloc::string::ToString;
use alloc::{format, vec};

use super::*;
use crate::format::Exception;
use crate::{Memory, layout};

/// Four inputs: a completion's with a monitor and masks of its own, a pattern for SP, a branch target's, and a store's.
const INPUTS: &str = "\
I|ADD (immediate)|armv8m.main+dsp
enc=T3,i=0c5,insn=f102 0301,r0=0,r1=1,r2=2,r3=3,r4=4,r5=5,r6=6,r7=7,r8=8,r9=9,r10=a,r11=b,r12=c,\
r14=e,r15=2000a5ac,xpsr=1000000,primask=1,basepri=20,mem=w78563412,mon=20019a58:4
enc=T3,i=0c6,insn=f102 0301,r0=0,r1=0,r2=0,r3=0,r4=0,r5=0,r6=0,r7=0,r8=0,r9=0,r10=0,r11=0,r12=0,\
r14=0,r15=2000a5ae,xpsr=1000000,faultmask=1,control=3,mem=f2/sp
enc=T1,i=it-run-last,insn=1c01,r0=0,r1=0,r2=0,r3=0,r4=0,r5=0,r6=0,r7=0,r8=0,r9=0,r10=0,r11=0,r12=0,\
r14=0,r15=20002000,xpsr=1001800,mem=t3
enc=T2,i=e01 a,insn=1c01,r0=0,r1=0,r2=0,r3=0,r4=0,r5=0,r6=0,r7=0,r8=0,r9=0,r10=0,r11=0,r12=0,\
r14=0,r15=20002002,xpsr=1000000,mem=s
";

/// Their results on the board, each with its input's hash: a completion with writes and its masked run, an exception,
/// a completion with no change but the pc, and one that moved the pc.
fn results(i: &InputFile) -> String {
    let h = |n: usize| format!("{:016x}", i.inputs[n].hash().expect("the input hashes"));
    format!(
        "R|ADD (immediate)|stm32u575\n\
         T3 0c5|{}|r3=2 xpsr=81000000 faultmask=1 basepri=40 control=1 w=20018001:aa|r3=2 primask=0\n\
         T3 0c6|{}|!undef_instr|-\n\
         T1 it-run-last|{}||-\n\
         T2 e01 a|{}|pc=20000000|-\n",
        h(0),
        h(1),
        h(2),
        h(3)
    )
}

/// The expected lines: an outcome with the case's masks, a lockup, and two with 0 0.
const EXPECTED: &str = "\
E|ADD (immediate)|stm32u575
T3 0c5|1 0|r3=2 primask=0
T3 0c6|0 1|!lockup
T1 it-run-last|0 0|
T2 e01 a|0 0|pc=20000000
";

fn inputs() -> InputFile {
    InputFile::parse(INPUTS).expect("the inputs parse")
}

#[test]
fn each_file_is_read_and_written_back_byte_for_byte() {
    let i = inputs();
    assert_eq!(i.to_text().expect("the file renders"), INPUTS);
    let text = results(&i);
    let r = ResultFile::parse(&text, &i).expect("the results parse");
    assert_eq!(r.to_text(&i).expect("the file renders"), text);
    let e = ExpectedFile::parse(EXPECTED, &i).expect("the expected file parses");
    assert_eq!(e.to_text(&i).expect("the file renders"), EXPECTED);
    assert_eq!(
        (i.class.as_str(), r.class.as_str()),
        ("ADD (immediate)", "ADD (immediate)")
    );
}

/// An input's hash is FNV-1a of its filled state, its full line: every key written, its default too.
#[test]
fn an_inputs_hash_is_its_filled_states() {
    let i = inputs();
    let line = INPUTS
        .lines()
        .nth(1)
        .expect("the inputs have a second line");
    assert_eq!(
        crate::input_line(&i.inputs[0]).expect("the input renders as a line"),
        line
    );
    let full = crate::format::line::full_line(&i.inputs[0]).expect("the input has a full line");
    assert!(full.contains(",msp=2001b840,psp=2001b984,") && full.ends_with(",mon=20019a58:4"));
    assert_eq!(
        i.inputs[0].hash().expect("the input hashes"),
        crate::input_hash(full.as_bytes())
    );
    assert_ne!(
        i.inputs[0].hash().expect("the input hashes"),
        i.inputs[1].hash().expect("the input hashes")
    );
}

/// A result has both outcomes and its hash.
#[test]
fn a_result_has_both_outcomes_and_its_hash() {
    let i = inputs();
    let text = results(&i);
    let r = ResultFile::parse(&text, &i).expect("the results parse");
    assert_eq!(r.results.len(), 4);
    let first = &r.results[0];
    assert_eq!(
        (first.id.as_str(), first.hash),
        ("T3 0c5", i.inputs[0].hash().expect("the input hashes"))
    );
    let Outcome::Final(end) = &first.plain else {
        panic!("{:?}", first.plain)
    };
    assert_eq!((end.regs[3], end.faultmask, end.control), (2, 1, 1));
    assert_eq!(
        end.writes,
        [Block {
            addr: 0x2001_8001,
            data: vec![0xAA]
        }]
    );
    assert!(matches!(&first.masked, Some(Outcome::Final(m)) if m.primask == 0));
    assert_eq!(
        r.results[1].plain,
        Outcome::Exception(Exception::UndefInstr)
    );
}

/// A line of a changed input, of no input, or of a hash not its input's is stale and goes; the file is written in the
/// inputs' order with the results it has.
#[test]
fn a_stale_result_goes_and_the_file_keeps_the_inputs_order() {
    let i = inputs();
    let text = results(&i);
    let r = ResultFile::parse(&text, &i).expect("the results parse");
    // The second input changed: its line is stale.
    let mut changed = i.clone();
    changed.inputs[1].state.regs[0] = 1;
    let r2 = ResultFile::parse(&text, &changed).expect("the results parse");
    let ids: Vec<&str> = r2.results.iter().map(|r| r.id.as_str()).collect();
    assert_eq!(ids, ["T3 0c5", "T1 it-run-last", "T2 e01 a"]);
    // A removed input: its line goes too.
    let mut fewer = i.clone();
    fewer.inputs.remove(3);
    assert_eq!(
        ResultFile::parse(&text, &fewer)
            .expect("the results parse")
            .results
            .len(),
        3
    );
    // Written in the inputs' order, whatever the order of the results.
    let mut shuffled = r.clone();
    shuffled.results.reverse();
    assert_eq!(shuffled.to_text(&i).expect("the file renders"), text);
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
        (0x2001_B840, 0x20)
    );
    assert_eq!(first.masks(), (1, 0));
    assert_eq!(
        first.state.exclusive.map(|e| (e.addr, e.size)),
        Some((0x2001_9A58, 4))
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
        (
            INPUTS.replacen("enc=T2,i=e01 a", "enc=T3,i=0c5", 1),
            "line 5",
        ),
        (INPUTS.replacen("mem=w78563412", "mem=q", 1), "line 2"),
        (INPUTS.replacen("enc=T3,i=0c6", "enc=T30c6", 1), "line 3"),
        (INPUTS.replacen("mem=f2/sp", "mem=f2/sp,", 1), "line 3"),
        (INPUTS.replacen("insn=1c01", "insn=1c0", 1), "line 4"),
        (
            INPUTS.replacen("r14=0,r15=2000a5ae", "r13=2001b984,r14=0,r15=2000a5ae", 1),
            "line 3",
        ),
        (
            INPUTS.replacen("mon=20019a58:4", "mon=20019a58", 1),
            "line 2",
        ),
        (
            INPUTS.replacen("mon=20019a58:4", "mon=20019a58:x", 1),
            "line 2",
        ),
        (
            INPUTS.replacen("mon=20019a58:4", "mon=2001xa58:4", 1),
            "line 2",
        ),
        (INPUTS.replacen("r3=3,r4=4", "r4=4,r3=3", 1), "line 2"),
        (INPUTS.replacen("r3=3,", "r3=3,r3=3,", 1), "line 2"),
        (INPUTS.replacen("r3=3,", "r33=3,", 1), "line 2"),
        (INPUTS.replacen("xpsr=1000000", "xpsr=100000x", 1), "line 2"),
        (
            INPUTS.replacen("basepri=20", "basepri=20,msplim=4", 1),
            "line 2",
        ),
    ];
    for (bad, want) in cases {
        assert_eq!(kind(InputFile::parse(&bad)), want, "{bad}");
    }
}

/// A results file of another header, class, or oracle, with a line that isn't a result, or with an id twice is an
/// error; a result of no input can't be written.
#[test]
fn a_results_file_that_isnt_one_is_an_error() {
    let i = inputs();
    let text = results(&i);
    let cases = [
        (text.replacen("R|", "E|", 1), "header"),
        (text.replacen("|stm32u575", "|unicorn", 1), "header"),
        (
            text.replacen("R|ADD (immediate)", "R|ADD (register)", 1),
            "inputs",
        ),
        (
            text.replacen("|!undef_instr|-", "|!undef_instr", 1),
            "line 3",
        ),
        (text.replacen("|!undef_instr|", "|!nothing|", 1), "line 3"),
        (text.replacen("T1 it-run-last|", "T3 0c5|", 1), "line 4"),
        (text.replacen("T2 e01 a|", "T2 e01 a|x", 1), "line 5"),
    ];
    for (bad, want) in cases {
        assert_eq!(kind(ResultFile::parse(&bad, &i)), want, "{bad}");
    }
    let mut extra = ResultFile::parse(&text, &i).expect("the results parse");
    extra.results[0].id = "T1 none".into();
    assert_eq!(kind(extra.to_text(&i)), "inputs");
}

/// An expected file of another header, class, or oracle, of lines that aren't one for each input in their order, or
/// with a line that isn't an expected one is an error.
#[test]
fn an_expected_file_that_isnt_its_inputs_is_an_error() {
    let i = inputs();
    let cases = [
        (EXPECTED.replacen("E|", "R|", 1), "header"),
        (
            EXPECTED.replacen("|stm32u575", "|unicorn qemu", 1),
            "header",
        ),
        (
            EXPECTED.replacen("E|ADD (immediate)", "E|ADD (register)", 1),
            "inputs",
        ),
        (
            EXPECTED.replacen("T2 e01 a|0 0|pc=20000000\n", "", 1),
            "inputs",
        ),
        (
            EXPECTED.replacen("T1 it-run-last|", "T2 e01 a|", 1),
            "inputs",
        ),
        (EXPECTED.replacen("|1 0|", "|1|", 1), "line 2"),
        (EXPECTED.replacen("|!lockup", "|!lockup|", 1), "line 3"),
        (EXPECTED.replacen("|0 0|pc=", "|0 0|pc=x", 1), "line 5"),
    ];
    for (bad, want) in cases {
        assert_eq!(kind(ExpectedFile::parse(&bad, &i)), want, "{bad}");
    }
    let mut short = ExpectedFile::parse(EXPECTED, &i).expect("the expected file parses");
    short.lines.pop();
    assert_eq!(kind(short.to_text(&i)), "inputs");
    let mut other = ExpectedFile::parse(EXPECTED, &i).expect("the expected file parses");
    other.lines[0].id = "T1 none".into();
    assert_eq!(kind(other.to_text(&i)), "inputs");
    let mut bad = ExpectedFile::parse(EXPECTED, &i).expect("the expected file parses");
    bad.lines[0].outcome = Outcome::Exception(Exception::Other("a|b".into()));
    assert_eq!(kind(bad.to_text(&i)), "text");
}

#[test]
fn an_inputs_file_cant_hold_a_separator() {
    let mut bad = inputs();
    bad.inputs[0].row = "a|b".into();
    assert_eq!(kind(bad.to_text()), "text");
    bad.inputs[0].row = "0c5".into();
    bad.class = "a\nb".into();
    assert_eq!(kind(bad.to_text()), "text");
}

/// A results line's changes that aren't ones are an error, as is a masked outcome that isn't one; `!other:` holds what
/// the board gave.
#[test]
fn a_results_line_of_changes_that_arent_ones_is_an_error() {
    let i = inputs();
    let text = results(&i);
    let cases = [
        (text.replacen("w=20018001:aa", "w=20018001", 1), "line 2"),
        (text.replacen("w=20018001:aa", "w=20018001:zz", 1), "line 2"),
        (text.replacen("r3=2 xpsr", "r3 xpsr", 1), "line 2"),
        (text.replacen("|r3=2 primask=0", "|!nothing", 1), "line 2"),
        (text.replacen("|!undef_instr|", "|!other:a b|", 1), "ok"),
    ];
    for (bad, want) in cases {
        assert_eq!(kind(ResultFile::parse(&bad, &i)), want, "{bad}");
    }
}

/// A results or expected file of another class than its inputs', of a class or an outcome the format can't hold, can't
/// be written.
#[test]
fn a_file_of_another_class_or_a_text_with_a_separator_cant_be_written() {
    let mut i = inputs();
    let mut r = ResultFile::parse(&results(&i), &i).expect("the results parse");
    let mut e = ExpectedFile::parse(EXPECTED, &i).expect("the expected file parses");
    let other = Outcome::Exception(Exception::Other("a|b".into()));
    let mut plain = r.clone();
    plain.results[1].plain = other.clone();
    let mut masked = r.clone();
    masked.results[0].masked = Some(other);
    assert_eq!(kind(plain.to_text(&i)), "text");
    assert_eq!(kind(masked.to_text(&i)), "text");
    r.class = "ADD (register)".into();
    e.class = "ADD (register)".into();
    assert_eq!(kind(r.to_text(&i)), "inputs");
    assert_eq!(kind(e.to_text(&i)), "inputs");
    i.class = "A|B".into();
    r.class = "A|B".into();
    e.class = "A|B".into();
    assert_eq!(kind(r.to_text(&i)), "text");
    assert_eq!(kind(e.to_text(&i)), "text");
}

/// A results line may change MSP and PSP and name what the board gave as `!other:`, both written back; a register named
/// twice, one that isn't one, or a block at no address is an error.
#[test]
fn a_results_line_changes_any_register_once() {
    let i = inputs();
    let text = results(&i);
    let sp = text.replacen(
        "xpsr=81000000",
        "xpsr=81000000 msp=2001b800 psp=2001b900",
        1,
    );
    let other = text.replacen("|!undef_instr|", "|!other:a b|", 1);
    for good in [sp, other] {
        assert_eq!(
            ResultFile::parse(&good, &i)
                .expect("the results parse")
                .to_text(&i)
                .expect("the results parse"),
            good
        );
    }
    let cases = [
        text.replacen("r3=2 xpsr", "r3=2 r3=3 xpsr", 1),
        text.replacen("r3=2 xpsr", "q9=2 xpsr", 1),
        text.replacen("w=20018001:aa", "w=2001x001:aa", 1),
    ];
    for bad in cases {
        assert_eq!(kind(ResultFile::parse(&bad, &i)), "line 2", "{bad}");
    }
}

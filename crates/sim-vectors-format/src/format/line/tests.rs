//! An input's line: `key=value` fields against the default state, read and written back, each rejection of the reader,
//! and the hash over the filled state.

use alloc::{format, vec};

use super::*;
use crate::format::{Exception, ExpectedFile, Final, InputFile, Insn, Outcome};

/// The main and the process stack pointers of the default state.
const MSP: u32 = 0x2001_B840;
const PSP: u32 = 0x2001_B984;

/// An input of a store's memory, every part of its state at its default but the pc and the xPSR.
fn plain() -> Input {
    let mut state = DEFAULT.clone();
    state.regs[15] = 0x2000_A5AC;
    state.xpsr = 0x0100_0000;
    Input {
        encoding: "T2".into(),
        row: "0c5".into(),
        insn: Insn::Wide(0xF102, 0x0301),
        state,
        pattern: Pattern {
            memory: Memory::Store,
            sp: false,
        },
    }
}

/// [`plain`] with every kind of field other than its default: a register, the process stack selected, the masks, the
/// limits, the memory, and the monitor.
fn busy() -> Input {
    let mut i = plain();
    let s = &mut i.state;
    s.regs[0] = 0x24;
    s.regs[13] = PSP;
    s.psp = PSP;
    s.control = 2;
    s.primask = 1;
    s.basepri = 0x40;
    s.msplim = 0x2001_B848;
    s.psplim = 0x2001_B980;
    s.exclusive = Some(Exclusive {
        addr: 0x2001_9A58,
        size: 4,
    });
    i.pattern = Pattern {
        memory: Memory::Function(2),
        sp: true,
    };
    i
}

const PLAIN: &str = "enc=T2,i=0c5,insn=f102 0301,r15=2000a5ac,xpsr=1000000,mem=s";
const BUSY: &str = "enc=T2,i=0c5,insn=f102 0301,r0=24,r15=2000a5ac,xpsr=1000000,primask=1,\
                    basepri=40,control=2,msplim=2001b848,psplim=2001b980,mem=f2/sp,mon=20019a58:4";

/// The default state: R0 to R12 and R14 the markers, R13 MSP, which SPSEL 0 selects, MSP and PSP the stack window's two
/// values, the rest 0.
#[test]
fn the_default_state_is_the_markers_the_two_stacks_and_zeros() {
    assert_eq!(DEFAULT.regs[..13], MARKERS[..13]);
    assert_eq!((DEFAULT.regs[13], DEFAULT.regs[14]), (MSP, MARKERS[14]));
    assert_eq!(DEFAULT.regs[15], 0);
    assert_eq!((DEFAULT.msp, DEFAULT.psp), (MSP, PSP));
    let rest = [
        DEFAULT.xpsr,
        DEFAULT.primask,
        DEFAULT.faultmask,
        DEFAULT.basepri,
        DEFAULT.control,
        DEFAULT.msplim,
        DEFAULT.psplim,
    ];
    assert_eq!(rest, [0; 7]);
    assert!(DEFAULT.mem.is_empty() && DEFAULT.exclusive.is_none());
    assert_eq!(
        DEFAULT_MEMORY,
        Pattern {
            memory: Memory::Word(0),
            sp: false
        }
    );
}

/// A line names its id, its instruction, and each part of the state that isn't its default, in the fixed order, in
/// lower-case hex; it reads back as its input.
#[test]
fn a_states_line_names_what_differs_and_reads_back() {
    for (input, line) in [(plain(), PLAIN), (busy(), BUSY)] {
        assert_eq!(input_line(&input).expect("the input has a line"), line);
        assert_eq!(parse_input(line), Ok(input));
    }
}

/// One state has one line: a field at its default is left out, whichever value the input started from.
#[test]
fn the_same_state_has_the_same_line() {
    let mut i = busy();
    i.state.regs[0] = MARKERS[0];
    let line = input_line(&i).expect("the input has a line");
    assert!(!line.contains("r0="), "{line}");
    i.state.msplim = 0;
    let line = input_line(&i).expect("the input has a line");
    assert!(!line.contains("msplim="), "{line}");
    i.pattern = DEFAULT_MEMORY;
    i.state.exclusive = None;
    let line = input_line(&i).expect("the input has a line");
    assert!(!line.contains("mem=") && !line.contains("mon="), "{line}");
}

/// A field at its default value, written out, reads as the line without it, and hashes the same.
#[test]
fn a_field_at_its_default_reads_as_without_it() {
    let written = PLAIN.replace(",mem=s", ",msplim=0,mem=s,mon=");
    let with_r0 = PLAIN.replace(",r15=", &format!(",r0={:x},r15=", MARKERS[0]));
    for text in [written, with_r0] {
        let input = parse_input(&text).expect("the line reads");
        assert_eq!(input, plain(), "{text}");
        assert_eq!(input.hash(), plain().hash(), "{text}");
    }
}

/// A row's name may hold commas and `=`, as a triple's does: the row runs to `,insn=`.
#[test]
fn a_rows_name_runs_to_the_instruction() {
    let mut i = plain();
    i.row = "eS=0,Rn:0,Rm:7fffffff".into();
    let line = input_line(&i).expect("the input has a line");
    assert!(line.starts_with("enc=T2,i=eS=0,Rn:0,Rm:7fffffff,insn=f102 0301,"));
    assert_eq!(parse_input(&line), Ok(i.clone()));
    i.row = "a,insn=b".into();
    assert!(input_line(&i).is_err());
    i.row = "a|b".into();
    assert!(input_line(&i).is_err());
}

/// The reader rejects an unknown, repeated, or out-of-order key, a line without its id or instruction, a value that
/// isn't lower-case hex, a limit not a multiple of 8, and R13, which is the stack pointer SPSEL selects.
#[test]
fn the_reader_rejects_what_isnt_a_line() {
    let bad = [
        ("an unknown key", format!("{PLAIN},r16=0")),
        ("a repeated key", format!("{PLAIN},mem=s")),
        (
            "an out-of-order key",
            PLAIN.replace("r15=2000a5ac,xpsr=1000000", "xpsr=1000000,r15=2000a5ac"),
        ),
        (
            "a key before the instruction",
            PLAIN.replace("enc=T2,i=0c5,", "i=0c5,enc=T2,"),
        ),
        ("no instruction", PLAIN.replace("insn=f102 0301,", "")),
        ("no encoding", PLAIN.replace("enc=T2,", "")),
        ("no row", PLAIN.replace("i=0c5,", "")),
        ("upper-case hex", PLAIN.replace("2000a5ac", "2000A5AC")),
        ("no value", format!("{PLAIN},primask")),
        (
            "an MSPLIM not a multiple of 8",
            format!("{PLAIN},msplim=2001b844").replace(",mem=s", ""),
        ),
        (
            "a PSPLIM not a multiple of 8",
            format!("{PLAIN},psplim=4").replace(",mem=s", ""),
        ),
        ("an R13", PLAIN.replace(",r15=", ",r13=2001b840,r15=")),
        ("no memory pattern", PLAIN.replace("mem=s", "mem=x")),
        (
            "a monitor without its size",
            format!("{PLAIN},mon=20019a58"),
        ),
    ];
    for (why, line) in bad {
        assert!(parse_input(&line).is_err(), "{why}: {line}");
    }
}

/// The hash is FNV-1a of the filled state's canonical bytes, the line with every key written; two lines of one state
/// hash the same, and a changed default would change it.
#[test]
fn the_hash_is_the_filled_states() {
    let i = busy();
    let full = full_line(&i).expect("the input has a full line");
    assert_eq!(i.hash(), Ok(input_hash(full.as_bytes())));
    let keys: Vec<&str> = full
        .split(",insn=")
        .nth(1)
        .expect("the line has its instruction")
        .split(',')
        .skip(1)
        .map(|f| f.split('=').next().unwrap_or_default())
        .collect();
    let names: Vec<String> = (0..16).map(|r| format!("r{r}")).collect();
    let mut want: Vec<&str> = names.iter().map(String::as_str).collect();
    want.extend([
        "xpsr",
        "msp",
        "psp",
        "primask",
        "faultmask",
        "basepri",
        "control",
        "msplim",
        "psplim",
        "mem",
        "mon",
    ]);
    assert_eq!(keys, want);
    assert_ne!(i.hash(), plain().hash());
    assert_ne!(
        i.hash(),
        Ok(input_hash(
            input_line(&i).expect("the input has a line").as_bytes()
        ))
    );
}

/// An inputs file is its header and a line per input; its id twice is an error.
#[test]
fn an_inputs_file_is_its_lines() {
    let text = format!(
        "I|ADD (immediate)|armv8m.main+dsp\n{PLAIN}\n{}\n",
        BUSY.replace("i=0c5", "i=0c6")
    );
    let file = InputFile::parse(&text).expect("the file parses");
    assert_eq!(file.inputs.len(), 2);
    assert_eq!(file.inputs[1].state.psplim, 0x2001_B980);
    assert_eq!(file.to_text().expect("the file renders"), text);
    let twice = format!("I|ADD (immediate)|armv8m.main+dsp\n{PLAIN}\n{PLAIN}\n");
    assert!(InputFile::parse(&twice).is_err());
}

/// An outcome names a change of MSPLIM and PSPLIM, `msplim=` and `psplim=`, after CONTROL.
#[test]
fn an_outcome_names_a_change_of_the_limits() {
    let inputs = InputFile {
        class: "MSR (register)".into(),
        inputs: vec![plain()],
    };
    let text = "E|MSR (register)|stm32u575\nT2 0c5|0 0|control=1 msplim=2001b000 psplim=8\n";
    let e = ExpectedFile::parse(text, &inputs).expect("the expected file parses");
    let Outcome::Final(end) = &e.lines[0].outcome else {
        panic!("{:?}", e.lines[0].outcome)
    };
    let Final { msplim, psplim, .. } = **end;
    assert_eq!((msplim, psplim), (0x2001_B000, 8));
    assert_eq!(e.to_text(&inputs).expect("the file renders"), text);
    let fault = "E|MSR (register)|stm32u575\nT2 0c5|0 0|!stack_overflow\n";
    let e = ExpectedFile::parse(fault, &inputs).expect("the expected file parses");
    assert_eq!(
        e.lines[0].outcome,
        Outcome::Exception(Exception::StackOverflow)
    );
    assert_eq!(e.lines[0].id, "T2 0c5");
}

/// R13 is the stack pointer CONTROL.SPSEL selects, which the reader derives and the writer leaves out; the full line,
/// which the hash takes, names it.
#[test]
fn r13_is_the_selected_stack_pointer() {
    let main = parse_input(PLAIN).expect("the line reads");
    assert_eq!(main.state.regs[13], MSP);
    let process = parse_input(&PLAIN.replace(",mem=s", ",psp=2001b980,control=2,mem=s"))
        .expect("the line reads");
    assert_eq!(process.state.regs[13], 0x2001_B980);
    let line = input_line(&process).expect("the input has a line");
    assert!(!line.contains("r13="), "{line}");
    let full = full_line(&process).expect("the input has a full line");
    assert!(full.contains(",r13=2001b980,"), "{full}");
}

/// An encoding has neither a separator nor a comma, in the writer and in the reader; an expected line's masks are two
/// numbers.
#[test]
fn an_encoding_has_no_separator_and_masks_are_numbers() {
    let mut i = plain();
    i.encoding = "T|2".into();
    assert!(input_line(&i).is_err());
    i.encoding = "T,2".into();
    assert!(input_line(&i).is_err());
    assert!(parse_input(&PLAIN.replace("enc=T2", "enc=T,2")).is_err());
    let inputs = InputFile {
        class: "TEST".into(),
        inputs: vec![plain()],
    };
    let text = "E|TEST|stm32u575\nT2 0c5|x 0|\n";
    assert!(ExpectedFile::parse(text, &inputs).is_err());
}

/// The stack pointer SPSEL selects is MSP or PSP by CONTROL.SPSEL, and the writer rejects an input whose R13 isn't it,
/// whose line would read back as another state.
#[test]
fn the_writer_rejects_an_r13_that_isnt_the_selected_stack_pointer() {
    let mut i = busy();
    assert_eq!(i.state.selected_sp(), PSP);
    i.state.control = 0;
    assert_eq!(i.state.selected_sp(), MSP);
    assert!(input_line(&i).is_err());
    assert!(i.hash().is_err());
    i.state.regs[13] = MSP;
    assert!(input_line(&i).is_ok());
}

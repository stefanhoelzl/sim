//! The replay's own tests: a case whose outcome has one wrong part fails with its name, a case that waits is counted
//! and not run, a case without an end fails, a file that the reader refuses fails, every case of the files runs or
//! waits, and a program by hand shows each part of an outcome that no running case of the board does: an end in a
//! handler, in unprivileged Thread mode, in lockup, and in an IT block.

use std::collections::{BTreeMap, BTreeSet};

use sim_vectors_format::layout::{CODE, STACK_TOP};
use sim_vectors_format::programs::{Expected, Outcome, start};

use super::{BUILT, Need, Replay, SHARDS, files, machine, parts, read, replay};

/// The program `pend/pendsv`, which the replay runs, of the committed files.
fn pendsv() -> Expected {
    let text = include_str!("../../../../tests/vectors/programs/expected/pend.txt");
    let file = read("pend", text).expect("the committed file reads");
    let mut lines = file.lines.into_iter();
    let case = lines.find(|e| e.run.name == "pendsv");
    case.expect("the group has the program")
}

/// `case` with the outcome of its text changed by `change`, a wrong one.
fn with(mut case: Expected, change: impl FnOnce(&str) -> String) -> Expected {
    let from = start(&case.run.image).expect("an image with a table");
    let text = change(&case.run.outcome.to_fields(&from));
    case.run.outcome = Outcome::parse(&text, &from).expect("an outcome as written");
    case
}

/// The replay of `case` alone, of the group `group`.
fn replayed(case: Expected) -> Replay {
    replay([("group".to_owned(), case)])
}

/// The case fails by its name with `now` in place of `was` in the board's outcome, both words in the message.
fn fails(was: &str, now: &str) {
    let wrong = replayed(with(pendsv(), |text| {
        assert!(text.contains(was), "{was:?} in {text:?}");
        text.replacen(was, now, 1)
    }));
    let difference = format!("group/pendsv: the board {now}, sim {was}");
    assert_eq!(wrong.differences, [difference]);
    assert_eq!(wrong.ran, ["group/pendsv"]);
}

#[test]
fn a_case_with_the_board_s_outcome_passes() {
    let right = replayed(pendsv());
    assert_eq!(right.differences, Vec::<String>::new());
    assert_eq!((right.ran.len(), right.waiting.len()), (1, 0));
}

#[test]
fn another_end_fails() {
    fails("bkpt 0", "bkpt 1");
}

#[test]
fn another_register_fails() {
    fails("r12=12223242", "r12=12223243");
}

#[test]
fn another_pc_fails() {
    fails("pc=20000286", "pc=20000288");
}

#[test]
fn another_byte_of_the_data_window_fails() {
    fails("w=20018004:14", "w=20018004:15");
}

/// A system register that the board changed and sim didn't: a built one, and one that the state alone holds.
#[test]
fn another_system_register_fails() {
    for word in ["ICSR=10000000", "SHPR3=800000", "SHCSR=400", "CFSR=200"] {
        let wrong = replayed(with(pendsv(), |text| format!("{text}{word}")));
        let difference = format!("group/pendsv: the board {word}, sim nothing");
        assert_eq!(wrong.differences, [difference]);
    }
}

/// A case of a block that isn't built is counted by that block and not run: its outcome, a wrong one, fails nothing.
#[test]
fn a_case_that_waits_is_counted_and_not_run() {
    let mut case = with(pendsv(), |text| text.replacen("bkpt 0", "bkpt 1", 1));
    case.needs = BTreeSet::from([Need::Scb, Need::Sleep]);
    let waits = replayed(case);
    assert_eq!((waits.ran.len(), waits.differences.len()), (0, 0));
    let names = vec!["group/pendsv".to_owned()];
    assert_eq!(waits.waiting, BTreeMap::from([("sleep".to_owned(), names)]));
}

/// A program that loops on itself, `B .` (T2) at its entry, has no end to compare.
#[test]
fn a_case_without_an_end_fails() {
    let mut case = pendsv();
    let from = start(&case.run.image).expect("an image with a table");
    let entry = (from.regs[15] - CODE) as usize;
    case.run.image[entry..entry + 2].copy_from_slice(&0xE7FE_u16.to_le_bytes());
    let differences = replayed(case).differences;
    assert_eq!(differences, ["group/pendsv: no end within 300 ms"]);
}

/// The reader's error is the replay's, with the file: a header of another kind, and a line cut short.
#[test]
fn a_file_that_the_reader_refuses_fails() {
    for text in [
        "R|pend|stm32u575\n",
        "E|pend|stm32u575\nclear|scb|0123456789abcdef\n",
    ] {
        let error = read("pend", text).expect_err("no expected file");
        assert!(error.starts_with("pend: "), "{error}");
    }
}

/// The name of each case of `part`, a file's text of the group `group`, with the blocks it needs, as written.
fn needs<'p>(group: &str, part: &'p str) -> Vec<(String, &'p str)> {
    let of = |line: &'p str| {
        let mut fields = line.split('|');
        let name = fields.next().expect("a name");
        (format!("{group}/{name}"), fields.next().expect("its needs"))
    };
    part.lines().skip(1).map(of).collect()
}

/// Every case of the files is in one shard, once, where it runs or waits: it needs built blocks alone, or others, which
/// the replay counts it by. The test prints the counts (`--nocapture`).
#[test]
fn every_case_runs_or_waits() {
    let files = files();
    let all: BTreeSet<String> = files
        .iter()
        .flat_map(|(group, text)| needs(group, text))
        .map(|(name, _)| name)
        .collect();
    let mut met = BTreeSet::new();
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for shard in 0..SHARDS {
        for (group, part) in parts(&files, shard) {
            for (name, needs) in needs(group, &part) {
                let missing = needs.split(',').filter(|n| !built(n));
                let missing = missing.collect::<Vec<_>>().join(",");
                *counts.entry(missing).or_default() += 1;
                assert!(met.insert(name.clone()), "{name} twice");
            }
        }
    }
    println!("cases by the blocks they wait for, none for those that run: {counts:?}");
    assert_eq!(met, all);
    assert!(counts.contains_key(""), "a case runs");
}

/// Whether the block `name` is built; a name that is no block's fails.
fn built(name: &str) -> bool {
    let need = Need::ALL.into_iter().find(|n| n.name() == name);
    BUILT.contains(&need.expect("a block"))
}

// ---- the outcome's parts that no running case of the board shows: a program each, by hand ----

/// The program at 0x40, behind the 16 words of the table, and the handler of every exception at 0x80.
const PROGRAM: u32 = CODE + 0x40;
const HANDLER: u32 = CODE + 0x80;

/// The image of `program` and `handler`, the main stack's top the stack window's.
fn image(program: &[u16], handler: &[u16]) -> Vec<u8> {
    let mut table = [HANDLER | 1; 16];
    (table[0], table[1]) = (STACK_TOP, PROGRAM | 1);
    let mut image: Vec<u8> = table.into_iter().flat_map(u32::to_le_bytes).collect();
    for code in [program, handler] {
        let end = image.len() + 0x40;
        image.extend(code.iter().flat_map(|h| h.to_le_bytes()));
        assert!(image.len() <= end, "the code fits its place");
        image.resize(end, 0);
    }
    image
}

/// The program of `code` and `handler` leaves the outcome whose three fields are `expected`.
fn leaves(code: &[u16], handler: &[u16], expected: &str) {
    let image = image(code, handler);
    let from = start(&image).expect("an image with a table");
    let outcome = Outcome::parse(expected, &from).expect("an outcome as written");
    let sim = machine::run(&image).expect("an end");
    assert_eq!(sim.to_fields(&from), expected);
    assert_eq!(sim, outcome);
}

/// `SVC #0`, `UDF #0`, and `BKPT #5` (T1 [DDI0553 rB.z §C2.4.242, §C2.4.259, §C2.4.25]).
const SVC: u16 = 0xDF00;
const UDF: u16 = 0xDE00;
const BKPT_5: u16 = 0xBE05;

/// An end in `SVCall`'s handler: IPSR 11 in the xPSR; LR `0xFFFF_FFB8`, from Thread mode on the main stack, and the frame
/// of 32 bytes; ICSR's VECTACTIVE 11 with RETTOBASE, one exception active [§D1.2.126 p.1678-1679]; and SHCSR's
/// SVCALLACT, bit 7 [§D1.2.233 p.1839].
#[test]
fn an_end_in_a_handler_shows_its_exception_active() {
    let registers = "r13=2001cfe0 r14=ffffffb8 pc=20000080 xpsr=100000b msp=2001cfe0";
    let expected = format!("bkpt 5|{registers}|ICSR=80b SHCSR=80");
    leaves(&[SVC], &[BKPT_5], &expected);
}

/// The same of the two that ICSR pends, exceptions 14 and 15: PENDSVACT, bit 10, and SYSTICKACT, bit 11.
#[test]
fn an_end_in_a_pended_exception_s_handler_shows_it_active() {
    // MOV.W r0, #1 << 28 or #1 << 26; STR.W r0, [r11, #0xD04].
    for (mov, value, n, shcsr) in [
        ([0xF04F, 0x5080], 1 << 28, 14, 1 << 10),
        ([0xF04F, 0x6080], 1 << 26, 15, 1 << 11),
    ] {
        let program = [mov[0], mov[1], 0xF8CB, 0x0D04];
        let registers = format!(
            "r0={value:x} r13=2001cfe0 r14=ffffffb8 pc=20000080 xpsr=100000{n:x} msp=2001cfe0"
        );
        let expected = format!("bkpt 5|{registers}|ICSR=80{n:x} SHCSR={shcsr:x}");
        leaves(&program, &[BKPT_5], &expected);
    }
}

/// An end in `HardFault` from an `SVC` with the frame on a process stack that no memory holds, at `0x1000_0000`: STKERR, CFSR bit 12, escalated to
/// `HardFault`, HFSR.FORCED, which is taken first [§E2.1.103 p.1962-1963], PSP below the frame; `SVCall` stays pending,
/// so ICSR's VECTPENDING is 11 and SHCSR has SVCALLPENDED, bit 15, beside HARDFAULTACT, bit 2 [§D1.2.233 p.1836-1842].
#[test]
fn an_end_with_an_exception_pending_shows_it() {
    // MOV.W r0, #0x10000000; MSR PSP, r0; MOVS r1, #2; MSR CONTROL, r1; ISB; SVC.
    let program = [
        0xF04F, 0x5080, 0xF380, 0x8809, 0x2102, 0xF381, 0x8814, 0xF3BF, 0x8F6F, SVC,
    ];
    let registers = "r0=10000000 r1=2 r14=ffffffbc pc=20000080 xpsr=1000003 psp=fffffe0";
    let system = "ICSR=b803 SHCSR=8004 CFSR=1000 HFSR=40000000";
    leaves(&program, &[BKPT_5], &format!("bkpt 5|{registers}|{system}"));
}

/// An end in unprivileged Thread mode, where a program's own load of SHPR3 is a bus fault [§B8.2 p.267]: the outcome has
/// SHPR3 as the program wrote it before.
#[test]
fn an_end_in_unprivileged_thread_mode_shows_the_built_registers() {
    // MOV.W r1, #0x800000; STR.W r1, [r11, #0xD20]; MOVS r0, #1; MSR CONTROL, r0; ISB; BKPT #5.
    let program = [
        0xF44F, 0x0100, 0xF8CB, 0x1D20, 0x2001, 0xF380, 0x8814, 0xF3BF, 0x8F6F, BKPT_5,
    ];
    let expected = "bkpt 5|r0=1 r1=800000 pc=20000052 control=1|SHPR3=800000";
    leaves(&program, &[BKPT_5], expected);
}

/// An UNDEFINED instruction in `HardFault`'s handler, itself entered by one, locks the core up at `0xEFFF_FFFE` [§B3.33
/// p.146], `HardFault` active: UNDEFINSTR, CFSR bit 16, and FORCED of the first.
#[test]
fn an_end_in_lockup_is_one() {
    let registers = "r13=2001cfe0 r14=ffffffb8 pc=effffffe xpsr=1000003 msp=2001cfe0";
    let system = "ICSR=803 SHCSR=4 CFSR=10000 HFSR=40000000";
    leaves(&[UDF], &[UDF], &format!("lockup|{registers}|{system}"));
}

/// The xPSR's GE, bits 19:16, and ITSTATE, IT\[1:0\] at bits 26:25 and IT\[7:2\] at bits 15:10 [§D1.2.221 p.1817]: GE
/// 0b1010 written, and a BKPT, which halts before it executes, first in an ITTTT NE block, ITSTATE `0b0001_1111`.
#[test]
fn an_end_in_an_it_block_shows_ge_and_itstate() {
    // MOV.W r0, #0xA0000; MSR APSR_nzcvqg, r0; ITTTT NE; BKPT #5; three NOPs.
    let program = [
        0xF44F, 0x2020, 0xF380, 0x8C00, 0xBF1F, BKPT_5, 0xBF00, 0xBF00, 0xBF00,
    ];
    leaves(
        &program,
        &[BKPT_5],
        "bkpt 5|r0=a0000 pc=2000004a xpsr=70a1c00|",
    );
}

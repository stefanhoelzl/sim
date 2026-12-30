//! The routes of the committed inputs (specs/architecture/isa-vectors.md, "A run on the board"): each row of the
//! classes the board routes by their encoding, on the route its instruction takes, which the class and its fields decide, not `route`'s masks.
//! BKPT its own [DDI0553 rB.z §C2.4.25 p.579]; a WFI the BKPT's where its IT condition passes [DDI0553 rB.z §C2.4.491
//! p.1436]; a CPSID (im 1) the debugger's [DDI0553 rB.z §C2.4.43 p.606]; an MSR to MSP, PSP, their limits, PRIMASK, or
//! FAULTMASK, or their `_NS` forms, the debugger's whatever its mask [DDI0553 rB.z §C2.4.126 p.760]; a set monitor the
//! debugger's; the rest the `DebugMonitor` step's.

use std::path::PathBuf;

use crate::format::{Input, InputFile, Mode, condition_passed, route};

/// The text of the committed inputs file of the class `slug`.
fn text(slug: &str) -> String {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/vectors/inputs");
    std::fs::read_to_string(dir.join(format!("{slug}.txt"))).expect("the inputs file reads")
}

/// The committed inputs of the class `slug`, which `inputs::tests::committed` compares with the plan's, byte for byte.
pub(crate) fn committed(slug: &str) -> InputFile {
    InputFile::parse(&text(slug)).expect("the inputs file parses")
}

/// Whether the header of the committed inputs of the class `slug` is an FP class's.
pub(crate) fn is_fp_class(slug: &str) -> bool {
    let text = text(slug);
    let isa = text
        .lines()
        .next()
        .and_then(|header| header.split('|').nth(2));
    isa == Some(crate::format::ISA_FP)
}

/// The route of an input of its class's own, if any, by the input's fields.
type Own = fn(&Input) -> Option<Mode>;

/// The classes the board routes by their encoding, each with its own route.
const CLASSES: [(&str, Own); 4] = [
    ("bkpt", |_| Some(Mode::Bkpt)),
    ("wfi", |i| {
        condition_passed(i.state.xpsr).then_some(Mode::Bkpt)
    }),
    // im, bit 4.
    ("cps", |i| {
        (i.insn.word() >> 4 & 1 == 1).then_some(Mode::Halting)
    }),
    // SYSm, bits 7:0 of the second halfword, without its bit 7, the _NS forms'.
    ("msr-register", |i| {
        matches!(i.insn.word() & 0x7F, 0x08..=0x0B | 0x10 | 0x13).then_some(Mode::Halting)
    }),
];

/// The route `input` takes: its class's own, else the debugger's with a set monitor, else the `DebugMonitor` step's.
fn expected(own: Own, input: &Input) -> Mode {
    let monitor = input.state.exclusive.is_some().then_some(Mode::Halting);
    own(input).or(monitor).unwrap_or(Mode::Monitor)
}

/// Every committed row of BKPT, WFI, CPS, and MSR (register), the rows of their should-be bits at their other values
/// among them, takes its instruction's route; some row of each takes its class's own.
#[test]
fn each_committed_row_takes_its_instructions_route() {
    for (slug, own) in CLASSES {
        let file = committed(slug);
        for input in &file.inputs {
            let row = &input.row;
            assert_eq!(route(input), expected(own, input), "{slug} {row}");
        }
        let owned = file.inputs.iter().filter(|i| own(i).is_some());
        assert_ne!(owned.count(), 0, "{slug}");
    }
}

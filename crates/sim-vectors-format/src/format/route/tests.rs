//! The routes of unmasked runs (moved from vectors-oracle with `route`), the encodings told by their fixed bits.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;

use super::*;
use crate::InputFile;

/// The keys of the special registers, in the order of a line's `special` numbers.
const SPECIAL: [&str; 7] = [
    "xpsr",
    "msp",
    "psp",
    "primask",
    "faultmask",
    "basepri",
    "control",
];

/// An input file of `lines`: an id, an instruction, the special registers, and the monitor each.
fn inputs(lines: &[(&str, &str, &str, &str)]) -> InputFile {
    let mut text = String::from("I|TEST|armv8m.main+dsp\n");
    for (id, insn, special, monitor) in lines {
        let (encoding, row) = id.split_once(' ').expect("an id is an encoding and a row");
        let _ = write!(text, "enc={encoding},i={row},insn={insn}");
        for r in 0..13 {
            let _ = write!(text, ",r{r}={:x}", r + 1);
        }
        let _ = write!(text, ",r14=e,r15=20008000");
        for (k, v) in SPECIAL.iter().zip(special.split(' ')) {
            let _ = write!(text, ",{k}={v}");
        }
        if !monitor.is_empty() {
            let _ = write!(text, ",mon={monitor}");
        }
        text.push('\n');
    }
    InputFile::parse(&text).expect("the inputs parse")
}

const PLAIN: &str = "1000000 2001b840 2001b984 0 0 0 0";

/// The routes: a BKPT its own; an open monitor, an access under SP, a mask set, an SP register to the debugger; the
/// rest the `DebugMonitor` step's.
#[test]
fn each_input_has_its_route() {
    let i = inputs(&[
        ("T1 000", "be00", PLAIN, ""),
        ("T1 001", "e842 1000", PLAIN, "20018100:4"),
        ("T1 002", "9001", PLAIN, ""),
        ("T1 003", "f380 8810", PLAIN, ""),
        ("T1 004", "f380 8809", PLAIN, ""),
        ("T1 005", "b672", PLAIN, ""),
        ("T1 006", "3001", PLAIN, ""),
        ("T1 007", "f8dd 0004", PLAIN, ""),
    ]);
    let routes: Vec<Mode> = i.inputs.iter().map(route).collect();
    assert_eq!(
        routes,
        [
            Mode::Bkpt,
            Mode::Halting,
            Mode::Halting,
            Mode::Halting,
            Mode::Halting,
            Mode::Halting,
            Mode::Monitor,
            Mode::Halting
        ]
    );
}

/// A WFI's route by its IT condition on the flags: each condition once where it passes and once where it fails;
/// a narrow LDM and a wide MSR of APSR are the `DebugMonitor` step's.
#[test]
fn a_wfi_takes_its_route_by_its_it_condition() {
    // (the condition, the flags NZCV, whether the WFI runs)
    let cases = [
        (0, 0b0100, true),
        (1, 0b0100, false),
        (2, 0b0010, true),
        (3, 0b0010, false),
        (4, 0b1000, true),
        (5, 0b1000, false),
        (6, 0b0001, true),
        (7, 0b0001, false),
        (8, 0b0010, true),
        (9, 0b0010, false),
        (10, 0b1000, false),
        (11, 0b1000, true),
        (12, 0b0100, false),
        (13, 0b0100, true),
        (14, 0b0000, true),
    ];
    for (cond, flags, runs) in cases {
        let it: u32 = cond << 4 | 0x8;
        let xpsr = flags << 28 | 1 << 24 | (it & 3) << 25 | (it >> 2) << 10;
        let special = alloc::format!("{xpsr:x} 2001b840 2001b984 0 0 0 0");
        let i = inputs(&[("T1 000", "bf30", &special, "")]);
        assert_eq!(route(&i.inputs[0]) == Mode::Bkpt, runs, "{cond}");
    }
    let i = inputs(&[
        ("T1 000", "c801", PLAIN, ""),
        ("T1 001", "f381 8c00", PLAIN, ""),
        ("T1 002", "f380 8800", PLAIN, ""),
    ]);
    assert!(i.inputs.iter().all(|x| route(x) == Mode::Monitor));
}

/// A should-be bit at its other value leaves the route: a WFI T2 with `(1)` at 0 and `(0)` at 1 is still a WFI, a CPSID
/// with its `(0)` at 1 still sets PRIMASK, an MSR to PRIMASK with its `(0)` bits at 1 and a mask other than 10 still the
/// debugger's [DDI0553 rB.z §C2.4.491 p.1436, §C2.4.43 p.606, §C2.4.126 p.760].
#[test]
fn a_should_be_bit_at_its_other_value_keeps_the_route() {
    let i = inputs(&[
        ("T2 000", "f3a7 8003", PLAIN, ""),
        ("T2 001", "f3af a803", PLAIN, ""),
        ("T1 002", "b67a", PLAIN, ""),
        ("T1 003", "f390 a410", PLAIN, ""),
        ("T1 004", "f380 8313", PLAIN, ""),
    ]);
    let routes: Vec<Mode> = i.inputs.iter().map(route).collect();
    assert_eq!(
        routes,
        [
            Mode::Bkpt,
            Mode::Bkpt,
            Mode::Halting,
            Mode::Halting,
            Mode::Halting
        ]
    );
}

/// The input of `insn` with every register its marker, but `r` at `value`.
fn with_register(insn: &str, (r, value): (usize, u32)) -> Input {
    let mut file = inputs(&[("T1 000", insn, PLAIN, "")]);
    let mut input = file.inputs.remove(0);
    input.state.regs[r] = value;
    input
}

/// An access that may reach the bytes under SP takes the debugger's step, where the step's frame can't overwrite what
/// it reads; any other the `DebugMonitor` step: by the base the encoding names [DDI0553 rB.z §C2.4.78 p.667,
/// §C2.4.224 p.911, §C2.4.76 p.659, §C2.4.144 p.794, §C2.4.147 p.798], SP or a register in the stack window
/// (`layout::STACK`), not the pc's literal and not a base in the data window.
#[test]
fn an_access_from_the_stack_window_takes_the_debuggers_step() {
    let (stack, data) = (layout::STACK + 0x100, layout::DATA + 0x100);
    let cases = [
        // LDR.W r0, [r1, #4] (T3), r1 in the stack window and in the data window.
        ("f8d1 0004", 1, stack, Mode::Halting),
        ("f8d1 0004", 1, data, Mode::Monitor),
        // LDM.W r2, {r0, r1} (T2), r2 in the stack window and in the data window.
        ("e892 0003", 2, stack, Mode::Halting),
        ("e892 0003", 2, data, Mode::Monitor),
        // LDR.W r0, [pc, #4] (literal, Rn 15): the code window, whatever r15's marker.
        ("f8df 0004", 1, stack, Mode::Monitor),
        // PUSH {r0}, POP {r0}: SP.
        ("b401", 1, data, Mode::Halting),
        ("bc01", 1, data, Mode::Halting),
        // LDR r0, [r1] and STR r0, [r1] (T1, base bits 5:3), STR r0, [r1, r0] (register).
        ("6808", 1, stack, Mode::Halting),
        ("6808", 1, data, Mode::Monitor),
        ("6008", 1, stack, Mode::Halting),
        ("5008", 1, stack, Mode::Halting),
        ("5008", 1, data, Mode::Monitor),
        // LDM r1!, {r2} (T1, base bits 10:8) and STM r1!, {r2}.
        ("c904", 1, stack, Mode::Halting),
        ("c904", 1, data, Mode::Monitor),
        ("c104", 1, stack, Mode::Halting),
        // LDR r0, [r1] with r1 at the window's end, past it: outside.
        ("6808", 1, layout::STACK_TOP, Mode::Monitor),
        ("6808", 1, layout::STACK, Mode::Halting),
    ];
    for (insn, r, value, mode) in cases {
        let input = with_register(insn, (r, value));
        assert_eq!(route(&input), mode, "{insn} r{r} {value:x}");
    }
}

/// A case with a limit other than 0 takes the debugger's step: the `DebugMonitor` step's frame would be stacked against
/// the limit. Both limits 0, the `DebugMonitor` step's.
#[test]
fn a_limit_other_than_0_takes_the_debuggers_step() {
    let mut input = with_register("3001", (1, 0));
    assert_eq!(route(&input), Mode::Monitor);
    input.state.msplim = 0x2001_B000;
    assert_eq!(route(&input), Mode::Halting);
    input.state.msplim = 0;
    input.state.psplim = 8;
    assert_eq!(route(&input), Mode::Halting);
}

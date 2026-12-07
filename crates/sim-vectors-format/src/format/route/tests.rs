//! The routes of unmasked runs (moved from vectors-oracle with `route`), the encodings told by their fixed bits.

use alloc::string::String;
use alloc::vec::Vec;
use core::fmt::Write as _;

use super::*;
use crate::InputFile;

/// An input file of `lines`: an id, an instruction, the special registers, and the monitor each.
fn inputs(lines: &[(&str, &str, &str, &str)]) -> InputFile {
    let mut text = String::from("I|TEST|armv8m.main+dsp\n");
    for (id, insn, special, monitor) in lines {
        let control = special.split(' ').nth(6).unwrap_or("0");
        let sp = if u32::from_str_radix(control, 16).unwrap() & 2 != 0 {
            "2001b984"
        } else {
            "2001b840"
        };
        let _ = writeln!(
            text,
            "{id}|{insn}|1 2 3 4 5 6 7 8 9 a b c d {sp} e 20008000|{special}|w0|{monitor}"
        );
    }
    InputFile::parse(&text).unwrap()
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

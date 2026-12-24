//! `SysTick` over its reloads, and over ENABLE with TICKINT, counted by its exceptions and by COUNTFLAG.
//!
//! No program logs a running count or how often a short reload wraps between two instructions, which cycles decide.

use super::case::{Case, Claimed, Source, text};
use super::claim::Word::{InThread, Is};

/// The reloads, each with the wraps that a program counts: the shortest ones, whose wraps outrun an instruction, a
/// byte's and a halfword's edges, and one of more than 16 bits.
pub(super) const RELOADS: [(u32, u32); 9] = [
    (1, 10),
    (2, 10),
    (3, 10),
    (7, 10),
    (0xFF, 10),
    (0x100, 10),
    (1999, 10),
    (0xFFFF, 2),
    (0x1_2345, 2),
];

/// `ICSR`'s PENDSTSET with VECTPENDING 15.
const PENDED: u32 = 1 << 26 | 15 << 12;

/// The lines that start the timer at `reload` from a count of 0 with `SYST_CSR` at `control`.
fn start(reload: u32, control: u32) -> [String; 3] {
    [
        format!("STORE SYST_RVR, {reload:#X}"),
        "STORE SYST_CVR, 0".into(),
        format!("STORE SYST_CSR, {control:#X}"),
    ]
}

/// The program `kind` of `reload`.
fn program(kind: &str, reload: u32, about: &str, lines: &[&[String]], log: Claimed) -> Case {
    Case {
        name: format!("{kind}-{reload:x}"),
        claim: log,
        // #[gamma::skip(collection.reverse_vec, reason = "the statements that a program shows are a set, whose order only `list` prints")]
        shows: vec!["IVHDT", "IVDJQ"],
        source: Source::Plan(text(
            &format!("SysTick with a reload of {reload}: {about}."),
            "common.inc",
            &lines.concat(),
        )),
    }
}

/// `lines` as owned text.
fn owned<const N: usize>(lines: [&str; N]) -> [String; N] {
    lines.map(String::from)
}

/// ENABLE with TICKINT: the handler counts `wraps` exceptions, then stops the timer and clears what a short reload has
/// pended again.
fn exceptions((reload, wraps): (u32, u32)) -> Case {
    let compare = |reg: &str| format!("cmp {reg}, #{wraps}");
    let wait = [
        "1:  COUNTED r0".into(),
        compare("r0"),
        "bne 1b".into(),
        "LOG r0".into(),
        "LOGREG SYST_CSR".into(),
        "LOGREG ICSR".into(),
    ];
    let end = owned(["STOP_TIMER", "END 0", "HANDLER h_systick", "COUNT r2"]);
    let handler = [
        compare("r2"),
        "bne 1f".into(),
        "STOP_TIMER".into(),
        "1:  bx lr".into(),
    ];
    let log = vec![Is(wraps), Is(4), InThread(0)];
    program(
        "exceptions",
        reload,
        "its exceptions counted",
        &[&start(reload, 7), &wait, &end, &handler],
        Claimed::log(log, None),
    )
}

/// The lines that wait for `wraps` COUNTFLAGs, whose reads each clear one, and log their count and the last read.
fn flags(wraps: u32) -> [String; 8] {
    [
        "1:  LOAD r1, SYST_CSR".into(),
        "tst r1, #0x10000".into(),
        "beq 1b".into(),
        "adds r0, r0, #1".into(),
        format!("cmp r0, #{wraps}"),
        "bne 1b".into(),
        "LOG r0".into(),
        "LOG r1".into(),
    ]
}

/// ENABLE without TICKINT: COUNTFLAG counts the wraps, and no exception pends.
fn polled((reload, wraps): (u32, u32)) -> Case {
    program(
        "flags",
        reload,
        "its COUNTFLAGs counted, TICKINT 0",
        &[
            &start(reload, 5),
            &flags(wraps),
            &owned(["LOGREG ICSR", "STOP_TIMER", "END 0"]),
        ],
        Claimed::log(vec![Is(wraps), Is(1 << 16 | 5), InThread(0)], None),
    )
}

/// ENABLE with TICKINT under PRIMASK: COUNTFLAG counts the wraps, and the exception pends once, however many there
/// are.
fn masked((reload, wraps): (u32, u32)) -> Case {
    program(
        "masked",
        reload,
        "its COUNTFLAGs counted, the exception held by PRIMASK",
        &[
            &owned(["cpsid i"]),
            &start(reload, 7),
            &flags(wraps),
            &owned(["LOGREG ICSR", "STOP_TIMER", "END 0"]),
        ],
        Claimed::log(vec![Is(wraps), Is(1 << 16 | 7), InThread(PENDED)], None),
    )
}

/// ENABLE 0, with TICKINT and without: 1000 reads see no COUNTFLAG, no exception pends, and the count stays 0.
fn stopped(control: u32) -> Case {
    let read = owned([
        "VALUE r0, 1000",
        "1:  LOAD r1, SYST_CSR",
        "tst r1, #0x10000",
        "bne 2f",
        "subs r0, r0, #1",
        "bne 1b",
        "2:  LOG r0",
        "LOG r1",
        "LOGREG SYST_CVR",
        "LOGREG ICSR",
        "STOP_TIMER",
        "END 0",
    ]);
    let kind = if control == 4 { "off" } else { "off-tickint" };
    program(
        kind,
        1,
        "ENABLE 0",
        &[&start(1, control), &read],
        Claimed::log(vec![Is(0), Is(control), Is(0), InThread(0)], None),
    )
}

/// The programs of every reload, then those of the timer that stands.
pub(super) fn cases() -> Vec<Case> {
    let of = |r| [exceptions(r), polled(r), masked(r)];
    let running = RELOADS.into_iter().flat_map(of);
    running.chain([4, 6].map(stopped)).collect()
}

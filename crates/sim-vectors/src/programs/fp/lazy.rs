//! The save by a handler's first FP instruction, and its faults: LSPERR, whose words lie at the priorities of unused
//! interrupts, and NOCP, CP10 refused for the code whose context it is [DDI0553 rB.z §B3.19 RQFWH p.111, §E2.1.401
//! p.2079-2080].

use super::{
    BASIC_HANDLER, BASIC_MAIN, BFRDY, FORCED, FP_FRAME, FP_HANDLER, FP_MAIN, FP_WORDS, FPCA, HFRDY,
    LAZY, LSPACT, LSPERR, MAIN_WORDS, MSP, NOCP, NOTHING, NPRIV, OF_HANDLER, OF_THREAD, ON,
    RESERVED, SAVED, SPLIMVIOL, Shown, USER, held, kept, record,
};
use crate::format::programs::{
    End,
    Need::{Nvic, Scb},
};
use crate::programs::claim::Word::{self, Code, Is};

/// Where the programs put FPCAR: 0x100 in `fp.inc`'s page, and `NVIC_IPR8`.
const PAGE: u32 = 0x2001_9100;
const PRIORITIES: u32 = 0xE000_E420;

/// A program of an interrupt's handler for each FP instruction: the handler's mark, FPCCR before the instruction and
/// after it, the thread's words in the frame, and what the instruction gave, `results`, but a store to the log, `false`,
/// which logs its own value before FPCCR.
fn kinds(name: &'static str, results: &[(&[u32], bool)]) -> Shown {
    let handler = |(n, (result, behind)): (u32, &(&[u32], bool))| {
        let result: Vec<Word> = result.iter().copied().map(Is).collect();
        let saved = [vec![Is(SAVED)], OF_THREAD.frame()].concat();
        let rest = if *behind {
            [saved, result]
        } else {
            [result, saved]
        };
        [vec![Is(0x100 + n), Is(RESERVED)], rest.concat()].concat()
    };
    let mut log: Vec<Word> = (0..).zip(results).flat_map(handler).collect();
    log.extend(OF_THREAD.all());
    let system = format!("{ON}{}", record(SAVED, MAIN_WORDS));
    Shown::new(name, log, kept(FPCA, OF_THREAD, &system))
        .needs(&[Nvic])
        .shows(&["RGHDJ", "RYTQC", "RNLHJ"])
}

/// The words S0 to S15 0, S16 to S31 the thread's, and FPSCR 0: what a return loads from a frame that no save wrote.
fn not_saved() -> Vec<Word> {
    [
        NOTHING.singles(0, 15),
        OF_THREAD.singles(16, 31),
        vec![Is(0)],
    ]
    .concat()
}

/// What the FPU holds then, with `system`.
fn left_unsaved(system: &str) -> String {
    held(FPCA, (NOTHING, OF_THREAD), 0, system)
}

/// The programs.
pub(super) fn programs() -> Vec<Shown> {
    [saves(), bus_faults(), refusals()].concat()
}

/// The saves that succeed, and the instructions and handlers without one.
#[expect(
    clippy::too_many_lines,
    reason = "a table: a program and its claim an entry"
)]
fn saves() -> Vec<Shown> {
    let s = |n| OF_THREAD.single(n);
    let on = |fpccr, fpcar| format!("{ON}{}", record(fpccr, fpcar));
    let held_by_thread = kept(FPCA, OF_THREAD, &on(SAVED, MAIN_WORDS));
    vec![
        kinds(
            "moves",
            &[
                (&[0x4040_0000], true),
                (&[s(16)], true),
                // FPSCR of the handler's context.
                (&[0], true),
                (&[], true),
                (&[s(16)], false),
            ],
        ),
        // 2 + 16u and 2 + 18u, u 2^-22: their sum 4 + 17 units of the last place, their quotient 1, N of the
        // comparison, the integer 2, the second operand where Z is 0, and 2.
        kinds(
            "arithmetic",
            &[
                (&[0x4080_0011], true),
                (&[0x3F80_0000], true),
                (&[1 << 31], true),
                (&[2], true),
                (&[s(18)], true),
                (&[0x4000_0000], true),
            ],
        ),
        kinds(
            "memory",
            &[
                (&[s(16)], true),
                (&[s(16)], true),
                (&[s(16), s(17), s(18), s(19)], true),
                (&[s(16), s(17), s(18), s(19)], true),
                (&[s(20), s(21), s(22)], true),
                (&[s(20), s(21), s(22)], true),
            ],
        ),
        Shown::new(
            "none",
            [
                vec![Is(0xB), Is(0), Is(RESERVED), Is(SAVED), Is(FPCA)],
                OF_THREAD.all(),
                NOTHING.frame(),
            ]
            .concat(),
            held_by_thread.clone(),
        )
        .shows(&["RSGKY", "RNLHJ", "RQRWD"]),
        Shown::new(
            "condition",
            [
                vec![Is(RESERVED), Is(0)],
                NOTHING.frame(),
                vec![Is(SAVED), Is(FPCA)],
                OF_THREAD.frame(),
                vec![Is(0x4040_0000)],
                OF_THREAD.all(),
            ]
            .concat(),
            held_by_thread.clone(),
        )
        .shows(&["RGHDJ"]),
        // FPSCR is FPDSCR's DN in the new context.
        Shown::new(
            "stored",
            [
                vec![Is(1 << 25), Is(LAZY | HFRDY), Is(FPCA)],
                OF_THREAD.frame(),
            ]
            .concat(),
            held(
                FPCA,
                (OF_HANDLER, OF_THREAD),
                1 << 25,
                &format!("{}FPDSCR=2000000", on(LAZY | HFRDY, PAGE)),
            ),
        )
        .shows(&["RGHDJ", "RYTQC"]),
        Shown::new(
            "below-limit",
            [
                vec![Is(LAZY | SPLIMVIOL | HFRDY), Is(FPCA)],
                NOTHING.frame(),
            ]
            .concat(),
            held(
                FPCA,
                (OF_HANDLER, OF_THREAD),
                0,
                &on(LAZY | SPLIMVIOL | HFRDY, PAGE),
            ),
        )
        .shows(&["RGHDJ", "RZLZG"]),
        Shown::new(
            "preempted",
            [
                vec![Is(RESERVED), Is(MAIN_WORDS)],
                vec![BASIC_HANDLER, Is(RESERVED), Is(MAIN_WORDS), Is(SAVED)],
                vec![Is(SAVED), Is(0)],
                OF_THREAD.frame(),
                vec![Is(SAVED)],
                OF_THREAD.frame(),
                OF_THREAD.all(),
            ]
            .concat(),
            held_by_thread,
        )
        .needs(&[Scb])
        .shows(&["RSGKY", "RGHDJ"]),
    ]
}

/// The saves whose store faults, LSPERR: escalated, locked up, pended, and pended as a fault that isn't enabled.
#[expect(
    clippy::too_many_lines,
    reason = "a table: a program and its claim an entry"
)]
fn bus_faults() -> Vec<Shown> {
    let faulted = |fpccr, fpcar| format!("{FORCED}{ON}{}", record(fpccr, fpcar));
    // SVCall's handler on the thread's FP frame, and the words of the FP frame below it.
    let in_handler = MSP - 2 * FP_FRAME + FP_WORDS;
    let from_handler = LAZY | HFRDY;
    vec![
        Shown::new(
            "fault-escalated",
            [
                vec![Is(0xB)],
                vec![Is(3), BASIC_HANDLER, Is(RESERVED), Is(0)],
                vec![Is(0xB1), Is(SAVED)],
                not_saved(),
                OF_THREAD.frame(),
            ]
            .concat(),
            left_unsaved(&faulted(SAVED, PAGE)),
        )
        .needs(&[Nvic])
        .faults(LSPERR)
        .shows(&["RQFWH", "RHPLM", "RRJHJ"]),
        Shown::new(
            "fault-locked",
            vec![Is(1)],
            kept(
                0,
                OF_THREAD,
                &format!("{ON}{}", record(LAZY | LSPACT, PRIORITIES)),
            ),
        )
        .needs(&[Nvic])
        .ends(End::Lockup, LSPERR)
        .shows(&["RRNKB", "RXHMT", "RRJHJ"]),
        Shown::new(
            "fault-pended",
            [
                vec![Is(0xB), Is(SAVED), Is(FPCA), Is(0x4040_0000)],
                vec![Is(3), FP_HANDLER, Is(from_handler | LSPACT), Is(in_handler)],
                vec![Is(0xB1)],
                not_saved(),
            ]
            .concat(),
            left_unsaved(&faulted(from_handler, in_handler)),
        )
        .needs(&[Nvic])
        .faults(LSPERR)
        .shows(&["RQFWH", "RHPLM", "RRJHJ"]),
        // Behind HardFault's CONTROL, FAULTMASK, which the return cleared.
        Shown::new(
            "fault-pended-return",
            [
                vec![Is(0xB), Is(0xB1)],
                vec![Is(3), FP_MAIN, Is(SAVED), Is(0), Is(0)],
                not_saved(),
            ]
            .concat(),
            left_unsaved(&faulted(SAVED, PRIORITIES)),
        )
        .needs(&[Nvic])
        .faults(LSPERR)
        .shows(&["RQFWH", "RHPLM", "RCDCR", "RRJHJ"]),
        Shown::new(
            "disabled-pended",
            vec![Is(LAZY | BFRDY | HFRDY), Is(FPCA)],
            held(
                FPCA,
                (OF_HANDLER, OF_THREAD),
                0,
                &format!("{ON}{}", record(LAZY | BFRDY | HFRDY, PRIORITIES)),
            ),
        )
        .needs(&[Nvic])
        .faults(LSPERR)
        .shows(&["RQFWH", "RHPLM", "RRJHJ"]),
    ]
}

/// The saves that CP10 refuses, NOCP: escalated, locked up, pended, and before SPLIMVIOL.
fn refusals() -> Vec<Shown> {
    let privileged = |fpccr, fpcar| format!("CPACR=500000 {}", record(fpccr, fpcar));
    vec![
        Shown::new(
            "nocp-escalated",
            [
                vec![Is(0xB)],
                vec![Is(3), BASIC_HANDLER, Is(RESERVED | USER), Is(NPRIV)],
                vec![Is(0xB1), Is(SAVED | USER)],
                OF_THREAD.frame(),
                OF_THREAD.all(),
            ]
            .concat(),
            kept(
                FPCA,
                OF_THREAD,
                &format!("{FORCED}{ON}{}", record(SAVED | USER, MAIN_WORDS)),
            ),
        )
        .faults(NOCP)
        .shows(&["RYTQC", "RQFWH", "RHPLM"]),
        Shown::new(
            "nocp-locked",
            vec![Is(1)],
            kept(0, OF_THREAD, &privileged(LAZY | USER | LSPACT, PAGE)),
        )
        .ends(End::Lockup, NOCP)
        .shows(&["RYTQC", "RRNKB", "RXHMT"]),
        Shown::new(
            "nocp-pended-return",
            [
                vec![Is(0xB), Is(0xB1), Is(3), FP_MAIN, Is(SAVED | USER)],
                not_saved(),
            ]
            .concat(),
            left_unsaved(&format!("{FORCED}{}", privileged(SAVED | USER, MAIN_WORDS))),
        )
        .faults(NOCP)
        .shows(&["RYTQC", "RQFWH", "RHPLM", "RCDCR"]),
        // Its handler writes FPCCR's value of the start.
        Shown::new(
            "nocp-below-limit",
            [
                vec![Is(3), BASIC_MAIN],
                vec![Is(LAZY | SPLIMVIOL | HFRDY | USER | LSPACT), Code, Is(LAZY)],
                NOTHING.frame(),
            ]
            .concat(),
            kept(0, OF_THREAD, &format!("{FORCED}{}", privileged(LAZY, PAGE))),
        )
        .faults(NOCP)
        .shows(&["RYTQC"]),
    ]
}

//! Tail chains whose frame has FP words, a derived fault of an entry with one, and two nested handlers with contexts
//! [DDI0553 rB.z §B3.26 RPLBN p.130, §E2.1.400 p.2079].

use super::{
    BASIC_MAIN, CLRONRET, FORCED, FP_FRAME, FP_HANDLER, FP_MAIN, FP_PROCESS, FP_WORDS, FPCA, HFRDY,
    LAZY, LSPACT, MAIN_WORDS, MSP, NOTHING, OF_HANDLER, OF_THREAD, ON, RESERVED, SAVED, SPSEL,
    STKERR, Shown, UNDEFINSTR, held, kept, record,
};
use crate::format::programs::Need::{Nvic, Scb};
use crate::programs::claim::Word::{self, Code, Is, Open};

/// A tail chain from the handler with the mark `first` to the one with the mark `second`, neither with an FP
/// instruction: FPCCR and FPCAR are the thread's entry's in both, and the last return finds the registers as they were.
fn from(name: &'static str, first: u32, stepped: &[Word], second: u32) -> Shown {
    let log = [
        vec![Is(first), FP_MAIN, Is(RESERVED)],
        stepped.to_vec(),
        vec![Is(second), FP_MAIN, Is(MSP - FP_FRAME)],
        vec![Is(RESERVED), Is(MAIN_WORDS), Is(0)],
        vec![Is(FPCA), Is(SAVED)],
        NOTHING.frame(),
    ];
    let fault = if stepped.is_empty() { "" } else { FORCED };
    let system = format!("{fault}{ON}{}", record(SAVED, MAIN_WORDS));
    Shown::new(name, log.concat(), kept(FPCA, OF_THREAD, &system))
        .needs(&[Scb])
        .shows(&["RPLBN", "RNLHJ"])
}

/// The programs.
#[expect(
    clippy::too_many_lines,
    reason = "a table: a program and its claim an entry"
)]
pub(super) fn programs() -> Vec<Shown> {
    let on = |fpccr, fpcar| format!("{ON}{}", record(fpccr, fpcar));
    // The process stack pointer of `derived` at NVIC_IPR31, and its frame at a multiple of 8.
    let below = 0xE000_E47C - FP_FRAME;
    // #[gamma::skip(literal.int_increment, reason = "a multiple of 4, whose bit 0 is 0")]
    let refused = below & !4;
    // SVCall's handler on the thread's FP frame, and the words of the FP frame below it.
    let in_handler = MSP - 2 * FP_FRAME + FP_WORDS;
    let from_handler = LAZY | HFRDY;
    vec![
        from("from-svcall", 0xB, &[], 0xE),
        from("from-pendsv", 0xE, &[], 0xF),
        from("from-systick", 0xF, &[], 0x13).needs(&[Scb, Nvic]),
        from("from-interrupt", 0x13, &[], 0xE).needs(&[Scb, Nvic]),
        from("from-hardfault", 3, &[Code], 0xE).faults(UNDEFINSTR),
        Shown::new(
            "basic",
            vec![
                Is(0xB),
                Is(0xE),
                BASIC_MAIN,
                Is(0),
                Is(1 << 25),
                Is(FPCA),
                Is(0),
            ],
            held(
                0,
                (OF_HANDLER, NOTHING),
                1 << 25,
                &format!("{ON}FPDSCR=2000000"),
            ),
        )
        .needs(&[Scb])
        .shows(&["RQRWD", "RZWQX"]),
        // The registers that the first return would have loaded are UNKNOWN in the second handler [§B3.22 RLMNG p.121].
        Shown::new(
            "saved",
            [
                vec![Is(0xB), Is(0xE), FP_MAIN, Is(SAVED), Is(0)],
                vec![Is(1 << 25), Is(FPCA)],
                vec![Open; 16],
                OF_THREAD.frame(),
                vec![Is(FPCA), Is(SAVED)],
            ]
            .concat(),
            kept(
                FPCA,
                OF_THREAD,
                &format!("{}FPDSCR=2000000", on(SAVED, MAIN_WORDS)),
            ),
        )
        .needs(&[Scb])
        .shows(&["RPLBN", "RNLHJ"]),
        // CLRONRET is for a tail chain too [§D1.2.100 p.1634].
        Shown::new(
            "clronret",
            [
                vec![Is(0xB), Is(0xE), FP_MAIN, Is(SAVED | CLRONRET)],
                NOTHING.singles(0, 15),
                OF_HANDLER.singles(16, 31),
                vec![Is(FPCA), Is(SAVED | CLRONRET)],
            ]
            .concat(),
            held(
                FPCA,
                (OF_THREAD, OF_HANDLER),
                OF_THREAD.status,
                &on(SAVED | CLRONRET, MAIN_WORDS),
            ),
        )
        .needs(&[Scb])
        .shows(&["RQFCN"]),
        Shown::new(
            "derived",
            [
                vec![Is(3), FP_PROCESS, Is(refused)],
                vec![Is(RESERVED), Is(refused + FP_WORDS)],
                vec![Is(0xB), FP_PROCESS, Is(RESERVED), Is(0)],
                vec![Is(1), Is(0x2001_B800 + FP_FRAME)],
                vec![Is(FPCA | SPSEL), Is(SAVED)],
            ]
            .concat(),
            kept(
                FPCA | SPSEL,
                OF_THREAD,
                &format!("{FORCED}{}", on(SAVED, 0x2001_9100)),
            ),
        )
        .needs(&[Nvic])
        .leaves_stack()
        .faults(STKERR)
        .shows(&["RPLBN", "RKWNM", "RRJHJ"]),
        Shown::new(
            "nested",
            [
                vec![Is(0xB)],
                OF_THREAD.frame(),
                vec![Is(0xE), FP_HANDLER],
                vec![Is(from_handler | LSPACT), Is(in_handler)],
                OF_HANDLER.frame(),
                vec![Is(from_handler), Is(0xB1), Is(FPCA)],
                OF_HANDLER.frame(),
                vec![Is(from_handler), Is(FPCA)],
                OF_THREAD.frame(),
            ]
            .concat(),
            kept(FPCA, OF_THREAD, &on(from_handler, in_handler)),
        )
        .needs(&[Scb])
        .shows(&["RSGKY", "RGHDJ", "RNLHJ"]),
    ]
}

//! What a return loads, by `EXC_RETURN.FType`, LSPACT, and FPCA; its faults with an FP frame; and CLRONRET [DDI0553
//! rB.z §B3.22 p.118-121, §E2.1.330 p.2056-2058].

use super::{
    BASIC_FRAME, BASIC_MAIN, CLRONRET, FORCED, FP_FRAME, FP_HANDLER, FP_MAIN, FP_PROCESS, FP_WORDS,
    FPCA, HFRDY, INVPC, LAZY, LSPACT, MAIN_WORDS, MSP, NOCP, NOTHING, NPRIV, OF_HANDLER, OF_SECOND,
    OF_THREAD, ON, PSP, RESERVED, SAVED, SPSEL, Shown, UNSTKERR, USER, held, kept, record,
};
use crate::format::programs::{
    End,
    Need::{Nvic, Scb},
};
use crate::programs::claim::Word::Is;

/// Where the handlers build a frame.
const BUILT: u32 = 0x2001_C800;

/// The programs.
pub(super) fn programs() -> Vec<Shown> {
    [loads(), handlers(), faults(), clears()].concat()
}

/// The returns that succeed.
#[expect(
    clippy::too_many_lines,
    reason = "a table: a program and its claim an entry"
)]
fn loads() -> Vec<Shown> {
    let on = |fpccr, fpcar| format!("{ON}{}", record(fpccr, fpcar));
    let loaded = held(
        FPCA,
        (OF_THREAD, OF_HANDLER),
        OF_THREAD.status,
        &on(SAVED, MAIN_WORDS),
    );
    let on_process = PSP - FP_FRAME + FP_WORDS;
    // FPSCR's bits of a word of ones, but for the flags that pend the FPU's interrupt, the reserved ones 0 [DDI0553 rB.z §D1.2.103].
    let all_status = 0xF7C0_0010;
    vec![
        Shown::new(
            "loaded",
            vec![Is(FPCA), Is(OF_HANDLER.status), Is(FPCA), Is(SAVED)],
            loaded.clone(),
        )
        .shows(&["RKPSS", "RQRWD", "RNLHJ", "RWCGV"]),
        Shown::new("loaded-fpca0", vec![Is(0), Is(FPCA), Is(SAVED)], loaded)
            .shows(&["RQRWD", "RNLHJ"]),
        Shown::new(
            "held-fpca1",
            [
                vec![Is(FPCA), Is(RESERVED), Is(FPCA), Is(SAVED)],
                NOTHING.frame(),
            ]
            .concat(),
            kept(FPCA, OF_THREAD, &on(SAVED, MAIN_WORDS)),
        )
        .shows(&["RQRWD", "RNLHJ"]),
        Shown::new(
            "basic-fpca1",
            vec![BASIC_MAIN, Is(0), Is(FPCA), Is(0), Is(LAZY)],
            kept(0, OF_HANDLER, ON),
        )
        .shows(&["RQRWD", "RNLHJ"]),
        // R0, R1, R12, and LR of the frame, and the stack pointer above it.
        Shown::new(
            "built",
            [
                [0x100, 0x101, 0x104, 0x105, BUILT + FP_FRAME, FPCA]
                    .map(Is)
                    .to_vec(),
                OF_SECOND.singles(0, 15),
                vec![Is(all_status)],
            ]
            .concat(),
            held(FPCA, (OF_SECOND, NOTHING), all_status, ON),
        )
        .shows(&["RQRWD", "RNLHJ", "RWCGV"]),
        // FPSCR of the thread's new context, which its first FP instruction makes behind the save.
        Shown::new(
            "basic-held",
            [
                vec![Is(0), Is(RESERVED), Is(0), Is(FPCA), Is(SAVED)],
                OF_THREAD.frame(),
            ]
            .concat(),
            held(FPCA, (OF_HANDLER, OF_THREAD), 0, &on(SAVED, MAIN_WORDS)),
        )
        .shows(&["RQRWD", "RNLHJ", "RGHDJ"]),
        Shown::new(
            "refused-held",
            vec![Is(FPCA), Is(SAVED)],
            kept(FPCA, OF_THREAD, &record(SAVED, MAIN_WORDS)),
        )
        .shows(&["RNLHJ", "RRXJC"]),
        Shown::new(
            "below-limit",
            vec![Is(PSP), Is(FPCA | SPSEL)],
            kept(FPCA | SPSEL, OF_THREAD, &on(SAVED, on_process)),
        )
        .shows(&["RGGRH", "IDSJN"]),
    ]
}

/// The returns to `SVCall`'s handler with a context, from `PendSV`'s, which preempts it.
fn handlers() -> Vec<Shown> {
    let from_handler = LAZY | HFRDY;
    // The FP words of a frame below SVCall's basic and its FP frame.
    let below = |frame| MSP - frame - FP_FRAME + FP_WORDS;
    let on_basic = record(from_handler, below(BASIC_FRAME));
    vec![
        Shown::new(
            "loaded-handler",
            [
                vec![Is(0xE)],
                OF_HANDLER.frame(),
                vec![Is(0xB1), Is(FPCA | NPRIV)],
                OF_HANDLER.frame(),
                OF_THREAD.frame(),
            ]
            .concat(),
            kept(
                FPCA,
                OF_THREAD,
                &format!("{ON}{}", record(from_handler, below(FP_FRAME))),
            ),
        )
        .needs(&[Scb])
        .shows(&["RRXJC", "RNLHJ"]),
        Shown::new(
            "held-handler",
            [
                vec![FP_HANDLER, Is(from_handler | LSPACT)],
                vec![Is(from_handler), Is(FPCA)],
                OF_HANDLER.frame(),
            ]
            .concat(),
            held(
                0,
                (OF_HANDLER, NOTHING),
                OF_HANDLER.status,
                &format!("{ON}{on_basic}"),
            ),
        )
        .needs(&[Scb])
        .shows(&["RNLHJ", "RQRWD"]),
        Shown::new(
            "refused-handler",
            vec![Is(3), FP_HANDLER, Is(from_handler), Is(0)],
            kept(0, OF_SECOND, &format!("{FORCED}{on_basic}")),
        )
        .needs(&[Scb])
        .ends(End::Bkpt(3), NOCP)
        .shows(&["RRXJC", "RWCSC", "RHTQX", "RVJKL"]),
    ]
}

/// The returns that fault: `HardFault` is tail-chained on the frame, and the registers stay [§B3.22 RWCSC p.120].
fn faults() -> Vec<Shown> {
    let faulted = |fpccr, fpcar| format!("{FORCED}{ON}{}", record(fpccr, fpcar));
    vec![
        Shown::new(
            "refused",
            vec![
                Is(0xB),
                Is(3),
                FP_MAIN,
                Is(MSP - FP_FRAME),
                Is(SAVED | USER),
                Is(NPRIV),
            ],
            kept(
                NPRIV,
                OF_HANDLER,
                &format!("{FORCED}CPACR=500000 {}", record(SAVED | USER, MAIN_WORDS)),
            ),
        )
        .ends(End::Bkpt(3), NOCP)
        .shows(&["RRXJC", "RWCSC", "RHTQX", "RVJKL"]),
        Shown::new(
            "invpc",
            vec![Is(0xB), Is(3), FP_MAIN, Is(BUILT), Is(RESERVED), Is(0)],
            kept(0, OF_THREAD, &faulted(RESERVED, MAIN_WORDS)),
        )
        .ends(End::Bkpt(3), INVPC)
        .shows(&["RNCQN", "RWCSC", "RVJKL"]),
        Shown::new(
            "unstkerr",
            vec![Is(0xB), Is(3), FP_PROCESS, Is(RESERVED), Is(0)],
            kept(0, OF_THREAD, &faulted(RESERVED, PSP - FP_FRAME + FP_WORDS)),
        )
        .needs(&[Nvic])
        .leaves_stack()
        .ends(End::Bkpt(3), UNSTKERR)
        .shows(&["RVJKL", "IDQWV", "RRJHJ"]),
    ]
}

/// CLRONRET [§B3.22 RQFCN p.120].
fn clears() -> Vec<Shown> {
    let clears = "FPCCR=d0000000";
    vec![
        Shown::new(
            "clronret",
            vec![Is(0)],
            held(0, (NOTHING, OF_HANDLER), 0, &format!("{ON}{clears}")),
        )
        .shows(&["RQFCN"]),
        Shown::new(
            "clronret-interrupt",
            vec![Is(0)],
            held(0, (NOTHING, OF_HANDLER), 0, &format!("{ON}{clears}")),
        )
        .needs(&[Nvic])
        .shows(&["RQFCN"]),
        Shown::new(
            "clronret-unused",
            vec![BASIC_MAIN, Is(0), Is(0)],
            kept(0, OF_THREAD, &format!("{ON}{clears}")),
        )
        .shows(&["RQFCN"]),
        Shown::new(
            "clronret-loaded",
            vec![Is(FPCA), Is(SAVED | CLRONRET)],
            held(
                FPCA,
                (OF_THREAD, OF_HANDLER),
                OF_THREAD.status,
                &format!("{ON}{}", record(SAVED | CLRONRET, MAIN_WORDS)),
            ),
        )
        .shows(&["RQFCN", "RNLHJ"]),
    ]
}

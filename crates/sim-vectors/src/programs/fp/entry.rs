//! The frame of an exception's entry with and without a context, and what the entry records of a context whose save it
//! leaves to the handler [DDI0553 rB.z §B3.19 RVBHY p.109-110, §B3.21 RZLZG p.115-116].

use super::{
    ASPEN, BASIC_FRAME, BASIC_MAIN, FORCED, FP_FRAME, FP_HANDLER, FP_MAIN, FP_PROCESS, FP_WORDS,
    FPCA, HFRDY, LAZY, LSPACT, MAIN_WORDS, MSP, NOCP, NOTHING, NPRIV, OF_HANDLER, OF_THREAD, ON,
    PSP, RESERVED, SAVED, SPLIMVIOL, SPSEL, STKOF, Shown, UNDEFINSTR, USER, held, kept, record,
};
use crate::format::programs::{End, Need::Scb};
use crate::programs::claim::Word::{self, Code, Is};

/// The basic words of the frame of a thread that set R0 to R3 and R12, LR as at the start, with SPREALIGN where the
/// stack pointer was no multiple of 8; not the return address, as `LOGFRAME` has it.
fn basic(realigned: bool) -> Vec<Word> {
    let xpsr = 1 << 24 | if realigned { 1 << 9 } else { 0 };
    [
        0x1020_3040,
        0x1121_3141,
        0x1323_3343,
        0x1424_3444,
        0x1222_3242,
        u32::MAX,
        xpsr,
    ]
    .map(Is)
    .to_vec()
}

/// An SVC with a context, from the stack pointer `sp`, whose frame starts at `frame`: with LSPEN 1, `lazy`, the handler
/// finds the FP words not written until its first FP instruction, else written by the entry.
fn with_context(name: &'static str, lazy: bool, (sp, frame): (u32, u32)) -> Shown {
    let (at_entry, after, words) = if lazy {
        (RESERVED, SAVED, frame + FP_WORDS)
    } else {
        (ASPEN, ASPEN, 0)
    };
    let before = if lazy { NOTHING } else { OF_THREAD };
    let log = [
        vec![FP_MAIN, Is(frame)],
        basic(sp != MSP),
        vec![Is(at_entry), Is(words), Is(0)],
        before.frame(),
        // The handler's context: FPDSCR's DN.
        vec![Is(1 << 25), Is(FPCA), Is(after)],
        OF_THREAD.frame(),
        vec![Is(after)],
        (sp != MSP).then_some(Is(sp)).into_iter().collect(),
        vec![Is(FPCA)],
        OF_THREAD.singles(0, 15),
        OF_HANDLER.singles(16, 31),
        vec![Is(OF_THREAD.status)],
    ];
    let system = format!("{ON}{}FPDSCR=2000000", record(after, words));
    let left = held(FPCA, (OF_THREAD, OF_HANDLER), OF_THREAD.status, &system);
    let shows: &[&str] = match (lazy, sp == MSP) {
        (true, true) => &[
            "RMFPR", "RPWWG", "RSGKY", "RZWQX", "RVBHY", "RGHDJ", "RYTQC", "RNLHJ",
        ],
        (true, false) => &["RPBVF", "RBKVD", "RVBHY", "RWCGV"],
        (false, true) => &["RMFPR", "RPWWG", "RSGKY", "RZWQX", "RNLHJ"],
        (false, false) => &["RPBVF", "RBKVD", "RWCGV"],
    };
    Shown::new(name, log.concat(), left).shows(shows)
}

/// An SVC whose frame lies below the limit of the stack from `sp`, with LSPEN 1: no word is stored, and `HardFault`'s
/// first FP instruction ends the save without a store.
fn below_limit(name: &'static str, lr: Word, sp: u32) -> Shown {
    let words = sp - FP_FRAME + FP_WORDS;
    let log = [
        vec![Is(3), lr, Is(sp), Is(RESERVED | SPLIMVIOL), Is(words)],
        vec![Is(SAVED | SPLIMVIOL)],
        vec![Is(0); 26],
    ];
    let system = format!("{FORCED}{ON}{}", record(SAVED | SPLIMVIOL, words));
    let left = held(FPCA, (OF_HANDLER, OF_HANDLER), 0, &system);
    Shown::new(name, log.concat(), left)
        .ends(End::Bkpt(3), STKOF)
        .shows(&["RJPFX", "RZLZG", "RDKSR", "RVBHY"])
}

/// The programs.
#[expect(
    clippy::too_many_lines,
    reason = "a table: a program and its claim an entry"
)]
pub(super) fn programs() -> Vec<Shown> {
    let without_context = |name, frame: u32, realigned, after: Vec<Word>| {
        let log = [
            vec![BASIC_MAIN, Is(frame)],
            basic(realigned),
            vec![Is(LAZY), Is(0)],
            after,
        ];
        Shown::new(name, log.concat(), kept(0, NOTHING, ON))
    };
    let at_once = "FPCCR=80000000";
    let on_process = PSP - FP_FRAME + FP_WORDS;
    // SVCall's handler on a basic frame, and the FP frame below it.
    let in_handler = MSP - BASIC_FRAME - FP_FRAME;
    let from_handler = LAZY | HFRDY;
    vec![
        without_context("basic", MSP - BASIC_FRAME, false, vec![Is(2)])
            .shows(&["RQDKQ", "RMFPR", "RPWWG", "RSGKY"]),
        without_context("basic-unaligned", MSP - 0x28, true, vec![Is(MSP - 4)])
            .shows(&["RPBVF", "RBKVD"]),
        with_context("lazy", true, (MSP, MSP - FP_FRAME)),
        with_context("lazy-unaligned", true, (MSP - 4, MSP - 0x70)),
        with_context("at-once", false, (MSP, MSP - FP_FRAME)),
        with_context("at-once-unaligned", false, (MSP - 4, MSP - 0x70)),
        Shown::new(
            "process",
            [
                vec![FP_PROCESS, Is(MSP), Is(PSP - FP_FRAME)],
                vec![Is(RESERVED), Is(on_process), Is(0)],
                OF_THREAD.frame(),
                vec![Is(FPCA | SPSEL)],
                OF_THREAD.all(),
            ]
            .concat(),
            kept(
                FPCA | SPSEL,
                OF_THREAD,
                &format!("{ON}{}", record(SAVED, on_process)),
            ),
        )
        .shows(&["RVBHY", "RWCGV"]),
        Shown::new(
            "unprivileged",
            [
                vec![FP_MAIN, Is(RESERVED | USER), Is(SAVED | USER)],
                OF_THREAD.frame(),
                vec![Is(FPCA)],
            ]
            .concat(),
            kept(
                FPCA,
                OF_THREAD,
                &format!("{ON}{}", record(SAVED | USER, MAIN_WORDS)),
            ),
        )
        .shows(&["RVBHY"]),
        // The thread has no context, so its LOGSTATUS shows a new one's FPSCR.
        Shown::new(
            "handler",
            [
                vec![BASIC_MAIN, FP_HANDLER, Is(in_handler)],
                vec![Is(from_handler | LSPACT), Is(in_handler + FP_WORDS)],
                OF_HANDLER.frame(),
                vec![Is(from_handler), Is(FPCA)],
                OF_HANDLER.all(),
                vec![Is(0)],
                OF_HANDLER.singles(0, 31),
                vec![Is(0)],
            ]
            .concat(),
            held(
                FPCA,
                (OF_HANDLER, OF_HANDLER),
                0,
                &format!("{ON}{}", record(from_handler, in_handler + FP_WORDS)),
            ),
        )
        .needs(&[Scb])
        .shows(&["RVBHY", "RSGKY"]),
        Shown::new(
            "primask",
            vec![Is(3), FP_MAIN, Is(RESERVED), Is(MAIN_WORDS), Code, Is(FPCA)],
            kept(
                FPCA,
                OF_THREAD,
                &format!("{FORCED}{ON}{}", record(SAVED, MAIN_WORDS)),
            ),
        )
        .faults(UNDEFINSTR)
        .shows(&["RVBHY"]),
        below_limit("limit-lazy", FP_PROCESS, PSP),
        below_limit("limit-main", FP_MAIN, MSP),
        Shown::new(
            "limit-at-once",
            [
                vec![Is(3), FP_PROCESS, Is(PSP), Is(ASPEN), Is(0)],
                vec![Is(0); 26],
            ]
            .concat(),
            held(
                FPCA,
                (OF_HANDLER, OF_HANDLER),
                0,
                &format!("{FORCED}{ON}{at_once}"),
            ),
        )
        .ends(End::Bkpt(3), STKOF)
        .shows(&["RZLZG", "RDKSR"]),
        // From SVCall's handler, whose stack pointer is the limit; PendSV stays pending.
        Shown::new(
            "limit-handler",
            vec![
                Is(3),
                FP_HANDLER,
                Is(MSP - BASIC_FRAME),
                Is(from_handler | LSPACT | SPLIMVIOL),
                Is(in_handler + FP_WORDS),
                Is(from_handler | SPLIMVIOL),
            ],
            held(
                FPCA,
                (OF_THREAD, OF_THREAD),
                0,
                &format!(
                    "{FORCED}{ON}{}",
                    record(from_handler | SPLIMVIOL, in_handler + FP_WORDS)
                ),
            ),
        )
        .needs(&[Scb])
        .ends(End::Bkpt(3), STKOF)
        .shows(&["RZLZG", "RDKSR", "RVBHY"]),
        Shown::new(
            "at-once-privileged",
            [vec![FP_MAIN], OF_THREAD.frame(), vec![Is(FPCA)]].concat(),
            kept(FPCA, OF_THREAD, &format!("CPACR=500000 {at_once}")),
        )
        .shows(&["RZWQX"]),
        Shown::new(
            "refused-unprivileged",
            [vec![FP_MAIN], NOTHING.frame(), vec![Is(ASPEN), Is(NPRIV)]].concat(),
            kept(NPRIV, OF_THREAD, &format!("{FORCED}CPACR=500000 {at_once}")),
        )
        .ends(End::Bkpt(3), NOCP)
        .shows(&["RKWNM"]),
        // The basic words are stored, the FP words aren't.
        Shown::new(
            "refused",
            [
                vec![FP_MAIN, Is(MSP - FP_FRAME)],
                basic(false),
                NOTHING.frame(),
                vec![Is(ASPEN), Is(0)],
            ]
            .concat(),
            kept(0, OF_THREAD, &format!("{FORCED}{at_once}")),
        )
        .ends(End::Bkpt(3), NOCP)
        .shows(&["RWCHZ", "RKWNM"]),
        // The pseudocode checks CP10 also below the limit and records NOCP too, but the entry may abandon the rest of its
        // stacking at STKOF [§B3.19 RVNSK p.108], as the board does.
        Shown::new(
            "refused-below",
            [vec![Is(3), FP_PROCESS, Is(PSP), Is(ASPEN)], vec![Is(0); 26]].concat(),
            kept(0, OF_THREAD, &format!("{FORCED}{at_once}")),
        )
        .ends(End::Bkpt(3), STKOF)
        .shows(&["RZLZG", "RKWNM"]),
        Shown::new("masked-lockup", vec![Is(FPCA)], kept(FPCA, OF_THREAD, ON))
            .ends(End::Lockup, 0)
            .shows(&["RGNVS", "RMBTM"]),
        Shown::new(
            "lockup",
            vec![Is(3), FP_MAIN],
            kept(
                0,
                OF_THREAD,
                &format!("{FORCED}{ON}{}", record(RESERVED, MAIN_WORDS)),
            ),
        )
        .ends(End::Lockup, UNDEFINSTR)
        .shows(&["RGNVS", "RMBTM", "RXHMT"]),
    ]
}

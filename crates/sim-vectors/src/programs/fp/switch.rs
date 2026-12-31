//! Two threads that `PendSV` switches as `FreeRTOS` does: each finds its registers as it left them.

use super::{
    ASPEN, Context, FP_FRAME, FP_WORDS, FPCA, OF_HANDLER, OF_THREAD, ON, PSP, SAVED, SPSEL, Shown,
    kept, record,
};
use crate::format::programs::Need::Scb;
use crate::programs::claim::Word::{self, Is};

/// The process stack pointer of the second thread once its first frame is loaded.
const SECOND: u32 = 0x2001_B700 + 0x20;

/// The mark `n`, a thread's R4 and R9 behind a switch, and its CONTROL.
fn registers(n: u32, (r4, r9): (u32, u32), control: u32) -> Vec<Word> {
    [n, r4, r9, control].map(Is).to_vec()
}

/// Two threads with a context each, FPCCR and FPCAR at the end `record`.
fn both(name: &'static str, system: &str) -> Shown {
    let of = |n, registers_of, context: Context| {
        [registers(n, registers_of, FPCA | SPSEL), context.all()].concat()
    };
    let log = [
        // The second thread's start: R0 of its frame, R4 0, and no context.
        [0xB1, 0x200, 0, SPSEL].map(Is).to_vec(),
        of(0xA1, (0xA4, 0xA9), OF_THREAD),
        of(0xB2, (0xB4, 0xB9), OF_HANDLER),
        of(0xA2, (0xA4, 0xA9), OF_THREAD),
    ];
    let left = kept(FPCA | SPSEL, OF_THREAD, &format!("{ON}{system}"));
    Shown::new(name, log.concat(), left)
        .needs(&[Scb])
        .shows(&["RSGKY", "RGHDJ", "RNLHJ"])
}

/// The programs.
pub(super) fn programs() -> Vec<Shown> {
    let words = |sp: u32| sp - FP_FRAME + FP_WORDS;
    let first = |n| registers(n, (0xA4, 0xA9), FPCA | SPSEL);
    let one = [
        [0xB1, 0x200, SPSEL, SAVED].map(Is).to_vec(),
        first(0xA1),
        vec![Is(SAVED)],
        OF_THREAD.all(),
        registers(0xB2, (0xB4, 0xB9), SPSEL),
        vec![Is(SAVED)],
        first(0xA2),
        OF_THREAD.all(),
    ];
    let left = format!("{ON}{}", record(SAVED, words(PSP)));
    vec![
        both("both", &record(SAVED, words(SECOND))),
        Shown::new("one", one.concat(), kept(FPCA | SPSEL, OF_THREAD, &left))
            .needs(&[Scb])
            .shows(&["RSGKY", "RQRWD"]),
        both("at-once", &record(ASPEN, 0)),
    ]
}

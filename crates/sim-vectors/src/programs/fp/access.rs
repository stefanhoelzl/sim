//! Who may run FP instructions, by CPACR and the privilege, and what makes a context: ASPEN, with FPDSCR's modes, and
//! CONTROL.FPCA by MSR.

use super::{
    BASIC_MAIN, Context, FORCED, FP_MAIN, FPCA, LSPEN, MAIN_WORDS, NOCP, NOTHING, OF_HANDLER,
    OF_THREAD, ON, RESERVED, SAVED, Shown, USER, held, kept, record,
};
use crate::programs::claim::Word::{Code, Is};

/// The programs.
#[expect(
    clippy::too_many_lines,
    reason = "a table: a program and its claim an entry"
)]
pub(super) fn programs() -> Vec<Shown> {
    let new_context = |modes| Context {
        base: 0,
        status: modes,
    };
    vec![
        Shown::new(
            "off",
            vec![Is(3), BASIC_MAIN, Code, Is(0)],
            kept(0, NOTHING, FORCED),
        )
        .faults(NOCP)
        .shows(&["RTKCW", "RDQRR"]),
        Shown::new(
            "undefined-off",
            vec![Is(3), Code, Is(1)],
            kept(0, NOTHING, FORCED),
        )
        .faults(NOCP)
        .shows(&["IGGMG"]),
        Shown::new(
            "privileged",
            vec![Is(3), FP_MAIN, Is(RESERVED | USER), Code],
            kept(
                FPCA,
                OF_THREAD,
                &format!("{FORCED}CPACR=500000 {}", record(SAVED | USER, MAIN_WORDS)),
            ),
        )
        .faults(NOCP)
        .shows(&["RVBHY", "RNLHJ"]),
        Shown::new(
            "unprivileged",
            [
                vec![Is(1 << 25)],
                OF_THREAD.all(),
                vec![Is(RESERVED | USER), Is(FPCA)],
            ]
            .concat(),
            kept(
                FPCA,
                OF_THREAD,
                &format!("{ON}{}FPDSCR=2000000", record(SAVED | USER, MAIN_WORDS)),
            ),
        )
        .shows(&["RZWQX", "RVBHY"]),
        Shown::new(
            "off-in-context",
            [
                vec![Is(3), FP_MAIN, Is(RESERVED), Is(MAIN_WORDS), Code, Is(FPCA)],
                OF_THREAD.all(),
            ]
            .concat(),
            kept(
                FPCA,
                OF_THREAD,
                &format!("{FORCED}{ON}{}", record(SAVED, MAIN_WORDS)),
            ),
        )
        .faults(NOCP)
        .shows(&["RSGKY", "RNLHJ"]),
        // FPDSCR's modes, then the bits written, which a store to FPDSCR leaves, then FPDSCR's new modes.
        Shown::new(
            "new-context",
            [
                0,
                0x0580_0000,
                FPCA,
                0x70C0_0010,
                0x70C0_0010,
                0,
                0x0240_0000,
                FPCA,
            ]
            .map(Is)
            .to_vec(),
            kept(
                FPCA,
                new_context(0x0240_0000),
                &format!("{ON}FPDSCR=2400000"),
            ),
        )
        .shows(&["RZWQX"]),
        Shown::new(
            "aspen-off",
            [
                vec![Is(0), Is(0), BASIC_MAIN, Is(LSPEN), Is(0), Is(0)],
                OF_HANDLER.singles(0, 15),
                OF_THREAD.singles(16, 31),
                vec![Is(OF_THREAD.status)],
            ]
            .concat(),
            held(
                0,
                (OF_HANDLER, OF_THREAD),
                OF_THREAD.status,
                &format!("{ON}FPCCR=40000000 FPDSCR=2400000"),
            ),
        )
        .shows(&["RSGKY"]),
        Shown::new(
            "fpca-by-msr",
            vec![
                Is(FPCA),
                FP_MAIN,
                Is(RESERVED),
                Is(MAIN_WORDS),
                Is(0),
                Is(FPCA),
                Is(0),
            ],
            kept(
                FPCA,
                NOTHING,
                &format!("{ON}{}FPDSCR=2400000", record(SAVED, MAIN_WORDS)),
            ),
        )
        .shows(&["RSGKY"]),
    ]
}

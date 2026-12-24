//! Every interrupt of the board, end to end: pending while it is disabled, taken once enabled, and taken back.

use super::case::{Case, Claimed, Source, text};
use super::claim::Word::{InHandler, InThread, Is};
use super::rules::INTERRUPTS;

/// The priority of interrupt `n`, one of the 16 levels: another in each byte of a word, and in the next word.
pub(super) const fn priority(n: u32) -> u32 {
    ((n + n / 4) % 16) << 4
}

/// The program of interrupt `n`.
fn interrupt(n: u32) -> Case {
    let (word, bit, exception) = (n / 32, 1u32 << (n % 32), 16 + n);
    let level = priority(n) << (8 * (n % 4));
    let set = |register: &str, value: u32| {
        // A value of the last levels in a word's top byte is a number that only WRITE stores.
        format!("WRITE str.w, {register}, 0, {value:#X}")
    };
    let pending = format!("LOGREG NVIC_ISPR{word}");
    let lines = [
        set(&format!("NVIC_IPR{}", n / 4), level),
        format!("LOGREG NVIC_IPR{}", n / 4),
        set(&format!("NVIC_ISPR{word}"), bit),
        "MARK 1".into(),
        pending.clone(),
        "LOGREG ICSR".into(),
        set(&format!("NVIC_ISER{word}"), bit),
        "MARK 2".into(),
        set(&format!("NVIC_ICER{word}"), bit),
        format!("LOGREG NVIC_ISER{word}"),
        set(&format!("NVIC_ISPR{word}"), bit),
        pending.clone(),
        set(&format!("NVIC_ICPR{word}"), bit),
        pending.clone(),
        "LOGREG ICSR".into(),
        "END 0".into(),
        format!("HANDLER h_irq{n}"),
        "mrs r0, ipsr".into(),
        "LOG r0".into(),
        "LOGREG ICSR".into(),
        pending,
        "bx lr".into(),
    ];
    let log = vec![
        Is(level),
        // Disabled, it waits: ISRPENDING without VECTPENDING [DDI0553 rB.z §D1.2.126 p.1678-1679, §B12.2 p.294].
        Is(1),
        Is(bit),
        InThread(1 << 22),
        // Enabled, it is taken before the next mark; its entry clears the pending bit [§B3.18 p.105].
        Is(exception),
        InHandler(1 << 11 | exception),
        Is(0),
        Is(2),
        Is(0),
        Is(bit),
        Is(0),
        InThread(0),
    ];
    Case {
        name: format!("irq{n:03}"),
        claim: Claimed::log(log, None),
        // #[gamma::skip(collection.reverse_vec, reason = "the statements that a program shows are a set, whose order only `list` prints")]
        shows: vec![
            "RCMTC", "IJQPH", "RKLWH", "RCCVJ", "RXNQW", "IBLWR", "ISVFP", "RQKFW", "RQXWD",
            "RBMLS", "RWQQB",
        ],
        source: Source::Plan(text(
            &format!("Interrupt {n}: pending while disabled, taken once enabled, taken back."),
            "accesses.inc",
            &lines,
        )),
    }
}

/// The program of each interrupt.
pub(super) fn cases() -> Vec<Case> {
    (0..INTERRUPTS).map(interrupt).collect()
}

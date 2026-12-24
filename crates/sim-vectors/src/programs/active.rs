//! What changes while an exception is active: its enable, its pending bit, its priority, and the masks.
//!
//! ```text
//!  disabled-<n>                  the handler of interrupt n disables it, which stays active until its return
//!  again-<exception>             the handler pends its own exception, which runs again behind the return
//!  <change>-<x>-<y>              x, active at 0x80, gets another priority, with y between the two:
//!      raised                    y, pended behind it, waits, where it preempted before
//!      lowered                   y, which waits, preempts at once
//!      lowered-first             y, pended behind it, preempts, where it waited before
//!  mask-<masks>-<x>              the handler of x sets the masks, which its return keeps but for FAULTMASK
//! ```

use super::case::{Case, Claimed, Source, text};
use super::claim::Word::{InHandler, InThread, Is};
use super::model::{ABOVE, Exception, FIRST, Mask, PENDSV, Run, SYSTICK, Step};

/// The interrupts of `disabled` and `again`: of the first, a middle, and the last word.
pub(super) const INTERRUPTS: [u32; 3] = [0, 40, 125];

/// `ICSR`'s ISRPENDING and RETTOBASE, and VECTPENDING of `n`.
const ISRPENDING: u32 = 1 << 22;
const RETTOBASE: u32 = 1 << 11;
const fn pending(n: u32) -> u32 {
    n << 12
}

/// The handler of interrupt `n` disables it, pends it, and pends another of its priority, which waits: the first stays
/// active until the return [DDI0553 rB.z §B12.2 IBLWR p.294], and then only the other runs.
fn disabled(n: u32) -> Case {
    let (word, bit, other) = (n / 32, 1u32 << (n % 32), n ^ 1);
    let store =
        |register: &str, value: u32| format!("WRITE str.w, {register}{word}, 0, {value:#X}");
    let load = |register: &str| format!("LOGREG {register}{word}");
    let both = bit | 1u32 << (other % 32);
    let priorities = 0x80 << (8 * (n % 4)) | 0x80 << (8 * (other % 4));
    let lines = [
        format!("WRITE str.w, NVIC_IPR{}, 0, {priorities:#X}", n / 4),
        store("NVIC_ISER", both),
        "MARK 1".into(),
        store("NVIC_ISPR", bit),
        "MARK 2".into(),
        load("NVIC_ISPR"),
        "LOGREG ICSR".into(),
        "END 0".into(),
        format!("HANDLER h_irq{n}"),
        "MARK 3".into(),
        store("NVIC_ICER", bit),
        load("NVIC_ISER"),
        "LOGREG ICSR".into(),
        store("NVIC_ISPR", bit),
        load("NVIC_ISPR"),
        "LOGREG ICSR".into(),
        store("NVIC_ISPR", both & !bit),
        "MARK 4".into(),
        "LOGREG ICSR".into(),
        "bx lr".into(),
        format!("HANDLER h_irq{other}"),
        "MARK 5".into(),
        "LOGREG ICSR".into(),
        "bx lr".into(),
    ];
    let (active, waits) = (RETTOBASE | (16 + n), 16 + other);
    let log = vec![
        Is(1),
        Is(3),
        Is(both & !bit),
        InHandler(active),
        Is(bit),
        InHandler(ISRPENDING | active),
        Is(4),
        InHandler(ISRPENDING | pending(waits) | active),
        Is(5),
        InHandler(ISRPENDING | RETTOBASE | waits),
        Is(2),
        Is(bit),
        InThread(ISRPENDING),
    ];
    Case {
        name: format!("disabled-{n:03}"),
        claim: Claimed::log(log, None),
        // #[gamma::skip(collection.reverse_vec, reason = "the statements that a program shows are a set, whose order only `list` prints")]
        shows: vec!["IBLWR", "ICTFJ", "RRKCQ"],
        source: Source::Plan(text(
            &format!("Interrupt {n}, disabled in its handler, stays active until its return."),
            "accesses.inc",
            &lines,
        )),
    }
}

/// An exception that its own handler pends: its name, its number, and the store that pends it.
pub(super) fn pended_again() -> Vec<(String, u32, String)> {
    let system = |name: &str, number, bit: u32| {
        (
            name.to_owned(),
            number,
            format!("WRITE str.w, ICSR, 0, {bit:#X}"),
        )
    };
    let mut all = vec![
        system("pendsv", PENDSV, 1 << 28),
        system("systick", SYSTICK, 1 << 26),
    ];
    all.extend(INTERRUPTS.map(|n| {
        let store = format!(
            "WRITE str.w, NVIC_ISPR{}, 0, {:#X}",
            n / 32,
            1u32 << (n % 32)
        );
        (format!("irq{n}"), 16 + n, store)
    }));
    all
}

/// The handler of `number` pends it again the first time: active and pending [DDI0553 rB.z §B3.13 ICTFJ p.93], it
/// waits for its own return and runs again.
fn again(name: &str, number: u32, store: &str) -> Case {
    let enable = number.checked_sub(16).map(|n| {
        let bit = 1u32 << (n % 32);
        format!("WRITE str.w, NVIC_ISER{}, 0, {bit:#X}", n / 32)
    });
    let mut lines: Vec<String> = enable.into_iter().collect();
    lines.extend(["MARK 1".into(), store.into()]);
    lines.extend(["MARK 2", "LOGREG ICSR", "END 0"].map(String::from));
    lines.push(format!("HANDLER h_{name}"));
    let count = ["COUNT r2", "LOG r2", "LOGREG ICSR", "COUNTED r2"];
    lines.extend(count.map(String::from));
    lines.extend(["cmp r2, #1".into(), "bne 1f".into(), store.into()]);
    lines.extend(["MARK 3", "LOGREG ICSR", "1:  bx lr"].map(String::from));
    let set = match number {
        PENDSV => 1 << 28,
        SYSTICK => 1 << 26,
        _ => ISRPENDING,
    };
    let active = RETTOBASE | number;
    let log = vec![
        Is(1),
        Is(1),
        InHandler(active),
        Is(3),
        InHandler(set | pending(number) | active),
        Is(2),
        InHandler(active),
        Is(2),
        InThread(0),
    ];
    Case {
        name: format!("again-{name}"),
        claim: Claimed::log(log, None),
        // #[gamma::skip(collection.reverse_vec, reason = "the statements that a program shows are a set, whose order only `list` prints")]
        shows: vec!["ICTFJ", "RRKCQ"],
        source: Source::Plan(text(
            &format!(
                "The exception {number}, pended in its own handler, runs again behind its return."
            ),
            "accesses.inc",
            &lines,
        )),
    }
}

/// The exceptions of a change of priority, by their names: the active one, then the other.
pub(super) const PAIRS: [[(&str, u32); 2]; 4] = [
    [("pendsv", PENDSV), ("systick", SYSTICK)],
    [("interrupt", FIRST), ("interrupt", ABOVE)],
    [("pendsv", PENDSV), ("interrupt", FIRST)],
    [("interrupt", FIRST), ("pendsv", PENDSV)],
];

/// The changes: the name, the active exception's priority behind it, the other's, and whether the other pends first.
pub(super) const CHANGES: [(&str, u8, u8, bool); 3] = [
    ("raised", 0x40, 0x60, false),
    ("lowered", 0xC0, 0xA0, true),
    ("lowered-first", 0xC0, 0xA0, false),
];

/// An enabled exception.
const fn at(number: u32, priority: u8) -> Exception {
    Exception {
        number,
        priority,
        enabled: true,
    }
}

/// The program of `change` for `pair`. The active exception counts with the priority that its register has
/// (`RawExecutionPriority` [DDI0553 rB.z §E2.1.340 p.2063-2064]).
fn changed(
    [(x_name, x), (y_name, y)]: [(&str, u32); 2],
    (name, to, other, pended): (&str, u8, u8, bool),
) -> Case {
    let (active, waiting) = (at(x, 0x80), at(y, other));
    let change = Step::Priorities(vec![at(x, to), waiting]);
    let pend = Step::Pend(vec![waiting]);
    let steps = if pended {
        vec![pend, change]
    } else {
        vec![change, pend]
    };
    let run = Run {
        exceptions: vec![active, waiting],
        handler: None,
        steps: vec![Step::Pend(vec![active]), Step::Mark(2)],
        nested: vec![(x, steps)],
        frames: true,
    };
    Case {
        name: format!("{name}-{x_name}-{y_name}"),
        claim: run.claim(),
        // #[gamma::skip(collection.reverse_vec, reason = "the statements that a program shows are a set, whose order only `list` prints")]
        shows: vec!["RVJPG", "RRKCQ"],
        source: Source::Plan(run.text(&format!(
            "The exception {x}, active at 0x80, goes to {to:#X}, with the exception {y} at {other:#X}: {name}."
        ))),
    }
}

/// The masks that a handler sets, each of which holds an exception at 0x40.
pub(super) const MASKS: [(&str, Mask); 5] = [
    ("primask", Mask::Primask),
    ("faultmask", Mask::Faultmask),
    ("basepri", Mask::Basepri(0x40)),
    ("primask-basepri", Mask::PrimaskBasepri(0x40)),
    ("faultmask-basepri", Mask::FaultmaskBasepri(0x40)),
];

/// The handler of `x` sets `mask` and pends `y` of a higher priority, which waits: the return sets FAULTMASK to 0 and
/// keeps PRIMASK and BASEPRI [DDI0553 rB.z §B3.32 RSKBJ p.145], so `y` follows it, or waits for the mask's end.
fn masked([(x_name, x), (_, y)]: [(&str, u32); 2], (name, mask): (&str, Mask)) -> Case {
    let (active, waiting) = (at(x, 0x80), at(y, 0x40));
    let run = Run {
        exceptions: vec![active, waiting],
        handler: None,
        steps: vec![
            Step::Pend(vec![active]),
            Step::Mark(2),
            Step::Masks,
            Step::Lift(mask),
            Step::Mark(3),
            Step::Masks,
        ],
        nested: vec![(x, vec![Step::Set(mask), Step::Pend(vec![waiting])])],
        frames: false,
    };
    Case {
        name: format!("mask-{name}-{x_name}"),
        claim: run.claim(),
        // #[gamma::skip(collection.reverse_vec, reason = "the statements that a program shows are a set, whose order only `list` prints")]
        shows: vec!["RSKBJ", "IBNJG"],
        source: Source::Plan(run.text(&format!(
            "The handler of the exception {x} sets the masks {name} and returns with the exception {y} pending."
        ))),
    }
}

/// The programs of every change.
pub(super) fn cases() -> Vec<Case> {
    let mut all: Vec<Case> = INTERRUPTS.map(disabled).to_vec();
    all.extend(
        pended_again()
            .iter()
            .map(|(name, n, store)| again(name, *n, store)),
    );
    let changes = |pair| CHANGES.map(|change| changed(pair, change));
    all.extend(PAIRS.into_iter().flat_map(changes));
    let masks = |pair| MASKS.map(|mask| masked(pair, mask));
    all.extend(PAIRS[..2].iter().flat_map(|pair| masks(*pair)));
    all
}

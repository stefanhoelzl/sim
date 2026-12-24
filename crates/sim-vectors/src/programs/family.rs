//! The two families: which pending exception is due, and what wakes a core.
//!
//! The rows of the first are [`design`]'s, every pair of levels of every two columns; [`super::model`] gives each its text and its
//! claim.
//!
//! ```text
//!  due:   first exception x second exception x mask x mode, mask x mode in full for PendSV alone, and two masks at once
//!  wake:  WFI or WFE x mask x mode in full, with PendSV pending, and two masks at once
//! ```

use std::collections::BTreeSet;

use super::case::{Case, Claimed, Source};
use super::model::{ABOVE, BELOW, Exception, FIRST, Mask, PENDSV, Run, SYSTICK, Step};
use crate::design::design;
use crate::format::programs::End;

/// The priority of the first exception, two lower ones, and two higher ones: the outer two are the second exception's,
/// the inner two `SVCall`'s and BASEPRI's, so that no row has a tie that its name doesn't say.
const AT: u8 = 0x80;
const LOWEST: u8 = 0xC0;
const LOWER: u8 = 0xA0;
const HIGHER: u8 = 0x60;
const HIGHEST: u8 = 0x40;

/// The levels of a column, each with its word in a program's name.
type Levels<T, const N: usize> = [(&'static str, T); N];

/// The first exception of the family of the due decision: its number, and whether it is enabled.
pub(super) const FIRSTS: Levels<(u32, bool), 4> = [
    ("pendsv", (PENDSV, true)),
    ("systick", (SYSTICK, true)),
    ("interrupt", (FIRST, true)),
    ("disabled", (FIRST, false)),
];
/// The second one's priority.
pub(super) const SECONDS: Levels<Option<u8>, 4> = [
    ("alone", None),
    ("lower", Some(LOWEST)),
    ("equal", Some(AT)),
    ("higher", Some(HIGHEST)),
];
/// The mask; a BASEPRI of a lower priority than the first exception's lets it pass.
pub(super) const MASKS: Levels<Mask, 6> = [
    ("open", Mask::None),
    ("primask", Mask::Primask),
    ("faultmask", Mask::Faultmask),
    ("basepri-lower", Mask::Basepri(LOWER)),
    ("basepri-equal", Mask::Basepri(AT)),
    ("basepri-higher", Mask::Basepri(HIGHER)),
];
/// Two masks at once, BASEPRI on each side of the exception's priority and at it.
pub(super) const TWO_MASKS: Levels<Mask, 6> = [
    ("primask-basepri-lower", Mask::PrimaskBasepri(LOWER)),
    ("primask-basepri-equal", Mask::PrimaskBasepri(AT)),
    ("primask-basepri-higher", Mask::PrimaskBasepri(HIGHER)),
    ("faultmask-basepri-lower", Mask::FaultmaskBasepri(LOWER)),
    ("faultmask-basepri-equal", Mask::FaultmaskBasepri(AT)),
    ("faultmask-basepri-higher", Mask::FaultmaskBasepri(HIGHER)),
];
/// The mode: `SVCall`'s priority in its handler.
pub(super) const MODES: Levels<Option<u8>, 4> = [
    ("thread", None),
    ("handler-lower", Some(LOWER)),
    ("handler-equal", Some(AT)),
    ("handler-higher", Some(HIGHER)),
];

/// The rows of the family of the due decision, a level of each column: the design's, then the mask with the mode in
/// full for `PendSV` alone, each once.
pub(super) fn due_rows() -> Vec<Vec<usize>> {
    let mut rows = design(&[FIRSTS.len(), SECONDS.len(), MASKS.len(), MODES.len()]);
    let modes = |mask| (0..MODES.len()).map(move |mode| vec![0, 0, mask, mode]);
    rows.extend((0..MASKS.len()).flat_map(modes));
    let mut seen = BTreeSet::new();
    rows.retain(|r| seen.insert(r.clone()));
    rows
}

/// The exceptions of `row`: the second is of the first's block. Of one priority, an interrupt's number lies below the
/// first's and above it in turn, by the mask's level.
pub(super) fn exceptions(row: &[usize]) -> Vec<Exception> {
    let (number, enabled) = FIRSTS[row[0]].1;
    let first = Exception {
        number,
        priority: AT,
        enabled,
    };
    let other = match number {
        PENDSV => SYSTICK,
        SYSTICK => PENDSV,
        _ if row[2].is_multiple_of(2) => BELOW,
        _ => ABOVE,
    };
    let second = SECONDS[row[1]].1.map(|priority| Exception {
        number: other,
        priority,
        enabled: true,
    });
    [first].into_iter().chain(second).collect()
}

/// The program of `row`: it pends under the mask, and logs `ICSR` there and behind the mask.
fn due_row(row: &[usize]) -> Case {
    let names = [FIRSTS[row[0]].0, SECONDS[row[1]].0];
    due_program(names, exceptions(row), MASKS[row[2]], MODES[row[3]])
}

/// The program of `exceptions`, `names` theirs, pended under `mask` in `mode`.
fn due_program(
    [first, second]: [&str; 2],
    exceptions: Vec<Exception>,
    (mask_name, mask): (&str, Mask),
    (mode, handler): (&str, Option<u8>),
) -> Case {
    // #[gamma::skip(collection.reverse_vec, reason = "the statements that a program shows are a set, whose order only `list` prints")]
    let mut shows = vec!["RVJPG", "RRGCH", "RCMTC", "ICTFJ"];
    shows.extend((mask != Mask::None).then_some("IBNJG"));
    shows.extend(matches!(mask, Mask::Primask | Mask::Faultmask).then_some("RQZWN"));
    shows.extend(handler.map(|_| "RRKCQ"));
    shows.extend((handler == Some(LOWER)).then_some("RVLDB"));
    shows.extend(match exceptions[..] {
        [_] => None,
        [_, second] if second.priority == AT => Some("RCQRV"),
        _ => Some("RCJDM"),
    });
    if mask == Mask::None && handler.is_none() {
        // Each store's effect on what is taken shows before the next mark: an indirect read.
        // #[gamma::skip(collection.reverse_array, reason = "the statements that a program shows are a set, whose order only `list` prints")]
        shows.extend(["RQXWD", "RBMLS", "RWQQB"]);
    }
    shows.extend((!exceptions[0].enabled).then_some("RCCVJ"));
    let run = Run {
        handler,
        steps: vec![
            Step::Set(mask),
            Step::Pend(exceptions.clone()),
            Step::Mark(2),
            Step::Icsr,
            Step::Lift(mask),
            Step::Mark(3),
            Step::Icsr,
        ],
        exceptions,
        nested: Vec::new(),
        frames: false,
    };
    Case {
        name: format!("{first}-{second}-{mask_name}-{mode}"),
        claim: run.claim(),
        shows,
        source: Source::Plan(run.text(&format!(
            "The first exception {first}, the second {second}; the mask {mask_name}; the mode {mode}."
        ))),
    }
}

/// An exception alone, by its level of [`FIRSTS`], for a program with two masks.
fn alone(level: usize) -> (&'static str, Exception) {
    let (name, (number, enabled)) = FIRSTS[level];
    let exception = Exception {
        number,
        priority: AT,
        enabled,
    };
    (name, exception)
}

/// The rows of two masks at once: `PendSV` and an interrupt, by their levels of [`FIRSTS`]; the places in
/// [`TWO_MASKS`]; and Thread mode and the handler of lower priority, by their levels of [`MODES`].
pub(super) fn two_mask_rows() -> Vec<[usize; 3]> {
    let modes = |first, mask| [0, 1].map(|mode| [first, mask, mode]);
    let masks = |first| (0..TWO_MASKS.len()).flat_map(move |mask| modes(first, mask));
    [0, 2].into_iter().flat_map(masks).collect()
}

/// The instructions of the family of waking, and the levels of [`MASKS`] and of [`MODES`] that it takes.
pub(super) const SLEEPS: [&str; 2] = ["wfi", "wfe"];
pub(super) const WAKE_MASKS: [usize; 4] = [0, 1, 2, 4];
pub(super) const WAKE_MODES: [usize; 3] = [0, 1, 2];

/// The program of the instruction `sleep` with `exception` pended under `mask` in `mode`; `name` begins its name.
fn wake_program(
    name: &str,
    sleep: &str,
    exception: Exception,
    (mask_name, mask): (&str, Mask),
    (mode, handler): (&str, Option<u8>),
) -> Case {
    let step = if sleep == "wfi" { Step::Wfi } else { Step::Wfe };
    let run = Run {
        exceptions: vec![exception],
        nested: Vec::new(),
        frames: false,
        handler,
        steps: vec![
            Step::ClearEvent,
            Step::Set(mask),
            Step::Pend(vec![exception]),
            Step::Mark(2),
            step,
            Step::Mark(3),
            Step::Lift(mask),
            Step::Mark(4),
        ],
    };
    let claim = run.claim();
    // #[gamma::skip(collection.reverse_vec, reason = "the statements that a program shows are a set, whose order only `list` prints")]
    let shows = match (sleep, &claim) {
        ("wfi", _) => vec!["RHRMJ"],
        (_, Claimed::Log(End::Sleep, ..)) => vec!["RDCMH", "RNNDK"],
        _ => vec!["RBPBR", "RHDXV"],
    };
    let pended = match exception.number {
        PENDSV => "PendSV".into(),
        n => format!("interrupt {}", n - 16),
    };
    let upper = sleep.to_uppercase();
    Case {
        name: format!("{name}-{mask_name}-{mode}"),
        claim,
        shows,
        source: Source::Plan(run.text(&format!(
            "{upper} with {pended} pended; the mask {mask_name}; the mode {mode}."
        ))),
    }
}

/// The programs of the due decision.
pub(super) fn due() -> Vec<Case> {
    let two = |[first, mask, mode]: [usize; 3]| {
        let (name, exception) = alone(first);
        due_program(
            [name, "alone"],
            vec![exception],
            TWO_MASKS[mask],
            MODES[mode],
        )
    };
    let rows = due_rows();
    let one = rows.iter().map(|r| due_row(r));
    one.chain(two_mask_rows().into_iter().map(two)).collect()
}

/// The programs of waking: with one mask, then with two.
pub(super) fn wake() -> Vec<Case> {
    let (_, pendsv) = alone(0);
    let mut all = Vec::new();
    for sleep in SLEEPS {
        for (mask, mode) in WAKE_MASKS
            .iter()
            .flat_map(|m| WAKE_MODES.map(|mode| (*m, mode)))
        {
            all.push(wake_program(sleep, sleep, pendsv, MASKS[mask], MODES[mode]));
        }
        for [first, mask, mode] in two_mask_rows() {
            let (exception_name, exception) = alone(first);
            let name = format!("{sleep}-{exception_name}");
            let mask = TWO_MASKS[mask];
            all.push(wake_program(&name, sleep, exception, mask, MODES[mode]));
        }
    }
    all
}

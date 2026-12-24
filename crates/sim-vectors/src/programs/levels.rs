//! Every priority level, and the sequences three deep, by [`super::model`].
//!
//! ```text
//!  levels:  <kind>-pair-<first>       two pending exceptions, the second at each of the 16 levels
//!           <kind>-basepri-<level>    one at the level, under each of the 16 values of BASEPRI
//!  deep:    nested-<a>-<b>-<c>        interrupt 40 at a, SysTick at b in its handler, then PendSV at c
//!           tail-<a>-<b>-<c>          the three pended under PRIMASK, then taken
//! ```

use super::case::{Case, Source};
use super::model::{ABOVE, Exception, FIRST, Mask, PENDSV, Run, SYSTICK, Step};

/// The priorities that the board has: 16, the upper 4 bits.
pub(super) fn all() -> impl Iterator<Item = u8> {
    (0..16).map(|level| level << 4)
}

/// An enabled exception.
const fn at(number: u32, priority: u8) -> Exception {
    Exception {
        number,
        priority,
        enabled: true,
    }
}

/// The two exceptions of a kind, by number.
const KINDS: [(&str, [u32; 2]); 2] = [("system", [PENDSV, SYSTICK]), ("interrupt", [FIRST, ABOVE])];

/// The two of `numbers` pended together, the first at `first`, the second at each level in turn: the lower priority
/// value runs first, of one priority the lower number, and the other waits for its return.
fn pairs(kind: &str, numbers: [u32; 2], first: u8) -> Case {
    let steps = all().flat_map(|second| {
        // #[gamma::skip(collection.reverse_vec, reason = "the order of what one store pends or sets shows nowhere")]
        let both = vec![at(numbers[0], first), at(numbers[1], second)];
        [
            Step::Priorities(both.clone()),
            Step::Set(Mask::Primask),
            Step::Pend(both),
            Step::Lift(Mask::Primask),
            Step::Mark(0x200 + u32::from(second)),
        ]
    });
    let run = Run {
        exceptions: numbers.map(|n| at(n, first)).to_vec(),
        handler: None,
        steps: steps.collect(),
        nested: Vec::new(),
        frames: false,
    };
    Case {
        name: format!("{kind}-pair-{first:02x}"),
        claim: run.claim(),
        // #[gamma::skip(collection.reverse_vec, reason = "the statements that a program shows are a set, whose order only `list` prints")]
        shows: vec!["RCQRV", "RCJDM", "RRKCQ"],
        source: Source::Plan(run.text(&format!(
            "Two pending exceptions, {} at {first:#X} and {} at each level.",
            numbers[0], numbers[1]
        ))),
    }
}

/// The exception `number` at `priority`, pended under each value of BASEPRI: taken at once, or held until it is lifted.
fn boosts(kind: &str, number: u32, priority: u8) -> Case {
    let e = at(number, priority);
    let steps = all().flat_map(|boost| {
        [
            Step::Set(Mask::Basepri(boost)),
            Step::Pend(vec![e]),
            Step::Mark(0x200 + u32::from(boost)),
            Step::Icsr,
            Step::Lift(Mask::Basepri(boost)),
        ]
    });
    let run = Run {
        exceptions: vec![e],
        handler: None,
        steps: steps.collect(),
        nested: Vec::new(),
        frames: false,
    };
    Case {
        name: format!("{kind}-basepri-{priority:02x}"),
        claim: run.claim(),
        // #[gamma::skip(collection.reverse_vec, reason = "the statements that a program shows are a set, whose order only `list` prints")]
        shows: vec!["IBNJG", "RVJPG", "RRGCH"],
        source: Source::Plan(run.text(&format!(
            "The exception {number} at {priority:#X} under each value of BASEPRI."
        ))),
    }
}

/// The programs of the levels.
pub(super) fn levels() -> Vec<Case> {
    let of_kind = |(kind, numbers): (&'static str, [u32; 2])| {
        let pairs = all().map(move |first| pairs(kind, numbers, first));
        pairs.chain(all().map(move |priority| boosts(kind, numbers[0], priority)))
    };
    KINDS.into_iter().flat_map(of_kind).collect()
}

/// Three priorities, and the patterns of them for three exceptions: the six orders, and every tie.
const THREE: [u8; 3] = [0x40, 0x80, 0xC0];
pub(super) fn patterns() -> impl Iterator<Item = [u8; 3]> {
    let pairs = THREE.into_iter().flat_map(|a| THREE.map(|b| (a, b)));
    pairs.flat_map(|(a, b)| THREE.map(|c| [a, b, c]))
}

/// The program of `pattern`, the three exceptions pended one in another's handler, or together.
fn sequence(nested: bool, pattern: [u8; 3]) -> Case {
    let [a, b, c] = pattern;
    let [first, second, third] = [at(FIRST, a), at(SYSTICK, b), at(PENDSV, c)];
    let (kind, words, steps, pends) = if nested {
        // #[gamma::skip(collection.reverse_vec, reason = "a handler's steps are found by its exception's number")]
        let pends = vec![
            (FIRST, vec![Step::Pend(vec![second])]),
            (SYSTICK, vec![Step::Pend(vec![third])]),
        ];
        let words = "each but the last pends the next in its handler";
        ("nested", words, vec![Step::Pend(vec![first])], pends)
    } else {
        let steps = vec![
            Step::Set(Mask::Primask),
            Step::Pend(vec![first, second, third]),
            Step::Lift(Mask::Primask),
        ];
        ("tail", "all pended under PRIMASK", steps, Vec::new())
    };
    let run = Run {
        exceptions: vec![first, second, third],
        handler: None,
        steps,
        nested: pends,
        frames: true,
    };
    // #[gamma::skip(collection.reverse_vec, reason = "the statements that a program shows are a set, whose order only `list` prints")]
    let mut shows = vec!["RFKXX", "RRKCQ"];
    shows.extend((!nested).then_some("RCQRV"));
    // The example's: the second preempts the first, and the third waits for it.
    shows.extend((nested && b < a && a < c).then_some("INCDS"));
    Case {
        name: format!("{kind}-{a:02x}-{b:02x}-{c:02x}"),
        claim: run.claim(),
        shows,
        source: Source::Plan(run.text(&format!(
            "Interrupt 40 at {a:#X}, SysTick's exception at {b:#X}, PendSV at {c:#X}: {words}."
        ))),
    }
}

/// The sequences three deep.
pub(super) fn deep() -> Vec<Case> {
    let of_kind = |nested| patterns().map(move |p| sequence(nested, p));
    [true, false].into_iter().flat_map(of_kind).collect()
}

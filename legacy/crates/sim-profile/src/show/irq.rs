//! View 5, interrupts (profiling.md "Command line and library"): per exception its entries and returns, what they cost, and what ran
//! while it was active.

use std::collections::BTreeMap;

use super::{column, count, fixed};
use crate::profile::{LabelValue, Profile, Stack};

/// The exceptions listed: the ones with the most time.
const TOP: usize = 10;

/// The system exceptions that have a name; the others from 16 on are interrupt lines.
const SYSTEM: [(i64, &str); 10] = [
    (2, "NMI"),
    (3, "HardFault"),
    (4, "MemManage"),
    (5, "BusFault"),
    (6, "UsageFault"),
    (7, "SecureFault"),
    (11, "SVCall"),
    (12, "DebugMon"),
    (14, "PendSV"),
    (15, "SysTick"),
];

/// What the samples labeled with one exception add up to.
#[derive(Default)]
struct Exception {
    /// Entries, tail-chains included: calls and host ns of their `nvic` frames.
    entries: (u64, u64),
    /// Returns.
    returns: (u64, u64),
    /// Host ns of every other sample: the work done while the exception was active.
    caused: u64,
    /// The vector target: the root of its entry (else of its return).
    target: Option<u64>,
}

/// The `exception` label of a stack.
fn exception_of(stack: &Stack) -> Option<i64> {
    stack
        .labels
        .iter()
        .find_map(|l| match (&l.key[..], &l.value) {
            ("exception", LabelValue::Num(n)) => Some(*n),
            _ => None,
        })
}

/// The line an exception number is: a system exception by name, else an interrupt line.
fn line(n: i64) -> String {
    match SYSTEM.iter().find(|(m, _)| *m == n) {
        Some((_, name)) => format!("{name} ({n})"),
        None if n >= 16 => format!("IRQ{} ({n})", n - 16),
        None => format!("exception {n}"),
    }
}

/// View 5: the exceptions with the most time. "Caused" is the work labeled with the exception (MMIO, helpers,
/// models, timers); the handler's own guest code and the functions it calls are counted under their own functions.
pub(super) fn lines(p: &Profile) -> Vec<String> {
    let (host, calls) = (column(p, "host_ns"), column(p, "calls"));
    let mut exceptions: BTreeMap<i64, Exception> = BTreeMap::new();
    for (stack, values) in p.samples() {
        let value = |c: Option<usize>| {
            let v = c.and_then(|c| values.get(c)).copied();
            u64::try_from(v.unwrap_or(0)).unwrap_or(0)
        };
        let Some(n) = exception_of(stack) else {
            continue;
        };
        let e = exceptions.entry(n).or_default();
        let (ns, n_calls) = (value(host), value(calls));
        match stack.frames.as_slice() {
            [root, nvic, kind] if nvic.name == "nvic" && kind.name == "return" => {
                e.returns = (e.returns.0 + n_calls, e.returns.1 + ns);
                e.target = e.target.or(root.address);
            }
            [root, nvic, kind]
                if nvic.name == "nvic" && ["entry", "tailchain"].contains(&kind.name.as_str()) =>
            {
                e.entries = (e.entries.0 + n_calls, e.entries.1 + ns);
                e.target = root.address;
            }
            _ => e.caused += ns,
        }
    }
    exceptions.retain(|_, e| e.entries.0 + e.returns.0 > 0);
    if exceptions.is_empty() {
        return vec!["no exceptions recorded".to_owned()];
    }
    let emulated = p.context("emulated-ns").and_then(|v| v.parse::<u64>().ok());
    let mut rows: Vec<_> = exceptions.into_iter().collect();
    rows.sort_by_key(|(n, e)| (std::cmp::Reverse(e.entries.1 + e.returns.1 + e.caused), *n));
    let mut lines = vec![format!(
        "{:<20}{:>9}{:>9}{:>10}{:>10}{:>11}  vector target",
        "line", "entries", "rate/s", "entry ns", "return ns", "caused ms"
    )];
    for (n, e) in rows.into_iter().take(TOP) {
        let rate = emulated
            .filter(|&ns| ns > 0)
            .map_or_else(|| "-".to_owned(), |ns| rate(e.entries.0, ns));
        lines.push(format!(
            "{:<20}{:>9}{rate:>9}{:>10}{:>10}{:>11}  {}",
            line(n),
            count(e.entries.0),
            per_call(e.entries),
            per_call(e.returns),
            fixed(e.caused, 1_000_000, 1),
            e.target.map_or_else(String::new, |a| format!("{a:#010x}")),
        ));
    }
    lines.push(String::new());
    lines.push("caused: work labeled with the exception; its guest code and callees count in their functions".to_owned());
    lines
}

/// Entries per emulated second.
fn rate(entries: u64, emulated_ns: u64) -> String {
    let per_second = u128::from(entries) * 1_000_000_000 / u128::from(emulated_ns);
    count(u64::try_from(per_second).unwrap_or(u64::MAX))
}

/// Host ns per call, `-` without calls.
fn per_call((calls, ns): (u64, u64)) -> String {
    if calls == 0 {
        "-".to_owned()
    } else {
        fixed(ns, calls, 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::Label;
    use crate::profile::tests::guest;

    /// A sample of exception `n`.
    fn labeled(mut stack: Stack, n: i64) -> Stack {
        stack.labels.push(Label {
            key: "exception".to_owned(),
            value: LabelValue::Num(n),
        });
        stack
    }

    fn cells(line: &str) -> Vec<&str> {
        line.split_whitespace().collect()
    }

    #[test]
    fn an_exception_has_its_entries_returns_and_caused_time() {
        let mut p = Profile::new();
        p.set_context("emulated-ns", 2_000_000_000_u64);
        let at = |kind: &[&str]| guest("TIM2_IRQHandler", 0x0800_0200, kind);
        for (stack, ns, n) in [
            (at(&["nvic", "entry"]), 22_800, 400),
            (at(&["nvic", "tailchain"]), 200, 4),
            (at(&["nvic", "return"]), 16_400, 400),
            (at(&["mmio", "reg:soc.tim2.SR w"]), 10_000_000, 400),
            (at(&["nvic"]), 1_000_000, 8),
        ] {
            p.add(labeled(stack, 61), &[ns, n, 0, 0, 0, 0]).unwrap();
        }
        // Not an exception's: thread mode, and a system exception that was only returned from.
        p.add(guest("main", 0x0800_0400, &["jit"]), &[9, 9, 0, 0, 0, 0])
            .unwrap();
        let tick = guest("SysTick_Handler", 0x0800_0300, &["nvic", "return"]);
        p.add(labeled(tick, 15), &[10, 1, 0, 0, 0, 0]).unwrap();
        let lines = lines(&p);
        assert_eq!(
            cells(&lines[1]),
            [
                "IRQ45",
                "(61)",
                "404",
                "202",
                "56.9",
                "41.0",
                "11.0",
                "0x08000200"
            ]
        );
        assert_eq!(
            cells(&lines[2]),
            [
                "SysTick",
                "(15)",
                "0",
                "0",
                "-",
                "10.0",
                "0.0",
                "0x08000300"
            ]
        );
        assert!(lines[0].starts_with("line") && lines[0].ends_with("vector target"));
        assert!(lines.last().unwrap().starts_with("caused:"));
        assert!(lines.iter().all(|l| l.chars().count() <= 100));
    }

    #[test]
    fn the_exceptions_with_the_most_time_come_first_and_only_the_top_are_listed() {
        let mut p = Profile::new();
        for n in 16..40_u32 {
            let entry = guest("h", 0x0800_0000 + 4 * u64::from(n), &["nvic", "entry"]);
            let ns = i64::from(n) * 100;
            p.add(labeled(entry, i64::from(n)), &[ns, 1, 0, 0, 0, 0])
                .unwrap();
        }
        let lines = lines(&p);
        assert_eq!(lines.len(), 1 + TOP + 2);
        assert_eq!(cells(&lines[1])[..2], ["IRQ23", "(39)"]);
        assert_eq!(cells(&lines[1])[2], "1", "no emulated time: the rate is -");
        assert_eq!(cells(&lines[1])[3], "-");
    }

    #[test]
    fn names_are_given_to_system_exceptions_and_numbers_to_the_lines() {
        assert_eq!(line(11), "SVCall (11)");
        assert_eq!(line(16), "IRQ0 (16)");
        assert_eq!(line(9), "exception 9");
        assert_eq!(rate(400, 2_000_000_000), "200");
        assert_eq!(rate(u64::MAX, 1), count(u64::MAX));
    }

    #[test]
    fn a_profile_without_exceptions_says_so() {
        let mut p = Profile::new();
        assert_eq!(lines(&p), ["no exceptions recorded"]);
        p.add(guest("f", 0x40, &["jit"]), &[1, 1, 0, 0, 0, 0])
            .unwrap();
        let caused = labeled(guest("f", 0x40, &["mmio"]), 61);
        p.add(caused, &[1, 1, 0, 0, 0, 0]).unwrap();
        assert_eq!(
            lines(&p),
            ["no exceptions recorded"],
            "work without entries"
        );
    }
}

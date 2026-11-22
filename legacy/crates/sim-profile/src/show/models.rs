//! View 4, models (profiling.md "Command line and library"): the handlers of each model with their calls and time, the agenda's
//! timers, and the settle loop of the instants: rounds per instant and the outputs that keep changing.

use std::collections::BTreeMap;

use super::{column, count, fixed};
use crate::profile::Profile;

/// The handlers listed: the ones with the most time.
const TOP: usize = 15;
/// The outputs listed: the ones that changed most often.
const OUTPUTS: usize = 5;

/// The suffix the register handlers of the MMIO path carry in their frame name.
const GATE_NOTE: &str = " (incl. gate, booking)";
/// The handlers of the machine's timers (`timer`, `timer#<i>`): one callback each.
const TIMER_HANDLERS: [&str; 1] = ["timer"];

/// The calls and the self time of the samples of one handler or one kind of work.
#[derive(Default, Clone, Copy)]
struct Work {
    calls: u64,
    ns: u64,
}

impl Work {
    fn add(&mut self, calls: u64, ns: u64) {
        self.calls += calls;
        self.ns += ns;
    }
}

/// What the samples add up to.
#[derive(Default)]
struct Totals {
    /// Per `<model>::<handler>`.
    handlers: BTreeMap<String, Work>,
    /// Firing an agenda entry, and planning the next step of the run loop.
    fired: Work,
    planned: Work,
    /// Instants settled, rounds of their loops, and commits per output.
    instants: u64,
    rounds: u64,
    commits: BTreeMap<String, u64>,
}

/// View 4: the handlers with the most time, then the agenda and the settle loop.
pub(super) fn lines(p: &Profile) -> Vec<String> {
    let (host, calls) = (column(p, "host_ns"), column(p, "calls"));
    let mut totals = Totals::default();
    for (stack, values) in p.samples() {
        let value = |c: Option<usize>| {
            let v = c.and_then(|c| values.get(c)).copied();
            u64::try_from(v.unwrap_or(0)).unwrap_or(0)
        };
        let names: Vec<&str> = stack.frames.iter().map(|f| f.name.as_str()).collect();
        let (calls, ns) = (value(calls), value(host));
        match names.as_slice() {
            [root, _, .., leaf] if root.starts_with("guest:") && leaf.starts_with("model:") => {
                let handler = leaf.trim_start_matches("model:");
                let handler = handler.strip_suffix(GATE_NOTE).unwrap_or(handler);
                totals
                    .handlers
                    .entry(handler.to_owned())
                    .or_default()
                    .add(calls, ns);
            }
            [_, "timers"] => totals.fired.add(calls, ns),
            [_, "timers", "plan"] => totals.planned.add(calls, ns),
            [_, "settle", "instant"] => totals.instants += calls,
            [_, "settle", "round"] => totals.rounds += calls,
            [_, "settle", commit] => {
                if let Some(output) = commit.strip_prefix("commit ") {
                    *totals.commits.entry(output.to_owned()).or_default() += calls;
                }
            }
            _ => {}
        }
    }
    if totals.handlers.is_empty() && totals.fired.calls + totals.instants == 0 {
        return vec!["no model work recorded".to_owned()];
    }
    let mut sections = vec![handler_table(&totals.handlers)];
    sections.push(agenda_lines(&totals));
    sections.push(settle_lines(&totals));
    sections.join(&String::new())
}

/// The handlers with the most time: calls, self time in total and per call.
fn handler_table(handlers: &BTreeMap<String, Work>) -> Vec<String> {
    let mut rows: Vec<_> = handlers.iter().collect();
    rows.sort_by_key(|&(name, work)| (std::cmp::Reverse(work.ns), name.as_str()));
    let mut lines = vec![format!(
        "{:<44}{:>9}{:>10}{:>9}",
        "model::handler", "calls", "total ms", "ns/call"
    )];
    for (name, work) in rows.into_iter().take(TOP) {
        lines.push(format!(
            "{name:<44}{:>9}{:>10}{:>9}",
            count(work.calls),
            fixed(work.ns, 1_000_000, 1),
            per_call(*work),
        ));
    }
    lines
}

/// The agenda: entries fired and the timer callbacks among them, and the planning of the run loop.
fn agenda_lines(t: &Totals) -> Vec<String> {
    let callbacks: u64 = t
        .handlers
        .iter()
        .filter(|(name, _)| {
            let handler = name.rsplit_once("::").map_or("", |(_, handler)| handler);
            TIMER_HANDLERS.iter().any(|h| handler.starts_with(h))
        })
        .map(|(_, work)| work.calls)
        .sum();
    let row = |label: &str, work: Work| {
        format!(
            "{label:<44}{:>9}{:>10}{:>9}",
            count(work.calls),
            fixed(work.ns, 1_000_000, 1),
            per_call(work)
        )
    };
    vec![
        format!(
            "{:<44}{:>9}{:>10}{:>9}",
            "agenda", "calls", "total ms", "ns/call"
        ),
        row("entries fired (framework, without handlers)", t.fired),
        row("plans of the run loop", t.planned),
        format!("timer callbacks fired: {}", count(callbacks)),
    ]
}

/// The settle loop: rounds per instant, and the outputs that changed most often.
fn settle_lines(t: &Totals) -> Vec<String> {
    let per_instant = if t.instants == 0 {
        "-".to_owned()
    } else {
        fixed(t.rounds, t.instants, 2)
    };
    let mut lines = vec![format!(
        "reconcile: {} instants settled, {} rounds ({per_instant} per instant)",
        count(t.instants),
        count(t.rounds)
    )];
    let mut outputs: Vec<_> = t.commits.iter().collect();
    outputs.sort_by_key(|&(name, &n)| (std::cmp::Reverse(n), name.as_str()));
    if !outputs.is_empty() {
        lines.push("outputs that changed most often (commits)".to_owned());
    }
    for (name, &n) in outputs.into_iter().take(OUTPUTS) {
        lines.push(format!("  {name:<42}{:>9}", count(n)));
    }
    lines
}

/// Host ns per call, `-` without calls.
fn per_call(work: Work) -> String {
    if work.calls == 0 {
        "-".to_owned()
    } else {
        fixed(work.ns, work.calls, 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::tests::{guest, named};

    /// A profile with the samples of step 4: handlers (register and machine-started), the agenda, the settle loop.
    fn profile() -> Profile {
        let mut p = Profile::new();
        let mut add = |frames: &[&str], ns: i64, calls: i64| {
            p.add(named(frames), &[ns, calls, 0, 0, 0, 0]).unwrap();
        };
        add(&["guest:(time)", "timers"], 3_000_000, 400);
        add(&["guest:(time)", "timers", "plan"], 2_000_000, 1_000);
        add(
            &["guest:(time)", "timers", "model:soc.tim2::timer#0"],
            27_000_000,
            300,
        );
        add(
            &["guest:(time)", "timers", "model:soc.tim2::timer"],
            1_000_000,
            100,
        );
        add(
            &["guest:(time)", "reconcile", "model:soc.nvic::reaction"],
            500_000,
            0,
        );
        add(&["guest:(time)", "settle", "instant"], 0, 400);
        add(&["guest:(time)", "settle", "round"], 0, 1_000);
        add(&["guest:(time)", "settle", "commit soc.tim2.irq"], 0, 300);
        add(&["guest:(time)", "settle", "commit soc.dma.irq[1]"], 0, 7);
        // A settle frame this view does not know is ignored.
        add(&["guest:(time)", "settle", "other"], 0, 99);
        // The register handlers of the MMIO path: the note on the gate is dropped.
        p.add(
            guest(
                "f",
                0x0800_0100,
                &[
                    "mmio",
                    "reg:soc.tim2.SR w",
                    "model:soc.tim2::write SR (incl. gate, booking)",
                ],
            ),
            &[16_000_000, 400, 0, 0, 0, 0],
        )
        .unwrap();
        p
    }

    #[test]
    fn a_profile_without_model_work_says_so() {
        assert_eq!(lines(&Profile::new()), ["no model work recorded"]);
    }

    #[test]
    fn the_handlers_are_listed_by_time_with_their_calls_and_cost_per_call() {
        let text = lines(&profile());
        let handlers: Vec<&str> = text[1..5]
            .iter()
            .map(|l| l.split_whitespace().next().unwrap())
            .collect();
        assert_eq!(
            handlers,
            [
                "soc.tim2::timer#0",
                "soc.tim2::write",
                "soc.tim2::timer",
                "soc.nvic::reaction",
            ]
        );
        assert_eq!(
            text[1].split_whitespace().collect::<Vec<_>>(),
            ["soc.tim2::timer#0", "300", "27.0", "90000.0"]
        );
        assert!(text[2].starts_with("soc.tim2::write SR"));
        assert!(text[4].ends_with('-'), "no calls, no cost per call");
    }

    #[test]
    fn the_agenda_counts_the_entries_fired_the_plans_and_the_timer_callbacks() {
        let text = lines(&profile()).join("\n");
        assert!(
            text.contains("entries fired (framework, without handlers)"),
            "{text}"
        );
        let row = |label: &str| {
            let line = text.lines().find(|l| l.starts_with(label)).unwrap();
            line[label.len()..]
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            row("entries fired (framework, without handlers)"),
            ["400", "3.0", "7500.0"]
        );
        assert_eq!(row("plans of the run loop"), ["1000", "2.0", "2000.0"]);
        assert!(text.contains("timer callbacks fired: 400"), "{text}");
    }

    #[test]
    fn the_settle_loop_gives_rounds_per_instant_and_the_outputs_that_keep_changing() {
        let text = lines(&profile()).join("\n");
        assert!(
            text.contains("reconcile: 400 instants settled, 1000 rounds (2.50 per instant)"),
            "{text}"
        );
        let (tim, dma) = (
            text.find("soc.tim2.irq").unwrap(),
            text.find("soc.dma.irq[1]").unwrap(),
        );
        assert!(tim < dma, "the most commits first: {text}");
    }

    #[test]
    fn without_settled_instants_there_is_no_rate_and_without_commits_no_outputs() {
        let mut p = Profile::new();
        p.add(
            named(&["guest:(time)", "timers", "model:soc.tim2::timer"]),
            &[1_000, 1, 0, 0, 0, 0],
        )
        .unwrap();
        let text = lines(&p).join("\n");
        assert!(
            text.contains("reconcile: 0 instants settled, 0 rounds (- per instant)"),
            "{text}"
        );
        assert!(!text.contains("outputs that changed"), "{text}");
    }
}

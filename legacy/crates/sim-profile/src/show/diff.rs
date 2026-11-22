//! View 8, diff (profiling.md "Command line and library"): two profiles side by side, each figure with Δ (other minus
//! base) and Δ%; a key on one side only is `new` or `gone`.
//!
//! The figures of each side are worked out on their own and only then subtracted. Flow figures (time, calls) are
//! sums over a run; memory figures are gauges, the state at the moment of collection: they are read per side with the
//! memory view's reader and subtracted as they are, and never added up or merged across the two sides.

use std::collections::BTreeMap;

use super::{ROWS, column, fixed, memory, row};
use crate::profile::Profile;

/// The rows listed per table: the ones that changed most.
const TOP: usize = 15;
/// The width of a row's label.
const LABEL: usize = 50;

/// The figures of one profile, by table.
#[derive(Default)]
struct Figures {
    /// Host ns per row of the summary's time table.
    rows: BTreeMap<String, i64>,
    /// Host ns per guest function (`guest:<name>`, `(time)` included), with what it caused.
    functions: BTreeMap<String, i64>,
    /// Host ns per model handler (leaf frame `model:…`).
    handlers: BTreeMap<String, i64>,
    /// Calls per engine counter.
    engine: BTreeMap<String, i64>,
    /// Bytes per memory category (gauges).
    categories: BTreeMap<String, i64>,
    /// Bytes per model (gauges).
    models: BTreeMap<String, i64>,
}

/// The unit of a table's figures.
#[derive(Clone, Copy)]
enum Unit {
    Ms,
    Count,
    Kib,
    Bytes,
}

impl Unit {
    fn show(self, n: u64) -> String {
        match self {
            Unit::Ms => fixed(n, 1_000_000, 1),
            Unit::Kib => fixed(n, 1024, 1),
            Unit::Count | Unit::Bytes => n.to_string(),
        }
    }

    /// A figure with its sign for a Δ (`+` or `-`; none for zero).
    fn delta(self, d: i128) -> String {
        let sign = sign(d);
        format!(
            "{sign}{}",
            self.show(u64::try_from(d.unsigned_abs()).unwrap_or(u64::MAX))
        )
    }
}

/// The sign written before a Δ: none for zero.
fn sign(d: i128) -> &'static str {
    match d {
        0 => "",
        1.. => "+",
        _ => "-",
    }
}

fn gauge(n: u64) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

fn figures(p: &Profile) -> Figures {
    let mut f = Figures::default();
    let (host, calls) = (column(p, "host_ns"), column(p, "calls"));
    let value = |values: &[i64], c: Option<usize>| c.and_then(|c| values.get(c)).copied();
    for (stack, values) in p.samples() {
        let names: Vec<&str> = stack.frames.iter().map(|fr| fr.name.as_str()).collect();
        let add = |map: &mut BTreeMap<String, i64>, key: &str, n: Option<i64>| {
            if let Some(n) = n {
                let slot = map.entry(key.to_owned()).or_default();
                *slot = slot.saturating_add(n);
            }
        };
        match names.as_slice() {
            // Gauges are read below, from the memory view's reader.
            ["memory", ..] | [] => {}
            ["framework", "engine", counter] => add(&mut f.engine, counter, value(values, calls)),
            [root, .., leaf] | [root @ leaf] => {
                let ns = value(values, host);
                if root.starts_with("guest:") {
                    add(&mut f.functions, root, ns);
                }
                if leaf.starts_with("model:") {
                    add(&mut f.handlers, leaf, ns);
                }
                if let (Some(r), true) = (row(stack), ns.is_some()) {
                    add(&mut f.rows, ROWS[r as usize].1.trim(), ns);
                }
            }
        }
    }
    if let Some(totals) = memory::totals(p) {
        f.categories = totals
            .categories
            .into_iter()
            .map(|(k, n)| (k, gauge(n)))
            .collect();
        f.models = totals
            .models
            .into_iter()
            .map(|(k, n)| (k, gauge(n)))
            .collect();
    }
    f
}

/// View 8: tables of the base and the other profile, with Δ and Δ%.
pub(super) fn lines(base: &Profile, other: &Profile, names: [&str; 2]) -> Vec<String> {
    let (b, o) = (figures(base), figures(other));
    let tables = [
        ("host time, ms", Unit::Ms, &b.rows, &o.rows),
        (
            "guest functions (with what they caused), ms",
            Unit::Ms,
            &b.functions,
            &o.functions,
        ),
        ("model handlers, ms", Unit::Ms, &b.handlers, &o.handlers),
        ("engine counters, calls", Unit::Count, &b.engine, &o.engine),
        (
            "memory (gauges), KiB",
            Unit::Kib,
            &b.categories,
            &o.categories,
        ),
        (
            "model state (gauges), bytes",
            Unit::Bytes,
            &b.models,
            &o.models,
        ),
    ];
    let mut lines = vec![format!(
        "sim profile diff  {} -> {}   (Δ = other - base)",
        names[0], names[1]
    )];
    for (title, unit, base, other) in tables {
        if base.is_empty() && other.is_empty() {
            continue;
        }
        lines.push(String::new());
        lines.extend(table(title, unit, base, other));
    }
    if lines.len() == 1 {
        lines.push("nothing to compare".to_owned());
    }
    lines
}

/// One table: the `TOP` keys whose figure changed most (then by name), `new` and `gone` marking keys of one side.
fn table(
    title: &str,
    unit: Unit,
    base: &BTreeMap<String, i64>,
    other: &BTreeMap<String, i64>,
) -> Vec<String> {
    let mut keys: Vec<&String> = base.keys().chain(other.keys()).collect();
    keys.sort();
    keys.dedup();
    let figure = |map: &BTreeMap<String, i64>, k: &str| map.get(k).copied();
    let delta = |k: &str| {
        i128::from(figure(other, k).unwrap_or(0)) - i128::from(figure(base, k).unwrap_or(0))
    };
    keys.sort_by_key(|k| (std::cmp::Reverse(delta(k).unsigned_abs()), k.as_str()));
    let show = |n: Option<i64>| {
        n.map_or_else(
            || "-".to_owned(),
            |n| unit.show(u64::try_from(n).unwrap_or(0)),
        )
    };
    let mut lines = vec![format!(
        "{title:<LABEL$}{:>11}{:>11}{:>11}{:>8}",
        "base", "other", "Δ", "Δ%"
    )];
    for k in keys.iter().take(TOP) {
        let (b, o) = (figure(base, k), figure(other, k));
        let pct = match (b, o) {
            (None, _) => "new".to_owned(),
            (_, None) => "gone".to_owned(),
            (Some(0), _) => "-".to_owned(),
            (Some(b), _) => {
                let d = delta(k);
                let p = fixed(
                    u64::try_from(d.unsigned_abs() * 100).unwrap_or(u64::MAX),
                    b.unsigned_abs(),
                    1,
                );
                format!("{}{p}", sign(d))
            }
        };
        let label: String = if k.chars().count() > LABEL - 1 {
            k.chars().take(LABEL - 2).chain(['…']).collect()
        } else {
            (*k).clone()
        };
        lines.push(format!(
            "{label:<LABEL$}{:>11}{:>11}{:>11}{pct:>8}",
            show(b),
            show(o),
            unit.delta(delta(k))
        ));
    }
    if keys.len() > TOP {
        lines.push(format!("{} more", keys.len() - TOP));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::tests::{guest, named};

    fn profile(jit: i64, handler: i64, ram: u64, blocks: i64) -> Profile {
        let mut p = Profile::new();
        p.add(guest("main", 0x0800_0000, &["jit"]), &[jit, 10, 0, 0, 0, 0])
            .unwrap();
        p.add(
            guest(
                "main",
                0x0800_0000,
                &["mmio", "reg:soc.x.R r", "model:soc.x::read R"],
            ),
            &[handler, 5, 0, 0, 0, 0],
        )
        .unwrap();
        // An engine counter as the recorder writes it (`Component::Counter`, profiling.md "The pprof file").
        p.add(
            named(&["framework", "engine", "blocks"]),
            &[0, blocks, 0, 0, 0, 0],
        )
        .unwrap();
        p.add_memory("guest ram", None, ram).unwrap();
        p.add_memory("model state", Some("soc.x"), 64).unwrap();
        p
    }

    #[test]
    fn flow_figures_and_gauges_are_subtracted() {
        let base = profile(2_000_000, 1_000_000, 4096, 100);
        let other = profile(3_000_000, 500_000, 2048, 150);
        let text = squash(&lines(&base, &other, ["a", "b"]));
        for expected in [
            "sim profile diff a -> b (Δ = other - base)",
            "guest:main 3.0 3.5 +0.5 +16.7",
            "model:soc.x::read R 1.0 0.5 -0.5 -50.0",
            "blocks 100 150 +50 +50.0",
            "guest ram 4.0 2.0 -2.0 -50.0",
            "soc.x 64 64 0 0.0",
        ] {
            assert!(text.contains(expected), "{expected}\n{text}");
        }
    }

    /// The lines with every run of blanks as one space, so that tests do not depend on the column widths.
    fn squash(lines: &[String]) -> String {
        let lines: Vec<String> = lines
            .iter()
            .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect();
        lines.join("\n")
    }

    #[test]
    fn gauges_are_not_added_up_like_flow_counts() {
        // The same figure on both sides: a merge would double it; the diff shows no change.
        let p = profile(1, 1, 4096, 1);
        let text = squash(&lines(&p, &p, ["a", "a"]));
        assert!(text.contains("guest ram 4.0 4.0 0.0 0.0"), "{text}");
    }

    #[test]
    fn memory_samples_are_not_handlers() {
        let p = profile(1, 1, 4096, 1);
        let text = lines(&p, &p, ["a", "a"]);
        assert!(text.iter().any(|l| l.starts_with("model:soc.x::read R")));
        assert!(
            !text.iter().any(|l| l.starts_with("model:soc.x ")),
            "{text:?}"
        );
    }

    #[test]
    fn keys_on_one_side_only_are_new_or_gone() {
        let mut base = Profile::new();
        base.add(guest("old", 0, &["jit"]), &[1_000_000, 1, 0, 0, 0, 0])
            .unwrap();
        let mut other = Profile::new();
        other
            .add(guest("fresh", 0, &["jit"]), &[2_000_000, 1, 0, 0, 0, 0])
            .unwrap();
        let text = squash(&lines(&base, &other, ["a", "b"]));
        assert!(text.contains("guest:fresh - 2.0 +2.0 new"), "{text}");
        assert!(text.contains("guest:old 1.0 - -1.0 gone"), "{text}");
    }

    #[test]
    fn a_key_that_was_zero_has_no_percentage() {
        let mut base = Profile::new();
        base.add(guest("f", 0, &["jit"]), &[0, 1, 0, 0, 0, 0])
            .unwrap();
        let mut other = Profile::new();
        other
            .add(guest("f", 0, &["jit"]), &[1_000_000, 1, 0, 0, 0, 0])
            .unwrap();
        let text = squash(&lines(&base, &other, ["a", "b"]));
        assert!(text.contains("guest:f 0.0 1.0 +1.0 -"), "{text}");
    }

    #[test]
    fn only_the_rows_that_changed_most_are_listed_and_long_labels_are_cut() {
        let mut base = Profile::new();
        for i in 0..20_i64 {
            let name = format!("f{i:02}{}", "x".repeat(60));
            base.add(guest(&name, 0, &["jit"]), &[i * 1_000_000, 1, 0, 0, 0, 0])
                .unwrap();
        }
        let text = lines(&base, &Profile::new(), ["a", "b"]);
        let functions: Vec<&String> = text.iter().filter(|l| l.starts_with("guest:f")).collect();
        assert_eq!(functions.len(), TOP);
        let label = &functions[0][..functions[0].find("   ").unwrap_or(0)];
        assert_eq!(label.chars().count(), LABEL - 1);
        assert!(
            label.starts_with("guest:f19x") && label.ends_with('…'),
            "{label}"
        );
        assert!(text.contains(&"5 more".to_owned()), "{text:?}");
    }

    #[test]
    fn profiles_without_figures_have_nothing_to_compare() {
        let text = lines(&Profile::new(), &Profile::new(), ["a", "b"]);
        assert_eq!(text[1], "nothing to compare");
        // A foreign profile's stacks are neither guest functions, handlers nor rows.
        let mut p = Profile::new();
        p.add(named(&["runtime.main"]), &[1, 0, 0, 0, 0, 0])
            .unwrap();
        assert_eq!(lines(&p, &p, ["a", "b"])[1], "nothing to compare");
        // A stack without frames has no figures either.
        let mut empty = Profile::new();
        empty
            .add(crate::profile::Stack::default(), &[1, 0, 0, 0, 0, 0])
            .unwrap();
        assert_eq!(lines(&empty, &empty, ["a", "b"])[1], "nothing to compare");
    }

    #[test]
    fn a_profile_without_time_columns_has_no_time_figures() {
        let types = vec![crate::profile::SampleType {
            name: "samples".into(),
            unit: "count".into(),
        }];
        let mut p = Profile::with_types(types, 0);
        p.add(guest("f", 0, &["jit"]), &[3]).unwrap();
        assert_eq!(lines(&p, &p, ["a", "b"])[1], "nothing to compare");
    }
}

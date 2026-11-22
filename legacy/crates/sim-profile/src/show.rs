//! Text views of a profile for `sim profile show` and `--profile-views` (profiling.md "Command line and library"): plain text, ASCII
//! bars, 100 columns at most.

use crate::profile::{Profile, Stack};

mod diff;
mod irq;
mod memory;
mod mmio;
mod models;

/// A view of a profile.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum View {
    /// View 1: where the run's host time went, and the run's context.
    Summary,
    /// View 3: the MMIO accesses by register and the frames of the slow path.
    Mmio,
    /// View 4: the models' handlers, the agenda's timers and the settle loop of the instants.
    Models,
    /// View 5: the interrupts, their entries and returns and what ran in them.
    Irq,
    /// View 7: the host memory by category and the models' state.
    Memory,
}

impl View {
    /// The views by name, as `--view` and `--profile-views` spell them.
    pub const NAMES: [(&'static str, View); 5] = [
        ("summary", View::Summary),
        ("mmio", View::Mmio),
        ("models", View::Models),
        ("irq", View::Irq),
        ("memory", View::Memory),
    ];

    /// The view called `name`.
    #[must_use]
    pub fn parse(name: &str) -> Option<View> {
        Self::NAMES
            .iter()
            .find(|(n, _)| *n == name)
            .map(|&(_, v)| v)
    }
}

/// `profile` as `view`, headed with `source` (the file or run it comes from).
#[must_use]
pub fn render(profile: &Profile, view: View, source: &str) -> String {
    let lines = match view {
        View::Summary => summary(profile, source),
        View::Mmio => mmio::lines(profile),
        View::Models => models::lines(profile),
        View::Irq => irq::lines(profile),
        View::Memory => memory::lines(profile),
    };
    to_text(&lines)
}

/// View 8: `other` against `base` (Δ = other - base), headed with their names (the files or runs they come from).
#[must_use]
pub fn render_diff(base: &Profile, other: &Profile, names: [&str; 2]) -> String {
    to_text(&diff::lines(base, other, names))
}

fn to_text(lines: &[String]) -> String {
    let mut text = lines.join("\n");
    text.push('\n');
    text
}

/// A row of the host-time table, in print order.
#[derive(Clone, Copy)]
enum Row {
    Jit,
    Interp,
    Helpers,
    Translation,
    Mmio,
    Models,
    Timers,
    Nvic,
    Reconcile,
    Idle,
}

const ROWS: [(Row, &str); 10] = [
    (Row::Jit, "guest code  jit (est. split)"),
    (Row::Interp, "            interp"),
    (Row::Helpers, "helpers"),
    (Row::Translation, "translation"),
    (Row::Mmio, "mmio path (framework)"),
    (Row::Models, "models"),
    (Row::Timers, "timers / agenda"),
    (Row::Nvic, "nvic (delivery, entry, return)"),
    (Row::Reconcile, "reconcile"),
    (Row::Idle, "idle (halted, host input)"),
];

/// The table row a stack's time belongs to; `None` for stacks that are not a simulator's pseudo-stack. Model
/// frames are leaves, so their self time is the model's, not the framework's above them.
fn row(stack: &Stack) -> Option<Row> {
    match stack.frames.as_slice() {
        [root, ..] if root.name == "idle" => Some(Row::Idle),
        [root, component, .., leaf] | [root, component @ leaf]
            if root.name.starts_with("guest:") =>
        {
            if leaf.name.starts_with("model:") {
                return Some(Row::Models);
            }
            COMPONENT_ROWS
                .iter()
                .find(|(name, _)| *name == component.name)
                .map(|&(_, row)| row)
        }
        _ => None,
    }
}

/// The row of the framework component named in the second frame of a stack.
const COMPONENT_ROWS: [(&str, Row); 8] = [
    ("jit", Row::Jit),
    ("interp", Row::Interp),
    ("helper", Row::Helpers),
    ("translate", Row::Translation),
    ("mmio", Row::Mmio),
    ("timers", Row::Timers),
    ("nvic", Row::Nvic),
    ("reconcile", Row::Reconcile),
];

fn summary(p: &Profile, source: &str) -> Vec<String> {
    let mut lines = header(p, source);
    lines.push(String::new());
    if p.context("sim-version").is_none() {
        lines.extend(totals(p));
        return lines;
    }
    let host = column(p, "host_ns");
    let mut sums = [0_i64; ROWS.len()];
    for (stack, values) in p.samples() {
        if let (Some(row), Some(&ns)) = (row(stack), host.and_then(|c| values.get(c))) {
            sums[row as usize] = sums[row as usize].saturating_add(ns);
        }
    }
    lines.extend(time_table(&sums, p.duration_nanos));
    lines.extend(engine_line(p));
    lines.extend(alloc_table(p));
    lines
}

/// Heap allocations of the main thread by the same rows as the time table: calls and bytes
/// requested. Frames are self-attributed, like their time. Empty when the run recorded none (the binary did not
/// install the counting allocator).
fn alloc_table(p: &Profile) -> Vec<String> {
    let rows = alloc_rows(p);
    if rows.is_empty() {
        return Vec::new();
    }
    let header = format!(
        "{:<34}{:>9}{:>12}",
        "heap allocations, main thread", "calls", "KiB"
    );
    let line = |&(label, (calls, bytes)): &(&str, (u64, u64))| {
        format!(
            "  {label:<32}{:>9}{:>12}",
            count(calls),
            fixed(bytes, 1024, 1)
        )
    };
    [String::new(), header]
        .into_iter()
        .chain(rows.iter().map(line))
        .collect()
}

/// The rows of the allocation table that have allocations: label, calls and bytes; `other` is what belongs to no
/// row of the time table. Empty if the profile has no allocation columns.
fn alloc_rows(p: &Profile) -> Vec<(&'static str, (u64, u64))> {
    let (Some(objects), Some(space)) = (column(p, "alloc_objects"), column(p, "alloc_space"))
    else {
        return Vec::new();
    };
    let mut sums = [(0_u64, 0_u64); ROWS.len() + 1];
    for (stack, values) in p.samples() {
        let get = |c: usize| {
            values
                .get(c)
                .and_then(|&n| u64::try_from(n).ok())
                .unwrap_or(0)
        };
        let slot = &mut sums[row(stack).map_or(ROWS.len(), |r| r as usize)];
        *slot = (
            slot.0.saturating_add(get(objects)),
            slot.1.saturating_add(get(space)),
        );
    }
    ROWS.iter()
        .map(|&(_, label)| label)
        .chain(["other"])
        .zip(sums)
        .filter(|(_, (calls, _))| *calls > 0)
        .collect()
}

/// The index of the sample type called `name`.
fn column(p: &Profile, name: &str) -> Option<usize> {
    p.sample_types().iter().position(|t| t.name == name)
}

/// The non-empty `parts` joined by three spaces.
fn join(parts: impl IntoIterator<Item = Option<String>>) -> String {
    parts.into_iter().flatten().collect::<Vec<_>>().join("   ")
}

/// The context lines: the run, the firmware and the machine, and the real-time factor.
fn header(p: &Profile, source: &str) -> Vec<String> {
    let ctx = |key: &str| p.context(key);
    let version = ctx("sim-version").map(|v| match ctx("commit") {
        Some(c) => format!("sim {v} ({c})"),
        None => format!("sim {v}"),
    });
    let host = ctx("host-cpu").map(|cpu| match ctx("cores") {
        Some(n) => format!("host {cpu}, {n} cores"),
        None => format!("host {cpu}"),
    });
    let m = &p.mapping;
    let firmware = (!m.file.is_empty()).then(|| {
        let id = (!m.build_id.is_empty()).then(|| format!(", build-id {}", m.build_id));
        let size = m.limit.saturating_sub(m.start);
        let file = m.file.rsplit('/').next().unwrap_or_default();
        format!("firmware {file} ({size} B{})", id.unwrap_or_default())
    });
    let models = ctx("models").map(|m| format!("models {}", m.split(',').count()));
    let engine = ctx("engine").map(|e| format!("engine {e}"));
    [
        vec![Some(format!("sim profile  {source}")), version, host],
        vec![firmware, models, engine],
        timing(p),
        vec![overhead(p)],
    ]
    .into_iter()
    .map(join)
    .filter(|line| !line.is_empty())
    .collect()
}

/// The `emulated … in … host   real-time factor …` parts of the header.
fn timing(p: &Profile) -> Vec<Option<String>> {
    let ctx_ns = |key: &str| p.context(key)?.parse::<u64>().ok();
    let wall = u64::try_from(p.duration_nanos).ok().filter(|&n| n > 0);
    let Some(wall) = wall else {
        return vec![None];
    };
    let Some(emulated) = ctx_ns("emulated-ns") else {
        return vec![Some(format!("window {} s", fixed(wall, 1_000_000_000, 3)))];
    };
    let busy = ctx_ns("idle-ns").and_then(|idle| wall.checked_sub(idle));
    vec![
        Some(format!(
            "emulated {} s in {} s host",
            fixed(emulated, 1_000_000_000, 3),
            fixed(wall, 1_000_000_000, 3)
        )),
        Some(format!("real-time factor {}x", fixed(emulated, wall, 2))),
        busy.filter(|&b| b > 0)
            .map(|b| format!("({}x without idle)", fixed(emulated, b, 2))),
    ]
}

/// The recorder's own cost as a share of the window.
fn overhead(p: &Profile) -> Option<String> {
    let wall = u64::try_from(p.duration_nanos).ok().filter(|&n| n > 0)?;
    let ns: u64 = p.context("overhead-ns")?.parse().ok()?;
    Some(format!(
        "profiling overhead ≈ {} %",
        fixed(ns.saturating_mul(100), wall, 1)
    ))
}

/// The host-time table: milliseconds, share of the window and a bar per row; `other` is the rest of the window.
fn time_table(sums: &[i64; ROWS.len()], window_ns: i64) -> Vec<String> {
    let ns = |v: i64| u64::try_from(v).unwrap_or(0);
    let total: u64 = sums.iter().map(|&v| ns(v)).sum();
    let window = ns(window_ns).max(total);
    let mut rows: Vec<(&str, u64)> = ROWS
        .iter()
        .map(|&(r, label)| (label, ns(sums[r as usize])))
        .collect();
    rows.push(("other", window - total));
    let mut lines = vec![format!(
        "{:<34}{:>9}{:>7}",
        "host time, main thread", "ms", "%"
    )];
    for (label, v) in rows {
        let permille = u128::from(v) * 1000 / u128::from(window.max(1));
        let bar = "#".repeat(usize::try_from(permille / 20).unwrap_or(0));
        let (ms, pct) = (
            fixed(v, 1_000_000, 1),
            fixed(v.saturating_mul(100), window, 1),
        );
        lines.push(
            format!("  {label:<32}{ms:>9}{pct:>7}  {bar}")
                .trim_end()
                .to_owned(),
        );
    }
    lines
}

/// The engine counters (`framework ← engine ← <counter>`) on one line.
fn engine_line(p: &Profile) -> Option<String> {
    let calls = column(p, "calls")?;
    let counter = |name: &str| {
        p.samples()
            .find(|(s, _)| {
                s.frames.len() == 3 && s.frames[1].name == "engine" && s.frames[2].name == name
            })
            .and_then(|(_, v)| v.get(calls).copied())
            .and_then(|n| u64::try_from(n).ok())
    };
    let blocks = counter("blocks")?;
    let part = |label: &str, name: &str| counter(name).map(|n| format!("{label} {}", count(n)));
    let interpreted = part("interpreted", "interpreted").map(|s| format!(" ({s})"));
    Some(join([
        Some(format!(
            "engine  blocks {}{}",
            count(blocks),
            interpreted.unwrap_or_default()
        )),
        part("translations", "translations"),
        part("code resets", "flushes"),
    ]))
}

/// The total of every sample type, for profiles that are not a simulator's (no pseudo-stacks of its own).
fn totals(p: &Profile) -> Vec<String> {
    let mut lines = vec![format!(
        "{:<22}{:<14}{:>16}",
        "sample type", "unit", "total"
    )];
    for (i, t) in p.sample_types().iter().enumerate() {
        let total = p.samples().fold(0_i64, |sum, (_, v)| {
            sum.saturating_add(v.get(i).copied().unwrap_or(0))
        });
        let default = if i == p.default_type() {
            "  (default)"
        } else {
            ""
        };
        lines.push(format!("{:<22}{:<14}{total:>16}{default}", t.name, t.unit));
    }
    lines
}

/// A count with `k` or `M` from ten thousand on (`M` from where the `k` figure would round to 1000).
fn count(n: u64) -> String {
    match n {
        999_950.. => format!("{} M", fixed(n, 1_000_000, 1)),
        10_000.. => format!("{} k", fixed(n, 1_000, 1)),
        _ => n.to_string(),
    }
}

/// `value / per` with `decimals` digits after the point, rounded half up (as the design's example is).
fn fixed(value: u64, per: u64, decimals: u8) -> String {
    let scale = 10_u128.pow(u32::from(decimals));
    let per = u128::from(per.max(1));
    let scaled = (u128::from(value) * scale * 2 + per) / (2 * per);
    let width = usize::from(decimals);
    format!("{}.{:0width$}", scaled / scale, scaled % scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::tests::sim_profile;

    #[test]
    fn numbers_are_rounded_half_up_to_their_digits() {
        assert_eq!(fixed(4_854, 1_000, 2), "4.85");
        assert_eq!(fixed(4_855, 1_000, 2), "4.86");
        assert_eq!(fixed(1_999_999, 1_000_000, 1), "2.0");
        assert_eq!(fixed(7, 0, 1), "7.0", "no division by zero");
        assert_eq!(fixed(u64::MAX, 1, 3), "18446744073709551615.000");
        let counts = [9_999, 10_000, 999_949, 999_950, 21_400_000].map(count);
        assert_eq!(counts, ["9999", "10.0 k", "999.9 k", "1.0 M", "21.4 M"]);
    }

    #[test]
    fn the_table_shows_the_shares_of_the_designs_example() {
        let mut sums = [0; ROWS.len()];
        let ms = [196_900_000, 9_300_000, 4_800_000, 12_000_000, 61_200_000];
        sums[..5].copy_from_slice(&ms);
        let lines = time_table(&sums, 412_000_000);
        let share = |line: &String| line.get(43..50).unwrap_or_default().trim().to_owned();
        let shares: Vec<_> = lines[1..6].iter().map(share).collect();
        assert_eq!(shares, ["47.8", "2.3", "1.2", "2.9", "14.9"]);
    }

    #[test]
    fn the_mmio_view_is_rendered_with_a_line_end() {
        let text = render(&sim_profile(), View::Mmio, "x");
        assert!(text.starts_with("register  r/w"));
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn the_irq_view_is_rendered_with_a_line_end() {
        let text = render(&sim_profile(), View::Irq, "x");
        assert!(text.starts_with("line"), "{text}");
        assert!(text.contains("IRQ45 (61)"), "{text}");
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn the_models_view_is_rendered_with_a_line_end() {
        let text = render(&sim_profile(), View::Models, "x");
        assert!(text.starts_with("model::handler"), "{text}");
        assert!(text.contains("soc.usart1::read ISR"), "{text}");
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn the_memory_view_is_rendered_with_a_line_end() {
        let text = render(&sim_profile(), View::Memory, "x");
        assert!(text.starts_with("memory category"), "{text}");
        assert!(text.contains("translated code"), "{text}");
        assert!(text.ends_with('\n'));
    }

    #[test]
    fn views_are_found_by_name() {
        assert_eq!(View::parse("summary"), Some(View::Summary));
        assert_eq!(View::parse("mmio"), Some(View::Mmio));
        assert_eq!(View::parse("models"), Some(View::Models));
        assert_eq!(View::parse("irq"), Some(View::Irq));
        assert_eq!(View::parse("memory"), Some(View::Memory));
        assert_eq!(View::parse("hotspots"), None);
    }

    #[test]
    fn a_stack_belongs_to_the_row_of_its_component_or_leaf() {
        let cases: [(&[&str], Option<Row>); 11] = [
            (&["guest:f", "jit"], Some(Row::Jit)),
            (&["guest:f", "mmio", "reg:x r"], Some(Row::Mmio)),
            (&["guest:f", "mmio", "model:a::b"], Some(Row::Models)),
            (&["idle"], Some(Row::Idle)),
            (&["guest:f"], None),
            (&["guest:f", "weird"], None),
            (&[], None),
            (&["guest:f", "weird"], None),
            (&["runtime.main", "main.main"], None),
            (&["memory"], None),
            (&["framework", "engine", "blocks"], None),
        ];
        for (frames, expected) in cases {
            let stack = crate::profile::tests::named(frames);
            assert_eq!(
                row(&stack).map(|r| r as usize),
                expected.map(|r| r as usize)
            );
        }
    }

    #[test]
    fn the_summary_of_a_simulator_profile_has_its_context_and_a_time_table() {
        let mut p = sim_profile();
        p.set_context("host-cpu", "Test CPU");
        p.set_context("cores", 4);
        p.set_context("commit", "a6a812c");
        p.set_context("models", "1:soc.usart1,2:soc.tim2");
        p.set_context("emulated-ns", 2_000_000_000_u64);
        p.set_context("idle-ns", 12_000_000_u64);
        p.set_context("overhead-ns", 12_360_000_u64);
        let text = render(&p, View::Summary, "out.pb.gz");
        let lines: Vec<_> = text.lines().collect();
        assert_eq!(
            lines[..4],
            [
                "sim profile  out.pb.gz   sim 0.0.0 (a6a812c)   host Test CPU, 4 cores",
                "firmware s3_timer.elf (38408 B, build-id 3f9c1e)   models 2   engine production",
                "emulated 2.000 s in 0.412 s host   real-time factor 4.85x   (5.00x without idle)",
                "profiling overhead ≈ 3.0 %",
            ]
        );
        let find = |label: &str| lines.iter().find(|l| l.starts_with(label)).copied();
        assert!(find("  models").is_some_and(|l| l.contains(" 53.6 ")));
        assert!(find("  other").is_some_and(|l| l.contains(" 333.4 ")));
        assert!(text.lines().all(|l| l.chars().count() <= 100));
    }

    #[test]
    fn allocations_are_listed_by_row_and_only_when_there_are_any() {
        let mut p = sim_profile();
        p.set_context("sim-version", "1");
        assert_eq!(alloc_table(&p), Vec::<String>::new(), "none recorded");
        let jit = crate::profile::tests::named(&["guest:f", "jit"]);
        let model = crate::profile::tests::named(&["guest:f", "mmio", "model:a::b"]);
        let odd = crate::profile::tests::named(&["framework", "x"]);
        p.add(jit, &[0, 0, 0, 0, 12_000, 3_145_728]).unwrap();
        p.add(model, &[0, 0, 0, 0, 5, 2_048]).unwrap();
        p.add(odd, &[0, 0, 0, 0, 1, 1_024]).unwrap();
        assert_eq!(
            alloc_table(&p),
            [
                "",
                "heap allocations, main thread         calls         KiB",
                "  guest code  jit (est. split)       12.0 k      3072.0",
                "  models                                  5         2.0",
                "  other                                   1         1.0",
            ]
        );
        let text = render(&p, View::Summary, "x");
        assert!(text.contains("heap allocations, main thread"), "{text}");
        let foreign = Profile::read(include_bytes!("../testdata/go-sample.cpu.pb.gz")).unwrap();
        assert_eq!(
            alloc_table(&foreign),
            Vec::<String>::new(),
            "no such columns"
        );
    }

    #[test]
    fn rows_that_exceed_the_window_leave_nothing_for_other() {
        let sums = [10_000_000, 0, 0, 0, 0, 0, 0, 0, 0, 0];
        let lines = time_table(&sums, 4_000_000);
        assert!(lines[1].contains("10.0") && lines[1].contains("100.0"));
        assert!(
            lines
                .last()
                .is_some_and(|l| l.starts_with("  other") && l.contains("0.0"))
        );
        let empty = time_table(&[0; ROWS.len()], 0);
        assert_eq!(empty.len(), ROWS.len() + 2);
    }

    #[test]
    fn a_profile_without_a_window_shows_the_engine_line_and_a_foreign_one_its_totals() {
        let mut p = Profile::new();
        p.set_context("sim-version", "1");
        p.merge(&crate::counts::counter_profile(&[
            (crate::Counter::Blocks, 2),
            (crate::Counter::Interpreted, 1),
        ]))
        .unwrap();
        let text = render(&p, View::Summary, "x");
        assert!(
            text.starts_with("sim profile  x   sim 1\n\nhost time"),
            "{text}"
        );
        assert!(
            text.ends_with("engine  blocks 2 (interpreted 1)\n"),
            "{text}"
        );
        let foreign = render(&Profile::default(), View::Summary, "y");
        assert!(foreign.contains("host_ns") && foreign.contains("(default)"));
    }

    /// The header lines of a profile with these context lines and this window.
    fn header_of(context: &[(&str, &str)], wall_ns: i64) -> Vec<String> {
        let mut p = Profile::new();
        for (key, value) in context {
            p.set_context(key, value);
        }
        p.duration_nanos = wall_ns;
        header(&p, "x")
    }

    #[test]
    fn the_header_leaves_out_what_the_profile_does_not_say() {
        let wall = 1_000_000_000;
        let windows = |emulated, idle| {
            [
                ("emulated-ns", emulated),
                ("idle-ns", idle),
                ("overhead-ns", "x"),
            ]
        };
        assert_eq!(
            header_of(&[("host-cpu", "X")], 0),
            ["sim profile  x   host X"]
        );
        assert_eq!(header_of(&[], wall), ["sim profile  x", "window 1.000 s"]);
        assert_eq!(
            header_of(&[("emulated-ns", "x")], wall)[1],
            "window 1.000 s"
        );
        let busy = header_of(&windows("2000000000", "500000000"), wall);
        assert_eq!(
            busy[1],
            "emulated 2.000 s in 1.000 s host   real-time factor 2.00x   (4.00x without idle)"
        );
        for idle in ["3000000000", "1000000000"] {
            let lines = header_of(&windows("2000000000", idle), wall);
            let expected = "emulated 2.000 s in 1.000 s host   real-time factor 2.00x";
            assert_eq!(lines[1..], [expected], "idle {idle}: no rate without idle");
        }
    }

    #[test]
    fn engine_counters_need_a_calls_column_and_blocks() {
        let mut no_blocks = Profile::new();
        no_blocks.set_context("sim-version", "1");
        no_blocks
            .merge(&crate::counts::counter_profile(&[(
                crate::Counter::Translations,
                3,
            )]))
            .unwrap();
        assert_eq!(engine_line(&no_blocks), None);
        let mut go = Profile::read(include_bytes!("../testdata/go-sample.cpu.pb.gz")).unwrap();
        go.set_context("sim-version", "1");
        assert_eq!(engine_line(&go), None, "no calls column");
        let text = render(&go, View::Summary, "go");
        assert!(
            text.contains("other") && !text.contains("engine  blocks"),
            "{text}"
        );
    }
}

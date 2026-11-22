//! View 3, memory accesses (profiling.md "Command line and library"): the MMIO accesses by register, the fast and slow accesses by function
//! with the reasons of the slow ones, then the frames of the slow path.

use std::collections::BTreeMap;

use super::{column, count, fixed};
use crate::profile::{Frame, Profile};

/// The registers listed: the ones with the most time.
const TOP: usize = 10;
/// The program counters listed per register: the ones with the most accesses.
const PCS: usize = 3;

/// The functions listed: the ones with the most slow accesses.
const FUNCTIONS: usize = 10;
/// The reasons listed per function: the most frequent ones.
const REASONS: usize = 3;

/// The counted accesses rooted at one function (a root the profile's symbols do not name is its own function, by its
/// address): per kind (load, store) the fast ones and the slow ones, and the slow ones by reason.
#[derive(Default)]
struct Function {
    fast: [u64; 2],
    slow: [u64; 2],
    reasons: BTreeMap<String, u64>,
}

/// What the samples below the `reg:` frame of one register and direction add up to.
#[derive(Default)]
struct Register {
    ns: u64,
    /// Admitted accesses: the calls of the model frames.
    calls: u64,
    /// The accesses by the PC they were rooted at.
    pcs: BTreeMap<u64, u64>,
}

/// The calls and the time of the frames of one kind.
#[derive(Default)]
struct Kind {
    ns: u64,
    calls: u64,
}

/// View 3: the registers with the most time, then the slow-path frames.
pub(super) fn lines(p: &Profile) -> Vec<String> {
    let (host, calls) = (column(p, "host_ns"), column(p, "calls"));
    let mut registers: BTreeMap<&str, Register> = BTreeMap::new();
    let mut kinds: BTreeMap<usize, Kind> = BTreeMap::new();
    let mut functions: BTreeMap<String, Function> = BTreeMap::new();
    for (stack, values) in p.samples() {
        let value = |c: Option<usize>| {
            let v = c.and_then(|c| values.get(c)).copied();
            u64::try_from(v.unwrap_or(0)).unwrap_or(0)
        };
        if let [root, access, what] = stack.frames.as_slice()
            && access.name == "access"
            && root.name.starts_with("guest:")
        {
            add_access(&mut functions, root, &what.name, value(calls));
            continue;
        }
        let [root, mmio, below @ ..] = stack.frames.as_slice() else {
            continue;
        };
        if !root.name.starts_with("guest:") || mmio.name != "mmio" {
            continue;
        }
        let index = kind_of(below, value(calls));
        let kind = kinds.entry(index).or_default();
        kind.ns += value(host);
        kind.calls += value(calls);
        if let Some(name) = below.first().and_then(|f| f.name.strip_prefix("reg:")) {
            let register = registers.entry(name).or_default();
            register.ns += value(host);
            // One count source per path: the model frame (routed) or the plain frame (generic).
            if index == ROUTED_MODEL || index == GENERIC {
                register.calls += value(calls);
                *register.pcs.entry(root.address.unwrap_or(0)).or_default() += value(calls);
            }
        }
    }
    if kinds.is_empty() && functions.is_empty() {
        return vec!["no MMIO accesses recorded".to_owned()];
    }
    let mut sections = Vec::new();
    if !kinds.is_empty() {
        sections.push(register_table(registers));
    }
    if !functions.is_empty() {
        sections.push(function_table(functions));
    }
    if !kinds.is_empty() {
        sections.push(kind_table(&kinds));
    }
    sections.join(&String::new())
}

/// Adds the `calls` of an `access` sample named `what` (`<kind> <reason>`) to the function it is rooted at.
fn add_access(functions: &mut BTreeMap<String, Function>, root: &Frame, what: &str, calls: u64) {
    let Some((kind, reason)) = what.split_once(' ') else {
        return;
    };
    let kind = match kind {
        "load" => 0,
        "store" => 1,
        _ => return,
    };
    let name = root.name.trim_start_matches("guest:").to_owned();
    let function = functions.entry(name).or_default();
    if reason == "fast" {
        function.fast[kind] += calls;
    } else {
        function.slow[kind] += calls;
        *function.reasons.entry(reason.to_owned()).or_default() += calls;
    }
}

/// `fast / slow (share of slow)` of one kind of access, as in the design's example; no share without slow ones.
fn fast_slow([fast, slow]: [u64; 2]) -> String {
    let share = if slow == 0 {
        String::new()
    } else {
        format!(" ({}%)", fixed(slow * 100, fast + slow, 1))
    };
    format!("{} / {}{share}", count(fast), count(slow))
}

/// The functions with the most slow accesses: fast and slow loads and stores, and the most frequent reasons of the
/// slow ones with their share of all slow accesses of the function.
fn function_table(functions: BTreeMap<String, Function>) -> Vec<String> {
    let mut rows: Vec<_> = functions.into_iter().collect();
    rows.sort_by_key(|(name, f)| (std::cmp::Reverse(f.slow[0] + f.slow[1]), name.clone()));
    let mut lines = vec![format!(
        "{:<14}{:<26}{:<26}slow reasons",
        "function", "loads fast/slow", "stores fast/slow"
    )];
    for (name, f) in rows.into_iter().take(FUNCTIONS) {
        let total = f.slow[0] + f.slow[1];
        let mut reasons: Vec<_> = f.reasons.into_iter().collect();
        reasons.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let reasons: Vec<_> = reasons
            .into_iter()
            .take(REASONS)
            .map(|(reason, n)| format!("{reason} {} %", (n * 200 + total) / (2 * total)))
            .collect();
        let reasons = if reasons.is_empty() {
            "-".to_owned()
        } else {
            reasons.join(", ")
        };
        lines.push(format!(
            "{name:<14}{:<26}{:<26}{reasons}",
            fast_slow([f.fast[0], f.slow[0]]),
            fast_slow([f.fast[1], f.slow[1]])
        ));
    }
    lines
}

/// The index in [`KINDS`] of the frames below `mmio` (`reg:` first) of a sample with `calls` calls.
///
/// A routed access has an outer `mmio` frame without calls and a model frame below it; the generic path
/// is one plain `mmio` frame with its register and the calls (profiling.md "MMIO and slow-path reasons").
fn kind_of(below: &[Frame], calls: u64) -> usize {
    let model = below.last().is_some_and(|f| f.name.starts_with("model:"));
    match (below.is_empty(), model, calls) {
        (true, ..) => NO_REGISTER,
        (_, true, _) => ROUTED_MODEL,
        (_, false, 0) => ROUTED_MMIO,
        (_, false, _) => GENERIC,
    }
}

const ROUTED_MMIO: usize = 0;
const ROUTED_MODEL: usize = 1;
const GENERIC: usize = 2;
const NO_REGISTER: usize = 3;

/// The kinds of slow-path frames, by [`kind_of`].
const KINDS: [&str; 4] = [
    "routed  mmio (lookup, framework)",
    "routed  model (incl. gate, booking)",
    "generic mmio (lookup, gate, model)",
    "mmio without a register",
];

fn register_table(registers: BTreeMap<&str, Register>) -> Vec<String> {
    let mut rows: Vec<_> = registers.into_iter().collect();
    rows.sort_by(|(an, a), (bn, b)| b.ns.cmp(&a.ns).then(an.cmp(bn)));
    let mut lines = vec![format!(
        "{:<28}{:>8}{:>9}{:>10}  top PCs (count)",
        "register  r/w", "count", "ns/acc", "total ms"
    )];
    for (name, r) in rows.into_iter().take(TOP) {
        let mut pcs: Vec<_> = r.pcs.into_iter().collect();
        pcs.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let pcs: Vec<_> = pcs
            .into_iter()
            .take(PCS)
            .map(|(pc, n)| format!("{pc:#010x} ({})", count(n)))
            .collect();
        let per = if r.calls == 0 {
            "-".to_owned()
        } else {
            fixed(r.ns, r.calls, 1)
        };
        lines.push(format!(
            "{:<28}{:>8}{per:>9}{:>10}  {}",
            name,
            count(r.calls),
            fixed(r.ns, 1_000_000, 1),
            pcs.join(", ")
        ));
    }
    lines
}

fn kind_table(kinds: &BTreeMap<usize, Kind>) -> Vec<String> {
    let mut lines = vec![format!(
        "{:<38}{:>8}{:>9}{:>10}",
        "slow-path frames", "calls", "ns/call", "total ms"
    )];
    for (&i, k) in kinds {
        lines.push(format!(
            "{:<38}{:>8}{:>9}{:>10}",
            KINDS[i],
            count(k.calls),
            fixed(k.ns, k.calls, 1),
            fixed(k.ns, 1_000_000, 1)
        ));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::tests::{guest, named};

    #[test]
    fn registers_are_listed_by_time_with_their_count_and_top_pcs() {
        let mut p = Profile::new();
        let model = "model:soc.tim2::write SR (incl. gate, booking)";
        for (pc, ns, n) in [(0x412, 2_000, 30), (0x420, 1_000, 10), (0x430, 500, 5)] {
            p.add(
                guest("f", pc, &["mmio", "reg:soc.tim2.SR w", model]),
                &[ns, n, 0, 0, 0, 0],
            )
            .unwrap();
        }
        p.add(
            guest("f", 0x412, &["mmio", "reg:soc.tim2.SR w"]),
            &[600, 0, 0, 0, 0, 0],
        )
        .unwrap();
        p.add(guest("h", 0x600, &["mmio"]), &[7, 1, 0, 0, 0, 0])
            .unwrap();
        p.add(
            guest("g", 0x500, &["mmio", "reg:soc.usart1.ISR r"]),
            &[100, 0, 0, 0, 0, 0],
        )
        .unwrap();
        let lines = lines(&p);
        let cells = |line: &String| {
            line.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        assert_eq!(
            cells(&lines[1]),
            [
                "soc.tim2.SR",
                "w",
                "45",
                "91.1",
                "0.0",
                "0x00000412",
                "(30),",
                "0x00000420",
                "(10),",
                "0x00000430",
                "(5)"
            ]
        );
        assert_eq!(cells(&lines[2]), ["soc.usart1.ISR", "r", "0", "-", "0.0"]);
        assert_eq!(
            lines[4].trim_end(),
            "slow-path frames                         calls  ns/call  total ms"
        );
    }

    /// `row` has `part`; the failure shows the row.
    fn assert_row_has(row: &str, part: &str) {
        assert!(row.contains(part), "{part:?} not in {row:?}");
    }

    #[test]
    #[should_panic(expected = "\"100.0 k\" not in \"calls 5\"")]
    fn a_row_without_the_part_fails_showing_the_row() {
        assert_row_has("calls 5", "100.0 k");
    }

    #[test]
    fn a_plain_generic_frame_is_its_own_row_and_counts_for_its_register() {
        let mut p = Profile::new();
        let generic = guest("dma_setup", 0x0800_0500, &["mmio", "reg:soc.gpdma1.C0CR w"]);
        p.add(generic, &[900_000, 100_000, 0, 0, 0, 0]).unwrap();
        let lines = lines(&p);
        let table: Vec<_> = lines
            .iter()
            .skip_while(|l| !l.starts_with("slow-path"))
            .collect();
        let labels: Vec<_> = table.iter().skip(1).map(|l| l[..38].trim_end()).collect();
        assert_eq!(labels, ["generic mmio (lookup, gate, model)"]);
        assert_row_has(table[1], "100.0 k");
        let register: Vec<_> = lines[1].split_whitespace().collect();
        assert_eq!(register[..4], ["soc.gpdma1.C0CR", "w", "100.0", "k"]);
    }

    /// The function table lists the functions by their slow accesses, with fast and slow loads and stores and the
    /// most frequent reasons (profiling.md "Command line and library"); a function without slow accesses has no share and no reason.
    #[test]
    fn functions_are_listed_with_fast_and_slow_counts_and_their_reasons() {
        let mut p = Profile::new();
        let mut add = |function: &str, pc, what: &str, calls| {
            let sample = guest(function, pc, &["access", what]);
            p.add(sample, &[0, calls, 0, 0, 0, 0]).unwrap();
        };
        add("0x08000100", 0x100, "load fast", 9_800_000);
        add("0x08000100", 0x100, "store fast", 4_100_000);
        add("0x08000100", 0x100, "load mmio", 10_000);
        add("0x08000200", 0x200, "load fast", 1_200_000);
        add("0x08000200", 0x200, "load mmio", 600_000);
        add("0x08000200", 0x200, "load crossing", 10_000);
        add("0x08000200", 0x200, "store grant", 300);
        add("0x08000200", 0x200, "store tap", 100);
        add("0x08000200", 0x200, "store stack", 100);
        add("0x08000200", 0x200, "store unmapped", 100);
        add("0x08000300", 0x300, "store fast", 5);
        add("0x08000300", 0x300, "wrong kind", 5);
        add("0x08000300", 0x300, "oops", 5);
        let lines = lines(&p);
        let cells = |line: &String| {
            line.split("  ")
                .filter(|c| !c.is_empty())
                .map(str::trim)
                .map(str::to_owned)
                .collect::<Vec<_>>()
        };
        let rows: Vec<_> = lines.iter().map(cells).collect();
        assert_eq!(
            rows,
            [
                [
                    "function",
                    "loads fast/slow",
                    "stores fast/slow",
                    "slow reasons"
                ],
                [
                    "0x08000200",
                    "1.2 M / 610.0 k (33.7%)",
                    "0 / 600 (100.0%)",
                    "mmio 98 %, crossing 2 %, grant 0 %"
                ],
                [
                    "0x08000100",
                    "9.8 M / 10.0 k (0.1%)",
                    "4.1 M / 0",
                    "mmio 100 %"
                ],
                ["0x08000300", "0 / 0", "5 / 0", "-"],
            ]
        );
    }

    /// Fast accesses are rooted at a block's start, slow ones at the instruction: once symbols name both PCs by their
    /// function, the function's fast and slow counts are one row.
    #[test]
    fn fast_and_slow_accesses_at_different_pcs_of_one_function_meet_in_one_row() {
        use crate::Symbols;
        use sim_types::Symbol;
        let mut p = Profile::new();
        p.add(
            guest("0x08000100", 0x0800_0100, &["access", "load fast"]),
            &[0, 90, 0, 0, 0, 0],
        )
        .unwrap();
        p.add(
            guest("0x08000114", 0x0800_0114, &["access", "load mmio"]),
            &[0, 10, 0, 0, 0, 0],
        )
        .unwrap();
        let function = Symbol {
            name: "poll".into(),
            addr: 0x0800_0101,
            size: 0x40,
        };
        p.fold_symbols(&Symbols::new(&[function]));
        let lines = lines(&p);
        assert_eq!(lines.len(), 2, "one function row: {lines:?}");
        assert_row_has(&lines[1], "poll ");
        assert_row_has(&lines[1], "90 / 10 (10.0%)");
    }

    #[test]
    fn every_kind_of_frame_has_a_row() {
        let below = |names: &[&str], calls| kind_of(&named(names).frames, calls);
        assert_eq!(below(&["reg:a.B r"], 0), ROUTED_MMIO);
        assert_eq!(below(&["reg:a.B r", "model:a::read B"], 5), ROUTED_MODEL);
        assert_eq!(below(&["reg:a.B r"], 5), GENERIC);
        assert_eq!(below(&[], 5), NO_REGISTER);
        assert_eq!(KINDS.len(), NO_REGISTER + 1);
    }

    #[test]
    fn a_profile_without_mmio_samples_or_columns_says_so() {
        let mut p = Profile::new();
        assert_eq!(lines(&p), ["no MMIO accesses recorded"]);
        p.add(named(&["guest:f", "jit"]), &[1, 1, 0, 0, 0, 0])
            .unwrap();
        assert_eq!(lines(&p), ["no MMIO accesses recorded"]);
        p.add(named(&["weird", "mmio"]), &[1, 1, 0, 0, 0, 0])
            .unwrap();
        assert_eq!(lines(&p), ["no MMIO accesses recorded"]);
        p.add(named(&["guest:f"]), &[1, 1, 0, 0, 0, 0]).unwrap();
        assert_eq!(lines(&p), ["no MMIO accesses recorded"]);
    }
}

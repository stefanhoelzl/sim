//! View 7, memory (profiling.md "Command line and library"): the host memory of the simulator at the moment the
//! profile was collected, by category and, for the models' state, per model.

use std::collections::BTreeMap;

use super::{column, fixed};
use crate::profile::Profile;

/// The models listed: the ones with the most state.
const TOP: usize = 15;
/// The category of the per-model samples (`memory ← model state ← model:<name>`).
const MODELS: &str = "model state";
/// The width of a bar of 100 %, in characters.
const BAR: u64 = 20;

/// What the samples add up to.
#[derive(Default)]
pub(super) struct Totals {
    /// Bytes per category, the models' state summed.
    pub(super) categories: BTreeMap<String, u64>,
    /// Bytes per model.
    pub(super) models: BTreeMap<String, u64>,
}

/// The memory figures of `p`, as they were at the moment it was collected: gauges, summed only over the samples
/// that split one figure (the models of the category `model state`). `None` if there are none.
pub(super) fn totals(p: &Profile) -> Option<Totals> {
    let bytes = column(p, "bytes")?;
    let mut totals = Totals::default();
    for (stack, values) in p.samples() {
        let n = values.get(bytes).copied().unwrap_or(0);
        let n = u64::try_from(n).unwrap_or(0);
        let names: Vec<&str> = stack.frames.iter().map(|f| f.name.as_str()).collect();
        let (category, model) = match names.as_slice() {
            ["memory", category] => (*category, None),
            ["memory", category, model] => (*category, Some(*model)),
            _ => continue,
        };
        *totals.categories.entry(category.to_owned()).or_default() += n;
        if let (MODELS, Some(model)) = (category, model) {
            let model = model.trim_start_matches("model:");
            *totals.models.entry(model.to_owned()).or_default() += n;
        }
    }
    (!totals.categories.is_empty()).then_some(totals)
}

/// View 7: the categories by size with their share, then the models with the most state.
pub(super) fn lines(p: &Profile) -> Vec<String> {
    let Some(totals) = totals(p) else {
        return vec!["no memory figures recorded".to_owned()];
    };
    let mut lines = category_table(&totals.categories);
    lines.push(String::new());
    lines.extend(model_table(&totals.models));
    lines
}

/// The categories, the largest first, with their share of the total.
fn category_table(categories: &BTreeMap<String, u64>) -> Vec<String> {
    let total: u64 = categories.values().sum();
    let mut rows: Vec<_> = categories.iter().collect();
    rows.sort_by_key(|&(name, &n)| (std::cmp::Reverse(n), name.as_str()));
    let mut lines = vec![format!("{:<28}{:>12}{:>7}", "memory category", "KiB", "%")];
    for (name, &n) in rows {
        let permille = u128::from(n) * 1000 / u128::from(total.max(1));
        let bar = "#".repeat(usize::try_from(permille * u128::from(BAR) / 1000).unwrap_or(0));
        let row = format!(
            "{name:<28}{:>12}{:>7}  {bar}",
            fixed(n, 1024, 1),
            fixed(n.saturating_mul(100), total, 1)
        );
        lines.push(row.trim_end().to_owned());
    }
    lines.push(format!("{:<28}{:>12}", "total", fixed(total, 1024, 1)));
    lines
}

/// The models with the most state, in bytes (the models' shallow size: what their boxes and vectors hold is not in it).
fn model_table(models: &BTreeMap<String, u64>) -> Vec<String> {
    let mut rows: Vec<_> = models.iter().collect();
    rows.sort_by_key(|&(name, &n)| (std::cmp::Reverse(n), name.as_str()));
    let mut lines = vec![format!("{:<28}{:>12}", "model state", "bytes")];
    for &(name, &n) in rows.iter().take(TOP) {
        lines.push(format!("{name:<28}{n:>12}"));
    }
    let rest = rows.get(TOP..).unwrap_or_default();
    if !rest.is_empty() {
        let bytes: u64 = rest.iter().map(|&(_, &n)| n).sum();
        lines.push(format!("{:<28}{bytes:>12}", format!("{} more", rest.len())));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::tests::named;

    fn profile() -> Profile {
        let mut p = Profile::new();
        p.add_memory("guest ram", None, 786_432).unwrap();
        p.add_memory("translated code", None, 1_048_576).unwrap();
        p.add_memory("block cache", None, 262_144).unwrap();
        p.add_memory(MODELS, Some("soc.tim2"), 200).unwrap();
        p.add_memory(MODELS, Some("soc.usart1"), 1_000).unwrap();
        p
    }

    #[test]
    fn categories_are_listed_by_size_with_their_share_and_a_total() {
        let lines = lines(&profile());
        assert_eq!(
            lines[..6],
            [
                "memory category                      KiB      %",
                "translated code                   1024.0   50.0  #########",
                "guest ram                          768.0   37.5  #######",
                "block cache                        256.0   12.5  ##",
                "model state                          1.2    0.1",
                "total                             2049.2",
            ]
        );
    }

    #[test]
    fn models_are_listed_by_state_size() {
        let lines = lines(&profile());
        assert_eq!(
            lines[7..],
            [
                "model state                        bytes",
                "soc.usart1                          1000",
                "soc.tim2                             200",
            ]
        );
    }

    #[test]
    fn only_the_largest_models_are_listed() {
        let mut p = Profile::new();
        for i in 0..20_u64 {
            p.add_memory(MODELS, Some(&format!("m{i:02}")), 100 + i)
                .unwrap();
        }
        let lines = lines(&p);
        // Category header, one category, total, blank, model header, TOP models, the rest.
        assert_eq!(lines.len(), 5 + TOP + 1);
        assert_eq!(lines[5], "m19                                  119");
        assert_eq!(lines[5 + TOP], "5 more                               510");
    }

    #[test]
    fn a_profile_without_a_bytes_column_says_so() {
        let types = vec![crate::profile::SampleType {
            name: "calls".into(),
            unit: "count".into(),
        }];
        assert_eq!(
            lines(&Profile::with_types(types, 0)),
            ["no memory figures recorded"]
        );
    }

    #[test]
    fn a_profile_without_memory_samples_says_so() {
        let mut p = Profile::new();
        p.add(named(&["guest:f", "jit"]), &[1, 1, 1, 0, 0, 0])
            .unwrap();
        assert_eq!(lines(&p), ["no memory figures recorded"]);
        assert_eq!(lines(&Profile::new()), ["no memory figures recorded"]);
    }
}

//! Function symbols of the firmware, which fold guest PCs into functions (profiling.md "Function symbols").

use sim_types::Symbol;

use crate::profile::{Frame, Profile};

/// The prefix of a guest root frame's name.
const GUEST: &str = "guest:";

/// The functions of the firmware by address.
#[derive(Clone, Default, PartialEq, Eq, Debug)]
pub struct Symbols {
    /// `(start, end, name)` by start; starts are unique, ranges do not overlap.
    functions: Vec<(u32, u64, String)>,
}

impl Symbols {
    /// The functions of `symbols`. A symbol covers `addr .. addr + size` (without the Thumb bit); one without size
    /// reaches up to the next symbol. Of several symbols at one address (aliases) the first by name is kept, and a
    /// range that would overlap the next function ends where that starts.
    #[must_use]
    pub fn new(symbols: &[Symbol]) -> Symbols {
        let mut all: Vec<_> = symbols
            .iter()
            .map(|s| (s.addr & !1, s.size, &s.name))
            .collect();
        all.sort_unstable_by(|a, b| (a.0, a.2).cmp(&(b.0, b.2)));
        all.dedup_by_key(|s| s.0);
        let starts: Vec<_> = all.iter().map(|s| u64::from(s.0)).collect();
        let functions = all
            .iter()
            .enumerate()
            .map(|(i, &(start, size, name))| {
                let next = starts
                    .get(i + 1)
                    .copied()
                    .unwrap_or(u64::from(u32::MAX) + 1);
                let end = match size {
                    0 => next,
                    n => next.min(u64::from(start) + u64::from(n)),
                };
                (start, end, name.clone())
            })
            .collect();
        Symbols { functions }
    }

    /// The name of the function containing `pc`.
    #[must_use]
    pub fn function(&self, pc: u64) -> Option<&str> {
        let after = self.functions.partition_point(|f| u64::from(f.0) <= pc);
        let (before, _) = self.functions.split_at(after);
        let (_, end, name) = before.last()?;
        (pc < *end).then_some(name.as_str())
    }

    /// The root frame of a guest PC: `guest:<function>` if a function contains it, else `guest:0x…` (as the
    /// recorder names it); the address stays the PC.
    fn root(&self, pc: u64) -> Frame {
        let name = self.function(pc).map_or_else(
            || format!("{GUEST}{pc:#010x}"),
            |function| format!("{GUEST}{function}"),
        );
        Frame::at(name, pc)
    }
}

impl Profile {
    /// Folds the guest roots at a PC into the functions of `symbols` (profiling.md "Function symbols"): the root frame
    /// is named by the function that contains its address, and the samples of all PCs of a function then share one
    /// root name. A PC outside every function keeps its address as its name. Nothing is lost: the values of stacks
    /// that fold together add up, and the frames keep their addresses (`--by pc`, the pprof locations).
    pub fn fold_symbols(&mut self, symbols: &Symbols) {
        let samples = std::mem::take(&mut self.samples);
        for (mut stack, values) in samples {
            if let Some(Frame {
                name,
                address: Some(pc),
            }) = stack.frames.first()
                && name.starts_with(GUEST)
            {
                stack.frames[0] = symbols.root(*pc);
            }
            self.insert(stack, &values);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::tests::guest;

    fn sym(name: &str, addr: u32, size: u32) -> Symbol {
        Symbol {
            name: name.into(),
            addr,
            size,
        }
    }

    fn table() -> Symbols {
        Symbols::new(&[
            sym("main", 0x0800_0101, 0x20),
            sym("tail", 0x0800_0200, 0),
            sym("alias", 0x0800_0200, 0),
            sym("end", 0x0800_0300, 0x10),
            sym("overlap", 0x0800_0310, 0x1000),
            sym("after", 0x0800_0320, 4),
        ])
    }

    #[test]
    fn a_function_contains_its_sized_range_without_the_thumb_bit() {
        let t = table();
        assert_eq!(t.function(0x0800_0100), Some("main"));
        assert_eq!(t.function(0x0800_011e), Some("main"));
        assert_eq!(
            t.function(0x0800_0120),
            None,
            "past its size, before the next symbol"
        );
        assert_eq!(t.function(0x0800_00ff), None, "before the first symbol");
    }

    #[test]
    fn a_symbol_without_size_reaches_the_next_one_and_aliases_keep_the_first_name() {
        let t = table();
        assert_eq!(t.function(0x0800_0200), Some("alias"));
        assert_eq!(t.function(0x0800_02fe), Some("alias"));
        assert_eq!(t.function(0x0800_0300), Some("end"));
    }

    #[test]
    fn a_range_ends_where_the_next_function_starts_and_the_last_may_reach_the_end() {
        let t = table();
        assert_eq!(t.function(0x0800_0318), Some("overlap"));
        assert_eq!(t.function(0x0800_031f), Some("overlap"));
        assert_eq!(t.function(0x0800_0320), Some("after"));
        assert_eq!(t.function(0x0800_0324), None);
        let last = Symbols::new(&[sym("top", 0xffff_fff0, 0)]);
        assert_eq!(last.function(0xffff_ffff), Some("top"));
        assert_eq!(Symbols::default().function(0), None);
    }

    #[test]
    fn folding_names_the_roots_by_function_keeps_unknown_pcs_and_adds_equal_stacks() {
        let mut p = Profile::new();
        let v = [10, 1, 0, 0, 0, 0];
        for stack in [
            guest("0x08000104", 0x0800_0104, &["jit"]),
            guest("0x08000110", 0x0800_0110, &["jit"]),
            guest("0x08000500", 0x0800_0500, &["jit"]),
        ] {
            p.add(stack, &v).unwrap();
        }
        p.add(
            crate::profile::tests::named(&["guest:(time)", "timers"]),
            &v,
        )
        .unwrap();
        p.fold_symbols(&table());
        let mut roots: Vec<_> = p
            .samples()
            .map(|(s, v)| (s.frames[0].name.clone(), s.frames[0].address, v[0]))
            .collect();
        roots.sort();
        assert_eq!(
            roots,
            [
                ("guest:(time)".to_owned(), None, 10),
                ("guest:0x08000500".to_owned(), Some(0x0800_0500), 10),
                ("guest:main".to_owned(), Some(0x0800_0104), 10),
                ("guest:main".to_owned(), Some(0x0800_0110), 10),
            ]
        );
    }
}

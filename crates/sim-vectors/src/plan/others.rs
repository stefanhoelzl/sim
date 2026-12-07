//! The rows besides the design's: an aligned access's three offsets, the places in IT blocks (1 to 4 instructions left,
//! executed and skipped, a store-exclusive's executed ones also with its monitor open), and for MOV (immediate) T1 each
//! condition with each NZCV and every ITSTATE an IT instruction makes, passed and failed. Their levels are those of the
//! design's rows: of a word the decoder doesn't call UNDEFINED, at an offset one that raises UNALIGNED or accesses memory,
//! and in an IT block one that has an effect, so that a skipped one shows. An encoding with an UNDEFINED word has it last in
//! a block, where it raises UNDEFINSTR, and skipped, where it raises nothing [DDI0553 rB.z §C1.3.3 p.463 RPCJZ, §C1.2.6 p.458 RCRWM].

use sim::desc::Isa as _;
use sim_isa_armv8m::Armv8m;

use super::{Column, Monitor, Plan, Row};
use crate::cases::{Left, Position, condition_passed};
use crate::format::XPSR_T;

/// The word a row asks for.
#[derive(Clone, Copy, Debug)]
pub(super) enum Word {
    /// One that isn't UNDEFINED and has an effect.
    Effect,
    /// One that isn't UNDEFINED, of a base that can hold this offset (not SP or the pc).
    Offset(u32),
    /// An UNDEFINED one.
    Undefined,
}

impl Plan {
    /// The other rows, in this order: the offsets, the IT blocks, the conditions.
    pub(crate) fn others(&self) -> Vec<Row> {
        let mut out: Vec<Row> = Vec::new();
        if self.must_align() {
            for offset in 1..4 {
                let name = format!("unaligned{offset}");
                out.extend(self.other(&name, out.len(), Position::Outside, Word::Offset(offset)));
            }
        }
        for left in Left::ALL {
            for (name, executes, open) in self.places() {
                let name = format!("it-{name}-{}", left.count());
                let row = self.other(&name, out.len(), Position::Left(left), Word::Effect);
                out.extend(row.map(|row| Row {
                    executes,
                    levels: self.opened(row.levels.clone(), open),
                    ..row
                }));
            }
        }
        for (name, executes) in [("run", true), ("skip", false)] {
            let name = format!("it-undefined-{name}-1");
            let row = self.other(&name, out.len(), Position::Left(Left::One), Word::Undefined);
            out.extend(row.map(|row| Row { executes, ..row }));
        }
        if self.hint.conditions {
            out.extend(self.conditions());
        }
        out
    }

    /// The rows of a place in an IT block: their name, whether they execute, and whether a store-exclusive's monitor is open.
    fn places(&self) -> Vec<(&'static str, bool, bool)> {
        let mut out = vec![("run", true, false), ("skip", false, false)];
        if matches!(self.summary.monitor, Monitor::Store { .. }) {
            out.push(("open", true, true));
        }
        out
    }

    /// `levels` with the monitor open, where `open` says.
    fn opened(&self, mut levels: Vec<usize>, open: bool) -> Vec<usize> {
        let monitor = self.columns.iter().position(|&c| c == Column::Monitor);
        if let Some(c) = monitor.filter(|_| open) {
            levels[c] = 0;
        }
        levels
    }

    /// Its place among the encodings of the tables, in their order.
    pub(super) fn place(&self) -> usize {
        let (i, e) = self.at;
        let before = Armv8m::INSTRUCTIONS[..i].iter();
        before.map(|entry| entry.encodings().len()).sum::<usize>() + e
    }

    /// The row `name` at `position`, the `k`-th of the other rows: of the first combination, from the row's number on,
    /// whose word stands there and is the one `word` asks for.
    pub(super) fn other(
        &self,
        name: &str,
        k: usize,
        position: Position,
        word: Word,
    ) -> Option<Row> {
        let offset = if let Word::Offset(offset) = word {
            offset
        } else {
            0
        };
        let pins = vec![None; self.counts.len()];
        let row = self.chosen_row((name, k), &pins, position, |row| {
            let row = Row {
                offset,
                ..row.clone()
            };
            self.asked(&row, word)
        });
        row.map(|row| Row { offset, ..row })
    }

    /// Whether the word of `row` stands at its place and is the one `word` asks for.
    fn asked(&self, row: &Row, word: Word) -> bool {
        self.case(row)
            .is_some_and(|prepared| self.asks(row, &prepared.case, word))
    }

    /// Whether the case `case` of `row` is of the word `word` asks for.
    fn asks(&self, row: &Row, case: &crate::cases::Case, word: Word) -> bool {
        let f = self.fields_of(case.insn.word());
        let base = self.role_registers(f)[0].is_some_and(|n| !matches!(n, 13 | 15));
        let undefined = self.undefined(f);
        match word {
            Word::Undefined => undefined,
            // An access that isn't UNDEFINED is the one that must be aligned.
            Word::Offset(_) => !undefined && base,
            Word::Effect => !undefined && self.without_effect(&row.levels, f).is_none(),
        }
    }

    /// The rows of each condition with each NZCV, last in a block, and of every ITSTATE an IT instruction makes,
    /// with flags that pass and with flags that fail it.
    fn conditions(&self) -> Vec<Row> {
        let mut states = Vec::new();
        for cond in 0..15u32 {
            states.extend((0..16).map(|nzcv| (cond << 4 | 8, nzcv, Left::One)));
            let lows = lows().filter(|&(low, _)| cond < 14 || low == 8);
            let both = lows.flat_map(|(low, left)| {
                [false, true].map(|passes| (cond << 4 | low, left, passes))
            });
            states.extend(both.filter_map(|(it, left, passes)| {
                let holds = |nzcv: &u32| condition_passed(xpsr_it(it) | nzcv << 28) == passes;
                (0..16).find(holds).map(|nzcv| (it, nzcv, left))
            }));
        }
        states.sort_unstable();
        states.dedup();
        states
            .into_iter()
            .enumerate()
            .filter_map(|(k, (it, nzcv, left))| {
                let xpsr = xpsr_it(it) | nzcv << 28 | XPSR_T;
                let row = self.other(
                    &format!("it{it:02x}-{nzcv:x}"),
                    k,
                    Position::Left(left),
                    Word::Effect,
                )?;
                Some(Row {
                    executes: condition_passed(xpsr),
                    xpsr: Some(xpsr),
                    ..row
                })
            })
            .collect()
    }
}

/// The low four bits of every ITSTATE an IT instruction makes, each with the instructions it leaves: each mark with every
/// pattern of the later instructions.
fn lows() -> impl Iterator<Item = (u32, Left)> {
    Left::ALL.into_iter().flat_map(|left| {
        let mark = u32::from(left.mark());
        (0..8 / mark).map(move |p| ((p * 2 * mark) | mark, left))
    })
}

/// The xPSR bits of ITSTATE `it`: IT\[1:0\] at 26:25, IT\[7:2\] at 15:10.
pub(super) const fn xpsr_it(it: u32) -> u32 {
    (it & 0b11) << 25 | (it >> 2) << 10
}

//! The rows besides the design's: an aligned access's three offsets, the places in IT blocks (1 to 4 instructions left,
//! executed and skipped, a store-exclusive's executed ones also with its monitor open), and for MOV (immediate) T1 each
//! condition with each NZCV and every ITSTATE an IT instruction makes, passed and failed. Their levels are those of the
//! design's rows: of a word that isn't UNDEFINED, at an offset one that raises UNALIGNED or accesses memory, and in an IT
//! block one that has an effect, so that a skipped one shows. An encoding with an UNDEFINED word has it last in a block, where
//! it raises UNDEFINSTR, and skipped, where it raises nothing [DDI0553 rB.z §C1.3.3 p.463 RPCJZ, §C1.2.6 p.458 RCRWM].

use super::{Column, Plan, Row, must_align};
use crate::cases::{Position, condition_passed};
use crate::format::{Exception, XPSR_T};
use crate::rules::{Fields, Monitor, RULES};

/// The encoding whose rows hold every condition and ITSTATE.
const CONDITIONS: (&str, &str) = ("MOV (immediate)", "T1");

/// The word a row asks for.
#[derive(Clone, Copy, Debug)]
enum Word {
    /// One that isn't UNDEFINED and has an effect.
    Effect,
    /// One that isn't UNDEFINED, of a base that can hold this offset (not SP or the pc).
    Offset(u32),
    /// An UNDEFINED one.
    Undefined,
}

impl Plan<'_> {
    /// The other rows, in this order: the offsets, the IT blocks, the conditions.
    pub(crate) fn others(&self) -> Vec<Row> {
        let mut out: Vec<Row> = Vec::new();
        if must_align(self.rule) {
            for offset in 1..4 {
                let name = format!("unaligned{offset}");
                out.extend(self.other(&name, out.len(), Position::Outside, Word::Offset(offset)));
            }
        }
        for left in 1..=4 {
            for (name, executes, open) in self.places() {
                let name = format!("it-{name}-{left}");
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
            let row = self.other(&name, out.len(), Position::Left(1), Word::Undefined);
            out.extend(row.map(|row| Row { executes, ..row }));
        }
        if (self.rule.instruction, self.rule.encoding) == CONDITIONS {
            out.extend(self.conditions());
        }
        out
    }

    /// The rows of a place in an IT block: their name, whether they execute, and whether a store-exclusive's monitor is open.
    fn places(&self) -> Vec<(&'static str, bool, bool)> {
        let mut out = vec![("run", true, false), ("skip", false, false)];
        if matches!(self.rule.roles.monitor, Monitor::Store { .. }) {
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

    /// Whether the word of `f` is a load or store of P 0 and W 0 of the P, U, W forms: UNDEFINED, or for the dual ones another
    /// encoding's [DDI0553 rB.z §C2.4.78, §C2.4.85, §C2.4.224, "if P == '0' && W == '0'"].
    pub(super) fn unindexed(&self, f: Fields) -> bool {
        let has = |c: char| self.fields.iter().any(|field| field.0 == c);
        "PUW".chars().all(has) && f.get('P') == 0 && f.get('W') == 0
    }

    /// Its place among the encodings of the rules.
    pub(super) fn place(&self) -> usize {
        let this = |r: &&crate::rules::Rule| {
            (r.instruction, r.encoding) == (self.rule.instruction, self.rule.encoding)
        };
        let before = RULES.iter().take_while(|r| !this(r));
        before.count()
    }

    /// The row `name` at `position`, the `k`-th of the other rows: of the first combination, from the row's number on,
    /// whose word stands there and is the one `word` asks for.
    fn other(&self, name: &str, k: usize, position: Position, word: Word) -> Option<Row> {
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
        self.case(row, 0)
            .is_some_and(|prepared| self.asks(row, &prepared.case, word))
    }

    /// Whether the case `case` of `row` is of the word `word` asks for.
    fn asks(&self, row: &Row, case: &crate::cases::Case, word: Word) -> bool {
        let f = self.rule.fields_of(case.insn.word());
        // CLREX names no base.
        let named = self.fields.iter().any(|field| field.0 == 'n');
        let base = named && !matches!(f.get('n'), 13 | 15);
        let ruling = self.rule.ruling(case.insn.word(), &case.state);
        let undefined = ruling.is_some_and(|r| r.exception() == Some(&Exception::UndefInstr))
            || self.unindexed(f);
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
            states.extend((0..16).map(|nzcv| (cond << 4 | 8, nzcv)));
            let lows = (1..16u32).filter(|&low| cond < 14 || low == 8);
            states.extend(
                lows.flat_map(|low| [(cond << 4 | low, false), (cond << 4 | low, true)])
                    .filter_map(|(it, passes)| {
                        let holds =
                            |nzcv: &u32| condition_passed(xpsr_it(it) | nzcv << 28) == passes;
                        (0..16).find(holds).map(|nzcv| (it, nzcv))
                    }),
            );
        }
        states.sort_unstable();
        states.dedup();
        states
            .into_iter()
            .enumerate()
            .filter_map(|(k, (it, nzcv))| {
                let left = 4 - u8::try_from(it.trailing_zeros()).unwrap_or(0);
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

/// The xPSR bits of ITSTATE `it`: IT\[1:0\] at 26:25, IT\[7:2\] at 15:10.
pub(super) const fn xpsr_it(it: u32) -> u32 {
    (it & 0b11) << 25 | (it >> 2) << 10
}

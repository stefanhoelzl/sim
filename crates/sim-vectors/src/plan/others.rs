//! The rows besides the design's: an aligned access's three offsets, four places in IT blocks (executed and skipped,
//! last and not last), and for MOV (immediate) T1 each condition with each NZCV and every ITSTATE an IT instruction
//! makes, passed and failed.

use super::{Plan, Row, TRIES, count, must_align};
use crate::cases::{Position, condition_passed};
use crate::format::XPSR_T;
use crate::rng::{Rng, hash};
use crate::rules::Fields;

/// The encoding whose rows hold every condition and ITSTATE.
const CONDITIONS: (&str, &str) = ("MOV (immediate)", "T1");

impl Plan<'_> {
    /// The other rows, in this order: the offsets, the IT blocks, the conditions.
    pub(crate) fn others(&self) -> Vec<Row> {
        let mut out = Vec::new();
        if must_align(self.rule) {
            for offset in 1..4 {
                out.extend(self.other(
                    &format!("unaligned{offset}"),
                    Position::Outside,
                    true,
                    offset,
                ));
            }
        }
        let inner =
            Position::Left(2 + u8::try_from(rng_of(&self.key(), "it").below(3)).unwrap_or(0));
        for (name, position, executes) in [
            ("it-run-last", Position::Left(1), true),
            ("it-skip-last", Position::Left(1), false),
            ("it-run-inner", inner, true),
            ("it-skip-inner", inner, false),
        ] {
            out.extend(self.other(name, position, executes, 0));
        }
        if (self.rule.instruction, self.rule.encoding) == CONDITIONS {
            out.extend(self.conditions());
        }
        out
    }

    /// The row `name` at `position`, its levels from its name's hash, of a word that stands there; with an offset,
    /// of a base that can hold it (not SP or the pc).
    fn other(&self, name: &str, position: Position, executes: bool, offset: u32) -> Option<Row> {
        let mut rng = rng_of(&self.key(), name);
        (0..TRIES).find_map(|_| {
            let levels = self
                .counts
                .iter()
                .map(|&n| rng.below(count(n)) as usize)
                .collect();
            let row = Row {
                name: name.into(),
                levels,
                position,
                executes,
                offset,
                xpsr: None,
            };
            let insn = self.word(&row)?;
            let n = Fields::new(insn.word(), self.rule.pattern).get('n');
            let base = self.rule.roles.base.is_some() && n != 13 && n != 15;
            (offset == 0 || base).then_some(row)
        })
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
            .filter_map(|(it, nzcv)| {
                let left = 4 - u8::try_from(it.trailing_zeros()).unwrap_or(0);
                let xpsr = xpsr_it(it) | nzcv << 28 | XPSR_T;
                let row = self.other(
                    &format!("it{it:02x}-{nzcv:x}"),
                    Position::Left(left),
                    condition_passed(xpsr),
                    0,
                )?;
                Some(Row {
                    xpsr: Some(xpsr),
                    ..row
                })
            })
            .collect()
    }
}

/// The random numbers of the row `name` of the encoding `key`.
fn rng_of(key: &str, name: &str) -> Rng {
    Rng::new(hash(&format!("{key} {name}")))
}

/// The xPSR bits of ITSTATE `it`: IT\[1:0\] at 26:25, IT\[7:2\] at 15:10.
pub(super) const fn xpsr_it(it: u32) -> u32 {
    (it & 0b11) << 25 | (it >> 2) << 10
}

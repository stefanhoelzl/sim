//! The answer to a register request ([`Response`]); the request itself is the unified memory access's
//! [`sim_types::mem::Request`], in the coordinates of the register window that answers it (memory-access.md
//! "Concepts"). The read methods of an instance answer from their memos ([`ReadMemos`]).

use sim_types::{Instant, track};

use crate::BusError;
use crate::model::Effects;
use crate::regs::methods::FieldBits;
use crate::time::{Anchored, Counter, Now, Timeline};
use crate::track::{MemoId, Memos};

/// The formula slots of an instance's formula views, the views that return an `Anchored<Counter>` (timelines.md
/// "Read methods that return timelines"): one per formula view, sized at build, the counter its red memo last
/// computed in its register (`None`: none yet, or emptied with every memo).
pub(crate) type Formulas = [Option<Formula>];

/// The counter of a formula view in its register, its shape chosen once, when its memo computes it, so a read
/// branches on nothing it didn't before: the slot's own test of its variant picks the shape.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Formula {
    /// The register's value is the count: a method of all the readable bits, or a count that never leaves its
    /// field, from bit 0, beside no other bits.
    Whole(Anchored<Counter>),
    /// The count in the field `(mask, lsb)`, beside the bits outside it of the readable stored word `word`.
    Placed {
        /// The view's counter.
        counter: Anchored<Counter>,
        /// The field `(mask, lsb)`.
        field: (u32, u32),
        /// The readable stored word.
        word: u32,
    },
}

impl Formula {
    /// The formula of the counter `counter` of a view of the field `field` (`(mask, lsb)`, `None` for all the
    /// readable bits) of a register whose readable stored word is `word`.
    pub(crate) fn of(counter: Anchored<Counter>, field: Option<(u32, u32)>, word: u32) -> Self {
        match field {
            Some((mask, lsb)) if lsb != 0 || word & !mask != 0 || !counter.fits(mask) => {
                Self::Placed {
                    counter,
                    field: (mask, lsb),
                    word,
                }
            }
            _ => Self::Whole(counter),
        }
    }

    /// The view's counter.
    const fn counter(&self) -> &Anchored<Counter> {
        match self {
            Self::Whole(counter) | Self::Placed { counter, .. } => counter,
        }
    }

    /// The register's value with the count `count`: the count, or the count merged into the stored word in its
    /// field, as the view's merge does.
    const fn value(&self, count: u32) -> u32 {
        match *self {
            Self::Whole(_) => count,
            Self::Placed {
                field: (mask, lsb),
                word,
                ..
            } => crate::regs::methods::merge(word, mask, lsb, count),
        }
    }

    /// The register's value as a formula of the instant from `from` on ([`Anchored::formula`]): the counter's
    /// record, placed in its field beside the word's other bits for a placed formula.
    pub(crate) fn formula(&self, from: Instant) -> Option<sim_types::image::FormulaRecord> {
        let record = self.counter().formula(from)?;
        Some(match *self {
            Self::Whole(_) => record,
            Self::Placed { field, word, .. } => record.in_field(field, word),
        })
    }
}

/// The answer to a [`sim_types::mem::Request`]: the bus word of a load (0 for a store), or the bus error.
pub type Response = Result<u32, BusError>;

/// The memos of the views and read actions of one instance, lent to one register read ([`crate::MappedMemory::read`]).
///
/// A memo is per register (by register index). A green memo answers without calling the view or read action. A red
/// one calls it in a frame of the instance's operation and keeps the result: a view's always, a read action's only
/// if it wrote no cell. Off (outside an instance, and for a read a view or read action makes of its own model),
/// every read calls it.
#[derive(Debug)]
pub struct ReadMemos<'a>(Option<MethodMemos<'a>>);

/// The answer of a register's read dispatch: its view's or read action's response, `None` for a register without one.
pub(crate) type MethodAnswer = Option<Response>;

/// The memos of an instance's views and read actions: the memo of register index `i` is `base + i`; the formula
/// slots of its formula views.
#[derive(Debug)]
struct MethodMemos<'a> {
    memos: Memos<'a, MethodAnswer>,
    base: usize,
    formulas: &'a mut Formulas,
}

impl<'a> ReadMemos<'a> {
    /// No memo: every read calls its view or read action.
    #[must_use]
    pub const fn off() -> Self {
        Self(None)
    }

    /// The memos `memos` of an instance, the view or read action of register index `i` being memo `base + i`, with the
    /// instance's formula slots.
    pub(crate) const fn of(
        memos: Memos<'a, MethodAnswer>,
        base: usize,
        formulas: &'a mut Formulas,
    ) -> Self {
        Self(Some(MethodMemos {
            memos,
            base,
            formulas,
        }))
    }

    /// The value of the formula view of register index `index` with formula slot `slot` (timelines.md "Read methods
    /// that return timelines"): while its memo is green, the stored formula's value at the read's instant, with no
    /// model call; else the formula `method` gives, computed in the memo's frame (green until a cell it read changes)
    /// and stored in the slot. The counter's next change goes to an enclosing frame as its expiry. Off: the formula
    /// `method` gives at the recorder's instant.
    pub(crate) fn formula(
        &mut self,
        (index, slot): (usize, usize),
        method: impl FnOnce() -> Option<Formula>,
    ) -> MethodAnswer {
        let Some(h) = &mut self.0 else {
            return method().map(|f| Ok(f.value(Now::default().value(f.counter()))));
        };
        let (id, now) = (MemoId::new(h.base + index), h.memos.now());
        match &h.formulas[slot] {
            Some(Formula::Whole(counter)) if !h.memos.is_red(id) => {
                h.memos.used_green(id);
                return Some(Ok(read_at(counter, now)));
            }
            Some(f @ Formula::Placed { .. }) if !h.memos.is_red(id) => {
                h.memos.used_green(id);
                return Some(Ok(f.value(read_at(f.counter(), now))));
            }
            _ => {}
        }
        let formula = h.memos.recompute(id, method);
        h.formulas[slot] = formula;
        formula.map(|f| Ok(f.value(read_at(f.counter(), now))))
    }

    /// The value of the view of register index `index`: the memo's while it is green, else `method`'s, in a frame of
    /// its own (a view writes nothing), so the read stays pure.
    #[expect(
        clippy::inline_always,
        reason = "p1_uart_tx callgrind, gate profile: inlined into the register table's shared read only when both are \
                  always inlined (16 984 045 Ir/iter with `#[inline]`, 16 504 317 always inlined)"
    )]
    #[inline(always)]
    pub(crate) fn shared(
        &mut self,
        index: usize,
        method: impl FnOnce() -> MethodAnswer,
    ) -> MethodAnswer {
        let Some(h) = &mut self.0 else {
            return method();
        };
        let id = MemoId::new(h.base + index);
        if h.memos.direct_use(id) {
            return method();
        }
        if let Some(value) = h.memos.use_green(id) {
            return value;
        }
        h.memos.evaluate(id, method)
    }

    /// The value of the view of register `index` that takes `fx` to warn (a warning changes nothing in the model),
    /// with the reader's effects `fx`, for a read of the byte lanes `lanes` (register position): while its memo is
    /// green, the memo's value, and the warnings its evaluation raised are reported again, in order; else `method`'s
    /// in a frame of its own, and the warnings it raises are kept with the memo. Each warning is kept with the
    /// register bits of the read method that raised it ([`FieldBits`]), and only those whose bits meet `lanes` are
    /// reported.
    #[inline]
    pub(crate) fn warning_view(
        &mut self,
        (index, lanes, fx): (usize, u32, &mut Effects<'_>),
        method: impl FnOnce(&mut Effects<'_>, &mut FieldBits<'_>) -> MethodAnswer,
    ) -> MethodAnswer {
        let Some(h) = &mut self.0 else {
            let (mark, bits) = (fx.mark(), &mut Vec::new());
            let value = FieldBits::raise(bits, fx, method);
            fx.keep_lanes(mark, bits, lanes);
            return value;
        };
        let id = MemoId::new(h.base + index);
        let direct = h.memos.direct_use(id);
        if !direct && let Some(value) = h.memos.use_green(id) {
            fx.replay(h.memos.warnings(id), lanes);
            return value;
        }
        h.evaluate_view((id, direct), (lanes, fx), method)
    }

    /// The value of the read action of register index `index` (the `#[model]` form's `&mut self` read method), with
    /// the reader's effects `fx`, in the instance's open operation: while its memo is green, the memo's value, and
    /// the warnings its evaluation raised are reported again, in order; else `method`'s, kept if it wrote nothing, and
    /// the warnings it raises are kept with the memo (a warning changes nothing in the model,
    /// so it keeps the read's memo, and a memoized read warns on every access). A read action runs its read methods
    /// whatever the lanes, so each of its warnings is reported at every read.
    pub(crate) fn action(
        &mut self,
        (index, fx): (usize, &mut Effects<'_>),
        method: impl FnOnce(&mut Effects<'_>) -> MethodAnswer,
    ) -> MethodAnswer {
        let Some(h) = &mut self.0 else {
            return method(fx);
        };
        let id = MemoId::new(h.base + index);
        if h.memos.direct_use(id) {
            return method(fx);
        }
        if let Some(value) = h.memos.use_green(id) {
            fx.replay(h.memos.warnings(id), u32::MAX);
            return value;
        }
        let mark = fx.mark();
        let value = h.memos.evaluate(id, || method(fx));
        h.memos.with_view_bits(|memos, raised| {
            raised.clear();
            raised.extend(fx.since(mark).iter().map(|&w| (w, u32::MAX)));
            memos.keep_warnings(id, raised);
        });
        value
    }

    /// The green memo of the read action of register index `index`, if any, unless its evaluation warned: then the
    /// read is pure, and a use the memo answered ([`Memos::use_green`]). A memo with warnings answers only a read
    /// with the reader's effects ([`ReadMemos::action`]), which reports them again.
    pub(crate) fn green(&mut self, index: usize) -> Option<MethodAnswer> {
        let h = self.0.as_mut()?;
        let id = MemoId::new(h.base + index);
        if !h.memos.warnings(id).is_empty() {
            return None;
        }
        h.memos.use_green(id)
    }
}

impl MethodMemos<'_> {
    /// The answer of the warning view `id` whose memo answers none ([`ReadMemos::warning_view`]): `method`'s, its
    /// warnings to `fx` where their bits meet `lanes`; kept with the memo unless it's `direct` (a plain call).
    fn evaluate_view(
        &mut self,
        (id, direct): (MemoId, bool),
        (lanes, fx): (u32, &mut Effects<'_>),
        method: impl FnOnce(&mut Effects<'_>, &mut FieldBits<'_>) -> MethodAnswer,
    ) -> MethodAnswer {
        let mark = fx.mark();
        self.memos.with_view_bits(|memos, raised| {
            let value = if direct {
                FieldBits::raise(raised, fx, method)
            } else {
                let value = memos.evaluate(id, || FieldBits::raise(raised, fx, method));
                memos.keep_warnings(id, raised);
                value
            };
            fx.keep_lanes(mark, raised, lanes);
            value
        })
    }
}

/// A formula's answer at `now`: the counter's value, and its next change as the expiry of an enclosing frame. It
/// reads the counter where it is held, without a copy.
fn read_at(counter: &Anchored<Counter>, now: Instant) -> u32 {
    track::expire_with(|| counter.next_change(now));
    counter.value_at(now)
}

#[cfg(test)]
#[path = "request_tests.rs"]
mod tests;

//! The limit column of an encoding whose words write a stack pointer (specs/architecture/isa-vectors.md, "The stack
//! limits"): its levels, each with each of SPSEL's levels, in rows of their own, and the new SP each row's word writes.
//!
//! The levels, of the stack the word writes (`LookUpSPLim` [DDI0553 rB.z §E2.1.278 p.2036], by SPSEL, or MSR's
//! register), multiples of 8 [§D1.2.177 p.1757], against SP before (`old`) and the value written (`new`), compared raw as
//! `ViolatesSPLim` does [§E2.1.432]: 0, the reset value, which every other row has; the multiple of 8 at or below `new`,
//! which passes, as the stack may reach the limit [§B3.21 p.115]; the next above `new`, which faults; the next above
//! `old` where it is at or below `new`, which only an increment has (capture-queue item 23, a writeback's check against
//! the final value or min(old, new)); the next above both, a limit raised above SP [§B3.21 p.116]. The other stack's
//! limit is the multiple of 8 just above its pointer, so that a check of the wrong stack faults.
//!
//! ```text
//!  design rows ──► those whose word writes a stack and has an effect ──► per target stack of MSR, per level and
//!                                                                     │   stack: the first that moves SP and holds it
//!                                                                     └──► none: a never, with its reason
//! ```
//!
//! The new SP is computed from the row's fields, its values, and its memory: an immediate's add or subtract, a
//! register's with its shift, a list's count and a writeback's offset (the access's offset), a load's word from the
//! pattern; MSR's register; each with its low two bits clear, as `_SP` writes it [DDI0553 rB.z §B3.8 p.79, §E2.1.12 p.1931].

use sim::desc::Field as _;
use sim_arch_armv8m::facts::{Access, Base, Facts, Offset, SpSource};
use sim_arch_armv8m::fields::{FieldKind, ModImm};

use super::case::select;
use super::typed::Fields;
use super::{Plan, Prepared, Row};
use crate::format::{Insn, Pattern, SPSEL, State};

/// The names of the levels, the first the reset value 0, which the design's rows hold.
pub(crate) const LEVELS: [&str; 5] = ["reset", "at", "above", "between", "both"];

/// The names of SPSEL's levels: MSP, PSP, and PSP with MSP the same.
pub(crate) const STACK_NAMES: [&str; 3] = ["msp", "psp", "same"];

/// The stacks MSR writes, each with the suffix of its rows' names: MSP's rows named as every other encoding's, PSP's
/// `-to-psp` after them.
const MSR_TARGETS: [(Option<Stack>, &str); 2] =
    [(Some(Stack::Main), ""), (Some(Stack::Process), "-to-psp")];

/// Why a level's limit wraps past 2^32.
const WRAPS: &str = "the limit wraps past 2^32";

/// A stack pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stack {
    /// MSP, whose limit is MSPLIM.
    Main,
    /// PSP, whose limit is PSPLIM.
    Process,
}

/// The stack pointer a word writes, and where the value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Target {
    /// The one SPSEL selects: a write of SP as a destination, or a writeback of SP as a base.
    Selected(Source),
    /// MSR's register, with Rn's value.
    Register(Stack),
}

/// Where the value a word writes to the stack pointer SPSEL selects comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    /// A load's word, from its access's address.
    Load(Access),
    /// This register, shifted, moved or added to or subtracted from SP.
    Register(u32),
    /// The word's immediate added to or subtracted from SP.
    Immediate,
    /// The writeback's offset added to SP.
    Writeback(i32),
}

/// What a row's word writes to a stack pointer: the stack, its value before, and the value written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Written {
    /// The stack.
    pub(crate) stack: Stack,
    /// Its pointer before.
    pub(crate) old: u32,
    /// The value written.
    pub(crate) new: u32,
}

/// The limit column's rows of an encoding, and the levels with a stack no row holds, each with its reason.
#[derive(Debug, Default)]
pub(crate) struct Limits {
    /// The rows, each a design row's word at a level and with a stack, named `limit-<level>-<stack>`, with its case;
    /// by level, then stack; of MSR, those to MSP, then those to PSP, named `limit-<level>-<stack>-to-psp`.
    pub(crate) rows: Vec<(Row, Prepared)>,
    /// The name of each row no design row's word can hold, and why.
    pub(crate) left: Vec<(String, &'static str)>,
}

impl Plan {
    /// The limit column's rows of the design's `rows`: for each level but the reset value and each of SPSEL's levels,
    /// the first row whose word stands, writes a stack, has an effect, moves SP (a decrement by 8 at least), and holds
    /// the level, of MSR once for each stack it writes, MSP and PSP; empty where no word writes a stack.
    pub(crate) fn limits(&self, rows: &[Row]) -> Limits {
        let mut out = Limits::default();
        if !self.summary.stack {
            return out;
        }
        let candidates: Vec<(&Row, Target)> = rows
            .iter()
            .filter_map(|r| self.writes_with_effect(r).map(|t| (r, t)))
            .collect();
        let targets: &[(Option<Stack>, &str)] = if self.is_msr() {
            &MSR_TARGETS
        } else {
            &[(None, "")]
        };
        for &(target, suffix) in targets {
            let of_target: Vec<(&Row, Target)> = candidates
                .iter()
                .copied()
                .filter(|&(_, t)| target.is_none_or(|s| t == Target::Register(s)))
                .collect();
            self.levels(&of_target, suffix, &mut out);
        }
        out
    }

    /// Adds to `out` the rows of `candidates`, each of one target stack, for each level but the reset value and each of
    /// SPSEL's levels, named `limit-<level>-<stack>` and `suffix`; else the name with why none holds it.
    fn levels(&self, candidates: &[(&Row, Target)], suffix: &str, out: &mut Limits) {
        for (level, l) in LEVELS.iter().enumerate().skip(1) {
            for (stack, s) in STACK_NAMES.iter().enumerate() {
                let name = format!("limit-{l}-{s}{suffix}");
                match self.first_holding(candidates, (level, stack), &name) {
                    Ok(row) => out.rows.push(row),
                    Err(why) => out.left.push((name, why)),
                }
            }
        }
    }

    /// The first of `candidates` at `level` with SPSEL's level `stack`, named `name`; else why the last can't hold it.
    fn first_holding(
        &self,
        candidates: &[(&Row, Target)],
        (level, stack): (usize, usize),
        name: &str,
    ) -> Result<(Row, Prepared), &'static str> {
        let mut why = "no row whose word writes a stack and has an effect";
        for &(base, target) in candidates {
            match self.limited((base, target), (level, stack), name) {
                Ok(row) => return Ok(row),
                Err(reason) => why = reason,
            }
        }
        Err(why)
    }

    /// The stack pointer the word of `row` writes, where it stands and has an effect.
    fn writes_with_effect(&self, row: &Row) -> Option<Target> {
        let f = self.fields_of(row.word.word());
        let stands = self.word(row).is_some() && self.without_effect(&row.levels, f).is_none();
        let target = self.facts(f).and_then(|facts| self.writes_stack(f, &facts));
        target.filter(|_| stands)
    }

    /// The row `base`, whose word writes `target`, at `level` with SPSEL's level `stack`, named `name`; the reason where
    /// it can't hold it.
    fn limited(
        &self,
        (base, target): (&Row, Target),
        (level, stack): (usize, usize),
        name: &str,
    ) -> Result<(Row, Prepared), &'static str> {
        let row = Row {
            name: name.into(),
            ..base.clone()
        };
        let mut prepared = self.prepare(&row);
        let state = &mut prepared.case.state;
        select(state, stack);
        let pattern = Pattern {
            memory: prepared.memory,
            sp: prepared.loads_sp,
        };
        let f = self.fields_of(prepared.case.insn.word());
        let written = self.written_by(f, target, state, pattern);
        // A row tells a check of the value written from one of SP before only where it moves SP, and a decrement by 8
        // at least, so that the level above the value written lies at or below SP.
        if written.new <= written.old && written.old - written.new < 8 {
            return Err("the value written is SP, or less than 8 below it");
        }
        let limit = limit(level, written)?;
        let (own, other, other_sp) = match written.stack {
            Stack::Main => (&mut state.msplim, &mut state.psplim, state.psp),
            Stack::Process => (&mut state.psplim, &mut state.msplim, state.msp),
        };
        *own = limit;
        *other = (other_sp & !7).wrapping_add(8);
        Ok((row, prepared))
    }

    /// What the word `insn` writes to a stack pointer from `s` with the memory `pattern`; none where it writes none.
    #[cfg(test)]
    pub(crate) fn written(&self, insn: Insn, s: &State, pattern: Pattern) -> Option<Written> {
        let f = self.fields_of(insn.word());
        let target = self.facts(f).and_then(|facts| self.writes_stack(f, &facts));
        target.map(|target| self.written_by(f, target, s, pattern))
    }

    /// What the word of `f`, which writes `target`, writes from `s` with the memory `pattern`: the stack, its pointer
    /// before, and the value written, its bits 1:0 0 as `_SP` writes it [DDI0553 rB.z §B3.8 p.79, §E2.1.12 p.1931].
    fn written_by(&self, f: Fields, target: Target, s: &State, pattern: Pattern) -> Written {
        let stack = match target {
            Target::Selected(_) if s.control & SPSEL != 0 => Stack::Process,
            Target::Selected(_) => Stack::Main,
            Target::Register(stack) => stack,
        };
        let old = match stack {
            Stack::Main => s.msp,
            Stack::Process => s.psp,
        };
        let new = self.new_value(f, target, s, pattern) & !3;
        Written { stack, old, new }
    }

    /// The value the word of `f` writes to `target` from `s` with the memory `pattern`, before `_SP` clears its low two
    /// bits: MSR's register; a load's word; a register's, shifted, moved or added to or subtracted from SP; an
    /// immediate added to or subtracted from SP; a writeback's offset added to SP.
    fn new_value(&self, f: Fields, target: Target, s: &State, pattern: Pattern) -> u32 {
        let Target::Selected(source) = target else {
            return s.regs[f.get("Rn") as usize];
        };
        let sp = s.regs[13];
        let first = if self.fields.iter().any(|x| x.name == "Rn") {
            s.regs[f.get("Rn") as usize]
        } else {
            sp
        };
        match source {
            Source::Load(a) => loaded(self.insn(f.word()), s.regs[15], pattern, address(a, s)),
            // A register source that writes SP stands only with LSL 0 to 3 [DDI0553 rB.z §C2.4.4 p.534]: its amount is
            // the shift's, 0 where the encoding has none.
            Source::Register(rm) => {
                let second = s.regs[rm as usize] << f.of_kind(FieldKind::ShiftAmount);
                self.operation(first, second)
            }
            Source::Immediate => self.operation(first, self.immediate(f)),
            Source::Writeback(i) => sp.wrapping_add_signed(i),
        }
    }

    /// `first` and `second` by the instruction's operation: a SUB's difference, a MOV's `second`, else the sum.
    fn operation(&self, first: u32, second: u32) -> u32 {
        if self.instruction.starts_with("SUB") {
            first.wrapping_sub(second)
        } else if self.instruction.starts_with("MOV") {
            second
        } else {
            first.wrapping_add(second)
        }
    }

    /// The immediate of the word of `f`: a modified immediate's expansion, or the plain immediate, times 4 in a 16-bit
    /// encoding of SP (`imm7:'00'`, `imm8:'00'` [DDI0553 rB.z §C2.4.3 p.532, §C2.4.237 p.937]).
    fn immediate(&self, f: Fields) -> u32 {
        if self.fields.iter().any(|x| x.kind == FieldKind::ModImm) {
            #[expect(
                clippy::expect_used,
                reason = "invariant-not-enforced: standing-modimm-expands a standing word's modified immediate expands"
            )]
            return ModImm::from_bits(f.of_kind(FieldKind::ModImm))
                .expand()
                .expect("a standing word's modified immediate expands");
        }
        let narrow = self.fixed.0 == 16;
        f.of_kind(FieldKind::Imm) << if narrow { 2 } else { 0 }
    }

    /// Whether it is MSR: a special register and MSR's mask.
    fn is_msr(&self) -> bool {
        self.has(&[FieldKind::SysM]) && self.has(&[FieldKind::MsrMask])
    }

    /// The stack pointer the word of `f` with `facts` writes: SP where it writes SP or writes SP back as a base (as
    /// `Facts::with_stack` derives SPSEL), MSP or PSP where MSR's `SYSm` names it (8, 9 [DDI0553 rB.z §C2.4.125 p.755]).
    pub(super) fn writes_stack(&self, f: Fields, facts: &Facts) -> Option<Target> {
        let sp = Base::Register(13);
        let source = match (facts.sp_write, facts.access) {
            (Some(SpSource::Memory), Some(a)) => Some(Source::Load(a)),
            (Some(SpSource::Register(m)), _) => Some(Source::Register(m)),
            (Some(SpSource::Immediate), _) => Some(Source::Immediate),
            (
                _,
                Some(Access {
                    base,
                    writeback: true,
                    offset: Offset::Immediate(i),
                    ..
                }),
            ) if base == sp => Some(Source::Writeback(i)),
            _ => None,
        };
        if let Some(source) = source {
            return Some(Target::Selected(source));
        }
        if !self.is_msr() {
            return None;
        }
        match f.of_kind(FieldKind::SysM) {
            8 => Some(Target::Register(Stack::Main)),
            9 => Some(Target::Register(Stack::Process)),
            _ => None,
        }
    }
}

/// The limit of `level` of a write `w`; why where the level can't be held.
fn limit(level: usize, w: Written) -> Result<u32, &'static str> {
    let above = |v: u32| (v & !7).checked_add(8).ok_or(WRAPS);
    match level {
        1 => Ok(w.new & !7),
        2 => above(w.new),
        3 => match above(w.old) {
            Ok(l) if l <= w.new => Ok(l),
            _ => Err("no multiple of 8 above SP and at or below the value written"),
        },
        _ => above(w.old.max(w.new)),
    }
}

/// The word a load reads at `addr` from the memory of `pattern` with `insn` at `pc`, which overwrites the pattern's
/// bytes there: a literal's word may hold the instruction's.
fn loaded(insn: Insn, pc: u32, pattern: Pattern, addr: u32) -> u32 {
    let code = insn.bytes();
    let byte = |a: u32| {
        let at = a.wrapping_sub(pc) as usize;
        code.get(at).copied().unwrap_or_else(|| pattern.byte(a))
    };
    u32::from_le_bytes([0, 1, 2, 3].map(|n| byte(addr.wrapping_add(n))))
}

/// The address of the access `a` from `s`: its base, the pc's word-aligned for a literal, plus its offset, none
/// post-indexed.
fn address(a: Access, s: &State) -> u32 {
    let base = match a.base {
        Base::Register(n) => s.regs[n as usize],
        Base::Pc => s.regs[15].wrapping_add(4) & !3,
    };
    let offset = match a.offset {
        _ if a.post => 0,
        Offset::Immediate(i) => i.cast_unsigned(),
        Offset::Index { register, shift } => s.regs[register as usize] << shift,
    };
    base.wrapping_add(offset)
}

#[cfg(test)]
mod tests;

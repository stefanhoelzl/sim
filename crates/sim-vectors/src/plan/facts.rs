//! What the translator's facts ([`sim_arch_armv8m::facts`]) give an encoding's plan: per word, a load of the pc
//! or of SP, a register written to SP, the access's first word and its index's shift, the monitor, and whether its
//! privilege matters; over the words that stand, the encoding's columns: a load's memory, a store's values, an access
//! of several words or one that must be aligned, the monitor, the carry as an operation, the privilege, and the state
//! it reads. A word the decoder doesn't decode has no facts.

use sim::desc::Decode;
use sim_arch_armv8m::facts::{
    Access, Base, Facts, Monitor as Does, Offset, Size, SpSource, State, Transfer,
};
use sim_arch_armv8m::fields::FieldKind;

use super::typed::Fields;
use super::values::{APSRS, PCS, PRIORITIES};
use super::{Column, Plan, STACKS};

/// The exclusive monitor of an encoding's cases.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Monitor {
    /// Open Access.
    #[default]
    Open,
    /// Set for the store-exclusive's own address and size, or open: the board tags the monitor with neither
    /// (`FAILED_APPROACHES.md:199`), and the cases show both.
    Store {
        /// The size in bytes.
        size: u8,
    },
    /// Open, or set at one of two addresses of the data window with each size: CLREX and the load-exclusives.
    Anywhere,
}

/// What the accesses of an encoding's standing words do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Accesses {
    /// A word loads.
    pub(crate) load: bool,
    /// A word stores.
    pub(crate) store: bool,
    /// A word accesses several words.
    pub(crate) several: bool,
}

impl Accesses {
    /// The accesses with `access` too.
    fn with(self, access: &Access) -> Self {
        let words = |size| matches!(size, Size::Words(_));
        let several = matches!(access.transfer, Transfer::Load(z) | Transfer::Store(z) if words(z));
        Self {
            load: self.load || matches!(access.transfer, Transfer::Load(_)),
            store: self.store || matches!(access.transfer, Transfer::Store(_)),
            several: self.several || several,
        }
    }
}

/// What an encoding's standing words read and write besides their accesses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Words {
    /// Every word reads the carry: the carry is an operand (ADC, SBC), not RRX's alone.
    pub(crate) carry: bool,
    /// A word's privilege changes what it does.
    pub(crate) privileged: bool,
    /// A word writes SP from a register, whose value must then be a multiple of 4.
    pub(crate) sp_register: bool,
}

/// What the facts of an encoding's standing words give its columns.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Summary {
    /// What their accesses do.
    pub(crate) access: Accesses,
    /// A word's access must be aligned: of a size it needs to align, or exclusive.
    pub(crate) align: bool,
    /// The monitor.
    pub(crate) monitor: Monitor,
    /// A word writes a stack pointer, which gives the encoding the limit column ([`Plan::limits`]).
    pub(crate) stack: bool,
    /// What the words read and write besides their accesses.
    pub(crate) words: Words,
    /// The state the words of an encoding of the FPU read, of which FPSCR gives it columns ([`Plan::fp_columns`]).
    pub(crate) fp: State,
    /// The state the words read, as the columns of [`STATE`] in that order, each with its levels.
    pub(crate) state: Vec<(Column, usize)>,
}

/// The state columns, in their order, each with its levels: SPSEL (MSP, PSP, and PSP with MSP the same), GE, BASEPRI,
/// the pc, the masks, and the APSR whole.
pub(crate) const STATE: [(Column, usize); 6] = [
    (Column::Spsel, STACKS),
    (Column::Ge, 16),
    (Column::Basepri, PRIORITIES.len()),
    (Column::Pc, PCS.len()),
    (Column::Masks, 4),
    (Column::Apsr, APSRS.len()),
];

impl Plan {
    /// The facts of the word of `f`, none where the decoder doesn't decode it.
    pub(crate) fn facts(&self, f: Fields) -> Option<Facts> {
        match self.known.get(&f.word()) {
            Some(known) => *known,
            None => self.decode_facts(f.word()),
        }
    }

    /// The facts of `word` from the decoder.
    fn decode_facts(&self, word: u32) -> Option<Facts> {
        self.described.facts(word).ok()
    }

    /// The facts of the words of the combinations, decoded once.
    pub(super) fn know(&self) -> super::memo::Map<u32, Option<Facts>> {
        let words = self.combos.iter().map(|c| c.word);
        words.map(|w| (w, self.decode_facts(w))).collect()
    }

    /// Whether the decoder calls the word of `f` UNDEFINED.
    pub(crate) fn undefined(&self, f: Fields) -> bool {
        matches!(self.described.decode(f.word()), Err(Decode::Undefined))
    }

    /// Whether the word of `f` loads the pc.
    #[cfg(test)]
    pub(crate) fn loads_pc(&self, f: Fields) -> bool {
        loads_pc(self.facts(f).as_ref())
    }

    /// What the first word of the access of the word of `f` adds to its base, of an immediate offset: 0 post-indexed,
    /// and of none.
    #[cfg(test)]
    pub(crate) fn first(&self, f: Fields) -> u32 {
        first(self.facts(f).as_ref())
    }

    /// Whether the privilege of the word of `f` changes what it does.
    pub(crate) fn privileged(&self, f: Fields) -> bool {
        self.facts(f).is_some_and(|facts| facts.privileged)
    }

    /// The facts of the words of the combinations.
    pub(super) fn summarize(&self) -> Summary {
        let mut s = Summary::default();
        let mut every_carry = None;
        let mut reads = [false; STATE.len()];
        for combo in &self.combos {
            let f = self.fields_of(combo.word);
            let Some(facts) = self.facts(f) else {
                continue;
            };
            if let Some(a) = facts.access {
                s.access = s.access.with(&a);
                s.align |= a.alignment() > 1 || a.exclusive;
            }
            s.monitor = monitor(&facts).unwrap_or(s.monitor);
            let carry = facts.reads.contains(State::C);
            every_carry = Some(every_carry.unwrap_or(true) && carry);
            if self.is_fp() {
                s.fp = s.fp.or(facts.reads);
            }
            s.words.privileged |= facts.privileged;
            s.words.sp_register |= masked(Some(&facts)).is_some();
            s.stack |= self.writes_stack(f, &facts).is_some();
            let state = self.state_read(f, &facts);
            for (read, now) in reads.iter_mut().zip(state) {
                *read |= now;
            }
        }
        s.words.carry = every_carry.unwrap_or(false);
        let hinted = |c: &Column| self.hint.state.contains(c);
        let read = STATE.iter().zip(reads);
        s.state = read
            .filter(|((c, _), r)| *r || hinted(c))
            .map(|(state, _)| *state)
            .collect();
        s
    }

    /// The state of [`STATE`] the word of `f` reads by `facts`, besides what a register field names (SP or the pc, whose
    /// columns the words that name them add): SPSEL, GE (the APSR whole where it reads Q too), BASEPRI, the pc of a
    /// pc-relative operand or a literal, the masks.
    fn state_read(&self, f: Fields, facts: &Facts) -> [bool; STATE.len()] {
        let reads = |s: State| facts.reads.contains(s);
        let names_sp = self.fields.iter().any(|field| {
            field.is_register() && field.bits.len() == 4 && field.bits.extract(f.word()) == 13
        });
        let bases = [FieldKind::Base, FieldKind::WbBase];
        let base = self.register_of(&bases, f);
        let literal = facts.access.is_some_and(|a| a.base == Base::Pc) && base != Some(15);
        let apsr = reads(State::Q);
        [
            reads(State::SPSEL) && !names_sp,
            reads(State::GE) && !apsr,
            reads(State::BASEPRI),
            facts.pc_relative.is_some() || literal,
            reads(State::MASKS),
            apsr,
        ]
    }
}

/// The monitor the word of `facts` has: a store-exclusive's of its access's size, a load-exclusive's or CLREX's
/// anywhere; none of a check without an access of a byte's size, which no word has.
fn monitor(facts: &Facts) -> Option<Monitor> {
    match facts.monitor? {
        Does::Check => store_size(facts).map(|size| Monitor::Store { size }),
        Does::Set | Does::Clear => Some(Monitor::Anywhere),
    }
}

/// The size in bytes of the one value a word of `facts` stores, none of another access.
fn store_size(facts: &Facts) -> Option<u8> {
    match facts.access?.transfer {
        Transfer::Store(Size::Bytes(n)) => u8::try_from(n).ok(),
        Transfer::Load(_) | Transfer::Store(Size::Words(_)) | Transfer::Preload => None,
    }
}

/// Whether a word of `facts` loads the pc.
pub(super) fn loads_pc(facts: Option<&Facts>) -> bool {
    facts.is_some_and(|facts| facts.pc_load.is_some())
}

/// Whether a word of `facts` loads a word to SP.
pub(super) fn loads_sp(facts: Option<&Facts>) -> bool {
    facts.is_some_and(|facts| facts.sp_write == Some(SpSource::Memory))
}

/// The register a word of `facts` writes to SP, whose value is a multiple of 4.
pub(super) fn masked(facts: Option<&Facts>) -> Option<u32> {
    match facts?.sp_write {
        Some(SpSource::Register(r)) => Some(r),
        _ => None,
    }
}

/// What the first word of the access of a word of `facts` adds to its base, of an immediate offset: 0 post-indexed,
/// and of none.
pub(super) fn first(facts: Option<&Facts>) -> u32 {
    let first = facts.and_then(|facts| facts.access?.first());
    first.map_or(0, i32::cast_unsigned)
}

/// The shift of the index of a word of `facts`, 0 of none.
pub(super) fn shift(facts: Option<&Facts>) -> u32 {
    match facts.and_then(|facts| facts.access).map(|a| a.offset) {
        Some(Offset::Index { shift, .. }) => shift,
        _ => 0,
    }
}

#[cfg(test)]
mod tests;

//! The values a field chooses to test, each naming its class, given the exact values of the fields before it and the
//! later ones at their first test values (specs/planned/hw-oracle/plan-from-decoder.md). A register field chooses one
//! register of each group (which one, by a rotation the rows advance) and the same register as each earlier register
//! field; a type of values of its own the values the decoder accepts there, a reserved hint's number one of them by the
//! rotation; another field its type's test values ([`Field::levels`]), and where their words' standing differs, the
//! UNPREDICTABLE edges between them: a value that stands next to one that doesn't ([`Edge`]), found by bisecting. Whether
//! a whole word stands is the leaf's to decide ([`crate::cases::stands`]).

use super::Plan;
use super::typed::{Bits, Field};
use sim_isa_armv8m::facts::Facts;

use crate::cases::{PLACES, Position, case_at, found};

/// A register group.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Group {
    /// R0 to R7.
    Low,
    /// R8 to R12.
    High,
    /// SP.
    Sp,
    /// LR.
    Lr,
    /// The pc.
    Pc,
}

impl Group {
    /// Every group.
    const ALL: [Self; 5] = [Self::Low, Self::High, Self::Sp, Self::Lr, Self::Pc];

    /// Its registers.
    pub(crate) const fn registers(self) -> std::ops::RangeInclusive<u32> {
        match self {
            Self::Low => 0..=7,
            Self::High => 8..=12,
            Self::Sp => 13..=13,
            Self::Lr => 14..=14,
            Self::Pc => 15..=15,
        }
    }

    /// The group of the register `r`.
    pub(crate) fn of(r: u32) -> Self {
        let mut all = Self::ALL.into_iter();
        all.find(|g| g.registers().contains(&r)).unwrap_or(Self::Pc)
    }
}

/// An UNPREDICTABLE edge: a value whose word stands next to a value whose word doesn't.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    /// The next value's word doesn't stand.
    Below,
    /// The previous value's word doesn't stand.
    Above,
}

/// What a chosen value names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// A register of this group that no earlier register field holds.
    Group(Group),
    /// The register of the earlier field of this name, the first that holds it.
    Same(&'static str),
    /// A test value of the field's type, or a value of its own, with a shift's amount.
    Pattern(u32, u32),
    /// A reserved hint's number, any of its values.
    Number,
    /// A value of a type of values of its own that the decoder rejects, any of them: a plan of UNPREDICTABLE words
    /// keeps them (`SYSm`'s 239), more than a field's classes can be (32, a bit each).
    Reserved,
    /// An UNPREDICTABLE edge, which may be one of the type's test values too.
    Edge(Edge),
}

impl Class {
    /// Its name in a row's or a pair's name: the group (`low`, `sp`), `same` and the field's name, a pattern's value in
    /// hex with a shift's amount, `below` or `above` of an edge, `number`.
    pub(crate) fn name(self) -> String {
        match self {
            Self::Group(g) => format!("{g:?}").to_lowercase(),
            Self::Same(name) => format!("same{name}"),
            Self::Pattern(v, 0) => format!("{v:x}"),
            Self::Pattern(v, a) => format!("{v:x}/{a}"),
            Self::Edge(Edge::Below) => "below".into(),
            Self::Edge(Edge::Above) => "above".into(),
            Self::Number => "number".into(),
            Self::Reserved => "reserved".into(),
        }
    }
}

/// What a probed word is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Probe {
    /// This encoding's, and it stands.
    Stands,
    /// This encoding's, and UNPREDICTABLE (or an instruction of another extension).
    Unpredictable,
    /// Another encoding's.
    Other,
}

/// A chosen value: the field's value, a shift's amount, and its class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Choice {
    /// The value.
    pub(crate) value: u32,
    /// A shift's amount, 0 for another field.
    pub(crate) amount: u32,
    /// Its class.
    pub(crate) class: Class,
}

/// How a field chooses its values.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    /// A register: a register of each group and the same as each earlier register field.
    Register,
    /// A reserved hint's number, of which each row takes one value the decoder accepts.
    Number,
    /// A type of values of its own ([`Field::is_own`]): those the decoder accepts.
    Own,
    /// Its type's test values and its UNPREDICTABLE edges ([`Field::is_probed`]).
    Probed,
    /// Its type's test values.
    Tested,
}

impl Role {
    /// The role of `field`.
    fn of(field: &Field) -> Self {
        if field.is_register() {
            Self::Register
        } else if field.is_number() {
            Self::Number
        } else if field.is_own() {
            Self::Own
        } else if field.is_probed() {
            Self::Probed
        } else {
            Self::Tested
        }
    }
}

/// A field as its chooser sees it, derived once per field.
#[derive(Clone, Debug)]
pub(crate) struct Chooser {
    role: Role,
    bits: Bits,
    /// The bits of a shift's amount.
    amount: Bits,
    /// The bits of the fields before it in pattern order, a shift's amount with its type.
    before: u32,
    /// The fields after it at their first test values, and at their last: the rests of a word it probes.
    later: [u32; 2],
    /// The register fields before it, in pattern order.
    earlier: Vec<(&'static str, Bits)>,
    /// Its type's test values, with a shift's amount.
    patterns: Vec<(u32, u32)>,
    /// Whether no field follows it.
    last: bool,
}

/// The chooser of each of `fields`, an encoding's in pattern order, but the shift's amount, which its type's values set.
pub(crate) fn choosers(fields: &[Field]) -> Vec<Chooser> {
    let amount = fields.iter().find(|f| f.is_amount()).map(|f| f.bits);
    let amount_of = |f: &Field| amount.filter(|_| f.is_shift()).unwrap_or(Bits::NONE);
    let slots: Vec<&Field> = fields.iter().filter(|f| !f.is_amount()).collect();
    let at = |f: &Field, level: Option<&(u32, u32)>| {
        let (v, a) = level.copied().unwrap_or((0, 0));
        f.bits.deposit(v) | amount_of(f).deposit(a)
    };
    let mut earlier = Vec::new();
    let mut before = 0;
    let mut out = Vec::new();
    for (k, field) in slots.iter().enumerate() {
        out.push(Chooser {
            role: Role::of(field),
            bits: field.bits,
            amount: amount_of(field),
            before,
            later: [
                slots[k + 1..]
                    .iter()
                    .fold(0, |w, f| w | at(f, f.levels.first())),
                slots[k + 1..]
                    .iter()
                    .fold(0, |w, f| w | at(f, f.levels.last())),
            ],
            earlier: earlier.clone(),
            patterns: field.levels.clone(),
            last: k + 1 == slots.len(),
        });
        if field.is_register() {
            earlier.push((field.name, field.bits));
        }
        before |= field.bits.deposit(u32::MAX) | amount_of(field).deposit(u32::MAX);
    }
    out
}

impl Chooser {
    /// The word of the value `(v, a)` after the fields set in `word`, the later ones at their first test values (`rest`
    /// 0) or their last (1).
    const fn probe(&self, word: u32, (v, a): (u32, u32), rest: usize) -> u32 {
        word & self.before | self.bits.deposit(v) | self.amount.deposit(a) | self.later[rest]
    }

    /// Whether `v` fits the field.
    const fn fits(&self, v: u32) -> bool {
        v < 1 << self.bits.len()
    }
}

impl Plan {
    /// The values the field of `c` chooses after the fields set in `word` (the later ones clear), into `out`: of a group's
    /// registers and of a number field's values the one `rotation` names.
    pub(crate) fn choices(&self, c: &Chooser, word: u32, rotation: usize, out: &mut Vec<Choice>) {
        out.clear();
        // An amount is its shift's: its patterns have it.
        match c.role {
            Role::Register => registers(c, word, rotation, out),
            Role::Number => {
                let free: Vec<u32> = self.own_choices(c, word).iter().map(|x| x.value).collect();
                let value = free.get(rotation % free.len().max(1));
                out.extend(value.map(|&value| Choice {
                    value,
                    amount: 0,
                    class: Class::Number,
                }));
            }
            Role::Own => out.extend(self.pass_choices(c, word)),
            Role::Probed | Role::Tested => self.tested(c, word, out),
        }
    }

    /// The choices of the field of values of its own, or of a reserved hint's number, of `c` after the fields set in
    /// `word`, each value with its class
    /// ([`Plan::own_class`]), found once per field and fields before it: the rows of a plan of UNPREDICTABLE words ask
    /// them again for each word.
    pub(super) fn own_choices(&self, c: &Chooser, word: u32) -> Vec<Choice> {
        let key = (c.bits.deposit(u32::MAX), word & c.before);
        if let Some(choices) = self.owned.borrow().get(&key) {
            return choices.clone();
        }
        let values = self.own_values(c, word).into_iter();
        let choices: Vec<Choice> = values
            .map(|value| Choice {
                value,
                amount: 0,
                class: self.own_class(c, word, value),
            })
            .collect();
        self.owned.borrow_mut().insert(key, choices.clone());
        choices
    }

    /// The choices of the field of values of its own of `c` the pass takes after the fields set in `word`, found once per
    /// field and fields before it. Of the reserved values, where they are the field's own (some value of it accepted
    /// here, or no field follows it), the first of each facts stands for the rest, so that the plan's columns still
    /// see what each does (MSR of `mask` 01 to MSP, privileged, beside a reserved register's, which writes nothing): a
    /// row of the class takes each ([`Plan::own_choices`]). Where an earlier field rejects every value, each stays, so
    /// that the later fields keep theirs.
    fn pass_choices(&self, c: &Chooser, word: u32) -> Vec<Choice> {
        let key = (c.bits.deposit(u32::MAX), word & c.before);
        if let Some(choices) = self.passed.borrow().get(&key) {
            return choices.clone();
        }
        let choices = self.own_choices(c, word);
        let own = c.last || choices.iter().any(|x| x.class != Class::Reserved);
        let mut seen: Vec<Option<Facts>> = Vec::new();
        let mut first_of_its_facts = |x: &Choice| {
            let probe = self.fixed.1 | c.probe(word, (x.value, 0), 0);
            let facts = self.described.facts(probe).ok();
            let new = !seen.contains(&facts);
            if new {
                seen.push(facts);
            }
            new
        };
        let kept: Vec<Choice> = choices
            .into_iter()
            .filter(|x| !own || x.class != Class::Reserved || first_of_its_facts(x))
            .collect();
        self.passed.borrow_mut().insert(key, kept.clone());
        kept
    }

    /// The values of the field of values of its own of `c` after the fields set in `word` that the decoder accepts, and
    /// those it rejects as UNPREDICTABLE where such a word is the plan's (a plan of UNPREDICTABLE words).
    fn own_values(&self, c: &Chooser, word: u32) -> Vec<u32> {
        let values = c.patterns.iter().map(|&(v, _)| v);
        values
            .filter(|&v| self.kept(self.fixed.1 | c.probe(word, (v, 0), 0)))
            .collect()
    }

    /// Whether the plan keeps `word` as a value of a type of values of its own: the decoder accepts it, or it is
    /// UNPREDICTABLE outside an IT block (rejected, or an instance's case) and the word is the plan's.
    fn kept(&self, word: u32) -> bool {
        let insn = self.insn(word);
        let unpredictable = case_at(insn, Position::Outside).is_some();
        self.accepts(word) || unpredictable && self.stands(word)
    }

    /// The class of the value `v` of the field of values of its own of `c` after the fields set in `word`: its value
    /// where the decoder accepts it, else reserved.
    fn own_class(&self, c: &Chooser, word: u32, v: u32) -> Class {
        if self.accepts(self.fixed.1 | c.probe(word, (v, 0), 0)) {
            Class::Pattern(v, 0)
        } else {
            Class::Reserved
        }
    }

    /// The values of the field `name`, of values of its own, that the decoder accepts given the fields before it in some
    /// combination.
    #[cfg(test)]
    pub(crate) fn accepted_values(&self, name: &str) -> Vec<u32> {
        let slot = self.slots.iter().find(|s| s.name == name);
        let mut out: Vec<u32> = slot.map_or_else(Vec::new, |slot| {
            let combos = self.combos.iter();
            combos
                .flat_map(|c| self.own_values(&slot.chooser, c.word))
                .collect()
        });
        out.sort_unstable();
        out.dedup();
        out
    }

    /// The classes of each field of `word` but the amounts (which their shifts' classes have): none for a value that is
    /// none of its field's choices, which the plan never makes.
    #[cfg(test)]
    pub(crate) fn field_classes(&self, word: u32) -> Vec<Vec<Class>> {
        let classes = |slot: &super::tree::Slot| {
            let mut out = Vec::new();
            self.classes_of(&slot.chooser, word, &mut out);
            out
        };
        self.slots.iter().map(classes).collect()
    }

    /// Another field's choices: its type's test values, then its edges. A value of several classes is a choice of each.
    fn tested(&self, c: &Chooser, word: u32, out: &mut Vec<Choice>) {
        for &(value, amount) in &c.patterns {
            out.push(Choice {
                value,
                amount,
                class: Class::Pattern(value, amount),
            });
        }
        if c.role == Role::Probed {
            for value in self.edges(c, word) {
                let classes = self.edge_classes(c, word, value);
                out.extend(classes.map(|class| Choice {
                    value,
                    amount: 0,
                    class: Class::Edge(class),
                }));
            }
        }
    }

    /// What the word of `v` of the field of `c` is, after the fields set in `word` and the later ones of `rest`, outside an
    /// IT block.
    fn probed(&self, c: &Chooser, (word, rest): (u32, usize), v: u32) -> Probe {
        self.probe(self.fixed.1 | c.probe(word, (v, 0), rest))
    }

    /// What `word` is, asked of the tables and the standing predicate once per word: it stands where it stands at one of
    /// the [`PLACES`], so that a plan of UNPREDICTABLE words has those that only an IT block makes UNPREDICTABLE; a word
    /// that stands at one of them stands outside an IT block too.
    pub(super) fn probe(&self, word: u32) -> Probe {
        if let Some(&probe) = self.probes.borrow().get(&word) {
            return probe;
        }
        let insn = self.insn(word);
        let probe = if found(insn) != Some(self.at) {
            Probe::Other
        } else if PLACES.iter().any(|&place| (self.standing)(insn, place)) {
            Probe::Stands
        } else {
            Probe::Unpredictable
        };
        self.probes.borrow_mut().insert(word, probe);
        probe
    }

    /// The edges of the field of `c` given the fields set in `word`: those it has with the later fields at their first test
    /// values and at their last, so that an UNPREDICTABLE condition of a later field (BFI's msb below its lsb) makes none
    /// of this one.
    fn edges(&self, c: &Chooser, word: u32) -> Vec<u32> {
        let key = (c.bits.deposit(u32::MAX), word & c.before);
        if let Some(edges) = self.edges.borrow().get(&key) {
            return edges.clone();
        }
        // Those with the later fields at their last test values are found only where there are some at their first.
        let mut edges = self.edges_at(c, (word, 0));
        if !edges.is_empty() {
            let last = self.edges_at(c, (word, 1));
            edges.retain(|v| last.contains(v));
        }
        self.edges.borrow_mut().insert(key, edges.clone());
        edges
    }

    /// The edges of the field of `c` after the fields set in `word` and the later ones of `rest`: between each two next
    /// test values, in order, of which one word of this encoding stands and the other is UNPREDICTABLE, the value that
    /// stands next to one that is; a test value may be one.
    fn edges_at(&self, c: &Chooser, at: (u32, usize)) -> Vec<u32> {
        let mut values: Vec<u32> = c.patterns.iter().map(|&(v, _)| v).collect();
        values.sort_unstable();
        values.dedup();
        let probes: Vec<Probe> = values.iter().map(|&v| self.probed(c, at, v)).collect();
        let unpredictable = |v: u32| self.probed(c, at, v) == Probe::Unpredictable;
        let mut out = Vec::new();
        for i in 1..values.len() {
            let (first, second) = (probes[i - 1], probes[i]);
            if !matches!(
                (first, second),
                (Probe::Stands, Probe::Unpredictable) | (Probe::Unpredictable, Probe::Stands)
            ) {
                continue;
            }
            let edge = bisect(
                (values[i - 1], values[i]),
                first == Probe::Unpredictable,
                unpredictable,
            );
            if self.probed(c, at, edge) == Probe::Stands && !out.contains(&edge) {
                out.push(edge);
            }
        }
        out
    }

    /// The edge classes of the value `v` of the field of `c` after the fields set in `word`, whose word stands: below where
    /// the next value's word is UNPREDICTABLE, above where the previous one's is, with the later fields at their first test
    /// values and at their last.
    fn edge_classes(&self, c: &Chooser, word: u32, v: u32) -> impl Iterator<Item = Edge> {
        let unpredictable =
            |v: u32| (0..2).all(|rest| self.probed(c, (word, rest), v) == Probe::Unpredictable);
        let below = c.fits(v + 1) && unpredictable(v + 1);
        let above = v > 0 && unpredictable(v - 1);
        [(below, Edge::Below), (above, Edge::Above)]
            .into_iter()
            .filter(|(is, _)| *is)
            .map(|(_, edge)| edge)
    }

    /// The classes of the value of the field of `c` in `word`, into `out`: none where it is none of its choices.
    pub(crate) fn classes_of(&self, c: &Chooser, word: u32, out: &mut Vec<Class>) {
        out.clear();
        let (v, a) = (c.bits.extract(word), c.amount.extract(word));
        match c.role {
            Role::Register => {
                let mut earlier = c.earlier.iter();
                let same = earlier.find(|(_, bits)| bits.extract(word) == v);
                let class = same.map_or(Class::Group(Group::of(v)), |&(name, _)| Class::Same(name));
                out.push(class);
                return;
            }
            Role::Number => {
                let choices = self.own_choices(c, word);
                out.extend(
                    choices
                        .iter()
                        .any(|x| x.value == v)
                        .then_some(Class::Number),
                );
                return;
            }
            Role::Own => {
                let choices = self.own_choices(c, word);
                out.extend(choices.iter().find(|x| x.value == v).map(|x| x.class));
                return;
            }
            Role::Probed | Role::Tested => {}
        }
        if c.patterns.contains(&(v, a)) {
            out.push(Class::Pattern(v, a));
        }
        if c.role != Role::Probed {
            return;
        }
        // An edge is next to an UNPREDICTABLE value; only then can the bisecting have found it.
        let edges: Vec<Edge> = self.edge_classes(c, word, v).collect();
        if !edges.is_empty() && self.edges(c, word).contains(&v) {
            out.extend(edges.into_iter().map(Class::Edge));
        }
    }
}

/// The value of the two between `low` and `high` whose `unpredictable` differs, where `low`'s is `from` and `high`'s the
/// other, that isn't UNPREDICTABLE.
fn bisect((mut low, mut high): (u32, u32), from: bool, unpredictable: impl Fn(u32) -> bool) -> u32 {
    while high - low > 1 {
        let middle = low + (high - low) / 2;
        if unpredictable(middle) == from {
            low = middle;
        } else {
            high = middle;
        }
    }
    if from { high } else { low }
}

/// A register field's choices: a register of each group, and the same as each earlier register field.
fn registers(c: &Chooser, word: u32, rotation: usize, out: &mut Vec<Choice>) {
    let held = |j: usize| c.earlier[j].1.extract(word);
    let groups = if c.bits.len() == 4 {
        &Group::ALL[..]
    } else {
        &Group::ALL[..1]
    };
    for &g in groups {
        let (mut free, mut count) = ([0; 8], 0);
        let taken = |v: u32| (0..c.earlier.len()).any(|j| held(j) == v);
        for v in g.registers().filter(|&v| c.fits(v) && !taken(v)) {
            (free[count], count) = (v, count + 1);
        }
        if count > 0 {
            out.push(Choice {
                value: free[rotation % count],
                amount: 0,
                class: Class::Group(g),
            });
        }
    }
    for (j, &(name, _)) in c.earlier.iter().enumerate() {
        let v = held(j);
        let first = !(0..j).any(|i| held(i) == v);
        if first && c.fits(v) {
            out.push(Choice {
                value: v,
                amount: 0,
                class: Class::Same(name),
            });
        }
    }
}

#[cfg(test)]
mod tests;
// The edges of a value that stands between two UNPREDICTABLE ones (the mutation run of hw-oracle feature 4).
#[cfg(test)]
mod edges;

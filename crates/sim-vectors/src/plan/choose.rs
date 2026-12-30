//! The values a field chooses to test, each naming its class, given the exact values of the fields before it and the
//! later ones at their first test values. A register field chooses one
//! register of each group (which one, by a rotation the rows advance) and the same register as each earlier register
//! field; a type of values of its own the values the decoder accepts there, a reserved hint's number one of them by the
//! rotation; another field its type's test values ([`Field::levels`]), and where their words' standing differs, the
//! UNPREDICTABLE edges between them: a value that stands next to one that doesn't ([`Edge`]), found by bisecting. Whether
//! a whole word stands is the leaf's to decide ([`crate::cases::stands_by`], [`Plan::probe`]).

use super::typed::{Bits, Field};
use super::{Plan, memo};
use sim_arch_armv8m::facts::Facts;
use sim_arch_armv8m::fields::FieldKind;

use crate::cases::Position;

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
    /// S0 to S15, which an exception's frame holds.
    S0To15,
    /// S16 to S31.
    S16To31,
    /// D0 to D7.
    D0To7,
    /// D8 to D15.
    D8To15,
}

impl Group {
    /// Every group of the core's registers.
    const ALL: [Self; 5] = [Self::Low, Self::High, Self::Sp, Self::Lr, Self::Pc];

    /// Its registers.
    pub(crate) const fn registers(self) -> std::ops::RangeInclusive<u32> {
        match self {
            Self::Low | Self::D0To7 => 0..=7,
            Self::High => 8..=12,
            Self::Sp => 13..=13,
            Self::Lr => 14..=14,
            Self::Pc => 15..=15,
            Self::S0To15 => 0..=15,
            Self::S16To31 => 16..=31,
            Self::D8To15 => 8..=15,
        }
    }

    /// Its registers, a bit each.
    const fn set(self) -> u32 {
        let (first, last) = (*self.registers().start(), *self.registers().end());
        u32::MAX >> (31 - (last - first)) << first
    }

    /// The group of the register `r`: whose [`Group::registers`] hold it, by a match that restates them; any other
    /// number the pc's.
    pub(crate) const fn of(r: u32) -> Self {
        match r {
            0..=7 => Self::Low,
            8..=12 => Self::High,
            13 => Self::Sp,
            14 => Self::Lr,
            _ => Self::Pc,
        }
    }
}

/// The registers a register field names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bank {
    /// R0 to R7, by a field of 3 bits.
    Low,
    /// The core's, by one of 4.
    Core,
    /// S0 to S31.
    Single,
    /// D0 to D31, of which the FPU has the first 16: a word of another is UNDEFINED, the class `undefined-fp`'s.
    Double,
}

impl Bank {
    /// The bank of `field`.
    fn of(field: &Field) -> Self {
        match field.kind {
            FieldKind::Single(_) => Self::Single,
            FieldKind::Double(_) => Self::Double,
            _ if field.bits.len() == 4 => Self::Core,
            _ => Self::Low,
        }
    }

    /// The groups of its registers that a plan's words name.
    const fn groups(self) -> &'static [Group] {
        match self {
            Self::Low => &[Group::Low],
            Self::Core => &Group::ALL,
            Self::Single => &[Group::S0To15, Group::S16To31],
            Self::Double => &[Group::D0To7, Group::D8To15],
        }
    }

    /// The group of its register `r`.
    fn group(self, r: u32) -> Group {
        match (self, r) {
            (Self::Low | Self::Core, _) => Group::of(r),
            (Self::Single, 0..=15) => Group::S0To15,
            (Self::Single, _) => Group::S16To31,
            (Self::Double, 0..=7) => Group::D0To7,
            (Self::Double, _) => Group::D8To15,
        }
    }

    /// Whether a field of the bank may name the register that one of `other` names.
    const fn shares(self, other: Self) -> bool {
        matches!(
            (self, other),
            (Self::Low | Self::Core, Self::Low | Self::Core)
                | (Self::Single, Self::Single)
                | (Self::Double, Self::Double)
        )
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
        if field.is_register() || field.is_fp() {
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
    /// The registers it names, where it names one.
    bank: Bank,
    bits: Bits,
    /// The bits of a shift's amount.
    amount: Bits,
    /// The bits of the fields before it in pattern order, a shift's amount with its type.
    before: u32,
    /// The fields after it at their first test values, and at their last: the rests of a word it probes.
    later: [u32; 2],
    /// The register fields before it that may name the same register, in pattern order.
    earlier: Vec<(&'static str, Bits)>,
    /// Its type's test values, with a shift's amount.
    patterns: Vec<(u32, u32)>,
    /// Its test values without their amounts, in order, each once: what its edges lie between.
    values: Vec<u32>,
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
    let mut earlier: Vec<(Bank, (&'static str, Bits))> = Vec::new();
    let mut before = 0;
    let mut out = Vec::new();
    for (k, field) in slots.iter().enumerate() {
        let bank = Bank::of(field);
        let shared = earlier.iter().filter(|(b, _)| bank.shares(*b));
        out.push(Chooser {
            role: Role::of(field),
            bank,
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
            earlier: shared.map(|&(_, field)| field).collect(),
            patterns: field.levels.clone(),
            values: sorted_values(&field.levels),
            last: k + 1 == slots.len(),
        });
        if field.is_register() || field.is_fp() {
            earlier.push((bank, (field.name, field.bits)));
        }
        before |= field.bits.deposit(u32::MAX) | amount_of(field).deposit(u32::MAX);
    }
    out
}

/// The values of the test values `levels` without their amounts, in order, each once.
fn sorted_values(levels: &[(u32, u32)]) -> Vec<u32> {
    let mut values: Vec<u32> = levels.iter().map(|&(v, _)| v).collect();
    values.sort_unstable();
    values.dedup();
    values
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
        let key = memo::key(c.bits.deposit(u32::MAX), word & c.before);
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
        let key = memo::key(c.bits.deposit(u32::MAX), word & c.before);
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
        let unpredictable = self.case_of(word, Position::Outside).is_some();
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

    /// The edges of the field of `c` given the fields set in `word`: those it has with the later fields at their first test
    /// values and at their last, so that an UNPREDICTABLE condition of a later field (BFI's msb below its lsb) makes none
    /// of this one.
    fn edges(&self, c: &Chooser, word: u32) -> Vec<u32> {
        let key = memo::key(c.bits.deposit(u32::MAX), word & c.before);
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
        let values = &c.values;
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
                let class = same.map_or(Class::Group(c.bank.group(v)), |&(name, _)| {
                    Class::Same(name)
                });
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

/// A register field's choices: a register of each group, the one `rotation` names of those that fit the field and no
/// earlier register field holds, in order; and the same as each earlier register field, the first that holds it. The
/// registers are bit sets of 32, the most a bank has.
fn registers(c: &Chooser, word: u32, rotation: usize, out: &mut Vec<Choice>) {
    let held = c
        .earlier
        .iter()
        .map(|&(name, bits)| (name, bits.extract(word)));
    let fits = u32::MAX >> (32 - (1 << c.bits.len()));
    let taken = held.clone().fold(0, |set, (_, r)| set | register(r));
    for &g in c.bank.groups() {
        let free = g.set() & fits & !taken;
        if free != 0 {
            out.push(Choice {
                value: nth_bit(free, rotation % free.count_ones() as usize),
                amount: 0,
                class: Class::Group(g),
            });
        }
    }
    let mut met = 0;
    for (name, r) in held {
        if met & register(r) == 0 && c.fits(r) {
            out.push(Choice {
                value: r,
                amount: 0,
                class: Class::Same(name),
            });
        }
        met |= register(r);
    }
}

/// The register `r` as a bit of a set of registers.
const fn register(r: u32) -> u32 {
    1 << r
}

/// The `n`-th of the bits set in `set`, the lowest the 0-th.
fn nth_bit(set: u32, n: usize) -> u32 {
    let mut left = set;
    for _ in 0..n {
        left &= left - 1;
    }
    left.trailing_zeros()
}

#[cfg(test)]
mod tests;
// The edges of a value that stands between two UNPREDICTABLE ones.
#[cfg(test)]
mod edges;

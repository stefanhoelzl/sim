//! The values a rule chooses to test, each naming its class: a field's function's verdict ([`Function::verdict`]),
//! given the exact values of the fields before it, through shared helpers by the field's type. A register field
//! chooses one register of each group its function allows (which one, by a rotation the rows advance) and the same
//! register as each earlier register field; a reserved hint's number one of its values, by the rotation; another field
//! its function's chosen values, the edges of its condition, and its type's test values ([`Field::levels`]) that the
//! function allows. A forbidden value is no class.

use super::{Bits, Fields, Function, Rule, Verdict};
use crate::plan::typed::Field;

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

/// What a chosen value names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// A register of this group that no earlier register field holds.
    Group(Group),
    /// The register of the earlier field of this letter, the first that holds it.
    Same(char),
    /// A pattern of the field's kind, with a shift's amount.
    Pattern(u32, u32),
    /// A number of its own kind, any of its values.
    Number,
    /// The function's chosen value of this number: an edge of its condition.
    Edge(usize),
}

impl Class {
    /// Its name in a row's or a pair's name: the group (`low`, `sp`), `same` and the field, a pattern's value in hex with a
    /// shift's amount, `edge` and its number, `number`.
    pub(crate) fn name(self) -> String {
        match self {
            Self::Group(g) => format!("{g:?}").to_lowercase(),
            Self::Same(letter) => format!("same{letter}"),
            Self::Pattern(v, 0) => format!("{v:x}"),
            Self::Pattern(v, a) => format!("{v:x}/{a}"),
            Self::Edge(i) => format!("edge{i}"),
            Self::Number => "number".into(),
        }
    }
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

/// A field as its chooser sees it, derived once per field.
#[derive(Clone, Debug)]
pub(crate) struct Chooser {
    /// Whether it names a register.
    register: bool,
    /// Whether it is a reserved hint's number, of which each row takes one value.
    number: bool,
    bits: Bits,
    /// The bits of a shift's amount.
    amount: Bits,
    /// The bits of the fields before it in pattern order.
    before: u32,
    /// The register fields before it, in pattern order.
    earlier: Vec<(char, Bits)>,
    function: Option<Function>,
    /// Its type's test values, with a shift's amount.
    patterns: Vec<(u32, u32)>,
}

impl Rule {
    /// The chooser of each of `fields`, the encoding's, in pattern order.
    pub(crate) fn choosers(&self, fields: &[Field]) -> Vec<Chooser> {
        let amount = fields.iter().find(|f| f.is_amount()).map(|f| f.bits);
        let mut earlier = Vec::new();
        let mut before = 0;
        let mut out = Vec::new();
        for field in fields {
            out.push(Chooser {
                register: field.is_register(),
                number: field.is_number(),
                bits: field.bits,
                amount: amount.filter(|_| field.is_shift()).unwrap_or(Bits::NONE),
                before,
                earlier: earlier.clone(),
                function: self.function(field.letter).copied(),
                patterns: field.levels.clone(),
            });
            if field.is_register() {
                earlier.push((field.letter, field.bits));
            }
            before |= field.bits.deposit(u32::MAX);
        }
        out
    }

    /// The verdict of the function of `c` on `(v, a)` after the fields of `word`; a field without a function allows
    /// every value and chooses none.
    fn verdict(&self, c: &Chooser, word: u32, (v, a): (u32, u32)) -> Verdict {
        c.function.map_or(Verdict::NotChosen, |f| {
            let with = (word | c.amount.deposit(a)) & c.before;
            f.verdict(Fields::new(with, &self.letters), v)
        })
    }

    /// Whether the function of `c` forbids `(v, a)` after the fields of `word`.
    fn forbids_value(&self, c: &Chooser, word: u32, v: (u32, u32)) -> bool {
        self.verdict(c, word, v) == Verdict::Forbidden
    }

    /// The values the field of `c` chooses after the fields set in `word` (the later ones clear), into `out`: of a group's
    /// registers and of a number field's values the one `rotation` names.
    pub(crate) fn choices(&self, c: &Chooser, word: u32, rotation: usize, out: &mut Vec<Choice>) {
        out.clear();
        // An amount is its shift's: its patterns have it.
        if c.register {
            self.registers(c, word, rotation, out);
        } else if c.number {
            let free = c.patterns.iter().map(|&(v, _)| v);
            let free: Vec<u32> = free
                .filter(|&v| !self.forbids_value(c, word, (v, 0)))
                .collect();
            let value = free.get(rotation % free.len().max(1));
            out.extend(value.map(|&value| Choice {
                value,
                amount: 0,
                class: Class::Number,
            }));
        } else {
            self.others(c, word, out);
        }
    }

    /// A register field's choices: a register of each group, and the same as each earlier register field.
    fn registers(&self, c: &Chooser, word: u32, rotation: usize, out: &mut Vec<Choice>) {
        let held = |j: usize| c.earlier[j].1.extract(word);
        let fits = |v: u32| v < 1 << c.bits.len();
        let groups = if c.bits.len() == 4 {
            &Group::ALL[..]
        } else {
            &Group::ALL[..1]
        };
        for &g in groups {
            let (mut free, mut count) = ([0; 8], 0);
            let taken = |v: u32| (0..c.earlier.len()).any(|j| held(j) == v);
            let allowed = |v: &u32| fits(*v) && !taken(*v) && !self.forbids_value(c, word, (*v, 0));
            for v in g.registers().filter(allowed) {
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
        for (j, &(letter, _)) in c.earlier.iter().enumerate() {
            let v = held(j);
            let first = !(0..j).any(|i| held(i) == v);
            if first && fits(v) && !self.forbids_value(c, word, (v, 0)) {
                out.push(Choice {
                    value: v,
                    amount: 0,
                    class: Class::Same(letter),
                });
            }
        }
    }

    /// Another field's choices: its function's chosen values, then its kind's patterns, each that it allows. A value of
    /// several classes is a choice of each.
    fn others(&self, c: &Chooser, word: u32, out: &mut Vec<Choice>) {
        let before = Fields::new(word & c.before, &self.letters);
        let picks = c.function.map_or(&[][..], |f| f.picks());
        let fits = |v: u32| v < 1 << c.bits.len();
        for (i, pick) in picks.iter().enumerate() {
            let value = pick(before);
            if fits(value) && !self.forbids_value(c, word, (value, 0)) {
                out.push(Choice {
                    value,
                    amount: 0,
                    class: Class::Edge(i),
                });
            }
        }
        for &(value, amount) in &c.patterns {
            if !self.forbids_value(c, word, (value, amount)) {
                out.push(Choice {
                    value,
                    amount,
                    class: Class::Pattern(value, amount),
                });
            }
        }
    }

    /// The classes of the value of the field of `c` in `word`, into `out`: none where its function forbids it or it is
    /// none of its choices.
    pub(crate) fn classes_of(&self, c: &Chooser, word: u32, out: &mut Vec<Class>) {
        out.clear();
        let (v, a) = (c.bits.extract(word), c.amount.extract(word));
        let verdict = self.verdict(c, word, (v, a));
        if verdict == Verdict::Forbidden {
            return;
        }
        if c.number {
            if c.patterns.contains(&(v, 0)) {
                out.push(Class::Number);
            }
            return;
        }
        if c.register {
            let mut earlier = c.earlier.iter();
            let same = earlier.find(|(_, bits)| bits.extract(word) == v);
            out.push(same.map_or(Class::Group(Group::of(v)), |&(letter, _)| {
                Class::Same(letter)
            }));
            return;
        }
        // The value is allowed: its classes are the edges it is, where the function chose it, and its pattern, where it
        // is one.
        if verdict == Verdict::Chosen && a == 0 {
            let before = Fields::new(word & c.before, &self.letters);
            let picks = c.function.map_or(&[][..], |f| f.picks());
            let edges = picks
                .iter()
                .enumerate()
                .filter(|(_, pick)| pick(before) == v);
            out.extend(edges.map(|(i, _)| Class::Edge(i)));
        }
        if c.patterns.contains(&(v, a)) {
            out.push(Class::Pattern(v, a));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Class, Group};
    use crate::plan::typed::{at, fields};
    use crate::rules::rule;

    /// The classes of the field `letter` of the word `word` of `instruction`'s `encoding`.
    fn classes(instruction: &str, encoding: &str, letter: char, word: u32) -> Vec<Class> {
        let rule = rule(instruction, encoding).unwrap();
        let typed = fields(at(instruction, encoding), rule);
        let fields = typed.iter().zip(rule.choosers(&typed));
        let (_, chooser) = fields
            .into_iter()
            .find(|(f, _)| f.letter == letter)
            .unwrap();
        let mut out = Vec::new();
        rule.classes_of(&chooser, word, &mut out);
        out
    }

    /// A value the rules forbid is no class, an allowed register its group: UDIV's Rd SP is UNPREDICTABLE [DDI0553 rB.z
    /// §C2.4.260 p.972].
    #[test]
    fn a_forbidden_value_has_no_class() {
        assert_eq!(classes("UDIV", "T1", 'd', 0xFBB0_FDF0), []);
        assert_eq!(
            classes("UDIV", "T1", 'd', 0xFBB0_F1F0),
            [Class::Group(Group::Low)]
        );
    }

    #[test]
    fn each_class_has_its_name() {
        let names = [
            Class::Group(Group::Sp),
            Class::Same('n'),
            Class::Pattern(0x55, 0),
            Class::Pattern(2, 21),
            Class::Edge(1),
            Class::Number,
        ]
        .map(Class::name);
        assert_eq!(names, ["sp", "samen", "55", "2/21", "edge1", "number"]);
    }

    /// A hint's number is the class "number" but those of other hints: 2 is WFE's [DDI0553 rB.z §C2.2.9.4 p.486].
    #[test]
    fn another_hints_number_has_no_class() {
        assert_eq!(classes("Reserved hint", "T1", 'h', 0xBF20), []);
        assert_eq!(classes("Reserved hint", "T1", 'h', 0xBF50), [Class::Number]);
    }
}

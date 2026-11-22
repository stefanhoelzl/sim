//! The register list of a block as `#[model]` takes it (`<block>_regs!`; sim-regs-macro's `module/list.rs` reads
//! the format): the block's registers with numbered fields folded into field arrays, and the reset values that
//! differ between instances chosen by a parameter.
//!
//! ```toml
//! [block]
//! name = "Gpio"
//! instances = ["GPIOA", "GPIOB", "GPIOC"]
//! parameter = { name = "port", values = ["A", "B", "C"] }   # optional: the parameter whose value names the
//!                                                           # instance, one value per instance
//!
//! [[field_fold]]
//! reg = "GPIO_MODER"                   # the register (name after the overrides and register folds)
//! fields = "MODE%s"                    # the numbered fields, `%s` = element number
//! first = 0                            # the first element number
//! count = 16                           # the number of elements (at least 2)
//! name = "MODE"                        # the field array
//! index = "PinNumber"                  # optional: its index type in model code (`usize` without one)
//! source = "RM0456 r7 §13.4.1 p.633"   # required citation
//! ```
//! The fields of a fold lie side by side from the first on (element `n` at bit `lsb + n * width`) and agree in
//! width, access type, values, and the reset kinds they survive. In their requirement they agree, or the first
//! elements require nothing and the others the same (the list's `requires(..) from N`). A field fold shapes
//! the register list.
//!
//! A register has one reset value where the instances agree on every bit of their own fields. Where they differ,
//! the list carries the most common value as `reset` and each other one as `reset(port = B | ..) VALUE`, so the
//! parameter `parameter` chooses it; without `parameter`, such a register is an error. The bits of a field that
//! requires a parameter count for neither: an instance whose parameters rule the field out reads it as 0.
//!
//! A register array folded with an `index` (`[[fold]]` of the overrides) carries its index type: `CXCR[16] @ 0x50
//! stride 0x80 index Channel`.

use crate::Error;
use crate::ir::{Block, Field, Requires};
use crate::overrides::{Fold, is_ident, is_path};
use serde::Deserialize;

/// The parameter whose value names the instance: `parameter = { name, values }` of `[block]`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Parameter {
    name: String,
    values: Vec<String>,
}

/// A field fold entry: numbered fields of one register become one field array.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FieldFold {
    reg: String,
    fields: String,
    first: u32,
    count: u32,
    name: String,
    index: Option<String>,
    source: String,
}

/// The register list of a block: per register (in the block's order) its reset values and its fields.
pub(crate) struct List {
    pub regs: Vec<ListReg>,
}

/// One register of the list.
pub(crate) struct ListReg {
    /// The reset value where no entry of `resets` holds.
    pub reset: u32,
    /// The other reset values, each with the parameter's values that choose it.
    pub resets: Vec<(Vec<String>, u32)>,
    /// The index type of a register array, where its fold declares one.
    pub index: Option<String>,
    pub fields: Vec<ListField>,
}

/// A field or a field array of the list: an array has its first element's bits and its element count and index
/// type.
pub(crate) struct ListField {
    pub field: Field,
    pub array: Option<(u32, Option<String>)>,
}

impl List {
    /// The list of `block` with the index types of the register folds `reg_folds`, the field folds `folds`, and
    /// the instance parameter `parameter`.
    pub(crate) fn new(
        block: &Block,
        (reg_folds, folds): (&[Fold], &[FieldFold]),
        parameter: Option<&Parameter>,
    ) -> Result<Self, Error> {
        let invalid = |msg: String| Error::Invalid(format!("block {}: {msg}", block.name));
        let values = parameter
            .map(|p| p.check(block.instances.len()))
            .transpose()
            .map_err(invalid)?;
        let mut regs: Vec<ListReg> = (0..block.fields.len())
            .map(|i| ListReg::new(block, i, values))
            .collect::<Result<_, _>>()
            .map_err(invalid)?;
        // A fold names the array it makes.
        for (reg, entry) in block.instances[0].regs.iter().zip(&mut regs) {
            entry.index = reg_folds
                .iter()
                .filter_map(Fold::index)
                .find(|(name, _)| *name == reg.name)
                .map(|(_, index)| index.to_owned());
        }
        for (n, fold) in folds.iter().enumerate() {
            fold.apply(block, &mut regs)
                .map_err(|msg| Error::FieldFold {
                    n: n + 1,
                    msg: format!("{}: {msg}", block.name),
                })?;
        }
        Ok(Self { regs })
    }
}

impl Parameter {
    /// The parameter's name and its values, checked: names, distinct, one per instance of `instances`.
    fn check(&self, instances: usize) -> Result<(&str, &[String]), String> {
        let distinct = self
            .values
            .iter()
            .enumerate()
            .all(|(i, v)| !self.values[..i].contains(v));
        if !is_ident(&self.name) || !self.values.iter().all(|v| is_ident(v)) || !distinct {
            return Err("`parameter` has a name and distinct values, each a name".to_owned());
        }
        if self.values.len() != instances {
            return Err(format!(
                "`parameter` has {} values for {instances} instances",
                self.values.len()
            ));
        }
        Ok((&self.name, &self.values))
    }
}

impl ListReg {
    /// Register `i` of `block`, its fields unfolded; `parameter`: the instance parameter's name and values. An
    /// error where the instances differ in its reset value and no parameter chooses it.
    ///
    /// The bits of a field that requires a parameter don't count as a difference: an instance whose parameters
    /// rule the field out reads it as 0 whatever its reset value, and the others take the bits of all.
    fn new(block: &Block, i: usize, parameter: Option<(&str, &[String])>) -> Result<Self, String> {
        let fields = block.fields[i]
            .iter()
            .map(|f| ListField {
                field: f.clone(),
                array: None,
            })
            .collect();
        let resets: Vec<u32> = block
            .instances
            .iter()
            .map(|inst| inst.regs[i].reset)
            .collect();
        let union = resets.iter().fold(0, |m, r| m | r);
        let conditional = block.fields[i]
            .iter()
            .filter(|f| f.requires.is_some())
            .fold(0, |m, f| m | f.mask());
        let agree = block.instances.iter().all(|inst| {
            let reg = &inst.regs[i];
            reg.reset & !conditional == union & reg.implemented() & !conditional
        });
        let (reset, resets) = match parameter {
            _ if agree => (union, Vec::new()),
            Some((name, values)) => by_parameter(&resets, name, values),
            None => {
                return Err(format!(
                    "the instances differ in the reset value of {}, and no `parameter` chooses it",
                    block.instances[0].regs[i].name
                ));
            }
        };
        Ok(Self {
            reset,
            resets,
            index: None,
            fields,
        })
    }
}

/// The reset values `resets` (one per instance) by the parameter `name` with one value per instance, `values`:
/// the most common value (the first of the most common ones), and each other with the parameter's values that
/// choose it, in instance order.
fn by_parameter(resets: &[u32], name: &str, values: &[String]) -> (u32, Vec<(Vec<String>, u32)>) {
    let count = |v: u32| resets.iter().filter(|&&r| r == v).count();
    let base =
        resets.iter().copied().fold(
            resets[0],
            |best, r| if count(r) > count(best) { r } else { best },
        );
    let mut others: Vec<(Vec<String>, u32)> = Vec::new();
    for (&reset, value) in resets.iter().zip(values).filter(|(r, _)| **r != base) {
        let choice = format!("{name} = {value}");
        match others.iter_mut().find(|(_, r)| *r == reset) {
            Some((choices, _)) => choices.push(choice),
            None => others.push((vec![choice], reset)),
        }
    }
    (base, others)
}

impl FieldFold {
    /// Replaces the numbered fields of the fold in `regs` (the list of `block`) by one field array.
    fn apply(&self, block: &Block, regs: &mut [ListReg]) -> Result<(), String> {
        if self.source.trim().is_empty() {
            return Err("`source` must cite the document".to_owned());
        }
        if !self.fields.contains("%s") || self.count < 2 {
            return Err(
                "`fields` needs `%s` (the element number) and `count` at least 2".to_owned(),
            );
        }
        if self.index.as_deref().is_some_and(|i| !is_path(i)) {
            return Err("`index` names a type by its path".to_owned());
        }
        let Some(at) = block.instances[0]
            .regs
            .iter()
            .position(|r| r.name == self.reg)
        else {
            return Err(format!("unknown register {}", self.reg));
        };
        let fields = &mut regs[at].fields;
        let mut elements = Vec::new();
        for n in self.first..self.first.saturating_add(self.count) {
            let name = self.fields.replace("%s", &n.to_string());
            let found = fields
                .iter()
                .position(|f| f.field.name == name && f.array.is_none());
            let Some(found) = found else {
                return Err(format!("unknown field {}.{name}", self.reg));
            };
            elements.push(fields.remove(found).field);
        }
        let mut array = self.check(&elements)?;
        array.name.clone_from(&self.name);
        let place = fields.partition_point(|f| f.field.lsb < array.lsb);
        fields.insert(
            place,
            ListField {
                field: array,
                array: Some((self.count, self.index.clone())),
            },
        );
        Ok(())
    }

    /// The first of `elements` with the requirement of all, if they lie side by side and agree.
    fn check(&self, elements: &[Field]) -> Result<Field, String> {
        let first = &elements[0];
        for (k, e) in (0_u32..).zip(elements) {
            let same = e.width == first.width
                && e.mode == first.mode
                && e.values == first.values
                && e.survives == first.survives;
            if !same || e.lsb != first.lsb + k * first.width {
                return Err(format!(
                    "field {}.{} differs from {} in width, access type, values, survival or position",
                    self.reg, e.name, first.name
                ));
            }
        }
        Ok(Field {
            requires: requirement(elements, &self.name)?,
            ..first.clone()
        })
    }
}

/// The requirement of the field array `name` of `elements`: theirs where all agree, or the later ones' from the
/// first that has one where the elements before it have none and the later ones agree; an error where neither
/// holds.
fn requirement(elements: &[Field], name: &str) -> Result<Option<Requires>, String> {
    let Some((from, later)) = (0_u32..)
        .zip(elements)
        .find_map(|(n, e)| Some((n, e.requires.as_ref()?)))
    else {
        return Ok(None);
    };
    let agree = elements
        .iter()
        .skip(from as usize)
        .all(|e| e.requires.as_ref() == Some(later));
    if !agree {
        return Err(format!(
            "the fields of {name} differ in their requirement: they agree, or the first require nothing and the \
             others the same"
        ));
    }
    Ok(Some(Requires {
        from,
        ..later.clone()
    }))
}

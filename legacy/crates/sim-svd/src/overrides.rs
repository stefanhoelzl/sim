//! Override files (`<ip>.overrides.toml`): block definition plus cited corrections of the SVD.
//!
//! ```toml
//! [block]
//! name = "Usart"                       # type prefix: UsartInstance, usart_regs!
//! instances = ["USART1", "UART4"]      # SVD peripherals sharing the block; the first is the reference
//!
//! [[override]]
//! peripheral = "UART4"                 # optional: only this instance
//! reg = "ICR"                          # register (name after earlier overrides)
//! field = "TCCF"                       # optional: a field instead of the register
//! mode = "w1c"                         # exactly one action: mode | add | remove | reset | rename |
//!                                      # requires | survives | unmodeled
//! source = "RM0456 r7 §66.8.12 p.2839" # required citation
//! ```
//! Actions: `mode` (`+`-separated `rw|ro|wo`, `wonce`, `w1c|w0c|w1s|w1t`, `rc|rs`; on a register: all its
//! fields); `add` (field: `{ lsb, width, access }`; register: `{ offset, access, reset? }`, one field
//! spanning the register); `remove = true`; `reset` (register value); `rename`; `requires` (field: the parameter
//! and variant it exists with, `requires = "synchronous = Present"`, or a list of them, of which any one suffices,
//! `requires = ["synchronous = Present", "smartcard = Present"]`, model.md "Parameters"); `survives` (register or
//! field: the reset kinds it keeps its value through, `survives = ["System"]`); `unmodeled = true` (register: the
//! model has no behavior for it, so `#[model]` serves it as storage through its field modes and warns
//! `Unmodeled { offset }` at its first access). Overrides apply in file order.
//!
//! The `parameter` of `[block]` and the `[[field_fold]]` entries shape only the register list (`list.rs`).
//!
//! An SVD that lists per-channel registers flat (`C0CR`, `C1CR`, ... without `dim`) gets its register arrays
//! from fold entries, applied after all overrides:
//!
//! ```toml
//! [[fold]]
//! regs = "C%sCR"                       # the flat registers, `%s` = element number (names after overrides)
//! first = 0                            # the first element number
//! count = 16                           # the number of elements (at least 2)
//! name = "CxCR"                        # the array
//! index = "Channel"                    # optional: its index type in model code (`usize` without one)
//! source = "RM0456 r7 §17.8.9 p.740"   # required citation
//! ```
//! The registers `regs` with `first .. first + count` must exist, have the same fields and reset value and lie
//! at a constant stride; they become one register array `name` (an array element is a register as before). The
//! `index` reaches only the register list (`list.rs`).

use crate::Error;
use crate::ir::{Dim, Field, Instance, Mode, Reg, Requires};
use crate::list::{FieldFold, Parameter};
use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct File {
    pub block: BlockCfg,
    #[serde(rename = "override", default)]
    pub overrides: Vec<Override>,
    #[serde(rename = "fold", default)]
    pub folds: Vec<Fold>,
    #[serde(rename = "field_fold", default)]
    pub field_folds: Vec<FieldFold>,
}

/// A fold entry: flat registers of one layout at a constant stride become one register array.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Fold {
    regs: String,
    first: u32,
    count: u32,
    name: String,
    index: Option<String>,
    source: String,
}

impl Fold {
    /// The array's name and its index type in model code, where the entry declares one.
    pub(crate) fn index(&self) -> Option<(&str, &str)> {
        Some((&self.name, self.index.as_deref()?))
    }

    /// Replaces the registers of the fold in `inst` by one register array.
    fn apply(&self, inst: &mut Instance) -> Result<(), String> {
        if self.source.trim().is_empty() {
            return Err("`source` must cite the document".to_owned());
        }
        if !self.regs.contains("%s") || self.count < 2 {
            return Err("`regs` needs `%s` (the element number) and `count` at least 2".to_owned());
        }
        if self.index.as_deref().is_some_and(|i| !is_path(i)) {
            return Err("`index` names a type by its path".to_owned());
        }
        let mut elements = Vec::new();
        for n in self.first..self.first.saturating_add(self.count) {
            let name = self.regs.replace("%s", &n.to_string());
            let Some(at) = inst.regs.iter().position(|r| r.name == name) else {
                return Err(format!("unknown register {name}"));
            };
            let reg = inst.regs.remove(at);
            if reg.dim.is_some() {
                return Err(format!("register {name} is already an array"));
            }
            elements.push(reg);
        }
        let mut array = elements.remove(0);
        let stride = elements[0].offset.wrapping_sub(array.offset);
        for (k, e) in (1_u32..).zip(&elements) {
            let same = e.reset == array.reset
                && e.fields == array.fields
                && e.unmodeled == array.unmodeled;
            if !same || e.offset.wrapping_sub(array.offset) != k.wrapping_mul(stride) {
                return Err(format!(
                    "register {} differs from {} in fields, reset value, unmodeled mark or stride {stride:#x}",
                    e.name, array.name
                ));
            }
        }
        array.name.clone_from(&self.name);
        array.dim = Some(Dim {
            len: self.count,
            stride,
        });
        inst.regs.push(array);
        Ok(())
    }
}

/// Applies all folds in file order (after the overrides).
pub(crate) fn fold(folds: &[Fold], inst: &mut Instance) -> Result<(), Error> {
    for (i, f) in folds.iter().enumerate() {
        f.apply(inst).map_err(|msg| Error::Fold {
            n: i + 1,
            msg: format!("{}: {msg}", inst.name),
        })?;
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct BlockCfg {
    pub name: String,
    pub instances: Vec<String>,
    pub parameter: Option<Parameter>,
}

/// One text or a list of them (`requires`).
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum OneOrMore {
    One(String),
    More(Vec<String>),
}

impl OneOrMore {
    fn as_slice(&self) -> &[String] {
        match self {
            Self::One(one) => std::slice::from_ref(one),
            Self::More(more) => more,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Override {
    peripheral: Option<String>,
    reg: String,
    field: Option<String>,
    source: String,
    mode: Option<String>,
    add: Option<Add>,
    remove: Option<bool>,
    reset: Option<u32>,
    rename: Option<String>,
    requires: Option<OneOrMore>,
    survives: Option<Vec<String>>,
    unmodeled: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Add {
    lsb: Option<u32>,
    width: Option<u32>,
    offset: Option<u32>,
    reset: Option<u32>,
    access: String,
}

/// What an override does, validated.
#[derive(Clone)]
enum Action<'a> {
    Reg(RegAction<'a>),
    NewReg { offset: u32, reset: u32, mode: Mode },
    RemoveReg,
    Field(&'a str, FieldAction<'a>),
}

#[derive(Clone, Copy)]
enum RegAction<'a> {
    Mode(Mode),
    Reset(u32),
    Rename(&'a str),
    Survives(&'a [String]),
    Unmodeled,
}

#[derive(Clone)]
enum FieldAction<'a> {
    Mode(Mode),
    Add { lsb: u32, width: u32, mode: Mode },
    Remove,
    Rename(&'a str),
    Requires(Requires),
    Survives(&'a [String]),
}

const ONE_ACTION: &str = "exactly one of `mode`, `add`, `remove = true`, `reset`, `rename`, `requires`, \
                          `survives`, `unmodeled = true` is required";

/// Parses an override file (syntax and schema only; see [`check`]).
pub(crate) fn parse(text: &str) -> Result<File, Error> {
    Ok(toml::from_str(text)?)
}

/// A validated override entry.
pub(crate) struct Checked<'a> {
    entry: &'a Override,
    action: Action<'a>,
}

/// Checks every entry: citation, instance name and exactly one valid action.
pub(crate) fn check(file: &File) -> Result<Vec<Checked<'_>>, Error> {
    check_entries(&file.overrides, &file.block.instances)
}

/// Checks every entry of `overrides` for the peripherals `instances`: citation, instance name and exactly one valid
/// action.
fn check_entries<'a>(
    overrides: &'a [Override],
    instances: &[String],
) -> Result<Vec<Checked<'a>>, Error> {
    check_each(overrides, |p| {
        if instances.iter().any(|i| i == p) {
            Ok(())
        } else {
            Err(format!("unknown instance `{p}`"))
        }
    })
}

/// Checks every entry of a stub's `overrides`, which apply to the peripheral and its secure alias alike: citation
/// and exactly one valid action, and no `peripheral`. A stub takes no `requires`, `survives`, or `unmodeled`: it has
/// no parameters and one reset kind, and every register of it is `unmodeled` already.
pub(crate) fn check_stub_entries(overrides: &[Override]) -> Result<Vec<Checked<'_>>, Error> {
    let checked = check_each(overrides, |_| {
        Err(
            "a stub's override applies to the peripheral and its secure alias alike: \
             `peripheral` is not taken"
                .to_owned(),
        )
    })?;
    for (n, c) in (1..).zip(&checked) {
        let refused = match c.action {
            Action::Field(_, FieldAction::Requires(_)) => "`requires`: a stub has no parameters",
            Action::Reg(RegAction::Survives(_)) | Action::Field(_, FieldAction::Survives(_)) => {
                "`survives`: a stub has one reset kind"
            }
            Action::Reg(RegAction::Unmodeled) => {
                "`unmodeled`: every register of a stub is unmodeled"
            }
            _ => continue,
        };
        let msg = format!("a stub's override takes no {refused}");
        return Err(Error::Override { n, msg });
    }
    Ok(checked)
}

/// Checks every entry of `overrides`: citation, the instance it names by `peripheral`, and exactly one valid action.
fn check_each(
    overrides: &[Override],
    peripheral: impl Fn(&str) -> Result<(), String>,
) -> Result<Vec<Checked<'_>>, Error> {
    let mut checked = Vec::new();
    for (i, o) in overrides.iter().enumerate() {
        let fail = |msg: String| Error::Override { n: i + 1, msg };
        if o.source.trim().is_empty() {
            return Err(fail("`source` must cite the document".to_owned()));
        }
        if let Some(p) = &o.peripheral {
            peripheral(p).map_err(fail)?;
        }
        checked.push(Checked {
            entry: o,
            action: o.action().map_err(fail)?,
        });
    }
    Ok(checked)
}

impl Override {
    fn action(&self) -> Result<Action<'_>, String> {
        let set = [
            self.mode.is_some(),
            self.add.is_some(),
            self.remove == Some(true),
            self.reset.is_some(),
            self.rename.is_some(),
            self.requires.is_some(),
            self.survives.is_some(),
            self.unmodeled == Some(true),
        ];
        if set.iter().filter(|&&s| s).count() != 1 {
            return Err(ONE_ACTION.to_owned());
        }
        let mode = self.mode.as_deref().map(Mode::parse).transpose()?;
        let rename = self.rename.as_deref().unwrap_or_default();
        let survives = self.survives.as_deref().map(kinds).transpose()?;
        if let Some(field) = &self.field {
            if let Some(kinds) = survives {
                return Ok(Action::Field(field, FieldAction::Survives(kinds)));
            }
            return Ok(Action::Field(field, self.field_action(mode, rename)?));
        }
        if self.requires.is_some() {
            return Err("`requires` applies to fields, not registers".to_owned());
        }
        if let Some(kinds) = survives {
            return Ok(Action::Reg(RegAction::Survives(kinds)));
        }
        if self.unmodeled == Some(true) {
            return Ok(Action::Reg(RegAction::Unmodeled));
        }
        Ok(if let Some(m) = mode {
            Action::Reg(RegAction::Mode(m))
        } else if let Some(add) = &self.add {
            let (None, None, Some(offset)) = (add.lsb, add.width, add.offset) else {
                return Err(
                    "a register `add` takes `offset`, `access` and optional `reset`".to_owned(),
                );
            };
            Action::NewReg {
                offset,
                reset: add.reset.unwrap_or(0),
                mode: Mode::parse(&add.access)?,
            }
        } else if self.remove == Some(true) {
            Action::RemoveReg
        } else if let Some(value) = self.reset {
            Action::Reg(RegAction::Reset(value))
        } else {
            Action::Reg(RegAction::Rename(rename))
        })
    }

    fn field_action<'a>(
        &'a self,
        mode: Option<Mode>,
        rename: &'a str,
    ) -> Result<FieldAction<'a>, String> {
        Ok(if let Some(m) = mode {
            FieldAction::Mode(m)
        } else if let Some(add) = &self.add {
            let (Some(lsb), Some(width), None, None) = (add.lsb, add.width, add.offset, add.reset)
            else {
                return Err("a field `add` takes `lsb`, `width` and `access`".to_owned());
            };
            FieldAction::Add {
                lsb,
                width,
                mode: Mode::parse(&add.access)?,
            }
        } else if self.remove == Some(true) {
            FieldAction::Remove
        } else if self.rename.is_some() {
            FieldAction::Rename(rename)
        } else if let Some(requires) = &self.requires {
            let texts = requires.as_slice();
            if texts.is_empty() {
                return Err("`requires = []` names no `PARAM = VARIANT`".to_owned());
            }
            let any = texts
                .iter()
                .map(|r| requirement(r))
                .collect::<Result<_, _>>()?;
            FieldAction::Requires(Requires { any, from: 0 })
        } else if self.unmodeled == Some(true) {
            return Err("`unmodeled = true` applies to registers, not fields".to_owned());
        } else {
            return Err("`reset` applies to registers, not fields".to_owned());
        })
    }

    /// Applies the override to `inst` if it targets it.
    fn apply(&self, action: Action<'_>, inst: &mut Instance) -> Result<(), String> {
        if self.peripheral.as_ref().is_some_and(|p| *p != inst.name) {
            return Ok(());
        }
        if let Action::NewReg {
            offset,
            reset,
            mode,
        } = action
        {
            if inst.reg_mut(&self.reg).is_some() {
                return Err(format!("register {} already exists", self.reg));
            }
            inst.regs.push(Reg {
                name: self.reg.clone(),
                offset,
                dim: None,
                reset,
                fields: vec![Field::new(self.reg.clone(), (0, 32), mode, Vec::new())],
                survives: Vec::new(),
                unmodeled: false,
            });
            return Ok(());
        }
        let Some(reg) = inst.reg_mut(&self.reg) else {
            return Err(format!("unknown register {}", self.reg));
        };
        match action {
            Action::Reg(RegAction::Mode(mode)) => reg.fields.iter_mut().for_each(|f| f.mode = mode),
            Action::Reg(RegAction::Reset(value)) => reg.reset = value,
            Action::Reg(RegAction::Rename(name)) => name.clone_into(&mut reg.name),
            Action::Reg(RegAction::Survives(kinds)) => kinds.clone_into(&mut reg.survives),
            Action::Reg(RegAction::Unmodeled) => reg.unmodeled = true,
            Action::Field(name, action) => apply_field(action, reg, name)?,
            Action::RemoveReg | Action::NewReg { .. } => inst.regs.retain(|r| r.name != self.reg),
        }
        Ok(())
    }
}

fn apply_field(action: FieldAction<'_>, reg: &mut Reg, name: &str) -> Result<(), String> {
    if let FieldAction::Add { lsb, width, mode } = action {
        if reg.field_mut(name).is_some() {
            return Err(format!("field {}.{name} already exists", reg.name));
        }
        reg.fields
            .push(Field::new(name.to_owned(), (lsb, width), mode, Vec::new()));
        return Ok(());
    }
    let reg_name = reg.name.clone();
    let Some(field) = reg.field_mut(name) else {
        return Err(format!("unknown field {reg_name}.{name}"));
    };
    match action {
        FieldAction::Mode(mode) => field.mode = mode,
        FieldAction::Rename(new) => new.clone_into(&mut field.name),
        FieldAction::Requires(requires) => field.requires = Some(requires),
        FieldAction::Survives(kinds) => kinds.clone_into(&mut field.survives),
        FieldAction::Remove | FieldAction::Add { .. } => reg.fields.retain(|f| f.name != name),
    }
    Ok(())
}

/// The parameter and variant of `requires = "PARAM = VARIANT"`.
fn requirement(text: &str) -> Result<(String, String), String> {
    match text.split_once('=').map(|(p, v)| (p.trim(), v.trim())) {
        Some((param, variant)) if is_ident(param) && is_ident(variant) => {
            Ok((param.to_owned(), variant.to_owned()))
        }
        _ => Err(format!("`requires = \"{text}\"` is not `PARAM = VARIANT`")),
    }
}

/// The reset kinds of `survives = [..]`: at least one, each a name.
fn kinds(kinds: &[String]) -> Result<&[String], String> {
    if kinds.is_empty() || !kinds.iter().all(|k| is_ident(k)) {
        return Err("`survives` lists one or more reset kinds by name".to_owned());
    }
    Ok(kinds)
}

/// Whether `s` is a Rust identifier of ASCII letters, digits, and underscores.
pub(crate) fn is_ident(s: &str) -> bool {
    s.chars()
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Whether `s` names a type by its path: names joined by `::` (`PinNumber`, `crate::Pin`).
pub(crate) fn is_path(s: &str) -> bool {
    s.split("::").all(is_ident)
}

/// Applies all overrides in file order.
pub(crate) fn apply(checked: &[Checked<'_>], inst: &mut Instance) -> Result<(), Error> {
    for (i, c) in checked.iter().enumerate() {
        c.entry
            .apply(c.action.clone(), inst)
            .map_err(|msg| Error::Override {
                n: i + 1,
                msg: format!("{}: {msg}", inst.name),
            })?;
    }
    Ok(())
}

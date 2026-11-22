//! Intermediate representation: one register block per instance, after overrides, plus validation.

use crate::Error;
use std::collections::BTreeMap;

/// Bus access of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Access {
    ReadWrite,
    ReadOnly,
    WriteOnly,
}

/// Write modifier of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WriteMod {
    Store,
    OneToClear,
    ZeroToClear,
    OneToSet,
    OneToToggle,
}

/// Read action of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ReadAction {
    None,
    Clear,
    Set,
}

/// The full mode of a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mode {
    pub access: Access,
    pub write_once: bool,
    pub write: WriteMod,
    pub read: ReadAction,
}

impl Mode {
    pub(crate) const RW: Self = Self {
        access: Access::ReadWrite,
        write_once: false,
        write: WriteMod::Store,
        read: ReadAction::None,
    };

    /// Read-only: no write behavior, no read action.
    pub(crate) const RO: Self = Self {
        access: Access::ReadOnly,
        ..Self::RW
    };

    /// Parses an override mode: `+`-separated tokens `rw | ro | wo`, `wonce`, `w1c | w0c | w1s | w1t`,
    /// `rc | rs` (each category at most once).
    pub(crate) fn parse(s: &str) -> Result<Self, String> {
        let mut mode = Self::RW;
        let mut seen = [false; 4];
        for token in s.split('+').map(str::trim) {
            let Some(aspect) = mode.apply(token) else {
                return Err(format!("unknown mode token `{token}` in `{s}`"));
            };
            if std::mem::replace(&mut seen[aspect], true) {
                return Err(format!("mode `{s}` sets one aspect twice"));
            }
        }
        mode.check()
            .map(|()| mode)
            .map_err(|e| format!("mode `{s}`: {e}"))
    }

    /// Applies one mode token. Returns the aspect it sets (0 access, 1 write-once, 2 write modifier, 3 read
    /// action), or `None` for an unknown token.
    fn apply(&mut self, token: &str) -> Option<usize> {
        let (aspect, apply): (usize, fn(&mut Self)) = match token {
            "rw" => (0, |m| m.access = Access::ReadWrite),
            "ro" => (0, |m| m.access = Access::ReadOnly),
            "wo" => (0, |m| m.access = Access::WriteOnly),
            "wonce" => (1, |m| m.write_once = true),
            "w1c" => (2, |m| m.write = WriteMod::OneToClear),
            "w0c" => (2, |m| m.write = WriteMod::ZeroToClear),
            "w1s" => (2, |m| m.write = WriteMod::OneToSet),
            "w1t" => (2, |m| m.write = WriteMod::OneToToggle),
            "rc" => (3, |m| m.read = ReadAction::Clear),
            "rs" => (3, |m| m.read = ReadAction::Set),
            _ => return None,
        };
        apply(self);
        Some(aspect)
    }

    /// Rejects combinations without a meaning.
    pub(crate) fn check(self) -> Result<(), &'static str> {
        match self.access {
            Access::ReadOnly if self.write != WriteMod::Store || self.write_once => {
                Err("a read-only field has no write behavior")
            }
            Access::WriteOnly if self.read != ReadAction::None => {
                Err("a write-only field has no read action")
            }
            _ => Ok(()),
        }
    }
}

/// The condition under which a field exists: one or more parameters with a variant, of which any one holds, for
/// the elements of a field array from `from` on (0: every element; the register list's `requires(..) from N`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Requires {
    pub any: Vec<(String, String)>,
    pub from: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Field {
    pub name: String,
    pub lsb: u32,
    pub width: u32,
    pub mode: Mode,
    /// Enumerated values `(name, value)`, empty if none.
    pub values: Vec<(String, u32)>,
    /// The condition the field exists under (`requires(synchronous = Present | smartcard = Present)` of the
    /// register list), `None` for a field every instance has.
    pub requires: Option<Requires>,
    /// The reset kinds the field survives (`survives(System)` of the register list), empty for none.
    pub survives: Vec<String>,
}

impl Field {
    /// A field of no parameter that survives no reset kind.
    pub(crate) const fn new(
        name: String,
        bits: (u32, u32),
        mode: Mode,
        values: Vec<(String, u32)>,
    ) -> Self {
        Self {
            name,
            lsb: bits.0,
            width: bits.1,
            mode,
            values,
            requires: None,
            survives: Vec::new(),
        }
    }

    /// Mask of the field in register position.
    pub(crate) fn mask(&self) -> u32 {
        (u32::MAX >> (32 - self.width)) << self.lsb
    }
}

/// Element count and stride of a register array (SVD `dim`, `dimIncrement`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Dim {
    pub len: u32,
    pub stride: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Reg {
    pub name: String,
    /// Offset of the register (of element 0 of an array).
    pub offset: u32,
    /// `Some` for a register array: every element has the reset value and fields of the register.
    pub dim: Option<Dim>,
    pub reset: u32,
    pub fields: Vec<Field>,
    /// The reset kinds the whole register survives (`survives(System)` of the register list), empty for none.
    pub survives: Vec<String>,
    /// The model has no behavior for the register (`unmodeled` of the register list): storage whose first access
    /// warns.
    pub unmodeled: bool,
}

impl Reg {
    pub(crate) fn implemented(&self) -> u32 {
        self.fields.iter().fold(0, |m, f| m | f.mask())
    }
    pub(crate) fn field_mut(&mut self, name: &str) -> Option<&mut Field> {
        self.fields.iter_mut().find(|f| f.name == name)
    }

    /// The offsets of the register or of every array element (`None` if one leaves the 32-bit window).
    pub(crate) fn element_offsets(&self) -> Option<Vec<u32>> {
        let Dim { len, stride } = self.dim.unwrap_or(Dim { len: 1, stride: 4 });
        (0..len)
            .map(|n| n.checked_mul(stride)?.checked_add(self.offset))
            .collect()
    }
}

/// One instance (SVD peripheral) of the block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Instance {
    pub name: String,
    pub base: u32,
    /// The size of its window: its SVD `addressBlock`.
    pub window: u32,
    pub regs: Vec<Reg>,
}

impl Instance {
    pub(crate) fn reg_mut(&mut self, name: &str) -> Option<&mut Reg> {
        self.regs.iter_mut().find(|r| r.name == name)
    }

    /// Sorts registers by offset and fields by bit position, then checks the layout.
    pub(crate) fn finish(&mut self) -> Result<(), Error> {
        self.regs.sort_by_key(|r| r.offset);
        let inst = &self.name;
        self.regs.iter_mut().try_for_each(|reg| reg.finish(inst))?;
        self.check_names_and_offsets()
    }

    /// Register names are unique and no two registers (or array elements) share an offset.
    fn check_names_and_offsets(&self) -> Result<(), Error> {
        let inst = &self.name;
        if let Some(r) = first_duplicate(&self.regs, |r| &r.name) {
            return Err(Error::Invalid(format!(
                "{inst}: duplicate register name {}",
                r.name
            )));
        }
        let mut elements = Vec::new();
        for r in &self.regs {
            let offsets = r.element_offsets().ok_or_else(|| {
                Error::Invalid(format!(
                    "{inst}.{}: the array leaves the 32-bit window",
                    r.name
                ))
            })?;
            elements.extend(offsets.into_iter().map(|o| (o, &r.name)));
        }
        let mut taken: BTreeMap<u32, &String> = BTreeMap::new();
        match elements
            .into_iter()
            .find_map(|(o, name)| Some((o, taken.insert(o, name)?, name)))
        {
            Some((o, first, second)) => Err(Error::Invalid(format!(
                "{inst}: registers {first} and {second} share offset {o:#x} (remove or rename one with an \
                 override)"
            ))),
            None => Ok(()),
        }
    }
}

impl Reg {
    /// Sorts the fields by bit position and checks alignment, field names, field bits and the reset value;
    /// `inst` names the instance in errors.
    fn finish(&mut self, inst: &str) -> Result<(), Error> {
        let at = format!("{inst}.{}", self.name);
        if let Some(Dim { stride, .. }) = self.dim
            && (stride == 0 || !stride.is_multiple_of(4))
        {
            return Err(Error::Invalid(format!(
                "{at}: array stride {stride:#x} is not a non-zero multiple of 4"
            )));
        }
        if !self.offset.is_multiple_of(4) {
            return Err(Error::Invalid(format!(
                "{at}: offset {:#x} is not word aligned",
                self.offset
            )));
        }
        if let Some(f) = first_duplicate(&self.fields, |f| &f.name) {
            return Err(Error::Invalid(format!(
                "{at}: duplicate field name {}",
                f.name
            )));
        }
        self.fields.sort_by_key(|f| f.lsb);
        let used = self.field_bits(&at)?;
        if self.reset & !used != 0 {
            return Err(Error::Invalid(format!(
                "{at}: reset value {:#010x} sets bits outside the fields ({used:#010x})",
                self.reset
            )));
        }
        Ok(())
    }

    /// The bits covered by the fields; every field lies inside the register and overlaps no other.
    fn field_bits(&self, at: &str) -> Result<u32, Error> {
        let mut used = 0u32;
        for f in &self.fields {
            if f.width == 0 || f.lsb + f.width > 32 {
                return Err(Error::Invalid(format!(
                    "{at}.{}: bits outside the register",
                    f.name
                )));
            }
            if used & f.mask() != 0 {
                return Err(Error::Invalid(format!(
                    "{at}.{}: overlaps another field",
                    f.name
                )));
            }
            used |= f.mask();
        }
        Ok(used)
    }
}

/// The first item whose name an earlier item already has.
fn first_duplicate<T>(items: &[T], name: impl Fn(&T) -> &String) -> Option<&T> {
    items
        .iter()
        .enumerate()
        .find_map(|(i, x)| items[..i].iter().any(|y| name(y) == name(x)).then_some(x))
}

/// A register block: its instances, and per register the union of their fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Block {
    pub name: String,
    pub instances: Vec<Instance>,
    /// Per register: the fields of all instances (same name ⇒ same layout and mode).
    pub fields: Vec<Vec<Field>>,
}

impl Block {
    /// Checks that all instances share the register layout and the window size, and that a field means the same
    /// everywhere.
    pub(crate) fn new(name: String, instances: Vec<Instance>) -> Result<Self, Error> {
        let Some(first) = instances.first() else {
            return Err(Error::Invalid(format!("block {name}: no instances")));
        };
        let same_layout = |i: &Instance| {
            i.regs.len() == first.regs.len()
                && i.regs.iter().zip(&first.regs).all(|(r, f)| {
                    (&r.name, r.offset, r.dim, &r.survives, r.unmodeled)
                        == (&f.name, f.offset, f.dim, &f.survives, f.unmodeled)
                })
        };
        let mut fields: Vec<Vec<Field>> = first.regs.iter().map(|_| Vec::new()).collect();
        for inst in &instances {
            if !same_layout(inst) {
                return Err(Error::Invalid(format!(
                    "{}: register layout differs from {} (use a separate block)",
                    inst.name, first.name
                )));
            }
            if inst.window != first.window {
                return Err(Error::Invalid(format!(
                    "{}: window {:#x} differs from {}'s {:#x} (use a separate block)",
                    inst.name, inst.window, first.name, first.window
                )));
            }
            for (union, reg) in fields.iter_mut().zip(&inst.regs) {
                merge_fields(union, reg, &inst.name)?;
            }
        }
        for union in &mut fields {
            union.sort_by_key(|f| f.lsb);
        }
        Ok(Self {
            name,
            instances,
            fields,
        })
    }
}

/// Adds the fields of `reg` (of instance `inst`) to `union`; a field another instance already has must match.
fn merge_fields(union: &mut Vec<Field>, reg: &Reg, inst: &str) -> Result<(), Error> {
    for f in &reg.fields {
        match union.iter().find(|g| g.name == f.name) {
            Some(g)
                if g.lsb != f.lsb
                    || g.width != f.width
                    || g.mode != f.mode
                    || g.values != f.values
                    || g.requires != f.requires
                    || g.survives != f.survives =>
            {
                return Err(Error::Invalid(format!(
                    "{inst}.{}.{}: field differs from another instance",
                    reg.name, f.name
                )));
            }
            Some(_) => {}
            None => union.push(f.clone()),
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_mode_token_parses() {
        let m = |s| Mode::parse(s).unwrap();
        assert_eq!(m("w0c").write, WriteMod::ZeroToClear);
        assert_eq!(m("w1s").write, WriteMod::OneToSet);
        assert_eq!(m("w1t").write, WriteMod::OneToToggle);
        assert_eq!(m("w1c").write, WriteMod::OneToClear);
        assert_eq!(m("ro + rc").read, ReadAction::Clear);
        assert_eq!(m("rs").read, ReadAction::Set);
        assert!(m("wo+wonce").write_once);
        assert_eq!(m("rw"), Mode::RW);
    }
}

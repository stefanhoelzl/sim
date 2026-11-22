//! SVD and `stubs.toml` → the Default Stubs (`svd2regs --stubs`, peripheral-model.md "Default stub"): per
//! stubbed peripheral its window and its registers, one entry per register or array element (`derivedFrom`
//! resolved by [`crate::svd::instance`]), with the reset values and field modes of the SVD, corrected by the
//! entry's cited overrides. Peripherals with equal registers and windows share one generated `#[model]` module
//! ([`crate::stub_emit`]).
//!
//! The input names the stubbed peripherals:
//!
//! ```toml
//! [[stub]]
//! name = "pka"                         # the part name
//! instance = "PKA"                     # the SVD peripheral
//! secure = "SEC_PKA"                   # optional: its secure alias, the same registers placed again
//! slot = { size = 0x2000, cite = "RM0456 r7 §2.3.2 Table 6 p.146" }
//!                                      # optional: the window, where the SVD block is only the register span
//! composite = false                    # optional: the board places it itself, outside its `Stubs` (default true)
//!
//! [[stub.override]]                    # optional: a correction of the SVD, in the format of `overrides.rs`
//!                                      # without `peripheral`, `requires`, `survives`, and `unmodeled`
//! reg = "DBGMCU_DBG_AUTH_HOST"         # applied to the peripheral and its secure alias
//! field = "AUTH_KEY"
//! mode = "wo"
//! source = "RM0456 r7 §75.12.4 p.3622"
//! ```

use crate::Error;
use crate::ir::{Instance, Mode, Reg};
use crate::overrides::{self, Checked, Override};
use crate::svd;
use serde::Deserialize;
use svd_parser::svd::Device;

/// The file `stubs.toml`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    stub: Vec<Spec>,
}

/// One `[[stub]]` entry.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Spec {
    name: String,
    instance: String,
    secure: Option<String>,
    slot: Option<Slot>,
    #[serde(default = "in_composite")]
    composite: bool,
    #[serde(rename = "override", default)]
    overrides: Vec<Override>,
}

/// The default of `composite`: the board's `Stubs` holds the stub.
const fn in_composite() -> bool {
    true
}

/// The reference manual's slot of a peripheral whose SVD block is only its register span.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Slot {
    size: u32,
    cite: String,
}

/// One field of a stub register: its name, its bits, and its SVD mode.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct StubField {
    pub(crate) name: String,
    pub(crate) lsb: u32,
    pub(crate) width: u32,
    pub(crate) mode: Mode,
}

/// One register (or array element) of a stub: its name, offset, reset value, and fields.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) offset: u32,
    pub(crate) reset: u32,
    pub(crate) fields: Vec<StubField>,
}

/// What decides whether two peripherals share a module: the window size and the registers, sorted by offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(crate) size: u32,
    pub(crate) entries: Vec<Entry>,
}

/// A window: its base address and size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct At {
    pub(crate) base: u32,
    pub(crate) size: u32,
}

/// One stubbed peripheral: its part name, its SVD name, its windows, the module that models it, and whether the
/// board's `Stubs` holds it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Placed {
    pub(crate) name: String,
    pub(crate) instance: String,
    pub(crate) window: At,
    /// The window of the secure alias.
    pub(crate) secure: Option<At>,
    /// Where the window is the slot of `stubs.toml`: the slot's citation.
    pub(crate) cite: Option<String>,
    /// The index of its module in [`Stubs::modules`].
    pub(crate) module: usize,
    pub(crate) composite: bool,
}

/// A generated module: its name and its layout.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Module {
    pub(crate) name: String,
    pub(crate) layout: Layout,
}

/// The Default Stubs: the modules and the stubbed peripherals, in the order of `stubs.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Stubs {
    pub(crate) modules: Vec<Module>,
    pub(crate) placed: Vec<Placed>,
}

/// The Default Stubs of the peripherals `toml` names, from the SVD `device` (widened, [`svd::widened`]).
///
/// # Errors
/// [`Error::Toml`] for an input that doesn't parse; [`Error::Invalid`] for a name or an instance given twice, an
/// instance the SVD doesn't have, a secure alias whose registers differ from its peripheral's, a register that is
/// not a word inside the window, or a window without exactly one address block.
pub(crate) fn stubs(device: &Device, toml: &str) -> Result<Stubs, Error> {
    let file: File = toml::from_str(toml)?;
    unique(file.stub.iter().map(|s| s.name.as_str()), "name")?;
    unique(
        file.stub
            .iter()
            .flat_map(|s| std::iter::once(&s.instance).chain(&s.secure))
            .map(String::as_str),
        "instance",
    )?;
    let windows = svd::windows(device)?;
    let window = |name: &str| {
        windows
            .iter()
            .find(|w| w.0 == name)
            .map(|&(_, base, size)| At { base, size })
            .ok_or_else(|| {
                Error::Invalid(format!("stubs.toml: {name}: no such peripheral in the SVD"))
            })
    };
    let mut stubs = Stubs {
        modules: Vec::new(),
        placed: Vec::new(),
    };
    for spec in &file.stub {
        let fixes = overrides::check_stub_entries(&spec.overrides)?;
        let svd_window = window(&spec.instance)?;
        let size = spec.slot.as_ref().map_or(svd_window.size, |s| s.size);
        let layout = layout(&corrected(device, &spec.instance, &fixes)?, size)?;
        let secure = match &spec.secure {
            Some(alias) => {
                let at = window(alias)?;
                let inst = corrected(device, alias, &fixes)?;
                Some(secure(&inst, &spec.instance, &layout, at)?)
            }
            None => None,
        };
        let module = stubs.module(&spec.instance, layout);
        stubs.placed.push(Placed {
            name: spec.name.clone(),
            instance: spec.instance.clone(),
            window: At { size, ..svd_window },
            secure,
            cite: spec.slot.as_ref().map(|s| s.cite.clone()),
            module,
            composite: spec.composite,
        });
    }
    stubs.name_modules();
    Ok(stubs)
}

/// The SVD peripheral `name` of `device` with the stub's overrides `fixes` applied.
///
/// # Errors
/// [`Error::Invalid`] for a peripheral the SVD doesn't have, [`Error::Override`] for an override that doesn't apply.
fn corrected(device: &Device, name: &str, fixes: &[Checked<'_>]) -> Result<Instance, Error> {
    let mut inst = svd::instance(device, name)?;
    overrides::apply(fixes, &mut inst)?;
    Ok(inst)
}

/// The window of the secure alias `alias` of `instance` and its layout `of`: at the SVD's base `at`, of the layout's
/// size.
///
/// # Errors
/// [`Error::Invalid`] where its registers differ from `instance`'s.
fn secure(alias: &Instance, instance: &str, of: &Layout, at: At) -> Result<At, Error> {
    if layout(alias, of.size)? != *of {
        return Err(Error::Invalid(format!(
            "stubs.toml: {}: the registers differ from those of {instance}",
            alias.name
        )));
    }
    Ok(At {
        size: of.size,
        ..at
    })
}

impl Stubs {
    /// The index of the module of `layout`, a new one (named after `instance` until [`Self::name_modules`]) where no
    /// module has it.
    fn module(&mut self, instance: &str, layout: Layout) -> usize {
        if let Some(i) = self.modules.iter().position(|m| m.layout == layout) {
            return i;
        }
        self.modules.push(Module {
            name: instance.to_ascii_lowercase(),
            layout,
        });
        self.modules.len() - 1
    }

    /// Names each module after its first peripheral without the trailing digits (`i2c` for I2C1 to I2C4), or with
    /// them where two modules would get the same name (`tim1`, `tim15`). An SVD name starts with a letter, so a stem is
    /// never empty.
    fn name_modules(&mut self) {
        let stems: Vec<String> = self.modules.iter().map(|m| stem(&m.name)).collect();
        for (m, own) in self.modules.iter_mut().zip(&stems) {
            if stems.iter().filter(|s| *s == own).count() == 1 {
                m.name.clone_from(own);
            }
        }
    }
}

/// `name` without its trailing digits and underscores.
fn stem(name: &str) -> String {
    name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_')
        .to_owned()
}

/// An error where an item of `items` comes twice; `what` names the key.
fn unique<'a>(items: impl Iterator<Item = &'a str>, what: &str) -> Result<(), Error> {
    let mut seen = std::collections::BTreeSet::new();
    for item in items {
        if !seen.insert(item) {
            return Err(Error::Invalid(format!(
                "stubs.toml: {what} {item} comes twice"
            )));
        }
    }
    Ok(())
}

/// The layout of `inst` in its window of `size` bytes: its registers expanded to one entry per array element,
/// sorted by offset.
///
/// # Errors
/// [`Error::Invalid`] for a register that is not word aligned or not inside the window. Of registers sharing an
/// offset (SVD alternates) the first in document order stands for the word; reset bits outside the fields are
/// read-only bits.
fn layout(inst: &Instance, size: u32) -> Result<Layout, Error> {
    let mut entries = Vec::new();
    for reg in &inst.regs {
        entries.extend(elements(&inst.name, reg, size)?);
    }
    // Alternates (SVD registers sharing an offset) describe one storage word: the first in document order stands
    // for it (the sort is stable).
    entries.sort_by_key(|e| e.offset);
    entries.dedup_by_key(|e| e.offset);
    Ok(Layout { size, entries })
}

/// The entries of register `reg` of peripheral `p` (one per array element, named `<reg><n>`).
fn elements(p: &str, reg: &Reg, size: u32) -> Result<Vec<Entry>, Error> {
    let at = format!("{p}.{}", reg.name);
    let offsets = reg
        .element_offsets()
        .ok_or_else(|| Error::Invalid(format!("{at}: the array leaves the 32-bit window")))?;
    let fields = fields(reg);
    let array = reg.dim.is_some();
    offsets
        .into_iter()
        .enumerate()
        .map(|(n, offset)| {
            if !offset.is_multiple_of(4) || offset.checked_add(4).is_none_or(|end| end > size) {
                return Err(Error::Invalid(format!(
                    "{at}: offset {offset:#x} is not a word inside the {size:#x}-byte window"
                )));
            }
            Ok(Entry {
                name: if array {
                    format!("{}{n}", reg.name)
                } else {
                    reg.name.clone()
                },
                offset,
                reset: reg.reset,
                fields: fields.clone(),
            })
        })
        .collect()
}

/// The fields of `reg`, sorted by bit position: the SVD's, and a read-only field `RESET_<lsb>` for each run of
/// bits the reset value sets outside them (the SVD says they read as set, and they keep their value).
fn fields(reg: &Reg) -> Vec<StubField> {
    let mut fields: Vec<StubField> = reg
        .fields
        .iter()
        .map(|f| StubField {
            name: f.name.clone(),
            lsb: f.lsb,
            width: f.width,
            mode: f.mode,
        })
        .collect();
    let mut unnamed = reg.reset & !reg.implemented();
    while unnamed != 0 {
        let lsb = unnamed.trailing_zeros();
        let width = (unnamed >> lsb).trailing_ones();
        fields.push(StubField {
            name: format!("RESET_{lsb}"),
            lsb,
            width,
            mode: Mode::RO,
        });
        unnamed &= !((u32::MAX >> (32 - width)) << lsb);
    }
    fields.sort_by_key(|f| f.lsb);
    fields
}

#[cfg(test)]
#[path = "stubs_tests.rs"]
mod tests;

//! SVD (via `svd-parser`, register properties expanded) → [`Instance`]. `derivedFrom` peripherals are
//! resolved here; register arrays (`dim` registers) and arrays of register groups (`dim` clusters) become
//! register arrays ([`Dim`]): a group array gives one array per register of the group, all with the
//! group's stride.

use crate::Error;
use crate::ir::{Access, Dim, Field, Instance, Mode, ReadAction, Reg, WriteMod};
use svd_parser::expand::{Index, derive_peripheral};
use svd_parser::svd::{
    self, ClusterInfo, DimElement, MaybeArray, ModifiedWriteValues, RegisterCluster, RegisterInfo,
};

/// Parses an SVD document and expands inherited register properties (arrays stay arrays).
pub(crate) fn parse(xml: &str) -> Result<svd::Device, Error> {
    let config = svd_parser::Config::default().expand_properties(true);
    svd_parser::parse_with_config(xml, &config).map_err(|e| Error::Svd(format!("{e:#}")))
}

/// The registers and the window of peripheral `name`, before overrides.
pub(crate) fn instance(device: &svd::Device, name: &str) -> Result<Instance, Error> {
    let invalid = |msg: &str| Error::Invalid(format!("{name}: {msg}"));
    let p = device
        .peripherals
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| invalid("no such peripheral in the SVD"))?;
    let p = resolved(&Index::create(device), p)?;
    let base = base(&p)?;
    let mut regs = Vec::new();
    for rc in p.registers.as_deref().unwrap_or_default() {
        match rc {
            RegisterCluster::Register(r) => regs.push(array_register(name, r)?),
            RegisterCluster::Cluster(MaybeArray::Array(c, dim)) => {
                regs.extend(cluster_registers(name, c, dim)?);
            }
            RegisterCluster::Cluster(MaybeArray::Single(c)) => {
                let msg = format!("cluster {} without `dim` is not supported", c.name);
                return Err(invalid(&msg));
            }
        }
    }
    Ok(Instance {
        name: name.to_owned(),
        base,
        window: window(&p)?,
        regs,
    })
}

/// The address window of every peripheral in document order: name, `baseAddress` and the size of its one
/// `addressBlock` (`derivedFrom` resolved). Several blocks or a block at a non-zero offset are rejected, not
/// merged.
pub(crate) fn windows(device: &svd::Device) -> Result<Vec<(String, u32, u32)>, Error> {
    if device.address_unit_bits != 8 {
        let msg = format!(
            "addressUnitBits {}: only byte addressing is supported",
            device.address_unit_bits
        );
        return Err(Error::Invalid(msg));
    }
    let index = Index::create(device);
    device
        .peripherals
        .iter()
        .map(|p| {
            let p = resolved(&index, p)?;
            Ok((p.name.clone(), base(&p)?, window(&p)?))
        })
        .collect()
}

/// The size of the window of `p` (`derivedFrom` resolved): the size of its one `addressBlock`, at offset 0.
fn window(p: &svd::Peripheral) -> Result<u32, Error> {
    match p.address_block.as_deref() {
        Some([block]) if block.offset == 0 => Ok(block.size),
        _ => Err(Error::Invalid(format!(
            "{}: a window needs exactly one addressBlock, at offset 0",
            p.name
        ))),
    }
}

/// `device` with every register narrower than 32 bits widened to 32 bits: its fields stay, the bits above them
/// are reserved (the bus view of a narrow register in a word-addressed window, e.g. a 16-bit timer register); a
/// narrow register without fields becomes one field of the whole word, as a 32-bit one.
pub(crate) fn widened(device: &svd::Device) -> svd::Device {
    fn widen(rcs: &mut [RegisterCluster]) {
        for rc in rcs {
            match rc {
                RegisterCluster::Register(r) if r.properties.size.is_some_and(|size| size < 32) => {
                    r.properties.size = Some(32);
                }
                RegisterCluster::Register(_) => {}
                RegisterCluster::Cluster(c) => widen(&mut c.children),
            }
        }
    }
    let mut device = device.clone();
    for p in &mut device.peripherals {
        if let Some(regs) = p.registers.as_mut() {
            widen(regs);
        }
    }
    device
}

/// Peripheral `p` with `derivedFrom` resolved.
fn resolved(index: &Index<'_>, p: &svd::Peripheral) -> Result<svd::Peripheral, Error> {
    let mut p = p.clone();
    if let Some(from) = p.derived_from.take() {
        derive_peripheral(&mut p, &from, index)
            .map_err(|e| Error::Svd(format!("{}: {e:#}", p.name)))?;
    }
    Ok(p)
}

/// The `baseAddress` of `p`.
#[expect(
    clippy::map_err_ignore,
    reason = "the message names the peripheral and the limit; the conversion error only says out of range"
)]
fn base(p: &svd::Peripheral) -> Result<u32, Error> {
    u32::try_from(p.base_address)
        .map_err(|_| Error::Invalid(format!("{}: base address does not fit 32 bits", p.name)))
}

/// A register or a register array of peripheral `p`.
fn array_register(p: &str, r: &svd::Register) -> Result<Reg, Error> {
    let at = format!("{p}.{}", r.name);
    match r {
        MaybeArray::Single(info) => register(&at, info, r.name.clone()),
        MaybeArray::Array(info, d) => {
            let mut reg = register(&at, info, array_name(&r.name))?;
            reg.dim = Some(dim(d));
            Ok(reg)
        }
    }
}

/// The registers of the group array `c` of peripheral `p`: one register array per register of the group
/// (named `<group>_<register>`), at the group's stride.
fn cluster_registers(p: &str, c: &ClusterInfo, d: &DimElement) -> Result<Vec<Reg>, Error> {
    let invalid = |msg: &str| Error::Invalid(format!("{p}.{}: {msg}", c.name));
    if c.derived_from.is_some() {
        return Err(invalid("derivedFrom clusters are not supported"));
    }
    let group = array_name(&c.name);
    c.children
        .iter()
        .map(|rc| {
            let RegisterCluster::Register(MaybeArray::Single(r)) = rc else {
                return Err(invalid(
                    "arrays and clusters inside a cluster array are not supported",
                ));
            };
            let at = format!("{p}.{}.{}", c.name, r.name);
            let mut reg = register(&at, r, format!("{group}_{}", r.name))?;
            reg.offset = c.address_offset + r.address_offset;
            reg.dim = Some(dim(d));
            Ok(reg)
        })
        .collect()
}

fn dim(d: &DimElement) -> Dim {
    Dim {
        len: d.dim,
        stride: d.dim_increment,
    }
}

/// The name of an array: `CCR%s` and `CCR[%s]` → `CCR`, `C%sCR` → `CxCR` (the reference manual's
/// notation).
fn array_name(svd_name: &str) -> String {
    let name = svd_name.replace("[%s]", "");
    let name = name.strip_suffix("%s").unwrap_or(&name);
    name.replace("%s", "x")
}

/// Register `r` named `name` (a register without fields gets one field of that name).
fn register(at: &str, r: &RegisterInfo, name: String) -> Result<Reg, Error> {
    let invalid = |msg: String| Error::Invalid(format!("{at}: {msg}"));
    if r.derived_from.is_some() {
        return Err(invalid(
            "derivedFrom registers are not supported".to_owned(),
        ));
    }
    let size = r.properties.size.unwrap_or(32);
    if size != 32 {
        return Err(invalid(format!("unsupported register size {size}")));
    }
    let reset = r.properties.reset_value.unwrap_or(0);
    let reset = u32::try_from(reset).map_err(|e| {
        invalid(format!(
            "reset value {reset:#x} is wider than 32 bits ({e})"
        ))
    })?;
    let inherit = (r.properties.access, r.modified_write_values, r.read_action);
    let fields = match r.fields.as_deref() {
        Some(fields) if !fields.is_empty() => fields
            .iter()
            .map(|f| {
                let mode = mode(
                    f.access.or(inherit.0),
                    f.modified_write_values.or(inherit.1),
                    f.read_action.or(inherit.2),
                )
                .map_err(|e| invalid(format!("field {}: {e}", f.name)))?;
                Ok(Field::new(
                    f.name.clone(),
                    (f.bit_range.offset, f.bit_range.width),
                    mode,
                    values(f),
                ))
            })
            .collect::<Result<_, Error>>()?,
        _ => vec![Field::new(
            name.clone(),
            (0, 32),
            mode(inherit.0, inherit.1, inherit.2).map_err(invalid)?,
            Vec::new(),
        )],
    };
    Ok(Reg {
        name,
        offset: r.address_offset,
        dim: None,
        reset,
        fields,
        survives: Vec::new(),
        unmodeled: false,
    })
}

/// The enumerated values of the first `enumeratedValues` block (default entries have no value).
fn values(f: &svd::FieldInfo) -> Vec<(String, u32)> {
    f.enumerated_values.first().map_or_else(Vec::new, |ev| {
        ev.values
            .iter()
            .filter_map(|v| Some((v.name.clone(), u32::try_from(v.value?).unwrap_or(u32::MAX))))
            .collect()
    })
}

fn mode(
    access: Option<svd::Access>,
    write: Option<ModifiedWriteValues>,
    read: Option<svd::ReadAction>,
) -> Result<Mode, String> {
    let (access, write_once) = match access.unwrap_or(svd::Access::ReadWrite) {
        svd::Access::ReadWrite => (Access::ReadWrite, false),
        svd::Access::ReadOnly => (Access::ReadOnly, false),
        svd::Access::WriteOnly => (Access::WriteOnly, false),
        svd::Access::ReadWriteOnce => (Access::ReadWrite, true),
        svd::Access::WriteOnce => (Access::WriteOnly, true),
    };
    let write = match write.unwrap_or(ModifiedWriteValues::Modify) {
        ModifiedWriteValues::Modify => WriteMod::Store,
        ModifiedWriteValues::OneToClear => WriteMod::OneToClear,
        ModifiedWriteValues::ZeroToClear => WriteMod::ZeroToClear,
        ModifiedWriteValues::OneToSet => WriteMod::OneToSet,
        ModifiedWriteValues::OneToToggle => WriteMod::OneToToggle,
        other => {
            return Err(format!(
                "unsupported modifiedWriteValues {}",
                other.as_str()
            ));
        }
    };
    let read = match read {
        None => ReadAction::None,
        Some(svd::ReadAction::Clear) => ReadAction::Clear,
        Some(svd::ReadAction::Set) => ReadAction::Set,
        Some(other) => {
            return Err(format!(
                "unsupported readAction {}: the read side effect is unspecified, so it cannot be \
                 generated (plain storage would silently drop it)",
                other.as_str()
            ));
        }
    };
    let mode = Mode {
        access,
        write_once,
        write,
        read,
    };
    mode.check().map(|()| mode).map_err(str::to_owned)
}

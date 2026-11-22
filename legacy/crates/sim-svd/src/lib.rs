//! Build-time SVD → register-module generator (specs/architecture/register-dsl.md).
//!
//! [`generate`] turns an SVD document plus an override file into the Rust module of one register block: the
//! instance enum, the register list `<block>_regs!` that `#[model(regs = ..)]` reads (`list.rs`) in the window of
//! the SVD address block its instances share, and a self-test of the instances. SVD `dim`
//! registers, `dim` clusters and folded flat registers (`[[fold]]` entries) become register arrays. The output is
//! committed; `./x regs` regenerates it with the `svd2regs` binary ([`run`]). The format of override files is
//! described in `overrides.rs`; every override needs a citation and the generator fails on overrides that reference
//! unknown instances, registers or fields.
//!
//! [`memory_map`] turns the SVD document into the module of the device's peripheral windows: one
//! `sim_types::Window` constant per peripheral instance (`./x regs` writes it with `svd2regs --map`).
//!
//! `stubs` turns it and the list of stubbed peripherals (`regs/stubs.toml`) into the Default Stubs
//! (`svd2regs --stubs`): the model crate's module, one `#[model]` per distinct stub layout and the placement table
//! `STUBS`, and the board's composite of the stubs it holds.
#![forbid(unsafe_code)]

mod emit;
mod ir;
mod list;
mod overrides;
mod stub_emit;
mod stubs;
mod svd;

use std::path::Path;

/// A generator error (host error; the message names the offending input).
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The SVD document could not be parsed.
    #[error("SVD: {0}")]
    Svd(String),
    /// The override file is not valid TOML or does not match the schema.
    #[error("overrides: {0}")]
    Toml(#[from] toml::de::Error),
    /// An override entry is invalid or does not apply (1-based entry number).
    #[error("override #{n}: {msg}")]
    Override {
        /// Position of the `[[override]]` entry in the file, from 1.
        n: usize,
        /// What is wrong.
        msg: String,
    },
    /// A fold entry is invalid or does not apply (1-based entry number).
    #[error("fold #{n}: {msg}")]
    Fold {
        /// Position of the `[[fold]]` entry in the file, from 1.
        n: usize,
        /// What is wrong.
        msg: String,
    },
    /// A field fold entry is invalid or does not apply (1-based entry number).
    #[error("field fold #{n}: {msg}")]
    FieldFold {
        /// Position of the `[[field_fold]]` entry in the file, from 1.
        n: usize,
        /// What is wrong.
        msg: String,
    },
    /// The resulting register layout is invalid.
    #[error("{0}")]
    Invalid(String),
    /// Reading or writing a file failed.
    #[error("{path}: {source}")]
    Io {
        /// The file.
        path: String,
        /// The I/O error.
        source: std::io::Error,
    },
    /// Wrong command line.
    #[error(
        "usage: svd2regs <device.svd> <block.overrides.toml> <out.rs> | svd2regs --map <device.svd> <out.rs> | svd2regs --stubs <device.svd> <stubs.toml> <models.rs> <board.rs>"
    )]
    Usage,
}

/// Generates the register module of the block described by `overrides` from the `svd` document.
/// `origin` names the inputs in the module header.
///
/// # Errors
/// Any [`Error`] except `Io` and `Usage`.
pub fn generate(svd: &str, overrides: &str, origin: &str) -> Result<String, Error> {
    let file = overrides::parse(overrides)?;
    let checked = overrides::check(&file)?;
    let device = svd::parse(svd)?;
    let mut instances = Vec::new();
    for name in &file.block.instances {
        let mut inst = svd::instance(&device, name)?;
        overrides::apply(&checked, &mut inst)?;
        overrides::fold(&file.folds, &mut inst)?;
        inst.finish()?;
        instances.push(inst);
    }
    let block = ir::Block::new(file.block.name.clone(), instances)?;
    let folds = (file.folds.as_slice(), file.field_folds.as_slice());
    let list = list::List::new(&block, folds, file.block.parameter.as_ref())?;
    Ok(emit::module(&block, &list, origin))
}

/// Generates the module of the device's peripheral windows from the `svd` document.
///
/// One `sim_types::Window` constant per peripheral instance (SVD name in upper case), from its `baseAddress`
/// and the size of its `addressBlock`. `origin` names the input in the module header.
///
/// # Errors
/// [`Error::Svd`] for an unparsable document, [`Error::Invalid`] for a peripheral without exactly one
/// address block at offset 0, a base address beyond 32 bits or `addressUnitBits` other than 8.
pub fn memory_map(svd: &str, origin: &str) -> Result<String, Error> {
    let device = svd::parse(svd)?;
    let windows = svd::windows(&device)?;
    Ok(emit::windows_module(&device.name, &windows, origin))
}

/// Generates the Default Stubs of the peripherals `list` names (`regs/stubs.toml`, its format in [`mod@stubs`]) from
/// the `svd` document: the model crate's module (one `#[model]` module per distinct stub layout, every register
/// `unmodeled`, with the reset values and field modes of the SVD, one register per array element, `derivedFrom`
/// resolved; the placement table `STUBS`; one test per module) and the board's file (its `#[derive(Composite)]
/// struct Stubs` and their placement). `origin` names the inputs in the headers.
///
/// # Errors
/// The errors of [`memory_map`], [`Error::Toml`] for a list that doesn't parse, and [`Error::Invalid`] for a list
/// entry the SVD doesn't match (a name or instance twice, an unknown instance, a secure alias with other
/// registers) or a peripheral whose registers a stub cannot hold (not word aligned, outside the window, an array
/// leaving the 32-bit space, a register wider than 32 bits), and [`Error::Override`] for a stub's override that is
/// invalid or does not apply.
pub(crate) fn stubs(svd: &str, list: &str, origin: &str) -> Result<(String, String), Error> {
    let device = svd::widened(&svd::parse(svd)?);
    let stubs = stubs::stubs(&device, list)?;
    Ok((
        stub_emit::models(&device.name, &stubs, origin)?,
        stub_emit::board(&device.name, &stubs, origin),
    ))
}

/// The `svd2regs` command line.
///
/// `<device.svd> <block.overrides.toml> <out.rs>` writes a register module ([`generate`]), `--map <device.svd>
/// <out.rs>` the peripheral windows ([`memory_map`]), and `--stubs <device.svd> <stubs.toml> <models.rs>
/// <board.rs>` the Default Stubs.
///
/// # Errors
/// [`Error::Usage`] for a wrong command line, [`Error::Io`] for unreadable inputs or an unwritable output,
/// otherwise the errors of [`generate`], [`memory_map`], or of the Default Stubs.
pub fn run(args: &[String]) -> Result<(), Error> {
    match args {
        [flag, svd, out] if flag == "--map" => {
            let origin = format!("`{}`", file_name(svd));
            write(out, &memory_map(&read(svd)?, &origin)?)
        }
        [flag, svd, list, models, board] if flag == "--stubs" => {
            let origin = format!("`{}` and `{}`", file_name(svd), file_name(list));
            let (models_text, board_text) = stubs(&read(svd)?, &read(list)?, &origin)?;
            write(models, &models_text)?;
            write(board, &board_text)
        }
        [svd, overrides, out] => {
            let origin = format!("`{}` and `{}`", file_name(svd), file_name(overrides));
            write(out, &generate(&read(svd)?, &read(overrides)?, &origin)?)
        }
        _ => Err(Error::Usage),
    }
}

fn write(path: &String, text: &str) -> Result<(), Error> {
    std::fs::write(path, text).map_err(|source| Error::Io {
        path: path.clone(),
        source,
    })
}

fn read(path: &String) -> Result<String, Error> {
    std::fs::read_to_string(path).map_err(|source| Error::Io {
        path: path.clone(),
        source,
    })
}

fn file_name(path: &String) -> String {
    Path::new(path)
        .file_name()
        .map_or_else(|| path.clone(), |n| n.to_string_lossy().into_owned())
}

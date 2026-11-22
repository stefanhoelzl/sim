//! The parts of the U585 assemblies ([`assemblies`]): every part each board binary's machine builds, with its model
//! type and its register windows.
//!
//! For the hardware page `docs/reference/supported-hardware.md`, which `tools/docs/gen.py hardware` generates from
//! the output of the binary `u585-hardware` ([`text`]).
//!
//! The page comes from the built machine ([`Machine::parts`]), so no part can be left out. The only hand-written part
//! is the spec table: which requirement spec directory under `crates/sim-periph-stm32/spec/` belongs to which model
//! type ([`spec_dir`]), the one thing the machine cannot know.

use std::fmt;
use std::io::{self, Write};

use sim_machine::{BuildError, Machine};
use sim_periph_stm32::flash::Flash;
use sim_periph_stm32::gpdma::Gpdma;
use sim_periph_stm32::gpio::Gpio;
use sim_periph_stm32::icache::Icache;
use sim_periph_stm32::pwr::Pwr;
use sim_periph_stm32::rcc::Rcc;
use sim_periph_stm32::tim::Tim;
use sim_periph_stm32::u585_stubs::StubPlacement;
use sim_periph_stm32::usart::Usart;

use crate::{Assembly, CpuOnly, Full};

/// One assembly and the machine built from it.
#[derive(Debug)]
pub struct Listing {
    /// The assembly's type name (`Full`).
    pub assembly: &'static str,
    /// The binary that runs it ([`Assembly::PROGRAM`]).
    pub program: &'static str,
    /// The machine built from it; [`Machine::parts`] lists its parts.
    pub machine: Machine,
}

/// An assembly that does not build.
#[derive(Debug)]
pub struct ListingError {
    /// The assembly's type name.
    pub assembly: &'static str,
    /// Why it does not build.
    pub error: BuildError,
}

impl fmt::Display for ListingError {
    /// `<assembly>: <error>`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.assembly, self.error)
    }
}

impl std::error::Error for ListingError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.error)
    }
}

/// The listed assemblies, [`Full`] and [`CpuOnly`], each built with [`Machine::build`].
///
/// # Errors
/// The [`ListingError`] of the first assembly that does not build.
pub fn assemblies() -> Result<Vec<Listing>, ListingError> {
    [
        ("Full", Full::PROGRAM, Machine::build(&Full::new())),
        ("CpuOnly", CpuOnly::PROGRAM, Machine::build(&CpuOnly::new())),
    ]
    .into_iter()
    .map(|(assembly, program, built)| listing(assembly, program, built))
    .collect()
}

/// The listing of the assembly `assembly` (run by `program`) from the result of its build.
fn listing(
    assembly: &'static str,
    program: &'static str,
    built: Result<Machine, BuildError>,
) -> Result<Listing, ListingError> {
    match built {
        Ok(machine) => Ok(Listing {
            assembly,
            program,
            machine,
        }),
        Err(error) => Err(ListingError { assembly, error }),
    }
}

/// The spec table: the full type name of each model with a requirement spec, and its spec directory.
fn spec_table() -> [(&'static str, &'static str); 8] {
    use std::any::type_name;
    [
        (type_name::<Rcc>(), "rcc"),
        (type_name::<Flash>(), "flash"),
        (type_name::<Icache>(), "icache"),
        (type_name::<Pwr>(), "pwr"),
        (type_name::<Gpio>(), "gpio"),
        (type_name::<Usart>(), "usart"),
        (type_name::<Gpdma>(), "gpdma"),
        (type_name::<Tim>(), "tim"),
    ]
}

/// The spec directory under `crates/sim-periph-stm32/spec/` of the model type `model`.
///
/// `model` is the full type name as [`sim_machine::PartInfo::model`] gives it (`sim_periph_stm32::usart::Usart` is
/// `usart`); `None` for a model without a spec and for any other name.
#[must_use]
pub fn spec_dir(model: &str) -> Option<&'static str> {
    spec_table()
        .into_iter()
        .find(|&(name, _)| name == model)
        .map(|(_, dir)| dir)
}

/// The type `path` without its module prefixes: `sim_periph_stm32::usart::Usart` is `Usart`, `a::B<c::D>` is `B<D>`.
#[must_use]
pub fn short_type(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    let mut ident = String::new();
    let mut chars = path.chars().peekable();
    while let Some(c) = chars.next() {
        if c.is_alphanumeric() || c == '_' {
            ident.push(c);
        } else if c == ':' && chars.peek() == Some(&':') {
            chars.next();
            ident.clear();
        } else {
            out.push_str(&ident);
            ident.clear();
            out.push(c);
        }
    }
    out.push_str(&ident);
    out
}

/// The model a part of the model type `model` lists as: `Stub` for a Default Stub (a model of
/// `sim_periph_stm32::u585_stubs`, one module per stub layout), else the [`short_type`] of `model`.
fn listed_type(model: &str) -> String {
    let placement = std::any::type_name::<StubPlacement>();
    let stubs = placement.strip_suffix("StubPlacement").unwrap_or(placement);
    if model.starts_with(stubs) {
        "Stub".to_owned()
    } else {
        short_type(model)
    }
}

/// The listing as text, the format `tools/docs/gen.py hardware` reads; one line each:
///
/// - `assembly <assembly> <program>` per listing, then per part of its machine, in [`Machine::parts`] order:
/// - `part <name> <spec directory or -> <model>` ([`spec_dir`]; the model is the rest of the line, a generic may hold
///   `, `): `Stub` for a Default Stub (a model of `sim_periph_stm32::u585_stubs`), else its [`short_type`];
/// - `window 0x<base> 0x<size>` per window, after its part, in `windows()` order (base 8 upper-case hex digits, size
///   upper-case hex without padding).
#[must_use]
pub fn text(listings: &[Listing]) -> String {
    let lines = listings.iter().flat_map(|l| {
        let parts = l.machine.parts().flat_map(|part| {
            let spec = spec_dir(part.model).unwrap_or("-");
            let head = format!("part {} {spec} {}\n", part.name, listed_type(part.model));
            let windows: Vec<String> = part
                .windows()
                .map(|w| format!("window 0x{:08X} 0x{:X}\n", w.base, w.size))
                .collect();
            std::iter::once(head).chain(windows)
        });
        std::iter::once(format!("assembly {} {}\n", l.assembly, l.program)).chain(parts)
    });
    lines.collect()
}

/// Why the binary `u585-hardware` ([`hardware`]) fails.
#[derive(Debug)]
pub enum HardwareError {
    /// It was given arguments: it takes none.
    Arguments,
    /// An assembly does not build.
    Listing(ListingError),
    /// The listing could not be written.
    Write(io::Error),
}

impl HardwareError {
    /// The exit status of the binary: 2 for [`HardwareError::Arguments`], 1 for the others.
    #[must_use]
    pub fn status(&self) -> u8 {
        match self {
            Self::Arguments => 2,
            Self::Listing(_) | Self::Write(_) => 1,
        }
    }
}

impl fmt::Display for HardwareError {
    /// `takes no arguments`, or the error of the listing or the write.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Arguments => f.write_str("takes no arguments"),
            Self::Listing(e) => write!(f, "{e}"),
            Self::Write(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for HardwareError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Arguments => None,
            Self::Listing(e) => Some(e),
            Self::Write(e) => Some(e),
        }
    }
}

/// What the binary `u585-hardware` does: write the [`text`] of the `listings` to `out`.
///
/// It takes no arguments (`arguments` counts them); the binary lists the [`assemblies`]. A closed pipe
/// (`BrokenPipe`) is no error: the reader has stopped reading.
///
/// # Errors
/// [`HardwareError::Arguments`] when `arguments` is not 0, before `listings` runs; the error of `listings`; the
/// error of the write.
pub fn hardware(
    arguments: usize,
    listings: fn() -> Result<Vec<Listing>, ListingError>,
    out: &mut dyn Write,
) -> Result<(), HardwareError> {
    if arguments > 0 {
        return Err(HardwareError::Arguments);
    }
    let listings = listings().map_err(HardwareError::Listing)?;
    match out.write_all(text(&listings).as_bytes()) {
        Err(e) if e.kind() != io::ErrorKind::BrokenPipe => Err(HardwareError::Write(e)),
        Ok(()) | Err(_) => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use std::any::type_name;

    use sim_periph_stm32::bus::ApbBridge;
    use sim_periph_stm32::u585;
    use sim_periph_stm32::u585_stubs::{STUBS, exti::Exti};

    use super::*;

    /// The lines of the block of `assembly` in `text`, its `assembly` line first.
    fn block<'t>(text: &'t str, assembly: &str) -> Vec<&'t str> {
        let start = format!("assembly {assembly} ");
        text.lines()
            .skip_while(|l| !l.starts_with(&start))
            .enumerate()
            .take_while(|&(i, l)| i == 0 || !l.starts_with("assembly "))
            .map(|(_, l)| l)
            .collect()
    }

    /// The `window` lines right after the line `part` of `lines`.
    fn windows_of<'t>(lines: &[&'t str], part: &str) -> Vec<&'t str> {
        lines
            .iter()
            .skip_while(|l| **l != part)
            .skip(1)
            .take_while(|l| l.starts_with("window "))
            .copied()
            .collect()
    }

    #[test]
    fn hwp_1_spec_table() {
        assert_eq!(spec_dir(type_name::<Usart>()), Some("usart"));
        assert_eq!(spec_dir(type_name::<Exti>()), None);
        assert_eq!(spec_dir(type_name::<ApbBridge>()), None);
        assert_eq!(spec_dir("Usart"), None);
        assert_eq!(spec_dir(type_name::<Tim>()), Some("tim"));
    }

    #[test]
    fn hwp_2_spec_table_live() {
        let specs =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../sim-periph-stm32/spec");
        let m = Machine::build(&Full::new()).unwrap();
        for (model, dir) in spec_table() {
            assert_eq!(spec_dir(model), Some(dir), "{model}");
            assert!(specs.join(dir).join("spec.md").is_file(), "{dir}/spec.md");
            assert!(
                m.parts().any(|p| p.model == model),
                "{model} is no model of Full"
            );
        }
    }

    #[test]
    fn hwp_3_short_type() {
        assert_eq!(short_type("sim_periph_stm32::usart::Usart"), "Usart");
        assert_eq!(short_type("a::B<c::D, e::F>"), "B<D, F>");
        assert_eq!(short_type("Usart"), "Usart");
        assert_eq!(short_type("a::B<c::D>"), "B<D>");
    }

    #[test]
    fn hwp_4_text_matches_parts() {
        let listings = assemblies().unwrap();
        let text = text(&listings);
        let mut expected = Vec::new();
        for l in &listings {
            expected.push(format!("assembly {} {}", l.assembly, l.program));
            for p in l.machine.parts() {
                let spec = spec_dir(p.model).unwrap_or("-");
                expected.push(format!("part {} {spec} {}", p.name, listed_type(p.model)));
                expected.extend(
                    p.windows()
                        .map(|w| format!("window 0x{:08X} 0x{:X}", w.base, w.size)),
                );
            }
        }
        assert_eq!(text.lines().collect::<Vec<_>>(), expected);
        assert!(text.ends_with('\n'));
        assert_eq!(expected[0], "assembly Full u585-full");
        assert_eq!(block(&text, "CpuOnly")[0], "assembly CpuOnly u585-cpu-only");
        assert_eq!(
            [listings[0].assembly, listings[1].assembly],
            ["Full", "CpuOnly"]
        );
    }

    #[test]
    fn hwp_5_full_real() {
        let text = text(&assemblies().unwrap());
        let full = block(&text, "Full");
        let parts: Vec<&str> = full
            .iter()
            .copied()
            .filter(|l| l.starts_with("part "))
            .collect();
        assert_eq!(parts[0], "part core.cpu - CortexM");
        // Full places the USARTs at their slots of the memory map (`u585::USART3`), which have the size of the register
        // list (`window 0x400;` in `regs/usart_v4.rs`).
        assert_eq!(u585::USART3.size, 0x400);
        assert_eq!(
            windows_of(&full, "part usart3 usart Usart"),
            ["window 0x40004800 0x400", "window 0x50004800 0x400"]
        );
        let bridges: Vec<&str> = parts
            .iter()
            .copied()
            .filter(|l| l.ends_with(" - ApbBridge"))
            .collect();
        let expected: Vec<String> = (1..=3)
            .map(|i| format!("part buses.apb{i}_bridge - ApbBridge"))
            .collect();
        assert_eq!(bridges, expected, "one bridge per APB bus");
        assert_eq!(
            windows_of(&full, "part dbgmcu - Stub"),
            ["window 0xE0044000 0x1000"]
        );
        assert_eq!(
            full.iter()
                .filter(|l| **l == "part core.vdd - Supply")
                .count(),
            1
        );
        assert_eq!(
            windows_of(&full, "part core.vdd - Supply"),
            Vec::<&str>::new()
        );
        assert!(full.contains(&"part core.reset - ResetController"));
        let n = parts.len();
        assert!(n > 100, "{n} parts");
    }

    /// Every Default Stub lists as `Stub`, each by its name in the generated placements, and no other part does.
    #[test]
    fn hwp_6_every_stub_lists_as_stub_and_no_other_part() {
        let text = text(&assemblies().unwrap());
        let stubs: Vec<&str> = block(&text, "Full")
            .into_iter()
            .filter(|l| l.starts_with("part ") && l.ends_with(" - Stub"))
            .collect();
        let mut names: Vec<&str> = stubs
            .iter()
            .map(|l| l["part ".len()..l.len() - " - Stub".len()].trim_start_matches("stubs."))
            .collect();
        names.sort_unstable();
        let mut want: Vec<&str> = STUBS.iter().map(|s| s.name).collect();
        want.sort_unstable();
        assert_eq!(names, want);
        assert!(!block(&text, "CpuOnly").iter().any(|l| l.ends_with(" Stub")));
        assert_eq!(listed_type(type_name::<Exti>()), "Stub");
        assert_eq!(listed_type(type_name::<ApbBridge>()), "ApbBridge");
    }

    #[test]
    fn hwp_listing_error_names_its_assembly_and_its_cause() {
        let e = listing("Full", "u585-full", Err(BuildError::MissingCore)).unwrap_err();
        assert_eq!(e.assembly, "Full");
        assert_eq!(e.to_string(), "Full: the machine has no core");
        let source = std::error::Error::source(&e).map(ToString::to_string);
        assert_eq!(source.as_deref(), Some("the machine has no core"));
    }

    /// Listings whose assembly does not build.
    fn no_core() -> Result<Vec<Listing>, ListingError> {
        Err(ListingError {
            assembly: "Full",
            error: BuildError::MissingCore,
        })
    }

    #[test]
    fn hwp_hardware_writes_the_text_of_the_assemblies() {
        let mut out = Vec::new();
        hardware(0, assemblies, &mut out).unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            text(&assemblies().unwrap())
        );
    }

    #[test]
    fn hwp_hardware_takes_no_arguments_and_checks_them_first() {
        let mut out = Vec::new();
        let e = hardware(1, no_core, &mut out).unwrap_err();
        assert_eq!(
            (e.to_string(), e.status()),
            ("takes no arguments".to_owned(), 2)
        );
        assert!(std::error::Error::source(&e).is_none());
        assert_eq!(out, Vec::<u8>::new());
    }

    #[test]
    fn hwp_hardware_reports_an_assembly_that_does_not_build() {
        let mut out = Vec::new();
        let e = hardware(0, no_core, &mut out).unwrap_err();
        let want = "Full: the machine has no core";
        assert_eq!((e.to_string(), e.status()), (want.to_owned(), 1));
        let source = std::error::Error::source(&e).map(ToString::to_string);
        assert_eq!(source.as_deref(), Some(want));
        let assembly = std::error::Error::source(&e)
            .and_then(|s| s.downcast_ref::<ListingError>())
            .map(|l| l.assembly);
        assert_eq!(assembly, Some("Full"));
        assert_eq!(out, Vec::<u8>::new());
    }

    #[test]
    fn hwp_hardware_reports_a_failed_write() {
        let mut full: &mut [u8] = &mut [0; 4];
        let e = hardware(0, assemblies, &mut full).unwrap_err();
        let want = "failed to write whole buffer";
        assert_eq!((e.to_string(), e.status()), (want.to_owned(), 1));
        let source = std::error::Error::source(&e).map(ToString::to_string);
        assert_eq!(source.as_deref(), Some(want));
        let kind = std::error::Error::source(&e)
            .and_then(|s| s.downcast_ref::<io::Error>())
            .map(io::Error::kind);
        assert_eq!(kind, Some(io::ErrorKind::WriteZero));
    }

    #[test]
    fn hwp_hardware_ends_without_error_at_a_closed_pipe() {
        let (reader, mut writer) = io::pipe().unwrap();
        drop(reader);
        hardware(0, assemblies, &mut writer).unwrap();
    }
}

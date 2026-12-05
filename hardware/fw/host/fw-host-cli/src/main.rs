//! The command-line tool of the driver-module firmware (README "Crates"): `fw-host-cli test [--serial SERIAL]
//! --target-image ELF --counter ADDR --reset ADDR` runs the hardware test on a module: the bridge steps through the
//! `nusb` adapter of `fw-host`'s `Transport`, then the SWD steps through the probe-rs `Session` adapter of its
//! `Debugger`, which opens the module again by the same selection for each attachment.
//!
//! A failure is one line on stderr, prefixed with the command, and exit code 1.
#![forbid(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

mod session;
mod usb;

use clap::Parser;
use clap_num::maybe_hex;
use fw_host::hardware_test::swd::Image;
use std::error::Error;
use std::path::PathBuf;
use std::process::ExitCode;

/// The command line of `fw-host-cli`.
#[derive(Debug, Parser)]
#[command(
    name = "fw-host-cli",
    about = "The command-line tool of the driver-module firmware",
    arg_required_else_help = false
)]
enum Cli {
    /// Runs the hardware test on a module.
    Test(Args),
}

/// What `fw-host-cli test` runs on.
#[derive(Debug, clap::Args)]
struct Args {
    /// The module's serial number; without it, the only module.
    #[arg(long, value_name = "SERIAL")]
    serial: Option<String>,
    /// The target test image's ELF file.
    #[arg(long = "target-image", value_name = "ELF")]
    elf: PathBuf,
    /// The address of its `COUNTER`, in hexadecimal with the prefix `0x` or in decimal.
    #[arg(long, value_name = "ADDR", value_parser = maybe_hex::<u32>)]
    counter: u32,
    /// The address of its reset handler, the Thumb bit clear, in hexadecimal with the prefix `0x` or in decimal.
    #[arg(long, value_name = "ADDR", value_parser = maybe_hex::<u32>)]
    reset: u32,
}

fn main() -> ExitCode {
    let Cli::Test(args) = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(error) => return refused(&error),
    };
    match test(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("fw-host-cli test: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Ends a command line that clap refused: the help as clap prints it, or clap's message as one line on stderr, its
/// first paragraph without the prefix `error: `, the usage and the hint after it left out.
fn refused(error: &clap::Error) -> ExitCode {
    if !error.use_stderr() {
        let _ = error.print();
        return ExitCode::SUCCESS;
    }
    let text = error.to_string();
    let message = text
        .lines()
        .take_while(|line| !line.is_empty())
        .map(str::trim)
        .collect::<Vec<_>>()
        .join(" ");
    eprintln!("fw-host-cli: {}", message.trim_start_matches("error: "));
    ExitCode::FAILURE
}

/// Opens the module with the serial number `serial`, or the only one, and runs the bridge steps on it, then the SWD
/// steps on the target behind it.
fn test(args: &Args) -> Result<(), Box<dyn Error + Send + Sync>> {
    let out = &mut std::io::stdout().lock();
    let transport = usb::Nusb::open(args.serial.as_deref())?;
    fw_host::hardware_test::run(transport, out)?;
    let mut probes = session::Probes {
        serial: args.serial.clone(),
    };
    let image = Image {
        elf: &args.elf,
        counter: args.counter,
        reset: args.reset,
    };
    fw_host::hardware_test::swd::run(&mut probes, &image, out)?;
    Ok(())
}

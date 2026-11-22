//! Unicorn-based instruction oracle for the harness (GPLv2; never a product dependency).
//!
//! - [`l1`]: the L1 instruction oracle (`InstrOracle` adapter) and the oracle set of the `l1` binary.
//! - The CPU-only competitor runner of the benchmark (`bench-unicorn`, tools/bench/README.md):
//!   minimal UART/GPIO register behavior (`devices`) and the Unicorn machine around them ([`runner`]),
//!   which loads the ELF image with `sim-loader` and serves Arm semihosting with `sim-semihost`.
#![forbid(unsafe_code)]

mod devices;
pub mod l1;
pub mod runner;

const USAGE: &str = "usage: bench-unicorn [--count-instructions] <firmware.elf>\n";

/// The `bench-unicorn` command line: `args` without the program name, `read` loads the ELF file.
///
/// Returns `(exit status, stdout, stderr)`. Exit status: 0 the guest reported success (`SYS_EXIT` with
/// `ADP_Stopped_ApplicationExit`), 1 it reported failure, 2 usage, load or emulation error. stdout is the
/// guest's console output; with `--count-instructions` stderr ends with `instructions=<n>`. The instruction
/// count is also the guest's semihosting time base: without it, time calls are emulation errors.
pub fn cli<E: std::fmt::Display>(
    args: &[String],
    read: impl Fn(&str) -> Result<Vec<u8>, E>,
) -> (u8, Vec<u8>, String) {
    let count = args.iter().any(|a| a == "--count-instructions");
    let files: Vec<&String> = args
        .iter()
        .filter(|a| *a != "--count-instructions")
        .collect();
    let [path] = files.as_slice() else {
        return (2, Vec::new(), USAGE.into());
    };
    let image = match read(path) {
        Ok(bytes) => sim_loader::Image::from_elf(&bytes).map_err(|e| e.to_string()),
        Err(e) => Err(e.to_string()),
    };
    let result = image.and_then(|img| {
        runner::run(
            &img,
            runner::Options {
                count_instructions: count,
            },
        )
        .map_err(|e| e.to_string())
    });
    match result {
        Ok(outcome) => {
            let err = outcome
                .instructions
                .map(|n| format!("instructions={n}\n"))
                .unwrap_or_default();
            (u8::from(!outcome.ok), outcome.output, err)
        }
        Err(msg) => (2, Vec::new(), format!("bench-unicorn: {path}: {msg}\n")),
    }
}

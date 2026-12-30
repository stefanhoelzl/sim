//! The ISA vectors' hardware oracle (specs/architecture/isa-vectors.md, "A run on the board"): the inputs stepped on
//! the `STM32U575` of the `NUCLEO-U575ZI-Q` through fw-host's debugger port ([`Target`]), with the runner (`vectors-runner`) in its SRAM.
//!
//! ```text
//!  inputs/<class>.txt, results/<class>.txt ──► Board::record ──► results/<class>.txt
//!     route: BKPT ──► its own route │ debugger ◄── monitor, under SP, masks, SP registers │ DebugMonitor ◄── the rest
//!  selftest/{inputs,expected}.txt ──► selftest ──► the cases that differ
//! ```
//!
//! The board's programs ([`programs`]) run beside it, on the debugger alone.
//!
//! The debugger drives the core by raw `DHCSR`, `DCRSR`, `DCRDR`, and `DFSR` accesses (the `debug` module); never probe-rs's core state
//! machine. It never writes flash, option bytes, or a FLASH register (the runner writes `FLASH_ACR.LATENCY`, the read wait
//! states of its clock), refuses a board with TZEN 1 or an RDP level other than 0, halts the core at reset before the
//! flash image runs, and releases it at the end.

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

mod board;
mod debug;
pub mod programs;
mod record;
mod wall;

pub use board::{Board, Counts, classify, record_of};
pub use debug::Image;
pub use record::Request;
pub use wall::Since;

use fw_host::hardware_test::swd::Target;
use sim_vectors_format::{Exception, ExpectedFile, InputFile, Outcome};
use vectors_protocol::{BKPT_IN_HARDFAULT, Mode};

/// Why the oracle stopped.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// The debugger's port failed.
    Port(String),
    /// The board answered what it shouldn't.
    Board(String),
    /// A board with TZEN 1 or RDP not 0xAA: its `FLASH_OPTR`.
    Refused(u32),
    /// The runner's ELF file.
    Image(String),
    /// A case: its id and why (an access outside the windows, a run that differs, a lost run).
    Case(String, String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Port(e) => write!(f, "debugger: {e}"),
            Self::Board(e) => write!(f, "board: {e}"),
            Self::Refused(optr) => write!(
                f,
                "refused: FLASH_OPTR {optr:#010x} has TZEN 1 or RDP not 0xAA"
            ),
            Self::Image(e) => write!(f, "runner image: {e}"),
            Self::Case(id, e) => write!(f, "{id}: {e}"),
        }
    }
}

impl std::error::Error for Error {}

/// The self-test's inputs.
///
/// A pattern-based case per group of behavior (memory, flags, the monitor, `ITSTATE`, the special registers, the process
/// stack, the masks, an event, faults, an SVC, a BKPT, and an interworking branch).
pub const SELFTEST_INPUTS: &str = include_str!("../selftest/inputs.txt");
/// Their expected outcomes, worked by hand.
pub const SELFTEST_EXPECTED: &str = include_str!("../selftest/expected.txt");

/// The self-test's inputs with an FP state.
///
/// Each stepping mechanism, a new context and none, CP10's refusals, the masks, BASEPRI, the process stack, the monitor,
/// the stack limits, the bytes under SP that a frame with an FP context covers, and every S register stored and loaded.
pub const SELFTEST_FP_INPUTS: &str = include_str!("../selftest/fp-inputs.txt");
/// Their expected outcomes, worked by hand.
pub const SELFTEST_FP_EXPECTED: &str = include_str!("../selftest/fp-expected.txt");

/// Runs the self-test of the FP cases on `board`, as [`selftest`]: the lines of the cases that differ.
///
/// # Errors
/// As [`selftest`].
pub fn selftest_fp<T: Target>(board: &mut Board<'_, T>) -> Result<Vec<String>, Error> {
    selftest_of(board, SELFTEST_FP_INPUTS, SELFTEST_FP_EXPECTED)
}

/// Runs the self-test on `board`.
///
/// Each case's outcome against its expected line, and a BKPT inside the `HardFault`
/// handler, which must lock the core up (capture-queue items 9 and 11). The lines of the cases that differ.
///
/// # Errors
/// The files' errors, the port's, and the board's.
pub fn selftest<T: Target>(board: &mut Board<'_, T>) -> Result<Vec<String>, Error> {
    selftest_of(board, SELFTEST_INPUTS, SELFTEST_EXPECTED)
}

/// The self-test of the inputs file `inputs` and the expected file `expected` on `board`.
pub(crate) fn selftest_of<T: Target>(
    board: &mut Board<'_, T>,
    inputs: &str,
    expected: &str,
) -> Result<Vec<String>, Error> {
    let inputs =
        InputFile::parse(inputs).map_err(|e| Error::Image(format!("self-test inputs: {e}")))?;
    let expected = ExpectedFile::parse(expected, &inputs)
        .map_err(|e| Error::Image(format!("self-test expected: {e}")))?;
    let (results, _) = board.record(&Request {
        inputs: &inputs,
        old: None,
        all: true,
        verify: true,
    })?;
    let mut wrong = Vec::new();
    for (e, r) in expected.lines.iter().zip(&results.results) {
        let got = match (&r.masked, e.masks) {
            (Some(m), masks) if masks != (0, 0) => m,
            _ => &r.plain,
        };
        if *got != e.outcome {
            wrong.push(format!("{}: expected {:?}, got {got:?}", e.id, e.outcome));
        }
    }
    let bkpt = inputs
        .inputs
        .iter()
        .map(|i| record_of(i, (0, 0)))
        .find(vectors_protocol::Record::is_bkpt);
    if let Some(rec) = bkpt {
        let got = board.batch(
            &[rec],
            Mode::Bkpt,
            BKPT_IN_HARDFAULT,
            &[board::Step::default()],
        )?;
        board.reset_load()?;
        if got != [board::Got::Lockup] {
            wrong.push(format!(
                "BKPT inside the HardFault handler: expected a lockup, got {got:?}"
            ));
        }
    }
    Ok(wrong)
}

/// The classes that `--class` names by `spec`, of `all`, those with an inputs file, whose text `text` gives.
///
/// Every one without it or for `all`, for `fp` every FP class by its file's header, else the slugs between the commas.
///
/// # Errors
/// `text`'s, for `fp`.
pub fn classes_of(
    spec: Option<&str>,
    all: Vec<String>,
    text: impl Fn(&str) -> Result<String, String>,
) -> Result<Vec<String>, String> {
    match spec {
        None | Some("all") => return Ok(all),
        Some("fp") => {}
        Some(slugs) => return Ok(slugs.split(',').map(str::to_owned).collect()),
    }
    let mut fp = Vec::new();
    for class in all {
        let is_fp = |text: String| {
            let header = text.lines().next();
            header.is_some_and(|h| h.split('|').nth(2) == Some(sim_vectors_format::ISA_FP))
        };
        if is_fp(text(&class)?) {
            fp.push(class);
        }
    }
    Ok(fp)
}

/// Whether an outcome is a lockup.
#[must_use]
pub fn is_lockup(o: &Outcome) -> bool {
    *o == Outcome::Exception(Exception::Lockup)
}

// The runs of FP cases.
#[cfg(test)]
mod fp_tests;
#[cfg(test)]
mod tests;

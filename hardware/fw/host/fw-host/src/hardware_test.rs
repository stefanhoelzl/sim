//! The bridge steps of the hardware test (hardware-test.md "The hardware test"): `fw-host-cli test` calls [`run`].
//!
//! It opens a bridge session and prints the firmware's build ID and protocol version, then runs step 1, the I2C
//! loopback, and step 2, the DMA checks, and prints one line for each step that passes. Each step is a list of
//! checks, and each check a list of actions: a batch of ops, each with the result it must get, a USB port reset, or
//! a new bridge session. The first result that diverges ends the test with its op and both results. [`swd`] holds
//! steps 3 to 8, which `fw-host-cli test` runs after [`run`].
//!
//! ```text
//!  run ──► request without ops ──► SessionStart
//!                                       │
//!                                       ▼
//!          step 1: i2c::checks ──► step 2: dma::checks
//!                      │                    │
//!                      └──► Client ◄────────┘
//! ```

mod dma;
mod expect;
mod i2c;
mod plan;
pub mod swd;

use crate::client::{Client, ClientError, Responses, Session};
use crate::transport::Transport;
use fw_protocol::{Channel, OpResult, OutOfRange, Timer};
use plan::{Action, Check, Line};
use std::io::{self, Write};

/// The name of step 1.
const STEP_1: &str = "step 1, the I2C loopback at 10 kHz";
/// The name of step 2.
const STEP_2: &str = "step 2, the DMA checks";
/// The bridge channels the checks use.
const CHANNELS: usize = 8;
/// The smallest arena the checks fit in.
const MIN_ARENA: u32 = 16 * 1024;

/// The first failure of the hardware test, with the step it ended.
#[derive(Debug, thiserror::Error)]
#[error("{step}: {cause}")]
pub struct Failure {
    /// The step: the session, or a step's name.
    step: &'static str,
    /// What failed.
    cause: Cause,
}

/// What ended the hardware test.
#[derive(Debug, thiserror::Error)]
enum Cause {
    /// The client failed.
    #[error(transparent)]
    Client(#[from] ClientError),
    /// A result diverged from the one its op must get.
    #[error("{check}: op {index}, {op}, answered {found}; expected {expected}")]
    Diverged {
        /// The check.
        check: &'static str,
        /// The op's index in its batch.
        index: usize,
        /// The op.
        op: String,
        /// What it answered.
        found: String,
        /// What it must answer.
        expected: String,
    },
    /// An action of the debugger failed.
    #[error("{action} failed: {source}")]
    Debugger {
        /// The action.
        action: String,
        /// Why it failed.
        source: Box<dyn std::error::Error + Send + Sync>,
    },
    /// A value the debugger read diverged from the one it must have.
    #[error("{what} is {found}; expected {expected}")]
    Found {
        /// The value.
        what: &'static str,
        /// What it is.
        found: String,
        /// What it must be.
        expected: String,
    },
    /// The bridge session offers less than the checks use.
    #[error(
        "the bridge session offers {0}; the checks need {channels} bridge channels, a pacing timer, and {kib} KiB of \
         arena",
        channels = CHANNELS,
        kib = MIN_ARENA / 1024
    )]
    Limits(String),
    /// A planned value is outside its type's range.
    #[error("a planned value is outside its range: {0}")]
    Value(#[from] OutOfRange),
    /// The output failed.
    #[error("writing the test's output failed: {0}")]
    Output(#[from] io::Error),
}

/// What the checks use of the bridge session: its bridge channels, a pacing timer, and the size of its arena.
#[derive(Debug, Clone, Copy)]
struct Lab {
    /// The first eight bridge channels.
    ch: [Channel; CHANNELS],
    /// The first pacing timer.
    timer: Timer,
    /// The size of the arena in bytes.
    arena_bytes: u32,
}

impl Lab {
    /// The checks' share of `session`.
    fn new(session: &Session) -> Result<Self, Cause> {
        let channels = <[Channel; CHANNELS]>::try_from(
            session.channels.iter().take(CHANNELS).collect::<Vec<_>>(),
        );
        match (channels, session.timers.iter().next()) {
            (Ok(ch), Some(timer)) if session.arena_bytes >= MIN_ARENA => Ok(Self {
                ch,
                timer,
                arena_bytes: session.arena_bytes,
            }),
            _ => Err(Cause::Limits(format!(
                "the channels {:?}, the timers {:?}, and {} bytes of arena",
                session.channels, session.timers, session.arena_bytes
            ))),
        }
    }
}

/// Runs the bridge steps of the hardware test on the module behind `transport` and writes one line to `out` for
/// the session and for each step that passes.
///
/// Before its `SessionStart`, the test sends a request without ops and skips its answer, so that an answer an earlier
/// host left behind can't pass as the answer to `SessionStart`. If the answer to the session's `SessionStart` doesn't
/// decode or carries another request's sequence number, the test resets the module's USB port once and starts again,
/// so that nothing an earlier host left behind answers in its place.
///
/// # Errors
///
/// [`Failure`] at the first transfer that fails, the first result that diverges, or the first line `out` refuses.
///
/// ```
/// use fw_host::{Transport, TransportError};
///
/// /// A module that has left the USB.
/// struct Gone;
///
/// impl Transport for Gone {
///     fn send(&mut self, _bytes: &[u8]) -> Result<(), TransportError> {
///         Err(TransportError::Disconnected)
///     }
///     fn receive<'b>(&mut self, _buf: &'b mut [u8]) -> Result<&'b [u8], TransportError> {
///         Err(TransportError::Disconnected)
///     }
///     fn reset(&mut self) -> Result<(), TransportError> {
///         Err(TransportError::Disconnected)
///     }
/// }
///
/// let failure = fw_host::hardware_test::run(Gone, &mut Vec::new()).expect_err("a module that left the USB fails the session");
/// assert_eq!(failure.to_string(), "session: the module left the USB");
/// ```
pub fn run(transport: impl Transport, out: &mut dyn Write) -> Result<(), Failure> {
    let mut client = Client::new(transport);
    let lab = open(&mut client, out).map_err(|cause| Failure {
        step: "session",
        cause,
    })?;
    for (step, checks) in [(STEP_1, i2c::checks(&lab)), (STEP_2, dma::checks(&lab))] {
        run_step(&mut client, &lab, &checks, out, step).map_err(|cause| Failure { step, cause })?;
    }
    Ok(())
}

/// Opens the bridge session and prints what it reports.
fn open<T: Transport>(client: &mut Client<T>, out: &mut dyn Write) -> Result<Lab, Cause> {
    let session = client.open_session()?;
    writeln!(
        out,
        "session: build ID {}, protocol {}, arena {} bytes",
        session.build_id, session.protocol, session.arena_bytes
    )?;
    Lab::new(&session)
}

/// Runs the checks of `step` and prints that it passed.
fn run_step<T: Transport>(
    client: &mut Client<T>,
    lab: &Lab,
    checks: &[Check],
    out: &mut dyn Write,
    step: &str,
) -> Result<(), Cause> {
    for check in checks {
        run_check(client, lab, check)?;
    }
    writeln!(out, "{step}: passed")?;
    Ok(())
}

/// Runs the actions of `check` in order; a replay gets the data of the last `Data` result of the action before it.
fn run_check<T: Transport>(client: &mut Client<T>, lab: &Lab, check: &Check) -> Result<(), Cause> {
    let mut recorded = Vec::new();
    for action in &check.actions {
        let done = match action {
            Action::Run(lines) => run_lines(client, check.name, lines),
            Action::Replay(build) => run_lines(client, check.name, &build(lab, &recorded)),
            Action::Reset => client.reset().map(|()| Vec::new()).map_err(Cause::from),
            Action::StartSession => client
                .start_session()
                .map(|_| Vec::new())
                .map_err(Cause::from),
        };
        recorded = done?;
    }
    Ok(())
}

/// Runs the ops of `lines` as one batch and compares each result with the line's expectation; answers the data of
/// the batch's last `Data` result, or none.
fn run_lines<T: Transport>(
    client: &mut Client<T>,
    check: &'static str,
    lines: &[Line],
) -> Result<Vec<u8>, Cause> {
    let ops = lines.iter().map(Line::op).collect::<Result<Vec<_>, _>>()?;
    let mut responses = Responses::default();
    let results = client.run(&ops, &mut responses)?;
    let diverged = lines
        .iter()
        .zip(&ops)
        .zip(&results)
        .enumerate()
        .find(|(_, ((line, _), result))| !line.expect.holds(result));
    match diverged {
        None => Ok(last_data(&results)),
        Some((index, ((line, op), result))) => {
            let (expected, found) = line.expect.divergence(result);
            Err(Cause::Diverged {
                check,
                index,
                op: format!("{op:?}"),
                found,
                expected,
            })
        }
    }
}

/// The data of the last `Data` among `results`, or none.
fn last_data(results: &[OpResult<'_>]) -> Vec<u8> {
    results
        .iter()
        .rev()
        .find_map(|result| match result {
            OpResult::Data(data) => Some(data.to_vec()),
            _ => None,
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests;

//! [`Semihosting`]: the semihosting host as a debug probe (debug.md). Like a real
//! probe it only has bus access through the debug access port: on connect it enables halting debug; when the
//! core halts on `BKPT #0xAB` it reads the registers through the Debug Control Block (`DCRSR`/`DCRDR`),
//! performs the call on guest memory, writes r0, steps the PC over the `BKPT` and resumes the core. Without
//! the probe, a `BKPT` escalates to `HardFault` (core behavior).
//!
//! Arm M-profile debug registers: `DHCSR` at `0xE000_EDF0` (write key `0xA05F` in [31:16], `C_DEBUGEN` [0],
//! `C_HALT` [1]) [DDI0553 rB.z §D1.2.39 p.1531-1532]; `DCRSR` at `0xE000_EDF4` (`REGSEL` [6:0], 0-12 =
//! R0-R12, 15 = `DebugReturnAddress`; `REGWnR` [16]) and `DCRDR` at `0xE000_EDF8` [DDI0553 rB.z §D1.2.34
//! p.1513-1514]; `DFSR` at `0xE000_ED30`, `BKPT` [1], write-one-to-clear [DDI0553 rB.z §D1.2.38 p.1529]. The
//! core completes a register transfer at the `DCRSR` write (`S_REGRDY` at once, crates/sim-cortex-m/spec/ref/debug.md §1.2).

use std::fmt;

use sim_types::{Addr, DebugAccess, DebugEvent, MemFault, Probe, ProbeAction};

use crate::config::Config;
use crate::console::Console;
use crate::exit::Exit;
use crate::files::Files;
use crate::host::{Call, Host, Outcome, Semihost, SemihostError};
use crate::mem::GuestMemory;

const DHCSR: u32 = 0xE000_EDF0;
const DFSR: u32 = 0xE000_ED30;
/// `DHCSR` write: the key and `C_DEBUGEN` (with `C_HALT` clear: run).
const DEBUG_RUN: u32 = 0xA05F_0001;
const DFSR_BKPT: u32 = 1 << 1;
/// REGSEL of `DebugReturnAddress` (the PC).
const PC: u32 = 15;
/// `BKPT #0xAB`, the M-profile semihosting trap ([SEMIHOST] "The semihosting interface").
const BKPT_SEMIHOSTING: u16 = 0xBEAB;

/// The semihosting host as a probe, with its console `C` and optional host files.
pub struct Semihosting<C> {
    host: Semihost,
    console: C,
    files: Option<Box<dyn Files + Send>>,
    exit: Option<Exit>,
    error: Option<SemihostError>,
}

impl<C: fmt::Debug> fmt::Debug for Semihosting<C> {
    /// The host files are a trait object without `Debug`; only whether there are any shows.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Semihosting")
            .field("host", &self.host)
            .field("console", &self.console)
            .field("files", &self.files.is_some())
            .field("exit", &self.exit)
            .field("error", &self.error)
            .finish()
    }
}

impl<C: Console + Send + 'static> Semihosting<C> {
    /// A probe with `config`, writing to `console`, without host files (ordinary paths fail with `ENOENT`).
    #[must_use]
    pub fn new(config: Config, console: C) -> Self {
        Self {
            host: Semihost::new(config),
            console,
            files: None,
            exit: None,
            error: None,
        }
    }

    /// The same probe serving ordinary `SYS_OPEN` paths from `files`.
    #[must_use]
    pub fn with_files(self, files: Box<dyn Files + Send>) -> Self {
        Self {
            files: Some(files),
            ..self
        }
    }

    /// The console (e.g. the captured output of a [`crate::MemConsole`]).
    #[must_use]
    pub const fn console(&self) -> &C {
        &self.console
    }

    /// The exit request of `SYS_EXIT` / `SYS_EXIT_EXTENDED`, once the guest made one.
    #[must_use]
    pub const fn exit(&self) -> Option<Exit> {
        self.exit
    }

    /// The call the host could not perform (the core stays halted, the probe passes the halt on).
    #[must_use]
    pub const fn error(&self) -> Option<&SemihostError> {
        self.error.as_ref()
    }

    /// Serves a halt: a semihosting call when the core halted on `BKPT #0xAB`, otherwise not this probe's.
    fn halted(&mut self, t: &mut dyn DebugAccess) -> Result<ProbeAction, SemihostError> {
        if t.read_word(DFSR)? & DFSR_BKPT == 0 {
            return Ok(ProbeAction::Pass);
        }
        let pc = t.read_core_register(PC)?;
        let mut insn = [0; 2];
        t.read(Addr::new(pc), &mut insn)?;
        if u16::from_le_bytes(insn) != BKPT_SEMIHOSTING {
            return Ok(ProbeAction::Pass);
        }
        let call = Call {
            op: t.read_core_register(0)?,
            param: t.read_core_register(1)?,
            now: t.now(),
        };
        let mut host = Host {
            console: &mut self.console,
            files: self.files.as_deref_mut().map(|f| f as &mut dyn Files),
        };
        let outcome = self.host.handle(call, &mut Port(&mut *t), &mut host)?;
        match outcome {
            Outcome::Return(r0) => {
                t.write_core_register(0, r0)?;
                t.write_core_register(PC, pc.wrapping_add(2))?;
                t.write_word(DFSR, DFSR_BKPT)?;
                t.write_word(DHCSR, DEBUG_RUN)?;
                Ok(ProbeAction::Continue)
            }
            Outcome::Exit(exit) => {
                self.exit = Some(exit);
                Ok(ProbeAction::Exit(exit_code(exit)))
            }
        }
    }
}

/// The exit code of an exit request: the application's status, 1 for any other stop (a failure).
fn exit_code(exit: Exit) -> i32 {
    match exit {
        Exit::Application { status } => status.cast_signed(),
        Exit::Stopped { .. } => 1,
    }
}

impl<C: Console + Send + 'static> Probe for Semihosting<C> {
    /// `Attached`: enables halting debug and passes the event on. `Halted`: serves a semihosting call (an
    /// error leaves the core halted and is kept, [`Semihosting::error`]). It schedules no wakeups and takes
    /// no host requests.
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        match ev {
            DebugEvent::Attached => {
                if let Err(fault) = t.write_word(DHCSR, DEBUG_RUN) {
                    self.error = Some(fault.into());
                }
                ProbeAction::Pass
            }
            DebugEvent::Halted => self.halted(t).unwrap_or_else(|e| {
                self.error = Some(e);
                ProbeAction::Pass
            }),
            DebugEvent::Wake | DebugEvent::HostRequest(_) => ProbeAction::Pass,
        }
    }
}

/// Guest memory through the debug access port.
struct Port<'a>(&'a mut dyn DebugAccess);

impl GuestMemory for Port<'_> {
    fn read(&mut self, addr: Addr, buf: &mut [u8]) -> Result<(), MemFault> {
        self.0.read(addr, buf)
    }

    fn write(&mut self, addr: Addr, data: &[u8]) -> Result<(), MemFault> {
        self.0.write(addr, data)
    }
}

#[cfg(test)]
#[path = "probe/tests.rs"]
mod tests;

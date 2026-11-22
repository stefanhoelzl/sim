//! Arm semihosting host side, as a pure port, and [`Semihosting`], the host as a debug probe of the machine.
//!
//! [SEMIHOST] = "Semihosting for `AArch32` and `AArch64`", Arm, release 2025Q4 (sources/manifest.toml id
//! `arm-semihosting-abi-aa-f44acc9`); citations name the section title, e.g. `SYS_OPEN (0x01)`.
//!
//! [`Semihost::handle`] performs one [`Call`] (operation number r0, parameter r1, current simulated time)
//! against guest memory ([`GuestMemory`]) and the host ports ([`Host`]: a [`Console`] and optional
//! [`Files`]). It returns the new r0 or an [`Exit`] request. Time never comes from the host clock:
//! `SYS_CLOCK`, `SYS_TIME` and `SYS_ELAPSED` derive from the `now` argument and [`Config`].
//!
//! Boundary (owned by the core model): the core recognizes the trap (`BKPT #0xAB` on M profile, [SEMIHOST]
//! "The semihosting interface"), calls `handle` with r0/r1, then writes [`Outcome::Return`] to r0 and
//! continues after the trap, or stops on [`Outcome::Exit`]; what a [`SemihostError`] does to the guest
//! (fault, halt) is the caller's choice. Only the 32-bit (`AArch32`) data-block layout is implemented.
//!
//! ```
//! use sim_semihost::{Call, Config, GuestMemory, Host, MemConsole, Outcome, Semihost};
//! use sim_types::{Addr, Instant, MemFault};
//!
//! struct Ram(Vec<u8>);
//! impl GuestMemory for Ram {
//!     fn read(&mut self, a: Addr, buf: &mut [u8]) -> Result<(), MemFault> {
//!         let at = a.get() as usize;
//!         buf.copy_from_slice(self.0.get(at..at + buf.len()).ok_or(MemFault { addr: a })?);
//!         Ok(())
//!     }
//!     fn write(&mut self, a: Addr, data: &[u8]) -> Result<(), MemFault> {
//!         let at = a.get() as usize;
//!         self.0.get_mut(at..at + data.len()).ok_or(MemFault { addr: a })?.copy_from_slice(data);
//!         Ok(())
//!     }
//! }
//!
//! let mut ram = Ram(b"hi\0".to_vec());
//! let mut console = MemConsole::new();
//! let mut host = Host { console: &mut console, files: None };
//! let mut sh = Semihost::new(Config::default());
//! // SYS_WRITE0 (0x04) with r1 pointing at "hi".
//! let call = Call { op: 0x04, param: 0, now: Instant::ZERO };
//! let out = sh.handle(call, &mut ram, &mut host).unwrap();
//! assert_eq!(out, Outcome::Return(0));
//! assert_eq!(console.stdout, b"hi");
//! ```
#![forbid(unsafe_code)]

mod config;
mod console;
mod exit;
mod files;
mod host;
mod mem;
mod probe;

pub use config::{Config, HeapInfo};
pub use console::{Console, MemConsole, StdConsole, Stream};
pub use exit::{Exit, StopReason};
pub use files::{Access, Errno, FileId, Files, MemFiles, OpenMode};
pub use host::{Call, Host, Outcome, Semihost, SemihostError};
pub use mem::GuestMemory;
pub use probe::Semihosting;

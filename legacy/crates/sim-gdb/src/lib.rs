//! GDB server adapter: [`Gdb`], a GDB Remote Serial Protocol stub as a debug probe of the machine
//! (debug.md; own RSP layer, human 2026-10-30 gdb-seam (b)).
//!
//! [GDB manual] = "Debugging with GDB", appendix "Remote Protocol" (sections named in the citations).
//! Packets: framing with `+`/`-` acknowledgments and `0x03` interrupts, `qSupported`, `qXfer:features:read`
//! (our Cortex-M33 target description with the FPU), `qAttached`, `?`, `g`/`G`, `p`/`P`, `m`/`M`, `Z0`/`z0`,
//! `Z1`/`z1`, `c`, `s`, `D`, `k`; every other packet gets the empty reply (not supported). The socket front end
//! feeds the bytes in as host requests and takes the replies from the sink.
#![forbid(unsafe_code)]

mod breakpoints;
mod packet;
mod probe;
mod target;
#[cfg(test)]
mod tests;

pub use probe::{Gdb, GdbError};

/// What GDB learns about the stub before it debugs.
///
/// The reply to `qSupported` on the first line, then the target description (`target.xml`), both exactly as the stub
/// sends them. The example `gdb_surface` prints it, so a review can compare the GDB features of two versions.
#[must_use]
pub fn surface() -> String {
    format!("{}\n{}", probe::supported_reply(), target::description())
}

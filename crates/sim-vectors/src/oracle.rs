//! The oracle port: an instruction oracle runs one instruction from a given state.
//!
//! Also the memory map every oracle provides, and the prelude, the instructions an oracle runs before the step to set
//! the special registers and the monitor.

use crate::format::{Insn, Outcome, State};

/// The memory every oracle provides, inside the Secure alias of the AN505 SSRAM: all of it zero but a step's blocks.
pub mod layout {
    /// The start of the memory.
    pub const RAM: u32 = 0x1000_0000;
    /// Its size.
    pub const RAM_SIZE: u32 = 0x40_0000;
    /// The vector table (QEMU's Secure VTOR at reset).
    pub const VECTOR_TABLE: u32 = 0x1000_0000;
    /// The exception handlers, `b .` loops, a word each.
    pub const HANDLERS: u32 = 0x1000_0400;
    /// Where an oracle runs the prelude.
    pub const PRELUDE: u32 = 0x1000_8000;
    /// The code window: the instruction under test is in it.
    pub const CODE: u32 = 0x1010_0000;
    /// Its size; the translator's runner maps it read-only.
    pub const CODE_SIZE: u32 = 0x2_0000;
    /// The data window: the base registers of loads and stores point into it.
    pub const DATA: u32 = 0x1020_0000;
    /// Its size.
    pub const DATA_SIZE: u32 = 0x1_0000;
    /// The stack window: both stack pointers point into it.
    pub const STACK: u32 = 0x1030_0000;
    /// Its size.
    pub const STACK_SIZE: u32 = 0x1000;
    /// The main stack pointer at reset, the top of the stack window.
    pub const STACK_TOP: u32 = STACK + STACK_SIZE;
}

/// One memory access an oracle that traces them saw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    /// The address.
    pub addr: u32,
    /// The size in bytes.
    pub size: u32,
    /// Whether it wrote.
    pub write: bool,
}

/// A failure of an oracle on the host; what the guest does is an [`Outcome`], never an error.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum OracleError {
    /// The I/O with an oracle's process failed.
    #[error("oracle I/O: {0}")]
    Io(String),
    /// An oracle answered what it shouldn't.
    #[error("oracle protocol: {0}")]
    Protocol(String),
    /// An oracle's engine failed.
    #[error("oracle engine: {0}")]
    Engine(String),
    /// No failure of its own: another class of the run failed.
    #[error("stopped: another class failed")]
    Stopped,
}

impl From<std::io::Error> for OracleError {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e.to_string())
    }
}

/// An instruction oracle: Unicorn or QEMU.
pub trait Oracle {
    /// Its name in the files, `unicorn` or `qemu`.
    fn name(&self) -> &'static str;

    /// Runs exactly the one instruction `insn`, placed at `initial.regs[15]`, from `initial`.
    ///
    /// # Errors
    /// Failures on the host only.
    fn step(&mut self, initial: &State, insn: Insn) -> Result<Outcome, OracleError>;
}

/// An instruction oracle that traces its memory accesses.
pub trait TracingOracle: Oracle {
    /// The memory accesses of the last [`Oracle::step`].
    fn accesses(&self) -> &[Access];
}

/// The oracles whose outcomes are compared: one that traces its accesses, and the others.
pub struct Oracles {
    /// The one whose accesses give a case its memory.
    pub tracing: Box<dyn TracingOracle>,
    /// The others.
    pub others: Vec<Box<dyn Oracle>>,
}

impl Oracles {
    /// `tracing` and one `other`.
    pub fn new(tracing: impl TracingOracle + 'static, other: impl Oracle + 'static) -> Self {
        Self {
            tracing: Box::new(tracing),
            others: vec![Box::new(other)],
        }
    }

    /// All, the tracing one first.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = &mut dyn Oracle> {
        let tracing: &mut dyn Oracle = &mut *self.tracing;
        let others = self.others.iter_mut().map(|o| {
            let other: &mut dyn Oracle = &mut **o;
            other
        });
        std::iter::once(tracing).chain(others)
    }

    /// Their names, in the order of [`Oracles::iter_mut`].
    #[must_use]
    pub fn names(&self) -> Vec<&'static str> {
        let others = self.others.iter().map(|o| o.name());
        std::iter::once(self.tracing.name()).chain(others).collect()
    }
}

impl std::fmt::Debug for Oracles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Oracles").field(&self.names()).finish()
    }
}

/// The prelude of a step: its code, which an oracle writes at [`layout::PRELUDE`] and runs to its end, and the
/// registers R0 to R7 it reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Prelude {
    /// The instructions' bytes, in memory order.
    pub code: Vec<u8>,
    /// R0 to R7 before it runs.
    pub regs: [u32; 8],
}

impl Prelude {
    /// The prelude of `initial`: a SEV first, so the event register is set in every case (QEMU's would otherwise
    /// carry over from the previous step: an exception entry sets it [DDI0553 rB.z §B2.1, RBPBR], only a reset
    /// clears it [RCXMT]); then MSR MSPLIM and PSPLIM 0, so no limit an earlier case set holds in the next one (QEMU
    /// resets only after a fault or a dropped privilege), then MSP, PSP, PRIMASK, BASEPRI, FAULTMASK, and CONTROL
    /// last (once it drops the privilege, an MSR does nothing), then the monitor: CLREX for Open Access, else a
    /// load-exclusive of its size from its address. The registers R13 and the rest are written after it, so R13
    /// lands in the stack pointer CONTROL selects.
    #[must_use]
    pub fn of(initial: &State) -> Self {
        // SEV [DDI0553 rB.z §C2.4.179].
        const SEV: u16 = 0xBF40;
        // MSR <SYSm>, R7: MSPLIM 10, PSPLIM 11; MSR <SYSm>, R1..R6: MSP 8, PSP 9, PRIMASK 16, BASEPRI 17,
        // FAULTMASK 19, CONTROL 20.
        let msr = [(10u16, 7u16), (11, 7)]
            .into_iter()
            .chain([8u16, 9, 16, 17, 19, 20].into_iter().zip(1u16..))
            .flat_map(|(sysm, n)| [0xF380 | n, 0x8800 | sysm]);
        let monitor = match initial.exclusive.map(|e| e.size) {
            None => [0xF3BF, 0x8F2F],
            Some(1) => [0xE8D0, 0x0F4F],
            Some(2) => [0xE8D0, 0x0F5F],
            Some(_) => [0xE850, 0x0F00],
        };
        let code = std::iter::once(SEV)
            .chain(msr)
            .chain(monitor)
            .flat_map(u16::to_le_bytes)
            .collect();
        let s = initial;
        let addr = s.exclusive.map_or(0, |e| e.addr);
        Self {
            code,
            regs: [
                addr,
                s.msp,
                s.psp,
                s.primask,
                s.basepri,
                s.faultmask,
                s.control,
                0,
            ],
        }
    }

    /// The address after its last instruction, where it ends.
    #[must_use]
    pub fn end(&self) -> u32 {
        layout::PRELUDE + u32::try_from(self.code.len()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests;

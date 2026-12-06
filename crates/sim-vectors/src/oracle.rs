//! The oracle port: an instruction oracle runs one instruction from a given state.
//!
//! Also the memory map every oracle provides, and the prelude, the instructions an oracle runs before the step to set
//! the special registers and the monitor.

use crate::format::{Insn, Outcome, State};

/// The memory map every oracle provides.
///
/// The code, data, and stack windows are RAM on QEMU's AN521 and on an STM32U585 alike, all of it zero but a step's
/// blocks; apart from them lies the oracles' own area in the AN521's SSRAM0.
///
/// The oracles' area: SSRAM0's Secure alias at `0x1000_0000` and its Non-secure alias at `0x0000_0000` are the same
/// bytes, and each 1 KiB block passes only the security its memory protection controller's LUT bit gives (qemu-11.1.2
/// hw/misc/tz-mpc.c:445, 483; `BLK_CFG` reads 5, so a block is 2^(5 + 5) bytes, tz-mpc.c:163-168). The first 4 KiB
/// stay Secure: the Secure vector table, its handlers, and the prelude's Secure part. The next 4 KiB are Non-secure
/// ([`SSRAM0_LUT`]): the Non-secure vector table, its handlers, and the prelude's Non-secure part.
pub mod layout {
    /// The Secure vector table, QEMU's Secure VTOR at reset (qemu-11.1.2 hw/arm/mps2-tz.c:1368).
    pub const VECTOR_TABLE: u32 = 0x1000_0000;
    /// The Secure exception handlers, `b .` loops, a word each.
    pub const HANDLERS: u32 = 0x1000_0400;
    /// The prelude's Secure part, which ends in a BXNS to [`PRELUDE`].
    pub const PRELUDE_SECURE: u32 = 0x1000_0800;
    /// The oracles' Non-secure area, at SSRAM0's Non-secure alias.
    pub const NON_SECURE: u32 = 0x0000_1000;
    /// Its size, four blocks of the memory protection controller.
    pub const NON_SECURE_SIZE: u32 = 0x1000;
    /// The Non-secure vector table (`VTOR_NS`).
    pub const VECTOR_TABLE_NS: u32 = NON_SECURE;
    /// The Non-secure exception handlers, `b .` loops, a word each.
    pub const HANDLERS_NS: u32 = NON_SECURE + 0x400;
    /// Where an oracle runs the prelude's Non-secure part.
    pub const PRELUDE: u32 = NON_SECURE + 0x800;
    /// The LUT word 0 of SSRAM0's memory protection controller: its blocks 4 to 7, [`NON_SECURE`], Non-secure.
    pub const SSRAM0_LUT: u32 = 0xF0;
    /// The LUT word 0 of SSRAM1's memory protection controller: its blocks 0 to 15, the data and stack windows,
    /// Non-secure.
    pub const SSRAM1_LUT: u32 = 0xFFFF;
    /// The code window, in the SSE-200's SRAM (qemu-11.1.2 hw/arm/armsse.c:534-542) and the STM32U585's SRAM1: the
    /// instruction under test is in it.
    pub const CODE: u32 = 0x2000_0000;
    /// Its size; the translator's runner maps it read-only.
    pub const CODE_SIZE: u32 = 0x2_0000;
    /// The data window, in the AN521's SSRAM1 (qemu-11.1.2 hw/arm/mps2-tz.c:217-220) and the STM32U585's SRAM4: the
    /// base registers of loads and stores point into it.
    pub const DATA: u32 = 0x2800_0000;
    /// Its size.
    pub const DATA_SIZE: u32 = 0x3000;
    /// The stack window, after the data window: both stack pointers point into it.
    pub const STACK: u32 = 0x2800_3000;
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

/// The prelude's Secure part, which an oracle that starts Secure runs after each reset.
///
/// It is written at [`layout::PRELUDE_SECURE`] and runs before the Non-secure part, a [`Prelude`]: MOVW and MOVT of
/// [`layout::PRELUDE`] into R8, then BXNS R8, which enters Non-secure state there, its bit 0 clear [DDI0553 rB.z
/// §C2.4.119 (T3), §C2.4.122, §C2.4.29]. It ends where the Non-secure part starts.
#[must_use]
pub fn prelude_secure() -> Vec<u8> {
    // MOVW (MOV T3) and MOVT T1: `F2x0 | i << 10 | imm4`, `imm3 << 12 | Rd << 8 | imm8`; BXNS: `4704 | Rm << 3`.
    let wide = |top: u16, imm: u32| {
        let imm = (imm & 0xFFFF) as u16;
        [
            0xF240 | top | (imm >> 11 & 1) << 10 | imm >> 12,
            (imm >> 8 & 7) << 12 | 8 << 8 | (imm & 0xFF),
        ]
    };
    wide(0, layout::PRELUDE)
        .into_iter()
        .chain(wide(0x80, layout::PRELUDE >> 16))
        .chain([0x4704 | 8 << 3])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// The prelude of a step, its Non-secure part: its code and the registers R0 to R7 it reads.
///
/// An oracle writes the code at [`layout::PRELUDE`] and runs it to its end; one that starts Secure runs
/// [`prelude_secure`] before it after each reset.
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

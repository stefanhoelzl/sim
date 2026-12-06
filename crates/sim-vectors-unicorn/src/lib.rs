//! The Unicorn instruction oracle of sim-vectors: Unicorn 2.1.3 (a QEMU 5.0 core) in `THUMB | MCLASS` mode with the
//! Cortex-M33 model, in-process. GPLv2, so apart from sim-vectors; deny.toml lets no other crate depend on
//! `unicorn-engine`.
//!
//! A step restores the context saved after the engine's creation, so every step starts privileged in Thread mode
//! (Unicorn's register API leaves CONTROL's cached privilege stale); runs the prelude, which sets the special
//! registers and the monitor; writes the registers; and runs the instruction until the address after it (Unicorn's
//! instruction count doesn't stop inside an IT block). An exception is caught by the interrupt hook, not delivered;
//! Unicorn reports the fault of the next instruction too (INVSTATE after a BX to an even address, a fetch from
//! unmapped memory after a branch), so an exception counts only if the pc didn't move, SVC excepted. An access to
//! unmapped memory stops the engine with an error, so with no MPU a data abort is an alignment fault. Unicorn stays
//! Secure (`MAPPED`).
//!
//! ```no_run
//! use sim_vectors::oracle::Oracle as _;
//!
//! let unicorn = sim_vectors_unicorn::Unicorn::new()?;
//! assert_eq!(unicorn.name(), "unicorn");
//! # Ok::<(), sim_vectors::oracle::OracleError>(())
//! ```

#![forbid(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

mod uc;

use sim_vectors::format::{Block, Exception, Final, Insn, Outcome, State, XPSR_T, changed_runs};
use sim_vectors::oracle::{Access, Oracle, OracleError, Oracles, Prelude, TracingOracle, layout};
use sim_vectors::qemu::{Qemu, QemuConfig};

/// What the oracle needs of the emulator: a port, so the tests inject the engine's failures.
pub(crate) trait Engine {
    /// Restores the context saved after the engine's creation.
    fn restore(&mut self) -> Result<(), OracleError>;
    /// Writes memory, dropping the code translated from it.
    fn write_mem(&mut self, addr: u32, data: &[u8]) -> Result<(), OracleError>;
    /// Reads memory.
    fn read_mem(&self, addr: u32, len: usize) -> Result<Vec<u8>, OracleError>;
    /// Writes the register `reg`.
    fn write_reg(&mut self, reg: Reg, value: u32) -> Result<(), OracleError>;
    /// Reads the register `reg`.
    fn read_reg(&self, reg: Reg) -> Result<u32, OracleError>;
    /// Runs from `pc` until `until` or one instruction: the engine's result and the number of the exception the
    /// interrupt hook caught.
    fn run(&mut self, pc: u32, until: u32) -> Result<Ran, OracleError>;
    /// The accesses of the last run.
    fn accesses(&self) -> &[Access];
}

/// A register of the engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reg {
    /// R0 to R15.
    R(u8),
    /// xPSR, written as its flags, ITSTATE, and T.
    Xpsr,
    /// MSP.
    Msp,
    /// PSP.
    Psp,
    /// PRIMASK.
    Primask,
    /// FAULTMASK.
    Faultmask,
    /// BASEPRI.
    Basepri,
    /// CONTROL.
    Control,
    /// IPSR.
    Ipsr,
}

/// What a run ended with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Ran {
    /// The engine's error, if it stopped with one.
    pub(crate) error: Option<Stop>,
    /// The exception number the interrupt hook caught.
    pub(crate) intr: Option<u32>,
}

/// An engine error that ends a run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stop {
    /// An invalid instruction.
    Invalid,
    /// An access to unmapped memory.
    Unmapped,
    /// Any other, with its name.
    Other(&'static str),
}

/// The Unicorn oracle.
pub struct Unicorn {
    engine: Box<dyn Engine>,
    dirty: Vec<(u32, usize)>,
}

impl std::fmt::Debug for Unicorn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Unicorn")
            .field("dirty", &self.dirty)
            .finish_non_exhaustive()
    }
}

impl Unicorn {
    /// The Cortex-M33 oracle, its memory mapped and its context saved.
    ///
    /// # Errors
    /// Unicorn can't create or set up the engine.
    pub fn new() -> Result<Self, OracleError> {
        uc::Uc::new().map(Self::with_engine)
    }

    /// The oracle on `engine`.
    pub(crate) fn with_engine(engine: impl Engine + 'static) -> Self {
        Self {
            engine: Box::new(engine),
            dirty: Vec::new(),
        }
    }

    /// Writes `data` at `addr`, to be zeroed before the next step.
    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), OracleError> {
        self.engine.write_mem(addr, data)?;
        self.dirty.push((addr, data.len()));
        Ok(())
    }

    /// Restores the context, zeroes what the last step wrote, writes the memory and the instruction, runs the
    /// prelude, and writes the registers.
    fn load(&mut self, initial: &State, insn: Insn) -> Result<(), OracleError> {
        self.engine.restore()?;
        for (addr, len) in std::mem::take(&mut self.dirty) {
            self.engine.write_mem(addr, &vec![0; len])?;
        }
        for block in &initial.mem {
            self.write(block.addr, &block.data)?;
        }
        self.write(initial.regs[15], &insn.bytes())?;
        let prelude = Prelude::of(initial);
        self.engine.write_mem(layout::PRELUDE, &prelude.code)?;
        for (n, value) in (0..).zip(prelude.regs) {
            self.engine.write_reg(Reg::R(n), value)?;
        }
        self.engine.write_reg(Reg::Xpsr, XPSR_T)?;
        let ran = self.engine.run(layout::PRELUDE, prelude.end())?;
        let pc = self.engine.read_reg(Reg::R(15))?;
        if ran
            != (Ran {
                error: None,
                intr: None,
            })
            || pc != prelude.end()
        {
            return Err(OracleError::Engine(format!(
                "prelude: {ran:?}, pc {pc:#010x}"
            )));
        }
        for (n, value) in (0..15).zip(initial.regs) {
            self.engine.write_reg(Reg::R(n), value)?;
        }
        self.engine.write_reg(Reg::Xpsr, initial.xpsr)
    }

    /// The special registers after a step, in `State`'s order. Unprivileged, Unicorn reads them as 0, so they're
    /// read in Handler mode (IPSR written 3; the next step restores the context).
    fn special(&mut self) -> Result<[u32; 6], OracleError> {
        let control = self.engine.read_reg(Reg::Control)?;
        if control & 1 != 0 {
            self.engine.write_reg(Reg::Ipsr, 3)?;
        }
        Ok([
            self.engine.read_reg(Reg::Msp)?,
            self.engine.read_reg(Reg::Psp)?,
            self.engine.read_reg(Reg::Primask)?,
            self.engine.read_reg(Reg::Faultmask)?,
            self.engine.read_reg(Reg::Basepri)?,
            control,
        ])
    }
}

/// The memory Unicorn maps, start and size: the code, data, and stack windows, and the oracles' Non-secure block, where
/// the prelude runs. Unicorn runs only the prelude's Non-secure part, so it stays Secure; it has no SAU or IDAU, so
/// every address is Secure to it (unicorn-engine-2.1.3 qemu/target/arm/helper.c:10491-10556 compiles the lookup out).
pub(crate) const MAPPED: [(u32, u32); 4] = [
    (layout::CODE, layout::CODE_SIZE),
    (layout::DATA, layout::DATA_SIZE),
    (layout::STACK, layout::STACK_SIZE),
    (layout::NON_SECURE, layout::NON_SECURE_SIZE),
];

/// Whether the access is inside the mapped memory: one outside it failed, wrote nothing, and has nothing to zero.
fn in_ram(a: &Access) -> bool {
    let end = u64::from(a.addr) + u64::from(a.size);
    MAPPED
        .iter()
        .any(|&(start, size)| a.addr >= start && end <= u64::from(start) + u64::from(size))
}

/// The exception of Unicorn's (QEMU 5's) number `intno`. A data abort can only be an alignment fault here (unmapped
/// memory stops the engine, no MPU or SAU regions), which QEMU 5 raises as one before it makes it an UNALIGNED `UsageFault`.
pub(crate) fn exception(intno: u32) -> Exception {
    match intno {
        1 => Exception::UndefInstr,
        2 => Exception::Svc,
        3 => Exception::BusFault,
        4 | 22 => Exception::Unaligned,
        7 => Exception::Bkpt,
        17 => Exception::NoCp,
        18 => Exception::InvState,
        19 => Exception::StackOverflow,
        21 => Exception::SecureFault,
        n => Exception::Other(format!("unicorn intr {n}")),
    }
}

/// The exception the instruction at `pc` raised, if any: the pc `after` the run, its end, and the caught number.
/// Unicorn stops only where the next instruction starts, so a fault of that one shows too; it's the next one's if the
/// pc moved. SVC is caught with the pc on.
pub(crate) fn raised(pc: u32, after: u32, ran: Ran) -> Option<Exception> {
    match (ran.intr, ran.error) {
        (Some(2), _) => Some(Exception::Svc),
        _ if after != pc => None,
        (Some(n), _) => Some(exception(n)),
        (None, None) => None,
        (None, Some(Stop::Invalid)) => Some(Exception::UndefInstr),
        (None, Some(Stop::Unmapped)) => Some(Exception::BusFault),
        (None, Some(Stop::Other(name))) => Some(Exception::Other(format!("unicorn {name}"))),
    }
}

impl Oracle for Unicorn {
    fn name(&self) -> &'static str {
        "unicorn"
    }

    fn step(&mut self, initial: &State, insn: Insn) -> Result<Outcome, OracleError> {
        self.load(initial, insn)?;
        let pc = initial.regs[15];
        let ran = self.engine.run(pc, pc + insn.size())?;
        let written: Vec<(u32, usize)> = self
            .engine
            .accesses()
            .iter()
            .filter(|a| a.write && in_ram(a))
            .map(|a| (a.addr, a.size as usize))
            .collect();
        self.dirty.extend(written);
        let after = self.engine.read_reg(Reg::R(15))?;
        if let Some(kind) = raised(pc, after, ran) {
            return Ok(Outcome::Exception(kind));
        }
        let mut regs = [0; 16];
        for (slot, n) in regs.iter_mut().zip(0..) {
            *slot = self.engine.read_reg(Reg::R(n))?;
        }
        let xpsr = self.engine.read_reg(Reg::Xpsr)?;
        let mut after = Vec::with_capacity(initial.mem.len());
        for block in &initial.mem {
            let data = self.engine.read_mem(block.addr, block.data.len())?;
            after.push(Block {
                addr: block.addr,
                data,
            });
        }
        let [msp, psp, primask, faultmask, basepri, control] = self.special()?;
        Ok(Outcome::Final(Box::new(Final {
            regs,
            xpsr,
            msp,
            psp,
            primask,
            faultmask,
            basepri,
            control,
            writes: changed_runs(&initial.mem, &after),
        })))
    }
}

impl TracingOracle for Unicorn {
    fn accesses(&self) -> &[Access] {
        self.engine.accesses()
    }
}

/// The oracles of the generator: Unicorn, which traces the accesses, and QEMU (`qemu-system-arm` on PATH).
///
/// # Errors
/// Either can't start.
pub fn oracles() -> Result<Oracles, OracleError> {
    both(|| Qemu::spawn(&QemuConfig::default()))
}

/// Unicorn and the oracle that `start` starts.
fn both<O: Oracle + 'static>(
    start: impl FnOnce() -> Result<O, OracleError>,
) -> Result<Oracles, OracleError> {
    Unicorn::new().and_then(|unicorn| start().map(|second| Oracles::new(unicorn, second)))
}

#[cfg(test)]
mod tests;

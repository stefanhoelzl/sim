//! L1 instruction oracle on Unicorn.
//!
//! Unicorn 2.1.3 (QEMU 5.0 core) in `THUMB | MCLASS` mode with the Cortex-M33 CPU model. Exceptions are
//! intercepted by an interrupt hook (Unicorn then does not deliver them), so the oracle reports the
//! exception kind instead of an exception-entry state, like the QEMU adapter does.

use sim_harness::l1::oracle::{Access, InstrOracle, OracleError, layout, msr_setup, prelude_insn};
use sim_harness::l1::qemu::{QemuConfig, QemuOracle};
use sim_harness::l1::state::{
    CPACR_FULL, Context, CpuSnapshot, Exception, FinalState, FpState, MemBlock, Outcome, XPSR_T,
    changed_runs,
};
pub use unicorn_engine::RegisterARM;
use unicorn_engine::unicorn_const::{Arch, HookType, MemType, Permission};
pub use unicorn_engine::unicorn_const::{Mode, uc_error};
use unicorn_engine::{ArmCpuModel, Unicorn};

const REGS: [RegisterARM; 16] = [
    RegisterARM::R0,
    RegisterARM::R1,
    RegisterARM::R2,
    RegisterARM::R3,
    RegisterARM::R4,
    RegisterARM::R5,
    RegisterARM::R6,
    RegisterARM::R7,
    RegisterARM::R8,
    RegisterARM::R9,
    RegisterARM::R10,
    RegisterARM::R11,
    RegisterARM::R12,
    RegisterARM::SP,
    RegisterARM::LR,
    RegisterARM::PC,
];

const S_REGS: [RegisterARM; 32] = [
    RegisterARM::S0,
    RegisterARM::S1,
    RegisterARM::S2,
    RegisterARM::S3,
    RegisterARM::S4,
    RegisterARM::S5,
    RegisterARM::S6,
    RegisterARM::S7,
    RegisterARM::S8,
    RegisterARM::S9,
    RegisterARM::S10,
    RegisterARM::S11,
    RegisterARM::S12,
    RegisterARM::S13,
    RegisterARM::S14,
    RegisterARM::S15,
    RegisterARM::S16,
    RegisterARM::S17,
    RegisterARM::S18,
    RegisterARM::S19,
    RegisterARM::S20,
    RegisterARM::S21,
    RegisterARM::S22,
    RegisterARM::S23,
    RegisterARM::S24,
    RegisterARM::S25,
    RegisterARM::S26,
    RegisterARM::S27,
    RegisterARM::S28,
    RegisterARM::S29,
    RegisterARM::S30,
    RegisterARM::S31,
];

/// Facts recorded by the engine hooks during a run.
#[derive(Debug, Default)]
pub struct Trace {
    accesses: Vec<Access>,
    intr: Option<u32>,
    /// A failing `emu_stop` in the interrupt hook: the run did not stop where the oracle assumes.
    stop_error: Option<uc_error>,
}

/// The Unicorn engine type used by [`UnicornOracle`].
pub type UcEngine = Unicorn<'static, Trace>;

/// What the oracle needs from the emulator (a port, so that tests can inject engine failures).
pub trait Engine {
    /// Writes memory and drops translated code for it.
    ///
    /// # Errors
    /// Engine errors.
    fn write_mem(&mut self, addr: u32, data: &[u8]) -> Result<(), uc_error>;
    /// Reads memory.
    ///
    /// # Errors
    /// Engine errors.
    fn read_mem(&self, addr: u32, len: usize) -> Result<Vec<u8>, uc_error>;
    /// Writes a register.
    ///
    /// # Errors
    /// Engine errors.
    fn write_reg(&mut self, reg: RegisterARM, value: u32) -> Result<(), uc_error>;
    /// Reads a register.
    ///
    /// # Errors
    /// Engine errors.
    fn read_reg(&self, reg: RegisterARM) -> Result<u32, uc_error>;
    /// Runs the instruction at `pc` (`len` bytes): stops at `pc + len` or after one instruction. Returns
    /// the engine result and the exception number intercepted by the interrupt hook.
    ///
    /// # Errors
    /// The engine could not be stopped at an intercepted exception: what it ran is unknown.
    fn run(&mut self, pc: u32, len: u64) -> Result<(Result<(), uc_error>, Option<u32>), uc_error>;
    /// Memory accesses of the last [`Engine::run`].
    fn accesses(&self) -> &[Access];
}

/// Creates the Unicorn engine with the [`layout`] RAM and the tracing hooks. Mode and CPU model are
/// parameters only so that tests can provoke creation failures; use [`UnicornOracle::new`].
///
/// # Errors
/// If Unicorn rejects the mode, the CPU model or the setup.
pub fn create_engine(mode: Mode, cpu_model: i32) -> Result<UcEngine, uc_error> {
    let mut uc = Unicorn::new_with_data(Arch::ARM, mode, Trace::default())?;
    uc.ctl_set_cpu_model(cpu_model)
        .and_then(|()| {
            let size = usize::try_from(layout::RAM_SIZE).unwrap_or(0);
            uc.mem_map(u64::from(layout::RAM_BASE), size, Permission::ALL)
        })
        .and_then(|()| {
            uc.add_intr_hook(|uc, intno| {
                let stopped = uc.emu_stop();
                let trace = uc.get_data_mut();
                trace.intr = Some(intno);
                trace.stop_error = trace.stop_error.or(stopped.err());
            })
        })
        .and_then(|_| {
            let kinds = HookType::MEM_READ | HookType::MEM_WRITE;
            uc.add_mem_hook(kinds, 0, u64::MAX, |uc, kind, addr, size, _| {
                uc.get_data_mut().accesses.push(Access {
                    addr: u32::try_from(addr).unwrap_or(u32::MAX),
                    size: u32::try_from(size).unwrap_or(u32::MAX),
                    write: kind == MemType::WRITE,
                });
                true
            })
        })?;
    Ok(uc)
}

impl Engine for UcEngine {
    fn write_mem(&mut self, addr: u32, data: &[u8]) -> Result<(), uc_error> {
        let start = u64::from(addr);
        self.mem_write(start, data)
            .and_then(|()| self.ctl_remove_cache(start, start + data.len() as u64))
    }

    fn read_mem(&self, addr: u32, len: usize) -> Result<Vec<u8>, uc_error> {
        self.mem_read_as_vec(u64::from(addr), len)
    }

    fn write_reg(&mut self, reg: RegisterARM, value: u32) -> Result<(), uc_error> {
        self.reg_write(reg, u64::from(value))
    }

    fn read_reg(&self, reg: RegisterARM) -> Result<u32, uc_error> {
        self.reg_read(reg)
            .map(|v| u32::try_from(v & 0xFFFF_FFFF).unwrap_or(0))
    }

    fn run(&mut self, pc: u32, len: u64) -> Result<(Result<(), uc_error>, Option<u32>), uc_error> {
        let trace = self.get_data_mut();
        trace.accesses.clear();
        trace.intr = None;
        trace.stop_error = None;
        let result = self.emu_start(u64::from(pc | 1), u64::from(pc) + len, 0, 1);
        let trace = self.get_data();
        trace.stop_error.map_or(Ok((result, trace.intr)), Err)
    }

    fn accesses(&self) -> &[Access] {
        &self.get_data().accesses
    }
}

/// The Unicorn oracle.
pub struct UnicornOracle {
    /// The context registers as the last step left them; `None` = unknown (the step may have changed them).
    applied: Option<Context>,
    engine: Box<dyn Engine>,
    dirty: Vec<(u32, usize)>,
}

impl std::fmt::Debug for UnicornOracle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UnicornOracle")
            .field("dirty", &self.dirty)
            .finish_non_exhaustive()
    }
}

fn engine_err(e: uc_error) -> OracleError {
    OracleError::Engine(format!("unicorn: {e:?}"))
}

impl UnicornOracle {
    /// A Cortex-M33 oracle.
    ///
    /// # Errors
    /// If Unicorn cannot create the engine.
    pub fn new() -> Result<Self, OracleError> {
        create_engine(
            Mode::THUMB | Mode::MCLASS,
            ArmCpuModel::UC_CPU_ARM_CORTEX_M33 as i32,
        )
        .map(Self::with_engine)
        .map_err(engine_err)
    }

    /// An oracle on top of any [`Engine`].
    pub fn with_engine(engine: impl Engine + 'static) -> Self {
        Self {
            applied: Some(Context::RESET),
            engine: Box::new(engine),
            dirty: Vec::new(),
        }
    }

    fn write(&mut self, addr: u32, data: &[u8]) -> Result<(), OracleError> {
        self.engine.write_mem(addr, data).map_err(engine_err)?;
        self.dirty.push((addr, data.len()));
        Ok(())
    }

    fn set(&mut self, reg: RegisterARM, value: u32) -> Result<(), OracleError> {
        self.engine.write_reg(reg, value).map_err(engine_err)
    }

    fn get(&self, reg: RegisterARM) -> Result<u32, OracleError> {
        self.engine.read_reg(reg).map_err(engine_err)
    }

    /// Runs the 4-byte setup instruction `insn` with r0 = `r0` at [`layout::PRELUDE`].
    fn prelude(&mut self, what: &str, insn: [u8; 4], r0: u32) -> Result<(), OracleError> {
        self.write(layout::PRELUDE, &insn)?;
        self.set(RegisterARM::R0, r0)?;
        self.set(RegisterARM::XPSR_NZCVQG, XPSR_T)?;
        let (result, intr) = self.engine.run(layout::PRELUDE, 4).map_err(engine_err)?;
        let pc = self.get(RegisterARM::PC)?;
        if result.is_ok() && intr.is_none() && pc == layout::PRELUDE + 4 {
            Ok(())
        } else {
            Err(OracleError::Engine(format!(
                "{what} prelude: {result:?} intr {intr:?} pc {pc:#010x}"
            )))
        }
    }

    /// Establishes the context registers Unicorn can set, by `MSR` instructions (a register write does not
    /// refresh the translation flags that FP and stack-limit checks depend on): CONTROL.FPCA and the stack
    /// limits. It cannot set CPACR (FP is always enabled) or FPDSCR: Unicorn has no system
    /// control space (`specs/archive/reviews/2026-10-30-fp-p0-probes.md at 922dd838`).
    fn apply_context(&mut self, want: &Context) -> Result<(), OracleError> {
        for (what, insn, value) in msr_setup(want) {
            self.prelude(what, insn, value)?;
        }
        Ok(())
    }

    fn write_fp(&mut self, fp: &FpState) -> Result<(), OracleError> {
        for (reg, word) in S_REGS.iter().zip(fp.s) {
            self.set(*reg, word)?;
        }
        self.set(RegisterARM::FPSCR, fp.fpscr)
    }

    fn read_fp(&self) -> Result<FpState, OracleError> {
        let mut s = [0; 32];
        for (word, reg) in s.iter_mut().zip(S_REGS) {
            *word = self.get(reg)?;
        }
        Ok(FpState {
            s,
            fpscr: self.get(RegisterARM::FPSCR)?,
        })
    }

    fn zero_dirty(&mut self) -> Result<(), OracleError> {
        for (addr, len) in std::mem::take(&mut self.dirty) {
            if in_ram(addr, len) {
                self.engine
                    .write_mem(addr, &vec![0; len])
                    .map_err(engine_err)?;
            }
        }
        Ok(())
    }
}

fn in_ram(addr: u32, len: usize) -> bool {
    let end = u64::from(addr) + len as u64;
    addr >= layout::RAM_BASE && end <= u64::from(layout::RAM_BASE) + u64::from(layout::RAM_SIZE)
}

/// Unicorn exception numbers (QEMU 5 `EXCP_*`) as [`Exception`]s. `EXCP_DATA_ABORT` can only be an
/// alignment fault here (all memory is mapped, no MPU/SAU regions are configured), which QEMU 5 raises as a
/// data abort before converting it to an UNALIGNED usage fault.
#[must_use]
pub(crate) fn map_intr(intno: u32) -> Exception {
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

/// Decides whether the instruction at `start_pc` raised an exception. Unicorn stops only when the next
/// instruction starts, so a fault of the *next* instruction (INVSTATE after a BX to an even address, a
/// fetch from unmapped memory after a branch) is reported too; it is recognized by the PC having moved.
/// SVC is reported with the PC already advanced.
#[must_use]
pub(crate) fn exception_of(
    start_pc: u32,
    pc_after: u32,
    result: Result<(), uc_error>,
    intr: Option<u32>,
) -> Option<Exception> {
    if intr == Some(2) {
        return Some(Exception::Svc);
    }
    if pc_after != start_pc {
        return None;
    }
    if let Some(n) = intr {
        return Some(map_intr(n));
    }
    match result {
        Ok(()) => None,
        Err(uc_error::INSN_INVALID) => Some(Exception::UndefInstr),
        Err(uc_error::READ_UNMAPPED | uc_error::WRITE_UNMAPPED | uc_error::FETCH_UNMAPPED) => {
            Some(Exception::BusFault)
        }
        Err(e) => Some(Exception::Other(format!("unicorn {e:?}"))),
    }
}

impl InstrOracle for UnicornOracle {
    fn name(&self) -> &'static str {
        "unicorn"
    }

    fn step(&mut self, init: &CpuSnapshot, insn: &[u8]) -> Result<Outcome, OracleError> {
        self.zero_dirty()?;
        for block in &init.mem {
            self.write(block.addr, &block.data)?;
        }
        let pc = init.regs[15];
        self.write(pc, insn)?;
        let context = init.context();
        if self.applied != Some(context) {
            self.apply_context(&context)?;
        }
        let monitor = (
            prelude_insn(init.exclusive),
            init.exclusive.map_or(0, |e| e.addr),
        );
        self.prelude("exclusive-monitor", monitor.0, monitor.1)?;
        for (reg, value) in REGS.iter().zip(init.regs).take(15) {
            self.set(*reg, value)?;
        }
        self.set(RegisterARM::XPSR_NZCVQG, init.xpsr)?;
        if let Some(fp) = &init.fp {
            self.write_fp(fp)?;
        }
        let (result, intr) = self.engine.run(pc, insn.len() as u64).map_err(engine_err)?;
        self.applied = (context == Context::RESET).then_some(context);
        let writes = self.engine.accesses().iter().filter(|a| a.write);
        let written: Vec<(u32, usize)> = writes
            .map(|a| (a.addr, usize::try_from(a.size).unwrap_or(0)))
            .collect();
        self.dirty.extend(written);
        let pc_after = self.get(RegisterARM::PC)?;
        if let Some(kind) = exception_of(pc, pc_after, result, intr) {
            return Ok(Outcome::Exception(kind));
        }
        let mut regs = [0; 16];
        for (slot, reg) in regs.iter_mut().zip(REGS) {
            *slot = self.get(reg)?;
        }
        let xpsr = self.get(RegisterARM::XPSR)?;
        let mut after = Vec::with_capacity(init.mem.len());
        for block in &init.mem {
            let data = self
                .engine
                .read_mem(block.addr, block.data.len())
                .map_err(engine_err)?;
            after.push(MemBlock {
                addr: block.addr,
                data,
            });
        }
        let fp = init.fp.as_ref().map(|_| self.read_fp()).transpose()?;
        Ok(Outcome::Final(Box::new(FinalState {
            regs,
            xpsr,
            writes: changed_runs(&init.mem, &after),
            fp,
        })))
    }

    fn accesses(&self) -> Option<&[Access]> {
        Some(self.engine.accesses())
    }

    /// Unicorn has no system control space: FP is always enabled (a snapshot with FP state and CPACR short of
    /// full access gets no NOCP) and a new FP context takes FPSCR = 0, not FPDSCR.
    fn supports(&self, init: &CpuSnapshot) -> bool {
        let context = init.context();
        init.fp.is_none()
            || (context.cpacr == CPACR_FULL && (context.fpdscr == 0 || context.control_fpca))
    }
}

/// The L1 oracle set: Unicorn (traces accesses, so it is first) and QEMU 11 (`$SIM_QEMU` or
/// `qemu-system-arm`).
///
/// # Errors
/// If either oracle cannot be started.
pub fn oracles() -> Result<Vec<Box<dyn InstrOracle>>, OracleError> {
    UnicornOracle::new().and_then(|unicorn| {
        QemuOracle::spawn(&QemuConfig::default()).map(|qemu| {
            let both: Vec<Box<dyn InstrOracle>> = vec![Box::new(unicorn), Box::new(qemu)];
            both
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_harness::l1::state::FixedContext;

    #[test]
    fn exception_numbers() {
        let expect = [
            (1, Exception::UndefInstr),
            (2, Exception::Svc),
            (3, Exception::BusFault),
            (4, Exception::Unaligned),
            (22, Exception::Unaligned),
            (7, Exception::Bkpt),
            (17, Exception::NoCp),
            (18, Exception::InvState),
            (19, Exception::StackOverflow),
            (21, Exception::SecureFault),
            (5, Exception::Other("unicorn intr 5".into())),
        ];
        for (n, kind) in expect {
            assert_eq!(map_intr(n), kind);
        }
    }

    #[test]
    fn attribution_of_engine_results() {
        let pc = 0x100;
        assert_eq!(
            exception_of(pc, pc + 2, Ok(()), Some(2)),
            Some(Exception::Svc)
        );
        assert_eq!(
            exception_of(pc, pc + 2, Err(uc_error::INSN_INVALID), Some(18)),
            None
        );
        assert_eq!(
            exception_of(pc, pc, Ok(()), Some(1)),
            Some(Exception::UndefInstr)
        );
        assert_eq!(exception_of(pc, pc, Ok(()), None), None);
        assert_eq!(
            exception_of(pc, pc, Err(uc_error::INSN_INVALID), None),
            Some(Exception::UndefInstr)
        );
        for e in [
            uc_error::READ_UNMAPPED,
            uc_error::WRITE_UNMAPPED,
            uc_error::FETCH_UNMAPPED,
        ] {
            assert_eq!(
                exception_of(pc, pc, Err(e), None),
                Some(Exception::BusFault)
            );
        }
        assert_eq!(
            exception_of(pc, pc, Err(uc_error::NOMEM), None),
            Some(Exception::Other("unicorn NOMEM".into()))
        );
    }

    #[test]
    fn unicorn_supports_what_needs_no_system_control_space() {
        let snapshot = |fp: bool, fixed: Option<FixedContext>| CpuSnapshot {
            regs: [0; 16],
            xpsr: XPSR_T,
            mem: vec![],
            exclusive: None,
            fp: fp.then_some(FpState {
                s: [0; 32],
                fpscr: 0,
            }),
            fixed,
        };
        let fixed = |cpacr, fpdscr, control_fpca| {
            Some(FixedContext {
                cpacr,
                fpdscr,
                control_fpca,
                ..FixedContext::default()
            })
        };
        let unicorn = UnicornOracle::new().unwrap();
        // No FP state: nothing to establish. FP state with the defaults (full access, active context).
        assert!(unicorn.supports(&snapshot(false, None)));
        assert!(unicorn.supports(&snapshot(true, None)));
        // CPACR without access would raise NOCP.
        assert!(!unicorn.supports(&snapshot(true, fixed(Some(0), None, None))));
        // FPDSCR matters only for a new FP context.
        assert!(unicorn.supports(&snapshot(true, fixed(None, Some(0x0400_0000), Some(true)))));
        assert!(unicorn.supports(&snapshot(true, fixed(None, Some(0), Some(false)))));
        assert!(!unicorn.supports(&snapshot(true, fixed(None, Some(0x0400_0000), Some(false)))));
    }

    #[test]
    fn ram_bounds() {
        assert!(in_ram(layout::RAM_BASE, 4));
        assert!(!in_ram(layout::RAM_BASE - 1, 4));
        assert!(!in_ram(layout::RAM_BASE + layout::RAM_SIZE - 2, 4));
    }
}

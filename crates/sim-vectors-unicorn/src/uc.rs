//! The engine: Unicorn's memory of the oracles' layout, its hooks, and the context every step restores.

use sim_vectors::oracle::{Access, OracleError, layout};
use unicorn_engine::unicorn_const::{Arch, HookType, MemType, Mode, Permission, uc_error};
use unicorn_engine::{ArmCpuModel, Context, RegisterARM, Unicorn};

use crate::{Engine, MAPPED, Ran, Reg, Stop};

/// What the hooks record during a run.
#[derive(Debug, Default)]
pub(crate) struct Trace {
    accesses: Vec<Access>,
    intr: Option<u32>,
}

/// The engine and the context saved after its creation.
pub(crate) struct Uc {
    uc: Unicorn<'static, Trace>,
    fresh: Context,
}

/// An engine error as an oracle's.
fn engine(e: uc_error) -> OracleError {
    OracleError::Engine(format!("unicorn: {e:?}"))
}

/// The registers of R0 to R15.
const R: [RegisterARM; 16] = [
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

/// Unicorn's register of `reg`: the xPSR written with its flags, GE, ITSTATE, T, and IPSR, and read whole.
fn register(reg: Reg, write: bool) -> RegisterARM {
    match reg {
        Reg::R(n) => R[usize::from(n)],
        Reg::Xpsr if write => RegisterARM::XPSR_NZCVQG,
        Reg::Xpsr => RegisterARM::XPSR,
        Reg::Msp => RegisterARM::MSP,
        Reg::Psp => RegisterARM::PSP,
        Reg::Primask => RegisterARM::PRIMASK,
        Reg::Faultmask => RegisterARM::FAULTMASK,
        Reg::Basepri => RegisterARM::BASEPRI,
        Reg::Control => RegisterARM::CONTROL,
        Reg::Ipsr => RegisterARM::IPSR,
    }
}

/// The interrupt hook: the run ends at the exception, which it records; a failed stop shows as a pc that moved on.
fn caught(uc: &mut Unicorn<'_, Trace>, intno: u32) {
    let _ = uc.emu_stop();
    uc.get_data_mut().intr = Some(intno);
}

/// The memory hook: records the access, an unmapped read too, which it leaves unhandled (the run stops with its error).
fn traced(uc: &mut Unicorn<'_, Trace>, kind: MemType, addr: u64, size: usize, _: i64) -> bool {
    uc.get_data_mut().accesses.push(Access {
        addr: u32::try_from(addr).unwrap_or(u32::MAX),
        size: u32::try_from(size).unwrap_or(u32::MAX),
        write: kind == MemType::WRITE,
    });
    kind != MemType::READ_UNMAPPED
}

/// Sets `uc` up: the Cortex-M33, the memory of [`MAPPED`], the hooks; its context then.
fn setup(uc: &mut Unicorn<'static, Trace>) -> Result<Context, uc_error> {
    uc.ctl_set_cpu_model(ArmCpuModel::UC_CPU_ARM_CORTEX_M33 as i32)
        .and_then(|()| {
            MAPPED.iter().try_for_each(|&(start, size)| {
                uc.mem_map(u64::from(start), size as usize, Permission::ALL)
            })
        })
        .and_then(|()| uc.add_intr_hook(caught))
        .and_then(|_| {
            uc.add_mem_hook(
                HookType::MEM_READ | HookType::MEM_WRITE | HookType::MEM_READ_UNMAPPED,
                0,
                u64::MAX,
                traced,
            )
        })
        .and_then(|_| uc.context_init())
}

impl Uc {
    /// The Cortex-M33 engine, its RAM mapped, its hooks added, its context saved.
    pub(crate) fn new() -> Result<Self, OracleError> {
        Unicorn::new_with_data(Arch::ARM, Mode::THUMB | Mode::MCLASS, Trace::default())
            .and_then(|mut uc| setup(&mut uc).map(|fresh| Self { uc, fresh }))
            .map_err(engine)
    }
}

impl Engine for Uc {
    fn restore(&mut self) -> Result<(), OracleError> {
        self.uc.context_restore(&self.fresh).map_err(engine)
    }

    fn write_mem(&mut self, addr: u32, data: &[u8]) -> Result<(), OracleError> {
        let start = u64::from(addr);
        self.uc
            .mem_write(start, data)
            .and_then(|()| self.uc.ctl_remove_cache(start, start + data.len() as u64))
            .map_err(engine)
    }

    fn read_mem(&self, addr: u32, len: usize) -> Result<Vec<u8>, OracleError> {
        self.uc
            .mem_read_as_vec(u64::from(addr), len)
            .map_err(engine)
    }

    fn write_reg(&mut self, reg: Reg, value: u32) -> Result<(), OracleError> {
        self.uc
            .reg_write(register(reg, true), u64::from(value))
            .map_err(engine)
    }

    fn read_reg(&self, reg: Reg) -> Result<u32, OracleError> {
        self.uc
            .reg_read(register(reg, false))
            .map(|v| u32::try_from(v & 0xFFFF_FFFF).unwrap_or_default())
            .map_err(engine)
    }

    fn run(&mut self, pc: u32, until: u32) -> Result<Ran, OracleError> {
        let trace = self.uc.get_data_mut();
        trace.accesses.clear();
        trace.intr = None;
        let count = usize::from(pc != layout::PRELUDE);
        let result = self
            .uc
            .emu_start(u64::from(pc | 1), u64::from(until), 0, count);
        Ok(Ran {
            error: result.err().map(stop),
            intr: self.uc.get_data().intr,
        })
    }

    fn accesses(&self) -> &[Access] {
        &self.uc.get_data().accesses
    }
}

/// The [`Stop`] of an engine error that ends a run.
fn stop(e: uc_error) -> Stop {
    match e {
        uc_error::INSN_INVALID => Stop::Invalid,
        uc_error::READ_UNMAPPED | uc_error::WRITE_UNMAPPED | uc_error::FETCH_UNMAPPED => {
            Stop::Unmapped
        }
        uc_error::NOMEM => Stop::Other("NOMEM"),
        _ => Stop::Other("error"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_engine_error_that_ends_a_run_is_its_stop() {
        assert_eq!(stop(uc_error::INSN_INVALID), Stop::Invalid);
        for e in [
            uc_error::READ_UNMAPPED,
            uc_error::WRITE_UNMAPPED,
            uc_error::FETCH_UNMAPPED,
        ] {
            assert_eq!(stop(e), Stop::Unmapped);
        }
        assert_eq!(stop(uc_error::NOMEM), Stop::Other("NOMEM"));
        assert_eq!(stop(uc_error::ARG), Stop::Other("error"));
        assert_eq!(
            engine(uc_error::ARG),
            OracleError::Engine("unicorn: ARG".into())
        );
    }
}

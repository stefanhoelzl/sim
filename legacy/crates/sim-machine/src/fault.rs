//! What generated code reports (non-generic): the JIT's fault type [`Fault`] and the neutral reading of a
//! run's exit ([`Stop`]), before the core's types come in (`machine.rs`).

use sim_engine::Exit as JitExit;
use sim_ir::{TrapId, WaitKind};
use sim_isa::TranslateError;
use sim_types::{Addr, BusFault, BusFaultKind};

use crate::error::MachineError;

/// A guest fault reported by generated code: a bus fault (data access or instruction fetch), a trap a helper
/// call raised (by the instruction set's trap id), a front-end failure (a host error), or a stalled access, whose
/// instruction does not retire and runs again at the repeat (`held.rs`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Fault {
    Bus(BusFault),
    Trap(TrapId),
    Front(Box<TranslateError>),
    Held,
}

impl From<TranslateError> for Fault {
    /// A failed fetch of a block's first instruction is a fetch bus fault; an invalid block a host error.
    fn from(e: TranslateError) -> Self {
        match e {
            TranslateError::Fetch { addr } => Self::Bus(BusFault {
                addr: Addr::new(addr),
                kind: BusFaultKind::Fetch,
            }),
            TranslateError::Invalid(_) => Self::Front(Box::new(e)),
        }
    }
}

/// Why a run stopped, in neutral terms.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Stop {
    Budget,
    Requested,
    Stepped,
    Trap(TrapId),
    Wait(WaitKind),
    Indirect,
    Breakpoint,
    Bus(BusFault),
    /// A stalled access: the instruction runs again once the hold ends (`held.rs`).
    Held,
}

/// The stop of a run's `exit` at `pc`.
///
/// # Errors
/// [`MachineError::Translate`] for a front-end failure.
pub(crate) fn stop_of(exit: JitExit<Fault>, pc: u32) -> Result<Stop, MachineError> {
    Ok(match exit {
        JitExit::Budget => Stop::Budget,
        JitExit::ExitRequested => Stop::Requested,
        JitExit::Stepped => Stop::Stepped,
        JitExit::Trap(id) | JitExit::Fault(Fault::Trap(id)) => Stop::Trap(id),
        JitExit::Wait(kind) => Stop::Wait(kind),
        JitExit::IndirectBranch => Stop::Indirect,
        JitExit::Breakpoint => Stop::Breakpoint,
        JitExit::Fault(Fault::Bus(fault)) => Stop::Bus(fault),
        JitExit::Fault(Fault::Held) => Stop::Held,
        JitExit::Fault(Fault::Front(error)) => {
            return Err(MachineError::Translate { pc, error: *error });
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_ir::VerifyError;

    #[test]
    fn fetch_failures_are_bus_faults_and_invalid_blocks_host_errors() {
        let fetch = Fault::from(TranslateError::Fetch { addr: 8 });
        let fault = BusFault {
            addr: Addr::new(8),
            kind: BusFaultKind::Fetch,
        };
        assert_eq!(fetch, Fault::Bus(fault));
        assert_eq!(
            stop_of(JitExit::Fault(fetch), 8).ok(),
            Some(Stop::Bus(fault))
        );
        let invalid = TranslateError::Invalid(VerifyError::NoEntryInstrStart);
        let front = stop_of(JitExit::Fault(Fault::from(invalid)), 4);
        let message = front.err().map(|e| e.to_string());
        assert_eq!(
            message.as_deref(),
            Some("translation at 0x00000004 failed: Invalid(NoEntryInstrStart)")
        );
    }

    /// The sizes of what the dispatch loop moves per block: a larger `Fault` is a regression.
    #[test]
    fn a_fault_and_its_exits_stay_16_bytes() {
        assert_eq!(size_of::<Fault>(), 16);
        assert_eq!(size_of::<Option<Fault>>(), 16);
        assert_eq!(size_of::<JitExit<Fault>>(), 16);
    }

    #[test]
    fn every_exit_has_its_stop() {
        let stops = [
            (JitExit::Budget, Stop::Budget),
            (JitExit::ExitRequested, Stop::Requested),
            (JitExit::Stepped, Stop::Stepped),
            (JitExit::Trap(TrapId(1)), Stop::Trap(TrapId(1))),
            (
                JitExit::Fault(Fault::Trap(TrapId(2))),
                Stop::Trap(TrapId(2)),
            ),
            (JitExit::Wait(WaitKind(0)), Stop::Wait(WaitKind(0))),
            (JitExit::IndirectBranch, Stop::Indirect),
            (JitExit::Breakpoint, Stop::Breakpoint),
            (JitExit::Fault(Fault::Held), Stop::Held),
        ];
        for (exit, stop) in stops {
            assert_eq!(stop_of(exit, 0).ok(), Some(stop));
        }
    }
}

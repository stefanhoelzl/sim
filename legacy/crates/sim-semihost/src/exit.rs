//! Exit requests from `SYS_EXIT` / `SYS_EXIT_EXTENDED` ([SEMIHOST] `SYS_EXIT (0x18)`, tables "Hardware vector
//! reason codes" and "Software reason codes").

/// `ADP_Stopped_ApplicationExit`: the application finished.
const ADP_STOPPED_APPLICATION_EXIT: u32 = 0x2_0026;

/// Why the guest stopped, other than a normal application exit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StopReason {
    /// `ADP_Stopped_BranchThroughZero` (0x20000).
    BranchThroughZero,
    /// `ADP_Stopped_UndefinedInstr` (0x20001).
    UndefinedInstr,
    /// `ADP_Stopped_SoftwareInterrupt` (0x20002).
    SoftwareInterrupt,
    /// `ADP_Stopped_PrefetchAbort` (0x20003).
    PrefetchAbort,
    /// `ADP_Stopped_DataAbort` (0x20004).
    DataAbort,
    /// `ADP_Stopped_AddressException` (0x20005).
    AddressException,
    /// `ADP_Stopped_IRQ` (0x20006).
    Irq,
    /// `ADP_Stopped_FIQ` (0x20007).
    Fiq,
    /// `ADP_Stopped_BreakPoint` (0x20020).
    BreakPoint,
    /// `ADP_Stopped_WatchPoint` (0x20021).
    WatchPoint,
    /// `ADP_Stopped_StepComplete` (0x20022).
    StepComplete,
    /// `ADP_Stopped_RunTimeErrorUnknown` (0x20023).
    RunTimeErrorUnknown,
    /// `ADP_Stopped_InternalError` (0x20024).
    InternalError,
    /// `ADP_Stopped_UserInterruption` (0x20025).
    UserInterruption,
    /// `ADP_Stopped_StackOverflow` (0x20027).
    StackOverflow,
    /// `ADP_Stopped_DivisionByZero` (0x20028).
    DivisionByZero,
    /// `ADP_Stopped_OSSpecific` (0x20029).
    OsSpecific,
    /// A code the specification does not define.
    Unknown(u32),
}

const REASONS: [(u32, StopReason); 17] = [
    (0x2_0000, StopReason::BranchThroughZero),
    (0x2_0001, StopReason::UndefinedInstr),
    (0x2_0002, StopReason::SoftwareInterrupt),
    (0x2_0003, StopReason::PrefetchAbort),
    (0x2_0004, StopReason::DataAbort),
    (0x2_0005, StopReason::AddressException),
    (0x2_0006, StopReason::Irq),
    (0x2_0007, StopReason::Fiq),
    (0x2_0020, StopReason::BreakPoint),
    (0x2_0021, StopReason::WatchPoint),
    (0x2_0022, StopReason::StepComplete),
    (0x2_0023, StopReason::RunTimeErrorUnknown),
    (0x2_0024, StopReason::InternalError),
    (0x2_0025, StopReason::UserInterruption),
    (0x2_0027, StopReason::StackOverflow),
    (0x2_0028, StopReason::DivisionByZero),
    (0x2_0029, StopReason::OsSpecific),
];

impl StopReason {
    fn from_code(code: u32) -> Self {
        REASONS
            .iter()
            .find(|(c, _)| *c == code)
            .map_or(Self::Unknown(code), |&(_, r)| r)
    }
}

/// The guest asked the simulation to stop.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Exit {
    /// `ADP_Stopped_ApplicationExit` with the C `exit()` status. 32-bit `SYS_EXIT` carries no status
    /// ([SEMIHOST] `SYS_EXIT (0x18)`, note); it is reported as 0.
    Application {
        /// Exit status.
        status: u32,
    },
    /// Any other reason code, with the subcode of `SYS_EXIT_EXTENDED` (none for 32-bit `SYS_EXIT`).
    Stopped {
        /// The reason.
        reason: StopReason,
        /// The subcode, if the call passed one.
        subcode: Option<u32>,
    },
}

impl Exit {
    pub(crate) fn from_call(reason: u32, subcode: Option<u32>) -> Self {
        if reason == ADP_STOPPED_APPLICATION_EXIT {
            Self::Application {
                status: subcode.unwrap_or(0),
            }
        } else {
            Self::Stopped {
                reason: StopReason::from_code(reason),
                subcode,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_defined_reason_code_round_trips() {
        for (code, reason) in REASONS {
            assert_eq!(StopReason::from_code(code), reason);
        }
        assert_eq!(StopReason::from_code(0x1234), StopReason::Unknown(0x1234));
    }

    #[test]
    fn application_exit_carries_the_status() {
        assert_eq!(
            Exit::from_call(ADP_STOPPED_APPLICATION_EXIT, Some(3)),
            Exit::Application { status: 3 }
        );
        assert_eq!(
            Exit::from_call(ADP_STOPPED_APPLICATION_EXIT, None),
            Exit::Application { status: 0 }
        );
    }

    #[test]
    fn other_reasons_are_stops() {
        assert_eq!(
            Exit::from_call(0x2_0024, Some(7)),
            Exit::Stopped {
                reason: StopReason::InternalError,
                subcode: Some(7)
            }
        );
    }
}

//! probe-rs's traits of a debug probe: `DebugProbe` and the raw DAP access, as probe-rs's `linuxspidevswd` driver
//! implements them.

use super::driver::{SwdProbe, probe_error};
use super::packet::{Nrst, levels};
use super::program::SequenceLen;
use crate::transport::Transport;
use fw_protocol::OutOfRange;
use probe_rs::CoreStatus;
use probe_rs::architecture::arm::sequences::ArmDebugSequence;
use probe_rs::architecture::arm::{
    ArmCommunicationInterface, ArmDebugInterface, ArmError, DapProbe, RawDapAccess, RegisterAddress,
};
use probe_rs::probe::{DebugProbe, DebugProbeError, ProbeError, WireProtocol};
use std::fmt::Debug;
use std::sync::Arc;
use std::time::Duration;

/// The nRESET bit of `swj_pins` (probe-rs `RawDapAccess::swj_pins`, the bits of CMSIS-DAP `DAP_SWJ_Pins`).
const NRESET: u32 = 1 << 7;
/// The SWDIO bit of `swj_pins`.
const SWDIO_BIT: u32 = 1 << 1;
/// How long `target_reset` holds NRST low: the 100 ms probe-rs waits after a deassert it can't read back.
pub(super) const RESET_PULSE: Duration = Duration::from_millis(100);

/// An SWJ sequence longer than its 64 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("an SWJ sequence of {0} bits is longer than the 64 bits it carries")]
struct SequenceTooLong(u8);

impl ProbeError for SequenceTooLong {}

impl<T: Transport + Send + Debug + 'static> DebugProbe for SwdProbe<T> {
    fn get_name(&self) -> &'static str {
        "fw-host SWD"
    }

    fn speed_khz(&self) -> u32 {
        self.divider.khz()
    }

    fn set_speed(&mut self, speed_khz: u32) -> Result<u32, DebugProbeError> {
        self.set_clock(speed_khz)
    }

    fn attach(&mut self) -> Result<(), DebugProbeError> {
        self.restart().map_err(probe_error)
    }

    fn detach(&mut self) -> Result<(), probe_rs::Error> {
        self.stop().map_err(probe_rs::Error::from)
    }

    fn target_reset(&mut self) -> Result<(), DebugProbeError> {
        self.target_reset_assert()?;
        std::thread::sleep(RESET_PULSE);
        self.target_reset_deassert()
    }

    fn target_reset_assert(&mut self) -> Result<(), DebugProbeError> {
        self.pins(Nrst::Asserted).map(drop).map_err(probe_error)
    }

    fn target_reset_deassert(&mut self) -> Result<(), DebugProbeError> {
        self.pins(Nrst::Released).map(drop).map_err(probe_error)
    }

    fn select_protocol(&mut self, protocol: WireProtocol) -> Result<(), DebugProbeError> {
        match protocol {
            WireProtocol::Swd => Ok(()),
            WireProtocol::Jtag => Err(DebugProbeError::UnsupportedProtocol(protocol)),
        }
    }

    fn active_protocol(&self) -> Option<WireProtocol> {
        Some(WireProtocol::Swd)
    }

    fn has_arm_interface(&self) -> bool {
        true
    }

    fn try_get_arm_debug_interface<'probe>(
        self: Box<Self>,
        sequence: Arc<dyn ArmDebugSequence>,
    ) -> Result<Box<dyn ArmDebugInterface + 'probe>, (Box<dyn DebugProbe>, ArmError)> {
        Ok(ArmCommunicationInterface::create(self, sequence, false))
    }

    fn into_probe(self: Box<Self>) -> Box<dyn DebugProbe> {
        self
    }

    fn try_as_dap_probe(&mut self) -> Option<&mut dyn DapProbe> {
        Some(self)
    }
}

impl<T: Transport + Send + Debug + 'static> DapProbe for SwdProbe<T> {}

impl<T: Transport + Send + Debug + 'static> RawDapAccess for SwdProbe<T> {
    fn raw_read_register(&mut self, address: RegisterAddress) -> Result<u32, ArmError> {
        let mut value = [0];
        self.read_block(address, &mut value)?;
        Ok(value[0])
    }

    fn raw_read_block(
        &mut self,
        address: RegisterAddress,
        values: &mut [u32],
    ) -> Result<(), ArmError> {
        self.read_block(address, values)
    }

    fn raw_write_register(&mut self, address: RegisterAddress, value: u32) -> Result<(), ArmError> {
        self.queue_writes(address, &[value]);
        Ok(())
    }

    fn raw_write_block(
        &mut self,
        address: RegisterAddress,
        values: &[u32],
    ) -> Result<(), ArmError> {
        self.queue_writes(address, values);
        Ok(())
    }

    fn raw_flush(&mut self) -> Result<(), ArmError> {
        self.flush()
    }

    fn jtag_sequence(&mut self, _cycles: u8, _tms: bool, _tdi: u64) -> Result<(), DebugProbeError> {
        Err(DebugProbeError::NotImplemented {
            function_name: "jtag_sequence",
        })
    }

    fn swj_sequence(&mut self, bit_len: u8, bits: u64) -> Result<(), DebugProbeError> {
        match (bit_len, SequenceLen::try_from(bit_len)) {
            (0, _) => Ok(()),
            (_, Ok(len)) => self.sequence(len, bits).map_err(probe_error),
            (_, Err(OutOfRange)) => Err(SequenceTooLong(bit_len).into()),
        }
    }

    /// Supports only `pin_select` nRESET: NRST asserted for nRESET 0 in `pin_out`, released for 1. Answers SWDIO's
    /// and NRST's levels in their bits, every other bit 0.
    fn swj_pins(
        &mut self,
        pin_out: u32,
        pin_select: u32,
        _pin_wait: u32,
    ) -> Result<u32, DebugProbeError> {
        if pin_select != NRESET {
            return Err(DebugProbeError::NotImplemented {
                function_name: "swj_pins with another pin than nRESET",
            });
        }
        let nrst = if pin_out & NRESET == 0 {
            Nrst::Asserted
        } else {
            Nrst::Released
        };
        let (swdio, nrst) = levels(self.pins(nrst).map_err(probe_error)?);
        Ok((u32::from(swdio) * SWDIO_BIT) | (u32::from(nrst) * NRESET))
    }

    fn into_probe(self: Box<Self>) -> Box<dyn DebugProbe> {
        self
    }

    fn core_status_notification(&mut self, _state: CoreStatus) -> Result<(), DebugProbeError> {
        Ok(())
    }
}

//! Debug probes (specs/architecture/debug.md): a probe is a machine component that
//! is plugged in explicitly and has only what a real probe has, bus access through the debug access port
//! ([`DebugAccess`]). It controls the core through the architecture's debug registers (Arm: the Debug Control
//! Block), as `OpenOCD` or `pyOCD` do. The machine calls [`Probe::on_event`] for the [`DebugEvent`]s and acts on
//! the returned [`ProbeAction`].

use std::any::Any;

use crate::{Addr, Instant};

/// A guest memory or register access through the debug access port that nothing answered or the target
/// refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("guest memory fault at {:#010x}", addr.get())]
pub struct MemFault {
    /// The faulting address.
    pub addr: Addr,
}

/// Why the machine calls a probe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DebugEvent<'a> {
    /// The probe was connected (at machine start, and again after a snapshot restore); a real probe enables
    /// halting debug now (Arm: `DHCSR.C_DEBUGEN`).
    Attached,
    /// The core entered Debug state (instead of polling it); the reason is in the debug registers (Arm:
    /// `DFSR`).
    Halted,
    /// The wakeup this probe scheduled ([`DebugAccess::wake_at`]) is due.
    Wake,
    /// A logged host request addressed to this probe (e.g. a GDB packet), in the order of the host-input log.
    HostRequest(&'a [u8]),
}

/// What a probe sees of the machine during one [`Probe::on_event`] call: bus accesses through the debug
/// access port at the current time, with their side effects (Arm: AHB-AP), and a wakeup request.
pub trait DebugAccess {
    /// Reads `buf.len()` bytes at `a`.
    ///
    /// # Errors
    /// [`MemFault`] at the first address nothing answers or the target refuses.
    fn read(&mut self, a: Addr, buf: &mut [u8]) -> Result<(), MemFault>;

    /// Writes `data` at `a`.
    ///
    /// # Errors
    /// [`MemFault`] at the first address nothing answers or the target refuses.
    fn write(&mut self, a: Addr, data: &[u8]) -> Result<(), MemFault>;

    /// The current simulated time.
    fn now(&self) -> Instant;

    /// Asks for a [`DebugEvent::Wake`] at `t` (replacing an earlier request of the probe).
    fn wake_at(&mut self, t: Instant);

    /// Reads the little-endian word at `a`.
    ///
    /// # Errors
    /// [`MemFault`] as for [`DebugAccess::read`].
    fn read_word(&mut self, a: u32) -> Result<u32, MemFault> {
        let mut b = [0; 4];
        self.read(Addr::new(a), &mut b)?;
        Ok(u32::from_le_bytes(b))
    }

    /// Writes the little-endian word `v` at `a`.
    ///
    /// # Errors
    /// [`MemFault`] as for [`DebugAccess::write`].
    fn write_word(&mut self, a: u32, v: u32) -> Result<(), MemFault> {
        self.write(Addr::new(a), &v.to_le_bytes())
    }

    /// Core register `regsel` (Arm: `DCRSR.REGSEL`) through `DCRSR` and `DCRDR` [DDI0553 rB.z §D1.2.34
    /// p.1513-1514]; the core completes the transfer at the `DCRSR` write, so it needs Debug state.
    ///
    /// # Errors
    /// [`MemFault`] as for [`DebugAccess::write`].
    fn read_core_register(&mut self, regsel: u32) -> Result<u32, MemFault> {
        self.write_word(DCRSR, regsel)?;
        self.read_word(DCRDR)
    }

    /// Writes `v` to core register `regsel` through `DCRDR` and `DCRSR` (`REGWnR` set).
    ///
    /// # Errors
    /// [`MemFault`] as for [`DebugAccess::write`].
    fn write_core_register(&mut self, regsel: u32, v: u32) -> Result<(), MemFault> {
        self.write_word(DCRDR, v)?;
        self.write_word(DCRSR, DCRSR_REGWNR | regsel)
    }
}

/// `DCRSR`, the core register selector of the Debug Control Block [DDI0553 rB.z §D1.2.34 p.1513].
const DCRSR: u32 = 0xE000_EDF4;
/// `DCRDR`, its data register [DDI0553 rB.z §D1.2.34 p.1514].
const DCRDR: u32 = 0xE000_EDF8;
/// `DCRSR.REGWnR`: write `DCRDR` to the register.
const DCRSR_REGWNR: u32 = 1 << 16;

/// What the machine does after a probe handled an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProbeAction {
    /// The probe handled the event; the machine continues.
    Continue,
    /// The probe does not handle the event: `Attached` and `Halted` go to the next probe.
    Pass,
    /// End the run with this exit code (e.g. semihosting `SYS_EXIT`).
    Exit(i32),
}

/// A debug probe: called by the machine with [`DebugEvent`]s.
///
/// It acts through [`DebugAccess`] and its return
/// value only. Effects of its accesses happen at once; the machine applies the [`ProbeAction`] after the
/// call returns. `Any` lets the owner of a machine reach its probe again (e.g. to read a captured console).
pub trait Probe: Send + Any {
    /// Handles `ev` with access `t` to the machine.
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mem_faults_name_their_address() {
        let fault = MemFault {
            addr: Addr::new(0x108),
        };
        assert_eq!(fault.to_string(), "guest memory fault at 0x00000108");
        assert_ne!(DebugEvent::Attached, DebugEvent::HostRequest(b"g"));
        assert_ne!(ProbeAction::Exit(0), ProbeAction::Pass);
    }

    /// A byte-addressed memory; a core behind `DCRSR` / `DCRDR` is not modeled: the log shows the word accesses.
    #[derive(Default)]
    struct Mem {
        bytes: std::collections::BTreeMap<u32, u8>,
        writes: Vec<(u32, u32)>,
    }

    impl DebugAccess for Mem {
        fn read(&mut self, a: Addr, buf: &mut [u8]) -> Result<(), MemFault> {
            for (i, b) in buf.iter_mut().enumerate() {
                *b = self
                    .bytes
                    .get(&(a.get() + u32::try_from(i).unwrap()))
                    .copied()
                    .unwrap_or(0);
            }
            Ok(())
        }

        fn write(&mut self, a: Addr, data: &[u8]) -> Result<(), MemFault> {
            self.writes
                .push((a.get(), u32::from_le_bytes(data.try_into().unwrap())));
            for (i, b) in data.iter().enumerate() {
                self.bytes.insert(a.get() + u32::try_from(i).unwrap(), *b);
            }
            Ok(())
        }

        fn now(&self) -> Instant {
            Instant::ZERO
        }

        fn wake_at(&mut self, _: Instant) {}
    }

    #[test]
    fn the_test_memory_has_no_clock_and_ignores_wakes() {
        let mut m = Mem::default();
        m.wake_at(Instant::ZERO);
        assert_eq!(m.now(), Instant::ZERO);
    }

    #[test]
    fn words_are_little_endian() {
        let mut m = Mem::default();
        m.write_word(0x2000_0000, 0x1122_3344).unwrap();
        assert_eq!(m.bytes[&0x2000_0000], 0x44);
        assert_eq!(m.read_word(0x2000_0000), Ok(0x1122_3344));
    }

    #[test]
    fn a_core_register_read_selects_then_reads_the_data_register() {
        let mut m = Mem::default();
        m.write_word(DCRDR, 0xCAFE).unwrap();
        m.writes.clear();
        assert_eq!(m.read_core_register(7), Ok(0xCAFE));
        assert_eq!(m.writes, [(DCRSR, 7)]);
    }

    #[test]
    fn a_core_register_write_fills_the_data_register_then_selects_with_regwnr() {
        let mut m = Mem::default();
        m.write_core_register(3, 0xBEEF).unwrap();
        assert_eq!(m.writes, [(DCRDR, 0xBEEF), (DCRSR, 1 << 16 | 3)]);
    }
}

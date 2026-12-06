//! The probe-rs adapter of fw-host's `Target` port on the `NUCLEO-U575ZI-Q`'s `STLINK-V3E` (USB 0483:374e): memory and
//! registers as words over probe-rs's memory interface of core 0; it never flashes, resets, or steps through probe-rs.

use fw_host::hardware_test::swd::Target;
use probe_rs::probe::list::Lister;
use probe_rs::{MemoryInterface, Permissions, Session};
use std::path::Path;
use std::time::Duration;

/// probe-rs's built-in target of the `NUCLEO-U575ZI-Q`.
const CHIP: &str = "STM32U575ZITxQ";
/// The SWD clock asked of the `STLINK-V3E`, kHz: the core's clock never goes below the reset clock, at which it works.
const SWD_KHZ: u32 = 24_000;

/// A failure of probe-rs.
type Failed = Box<dyn std::error::Error + Send + Sync>;

/// One probe-rs session on the `STLINK-V3E`.
#[derive(Debug)]
pub(crate) struct Stlink {
    session: Session,
    khz: u32,
}

impl Stlink {
    /// Opens the `STLINK-V3E` and attaches to the `STM32U575` without a reset.
    pub(crate) fn open() -> Result<Self, Failed> {
        let info = Lister::new()
            .list_all()
            .into_iter()
            .find(|p| p.vendor_id == 0x0483 && p.product_id == 0x374E)
            .ok_or("no STLINK-V3E (0483:374e)")?;
        let mut probe = info.open()?;
        let khz = probe.set_speed(SWD_KHZ)?;
        let session = probe.attach(CHIP, Permissions::default())?;
        Ok(Self { session, khz })
    }
}

/// What the oracle never asks of the port.
fn never(what: &str) -> Failed {
    format!("vectors-oracle never {what} through probe-rs").into()
}

impl Target for Stlink {
    type Error = Failed;

    fn khz(&self) -> u32 {
        self.khz
    }

    fn dpidr(&mut self) -> Result<u32, Failed> {
        Err(never("reads the DPIDR"))
    }

    fn flash_elf(&mut self, _: &Path) -> Result<(), Failed> {
        Err(never("flashes"))
    }

    fn flash_data(&mut self, _: u32, _: &[u8]) -> Result<Duration, Failed> {
        Err(never("flashes"))
    }

    fn reset(&mut self) -> Result<(), Failed> {
        Err(never("resets"))
    }

    fn run(&mut self) -> Result<(), Failed> {
        Err(never("runs the core"))
    }

    fn halt(&mut self) -> Result<(), Failed> {
        Err(never("halts the core"))
    }

    fn step(&mut self) -> Result<(), Failed> {
        Err(never("steps the core"))
    }

    fn pc(&mut self) -> Result<u32, Failed> {
        Err(never("reads the pc"))
    }

    fn read_u32(&mut self, address: u32) -> Result<u32, Failed> {
        Ok(self.session.core(0)?.read_word_32(u64::from(address))?)
    }

    fn write(&mut self, address: u32, data: &[u8]) -> Result<(), Failed> {
        let mut core = self.session.core(0)?;
        if address.is_multiple_of(4) && data.len().is_multiple_of(4) {
            let words: Vec<u32> = data
                .chunks(4)
                .map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect();
            core.write_32(u64::from(address), &words)?;
        } else {
            core.write_8(u64::from(address), data)?;
        }
        Ok(core.flush()?)
    }

    fn read(&mut self, address: u32, data: &mut [u8]) -> Result<(), Failed> {
        let mut core = self.session.core(0)?;
        if address.is_multiple_of(4) && data.len().is_multiple_of(4) {
            let mut words = vec![0u32; data.len() / 4];
            core.read_32(u64::from(address), &mut words)?;
            for (c, w) in data.chunks_mut(4).zip(words) {
                c.copy_from_slice(&w.to_le_bytes());
            }
            Ok(())
        } else {
            Ok(core.read_8(u64::from(address), data)?)
        }
    }
}

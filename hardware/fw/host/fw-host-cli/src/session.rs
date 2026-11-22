//! The probe-rs `Session` adapter of `fw-host`'s port `Debugger`: each attachment opens the module again, opens the
//! SWD driver on it, and attaches probe-rs to the STM32U575 of the NUCLEO-U575ZI-Q.

use crate::usb::Nusb;
use fw_host::hardware_test::swd::{Attach, Debugger, Target};
use fw_host::swd::{SwdProbe, SwdSettings};
use probe_rs::flashing::{DownloadOptions, ElfLoader, ElfOptions};
use probe_rs::{MemoryInterface, Permissions, Session};
use std::error::Error;
use std::fs::File;
use std::path::Path;
use std::time::Duration;

/// The target of probe-rs's built-in registry: the NUCLEO-U575ZI-Q's STM32U575ZIT6Q.
const CHIP: &str = "STM32U575ZITxQ";
/// How long a halt may take.
const HALT_TIMEOUT: Duration = Duration::from_millis(500);

/// A failure of the driver, of probe-rs, or of the image's file.
type Failed = Box<dyn Error + Send + Sync>;

/// The modules with the serial number `serial`, or the only module.
#[derive(Debug)]
pub(crate) struct Probes {
    /// The serial number that selects the module.
    pub(crate) serial: Option<String>,
}

/// One probe-rs session.
#[derive(Debug)]
pub(crate) struct Attached {
    /// The session.
    session: Session,
    /// The SWD clock the driver runs.
    khz: u32,
}

impl Debugger for Probes {
    type Error = Failed;
    type Target<'a> = Attached;

    fn attach(&mut self, khz: u32, attach: Attach) -> Result<Attached, Failed> {
        let transport = Nusb::open(self.serial.as_deref())?;
        let settings = SwdSettings {
            khz,
            ..SwdSettings::default()
        };
        let probe = SwdProbe::open(transport, settings)?;
        let khz = probe.speed_khz();
        let session = match attach {
            Attach::Normal => probe.attach(CHIP, Permissions::default()),
            Attach::UnderReset => probe.attach_under_reset(CHIP, Permissions::default()),
        }?;
        Ok(Attached { session, khz })
    }
}

impl Attached {
    /// Commits `loader` with verification.
    fn commit(&mut self, loader: &probe_rs::flashing::FlashLoader) -> Result<(), Failed> {
        let mut options = DownloadOptions::default();
        options.verify = true;
        loader.commit(&mut self.session, options)?;
        Ok(())
    }
}

impl Target for Attached {
    type Error = Failed;

    fn khz(&self) -> u32 {
        self.khz
    }

    fn dpidr(&mut self) -> Result<u32, Failed> {
        use probe_rs::architecture::arm::dp::{DPIDR, DpAddress, DpRegister};
        let interface = self.session.get_arm_interface()?;
        Ok(interface.read_raw_dp_register(DpAddress::Default, DPIDR::ADDRESS)?)
    }

    fn flash_elf(&mut self, elf: &Path) -> Result<(), Failed> {
        let mut loader = self.session.target().flash_loader();
        let mut file = File::open(elf)?;
        loader.load_image(
            &mut self.session,
            &mut file,
            ElfLoader(ElfOptions::default()),
            None,
        )?;
        self.commit(&loader)
    }

    #[expect(
        clippy::disallowed_types,
        reason = "the hardware test measures the flash load's wall-clock time; fw-host-cli is a host tool, not a model"
    )]
    fn flash_data(&mut self, address: u32, data: &[u8]) -> Result<Duration, Failed> {
        let start = std::time::Instant::now();
        let mut loader = self.session.target().flash_loader();
        loader.add_data(u64::from(address), data)?;
        self.commit(&loader)?;
        Ok(start.elapsed())
    }

    fn reset(&mut self) -> Result<(), Failed> {
        Ok(self.session.core(0)?.reset()?)
    }

    fn run(&mut self) -> Result<(), Failed> {
        Ok(self.session.core(0)?.run()?)
    }

    fn halt(&mut self) -> Result<(), Failed> {
        self.session.core(0)?.halt(HALT_TIMEOUT)?;
        Ok(())
    }

    fn step(&mut self) -> Result<(), Failed> {
        self.session.core(0)?.step()?;
        Ok(())
    }

    fn pc(&mut self) -> Result<u32, Failed> {
        let mut core = self.session.core(0)?;
        let pc = core.program_counter();
        Ok(core.read_core_reg(pc)?)
    }

    fn read_u32(&mut self, address: u32) -> Result<u32, Failed> {
        Ok(self.session.core(0)?.read_word_32(u64::from(address))?)
    }

    /// Writes through probe-rs's block write, in words where `address` and the length are aligned.
    fn write(&mut self, address: u32, data: &[u8]) -> Result<(), Failed> {
        let mut core = self.session.core(0)?;
        Ok(MemoryInterface::write(&mut core, u64::from(address), data)?)
    }

    /// Reads through probe-rs's block read, in words where `address` and the length are aligned.
    fn read(&mut self, address: u32, data: &mut [u8]) -> Result<(), Failed> {
        let mut core = self.session.core(0)?;
        Ok(MemoryInterface::read(&mut core, u64::from(address), data)?)
    }
}

//! The module's `Hardware` for `fw-core`'s bridge: I2C1 through embassy-rp's driver, the PIO, DMA, GPIO, and pad
//! registers through the PAC, and the arena and every DMA register write through [`dma`](super::dma).
//!
//! The I2C1 driver is built for each op on reborrowed peripherals and dropped at the op's end or its cancellation,
//! because embassy-rp's `set_config` doesn't recover I2C1 after a dropped transfer: building the driver resets I2C1
//! and configures it (embassy-rp 0.10.0 `i2c.rs` lines 393 to 408). A driver kept beside its peripherals would borrow
//! them from its own struct.
#![forbid(unsafe_code)]

use super::dma;
use crate::Irqs;
use embassy_rp::Peri;
use embassy_rp::i2c::{self, AbortReason, I2c};
use embassy_rp::pac;
use embassy_rp::pac::io::regs::GpioCtrl as FuncselReg;
use embassy_rp::pac::pads::regs::GpioCtrl as PadReg;
use embassy_rp::pac::pio::regs::{Ctrl, Gpiobase};
use embassy_rp::peripherals::{I2C1, PIN_2, PIN_3};
use fw_core::bridge::{
    BridgeChannel, ChannelConfig, Function, Hardware, I2cFailure, I2cSpeed, I2cTransfer,
    PadControl, ReadReg, WriteReg,
};
use fw_protocol::{Block, Channels, Pin, Sm};

/// The peripherals of the I2C bridge: I2C1 on GPIO 3 (SCL) and GPIO 2 (SDA).
pub(crate) struct I2cPeripherals {
    pub(crate) i2c1: Peri<'static, I2C1>,
    pub(crate) scl: Peri<'static, PIN_3>,
    pub(crate) sda: Peri<'static, PIN_2>,
}

/// The module's hardware as the bridge sees it.
pub(crate) struct ModuleHardware {
    /// The I2C bridge's peripherals, reborrowed by each driver.
    i2c: I2cPeripherals,
    /// The configuration of the last `i2c_configure`: its speed, internal pull-ups off (README "The I2C bridge").
    config: i2c::Config,
}

impl ModuleHardware {
    /// The hardware with the I2C bridge's peripherals `i2c`; I2C1 runs once the bridge configures it.
    pub(crate) fn new(i2c: I2cPeripherals) -> Self {
        let mut config = i2c::Config::default();
        config.sda_pullup = false;
        config.scl_pullup = false;
        Self { i2c, config }
    }

    /// A driver of I2C1 at the configured speed, which resets I2C1 and configures it.
    fn driver(&mut self) -> I2c<'_, I2C1, i2c::Async> {
        let I2cPeripherals { i2c1, scl, sda } = &mut self.i2c;
        I2c::new_async(
            i2c1.reborrow(),
            scl.reborrow(),
            sda.reborrow(),
            Irqs,
            self.config,
        )
    }
}

/// The bridge's class of the I2C driver's error. The match has no wildcard, so a new variant fails the build.
fn failure(error: i2c::Error) -> I2cFailure {
    match error {
        i2c::Error::Abort(AbortReason::NoAcknowledge) => I2cFailure::AddressNack,
        i2c::Error::Abort(AbortReason::ArbitrationLoss) => I2cFailure::ArbitrationLoss,
        i2c::Error::Abort(AbortReason::Other(source)) => I2cFailure::Abort { source },
        // The variants the bridge never gets.
        #[expect(
            deprecated,
            reason = "the match names `AddressReserved` too, so that a new variant fails the build"
        )]
        // Only the target driver builds it (embassy-rp 0.10.0 `i2c_slave.rs` line 396).
        i2c::Error::Abort(AbortReason::TxNotEmpty(_))
        // The bridge's read lengths are nonzero (`Len`).
        | i2c::Error::InvalidReadBufferLength
        // The bridge's writes have at least one byte (`Bytes`).
        | i2c::Error::InvalidWriteBufferLength
        // An `I2cAddr` is at most 0x7F.
        | i2c::Error::AddressOutOfRange(_)
        // Deprecated, and never produced by embassy-rp 0.10.0 (`i2c.rs` line 45).
        | i2c::Error::AddressReserved(_) => I2cFailure::Refused,
    }
}

/// The registers of `block`.
const fn pio(block: Block) -> pac::pio::Pio {
    match block {
        Block::Pio0 => pac::PIO0,
        Block::Pio1 => pac::PIO1,
        Block::Pio2 => pac::PIO2,
    }
}

/// The registers of the state machine `sm` of `block`.
fn state_machine(block: Block, sm: Sm) -> pac::pio::StateMachine {
    pio(block).sm(usize::from(sm.get()))
}

/// The registers of the bridge channel `ch`.
fn channel(ch: BridgeChannel) -> pac::dma::Channel {
    pac::DMA.ch(usize::from(ch.get()))
}

impl Hardware for ModuleHardware {
    async fn i2c(&mut self, transfer: I2cTransfer<'_>) -> Result<(), I2cFailure> {
        let mut driver = self.driver();
        let result = match transfer {
            I2cTransfer::Write { addr, bytes } => {
                let bytes = bytes.get().iter().copied();
                driver.write_async(addr.get(), bytes).await
            }
            I2cTransfer::Read { addr, buf } => driver.read_async(addr.get(), buf).await,
            I2cTransfer::WriteRead { addr, bytes, buf } => {
                let bytes = bytes.get().iter().copied();
                driver.write_read_async(addr.get(), bytes, buf).await
            }
        };
        result.map_err(failure)
    }

    fn i2c_configure(&mut self, speed: I2cSpeed) {
        self.config.frequency = speed.get().get();
        // Built and dropped: I2C1 is reset and configured, enabled, with no command queued.
        let _ = self.driver();
    }

    fn copy_in(&mut self, offset: u32, bytes: &[u8]) {
        dma::copy_in(offset, bytes);
    }

    fn copy_out(&mut self, offset: u32, out: &mut [u8]) {
        dma::copy_out(offset, out);
    }

    fn read(&mut self, reg: ReadReg) -> u32 {
        match reg {
            ReadReg::DmaCtrl(ch) => channel(ch).ctrl_trig().read().0,
            ReadReg::DmaTransCount(ch) => channel(ch).trans_count().read().0,
            ReadReg::DmaChanAbort => pac::DMA.chan_abort().read().0,
            ReadReg::PioCtrl(block) => pio(block).ctrl().read().0,
            ReadReg::PioFdebug(block) => pio(block).fdebug().read().0,
            ReadReg::PioFlevel(block) => pio(block).flevel().read().0,
            ReadReg::PioIrq(block) => pio(block).irq().read().0,
            ReadReg::PioSmAddr(block, sm) => state_machine(block, sm).addr().read().0,
            ReadReg::PioSmExecCtrl(block, sm) => state_machine(block, sm).execctrl().read().0,
        }
    }

    fn write(&mut self, reg: WriteReg, value: u32) {
        match reg {
            WriteReg::DmaCtrl(ch) => dma::write_ctrl(ch, value),
            WriteReg::DmaTimer(timer) => dma::write_timer(timer, value),
            WriteReg::DmaChanAbort => dma::write_abort(value),
            WriteReg::PioCtrl(block) => pio(block).ctrl().write_value(Ctrl(value)),
            WriteReg::PioGpioBase(block) => pio(block).gpiobase().write_value(Gpiobase(value)),
        }
    }

    fn dma_configure(&mut self, ch: BridgeChannel, config: &ChannelConfig) {
        dma::configure(ch, config);
    }

    fn dma_trigger(&mut self, channels: Channels) {
        dma::trigger(channels);
    }

    fn pad(&mut self, pin: Pin, pad: PadControl) {
        pac::PADS_BANK0
            .gpio(usize::from(pin.get()))
            .write_value(PadReg(pad.bits()));
    }

    fn funcsel(&mut self, pin: Pin, function: Function) {
        pac::IO_BANK0
            .gpio(usize::from(pin.get()))
            .ctrl()
            .write_value(FuncselReg(u32::from(function.bits())));
    }
}

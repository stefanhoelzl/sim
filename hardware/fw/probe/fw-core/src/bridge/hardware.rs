//! The hardware port of the bridge: [`Hardware`] and the typed values that cross it. `fw` implements it with
//! embassy-rp's I2C driver, the PAC, and its DMA module; the unit tests implement it with a fake that records every
//! call.

use crate::bridge::regs;
use crate::clocks::PERI_CLOCK;
use fw_protocol::{
    Block, Bytes, Channel, Channels, Count, Drive, Hz, I2cAddr, Input, OutOfRange, Pin, Pull,
    Schmitt, Slew, Sm, Timer,
};

/// What the bridge needs from the module's hardware. Every method but [`Hardware::i2c`] returns at once.
pub trait Hardware {
    /// Runs `transfer` on I2C1 at the speed of the last [`Hardware::i2c_configure`].
    ///
    /// The bridge drops the future when its timeout passes first or when `fw` cancels the request; the bridge then
    /// calls [`Hardware::i2c_configure`] before the next I2C op.
    ///
    /// # Errors
    ///
    /// [`I2cFailure`] when I2C1 or its driver ends the transfer early.
    fn i2c(&mut self, transfer: I2cTransfer<'_>) -> impl Future<Output = Result<(), I2cFailure>>;

    /// Resets I2C1 and configures it at `speed`, with the internal pull-ups of GPIO 2 and 3 off, and keeps `speed` for
    /// later transfers; I2C1 is left enabled, with no command queued and both lines released.
    fn i2c_configure(&mut self, speed: I2cSpeed);

    /// Copies `bytes` into the arena at `offset`. The bridge calls it only while no bridge channel runs, and only
    /// within the arena.
    fn copy_in(&mut self, offset: u32, bytes: &[u8]);

    /// Copies the arena at `offset` into `out`, on the same terms as [`Hardware::copy_in`].
    fn copy_out(&mut self, offset: u32, out: &mut [u8]);

    /// Reads the register `reg`.
    fn read(&mut self, reg: ReadReg) -> u32;

    /// Writes `value` to the register `reg`.
    fn write(&mut self, reg: WriteReg, value: u32);

    /// Programs the bridge channel `ch` without starting it: `READ_ADDR`, `WRITE_ADDR`, and `TRANS_COUNT`, then
    /// `CTRL` through its alias `AL1_CTRL`, none of them a trigger register (RP2350 Datasheet r8 §12.6.10, Table 1255).
    fn dma_configure(&mut self, ch: BridgeChannel, config: &ChannelConfig);

    /// Starts the bridge channels `channels` with one write of `MULTI_CHAN_TRIGGER`, with compiler fences around it, so
    /// the arena's copies stay before the start.
    fn dma_trigger(&mut self, channels: Channels);

    /// Writes the pad control register of `pin`, with its output disable bit `OD` 0.
    fn pad(&mut self, pin: Pin, pad: PadControl);

    /// Writes `GPIO_CTRL` of `pin`: its function `FUNCSEL`, every override 0 (normal).
    fn funcsel(&mut self, pin: Pin, function: Function);
}

/// One I2C transfer of the bridge, with nonzero lengths.
#[derive(Debug, PartialEq, Eq)]
pub enum I2cTransfer<'a> {
    /// Writes `bytes` to `addr`.
    Write {
        /// The target.
        addr: I2cAddr,
        /// The bytes.
        bytes: Bytes<'a>,
    },
    /// Reads `buf.len()` bytes from `addr` into `buf`.
    Read {
        /// The target.
        addr: I2cAddr,
        /// Where the bytes go, at least one.
        buf: &'a mut [u8],
    },
    /// Writes `bytes` to `addr`, then reads `buf.len()` bytes into `buf` after a repeated start.
    WriteRead {
        /// The target.
        addr: I2cAddr,
        /// The bytes to write.
        bytes: Bytes<'a>,
        /// Where the bytes read go, at least one.
        buf: &'a mut [u8],
    },
}

impl I2cTransfer<'_> {
    /// The bytes on the bus: each address byte and each data byte.
    pub(crate) fn bus_bytes(&self) -> usize {
        match self {
            Self::Write { bytes, .. } => 1 + bytes.get().len(),
            Self::Read { buf, .. } => 1 + buf.len(),
            Self::WriteRead { bytes, buf, .. } => 2 + bytes.get().len() + buf.len(),
        }
    }
}

/// Why I2C1 or its driver ended a transfer early, as `fw` classifies the driver's error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum I2cFailure {
    /// The target didn't acknowledge its address.
    AddressNack,
    /// I2C1 lost the arbitration.
    ArbitrationLoss,
    /// I2C1 aborted the transfer for another reason, with its `IC_TX_ABRT_SOURCE` bits.
    Abort {
        /// The `IC_TX_ABRT_SOURCE` register.
        source: u32,
    },
    /// The driver refused the transfer without using the bus.
    Refused,
}

/// An I2C bus speed that embassy-rp 0.10.0's I2C driver accepts at the peripheral clock `clk_peri`, 144 MHz.
///
/// ```
/// use fw_core::bridge::I2cSpeed;
/// use fw_protocol::Hz;
///
/// assert_eq!(Hz::from(I2cSpeed::DEFAULT), Hz::new(100_000));
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct I2cSpeed(Hz);

impl I2cSpeed {
    /// 100 kHz, the speed of I2C1 until the first `I2cConfig` and after `StopAll`; embassy-rp's default (`i2c.rs`
    /// line 81). A unit test checks that the driver accepts it.
    pub const DEFAULT: Self = Self(Hz::new(100_000));

    /// The speed.
    #[must_use]
    pub const fn get(self) -> Hz {
        self.0
    }
}

impl TryFrom<Hz> for I2cSpeed {
    type Error = OutOfRange;

    /// The speed `speed`, if the I2C driver accepts it at `clk_peri`.
    fn try_from(speed: Hz) -> Result<Self, OutOfRange> {
        if regs::i2c_accepts(PERI_CLOCK.get(), speed.get()) {
            Ok(Self(speed))
        } else {
            Err(OutOfRange)
        }
    }
}

impl From<I2cSpeed> for Hz {
    fn from(speed: I2cSpeed) -> Self {
        speed.get()
    }
}

/// A DMA channel that the bridge owns, 0 to 7, which `SessionStart` lists (README "Concepts", bridge channel).
///
/// ```
/// use fw_core::bridge::BridgeChannel;
/// use fw_protocol::Channel;
///
/// assert_eq!(BridgeChannel::try_from(Channel::try_from(7)?).map(BridgeChannel::get), Ok(7));
/// assert!(BridgeChannel::try_from(Channel::try_from(8)?).is_err());
/// # Ok::<(), fw_protocol::OutOfRange>(())
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct BridgeChannel(Channel);

/// The number of bridge channels.
pub(crate) const BRIDGE_CHANNELS: u8 = 8;

impl BridgeChannel {
    /// The channel's number, 0 to 7.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0.get()
    }

    /// The bridge channels, in ascending order.
    pub(crate) fn all() -> impl Iterator<Item = Self> {
        Channels::from(BRIDGE_MASK).iter().map(Self)
    }

    /// The protocol's channel.
    pub(crate) const fn channel(self) -> Channel {
        self.0
    }

    /// The channel's index into a table of the bridge channels.
    pub(crate) fn index(self) -> usize {
        usize::from(self.get())
    }
}

/// The bits of the bridge channels in a channel set.
pub(crate) const BRIDGE_MASK: u16 = (1 << BRIDGE_CHANNELS) - 1;

impl TryFrom<Channel> for BridgeChannel {
    type Error = OutOfRange;

    fn try_from(channel: Channel) -> Result<Self, OutOfRange> {
        if channel.get() < BRIDGE_CHANNELS {
            Ok(Self(channel))
        } else {
            Err(OutOfRange)
        }
    }
}

impl From<BridgeChannel> for Channel {
    fn from(channel: BridgeChannel) -> Self {
        channel.channel()
    }
}

/// A register the bridge reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadReg {
    /// The channel's `CHx_CTRL_TRIG`, read without a trigger.
    DmaCtrl(BridgeChannel),
    /// The channel's `CHx_TRANS_COUNT`.
    DmaTransCount(BridgeChannel),
    /// The DMA's `CHAN_ABORT`.
    DmaChanAbort,
    /// The block's `CTRL`.
    PioCtrl(Block),
    /// The block's `FDEBUG`.
    PioFdebug(Block),
    /// The block's `FLEVEL`.
    PioFlevel(Block),
    /// The block's `IRQ`.
    PioIrq(Block),
    /// The state machine's `SMx_ADDR`.
    PioSmAddr(Block, Sm),
    /// The state machine's `SMx_EXECCTRL`.
    PioSmExecCtrl(Block, Sm),
}

/// A register the bridge writes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteReg {
    /// The channel's `CHx_AL1_CTRL`, which isn't a trigger register.
    DmaCtrl(BridgeChannel),
    /// The DMA pacing timer's `TIMERn`.
    DmaTimer(Timer),
    /// The DMA's `CHAN_ABORT`.
    DmaChanAbort,
    /// The block's `CTRL`.
    PioCtrl(Block),
    /// The block's `GPIOBASE`.
    PioGpioBase(Block),
}

/// Where a channel reads or writes: an offset into the arena, which only `fw` turns into an address, or a bus address.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Address {
    /// The arena at this byte offset.
    Arena(u32),
    /// This bus address.
    Bus(u32),
}

/// The programming of one bridge channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelConfig {
    /// `READ_ADDR`.
    pub read: Address,
    /// `WRITE_ADDR`.
    pub write: Address,
    /// `TRANS_COUNT`, whose `MODE` bits stay 0.
    pub count: Count,
    /// `CTRL`, with `EN` set and both error flags written 1, so they clear.
    pub ctrl: u32,
}

/// The pad's isolation latch (`ISO`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Isolation {
    /// The pad follows its function.
    Off,
    /// The pad holds its state.
    On,
}

/// The fields of a pad control register (RP2350 Datasheet r8 §9.11.3, `PADS_BANK0: GPIO0`, Table 885, p. 705).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PadControl {
    /// `PUE` and `PDE`.
    pub pull: Pull,
    /// `DRIVE`.
    pub drive: Drive,
    /// `SLEWFAST`.
    pub slew: Slew,
    /// `SCHMITT`.
    pub schmitt: Schmitt,
    /// `IE`.
    pub input: Input,
    /// `ISO`.
    pub isolation: Isolation,
}

impl PadControl {
    /// The register's value, with `OD` 0.
    ///
    /// ```
    /// use fw_core::bridge::{Isolation, PadControl};
    /// use fw_protocol::{Drive, Input, Pull, Schmitt, Slew};
    ///
    /// let pad = PadControl {
    ///     pull: Pull::Up,
    ///     drive: Drive::Ma4,
    ///     slew: Slew::Slow,
    ///     schmitt: Schmitt::On,
    ///     input: Input::On,
    ///     isolation: Isolation::Off,
    /// };
    /// assert_eq!(pad.bits(), 0x05A, "IE, 4 mA, pull-up, Schmitt");
    /// ```
    #[must_use]
    pub const fn bits(self) -> u32 {
        regs::pad_bits(self)
    }
}

/// The boot pad state of every GPIO but the fixed pins, at boot and after `StopAll` (README "Pins").
///
/// Input on, pulls off, isolation on, 4 mA, slow slew, and the Schmitt trigger of the pad's reset value (`SCHMITT` 1,
/// Table 885).
pub(crate) const BOOT_PAD: PadControl = PadControl {
    pull: Pull::None,
    drive: Drive::Ma4,
    slew: Slew::Slow,
    schmitt: Schmitt::On,
    input: Input::On,
    isolation: Isolation::On,
};

/// The start of a pad that `PinAssign` gives a block: the boot pad state with its isolation off (README "Pins").
pub(crate) const ASSIGNED_PAD: PadControl = PadControl {
    isolation: Isolation::Off,
    ..BOOT_PAD
};

/// The function of a GPIO (`FUNCSEL`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Function {
    /// No function: `NULL`.
    Null,
    /// A PIO block.
    Pio(Block),
}

impl Function {
    /// The `FUNCSEL` value (RP2350 Datasheet r8 §9.11.1, `IO_BANK0: GPIO0_CTRL`, Table 683, p. 554).
    ///
    /// ```
    /// use fw_core::bridge::Function;
    /// use fw_protocol::Block;
    ///
    /// assert_eq!((Function::Null.bits(), Function::Pio(Block::Pio2).bits()), (31, 8));
    /// ```
    #[must_use]
    pub const fn bits(self) -> u8 {
        regs::funcsel(self)
    }
}

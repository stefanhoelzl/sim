//! The pins of the PIO bridge (README "Pins" and "The PIO bridge"): which block holds each pin, the fixed pins, each
//! block's GPIOBASE, and the pad and function writes of `PinAssign`, `PinRelease`, `PadConfig`, and `StopAll`.
//!
//! The pins a block holds are the one source of its GPIOBASE: 16 when any of them is GPIO 32 or above, else 0. A block
//! sees a window of 32 GPIOs from its GPIOBASE, so its pins fit a window unless they include one below 16 and one of
//! 32 or above (RP2350 Datasheet r8 §11.7, `GPIOBASE`, Table 1070, p. 865).

use super::hardware::{ASSIGNED_PAD, BOOT_PAD, Function, Isolation, PadControl};
use super::{Answer, BLOCKS, Hardware, ReadReg, WriteReg, regs};
use fw_protocol::{Block, Drive, GpioBase, Input, OpResult, Pin, Pins, Pull, Schmitt, Slew};

/// The fixed pins: GPIO 2 (I2C1 SDA), GPIO 3 (I2C1 SCL), and GPIO 25 (the LED) (README "Concepts").
const FIXED: u64 = 1 << 2 | 1 << 3 | 1 << 25;
/// The GPIOs below 16, which the window from GPIO 16 doesn't reach.
const BELOW_16: u64 = (1 << 16) - 1;
/// The GPIOs from 32 on, which the window from GPIO 0 doesn't reach.
const FROM_32: u64 = !((1 << 32) - 1);

/// The pad fields of a `PadConfig`.
#[derive(Debug, Clone, Copy)]
pub(super) struct Fields {
    /// The pulls.
    pub(super) pull: Pull,
    /// The drive strength.
    pub(super) drive: Drive,
    /// The slew rate.
    pub(super) slew: Slew,
    /// The Schmitt trigger.
    pub(super) schmitt: Schmitt,
    /// The input buffer.
    pub(super) input: Input,
}

/// The GPIOBASE of a block that holds the pins `held`.
const fn base(held: u64) -> GpioBase {
    if held & FROM_32 == 0 {
        GpioBase::Gpio0
    } else {
        GpioBase::Gpio16
    }
}

/// The `GPIOBASE` register's value of `base`.
const fn base_bits(base: GpioBase) -> u32 {
    match base {
        GpioBase::Gpio0 => 0,
        GpioBase::Gpio16 => regs::GPIOBASE_16,
    }
}

/// The index of `block` into a table of the blocks.
const fn index(block: Block) -> usize {
    match block {
        Block::Pio0 => 0,
        Block::Pio1 => 1,
        Block::Pio2 => 2,
    }
}

/// Whether a state machine of `block` is enabled.
fn running(hw: &mut impl Hardware, block: Block) -> bool {
    hw.read(ReadReg::PioCtrl(block)) & regs::SM_ENABLE != 0
}

/// `FixedPin` if `pins` holds a fixed pin.
fn check_fixed(pins: u64) -> Result<(), OpResult<'static>> {
    if pins & FIXED == 0 {
        Ok(())
    } else {
        Err(OpResult::FixedPin)
    }
}

/// The pins each PIO block holds, as bit masks.
#[derive(Debug, Default)]
pub(super) struct PinOwners([u64; 3]);

impl PinOwners {
    /// `PinAssign`: gives `pins` to `block` and answers its GPIOBASE.
    pub(super) fn assign(&mut self, hw: &mut impl Hardware, pins: Pins, block: Block) -> Answer {
        let bits = u64::from(pins);
        check_fixed(bits)?;
        let others = self
            .0
            .iter()
            .enumerate()
            .filter(|&(b, _)| b != index(block));
        if others.fold(0, |all, (_, held)| all | held) & bits != 0 {
            return Err(OpResult::PinTaken);
        }
        let held = self.0[index(block)] | bits;
        if held & BELOW_16 != 0 && held & FROM_32 != 0 {
            return Err(OpResult::WindowConflict);
        }
        self.check_base(hw, block, held)?;
        self.hold(hw, block, held);
        for pin in pins.iter() {
            hw.funcsel(pin, Function::Pio(block));
            hw.pad(pin, ASSIGNED_PAD);
        }
        Ok(OpResult::GpioBase(base(held)))
    }

    /// `PinRelease`: returns `pins` to the boot pad state.
    pub(super) fn release(&mut self, hw: &mut impl Hardware, pins: Pins) -> Answer {
        let bits = u64::from(pins);
        check_fixed(bits)?;
        for block in BLOCKS {
            self.check_base(hw, block, self.0[index(block)] & !bits)?;
        }
        for block in BLOCKS {
            self.hold(hw, block, self.0[index(block)] & !bits);
        }
        for pin in pins.iter() {
            boot(hw, pin);
        }
        Ok(OpResult::Done)
    }

    /// `BlockRunning` if the pins `held` would change the GPIOBASE of `block` while one of its state machines is
    /// enabled.
    fn check_base(
        &self,
        hw: &mut impl Hardware,
        block: Block,
        held: u64,
    ) -> Result<(), OpResult<'static>> {
        if base(held) != base(self.0[index(block)]) && running(hw, block) {
            return Err(OpResult::BlockRunning);
        }
        Ok(())
    }

    /// Makes `held` the pins of `block`, after writing its GPIOBASE if that changes.
    fn hold(&mut self, hw: &mut impl Hardware, block: Block, held: u64) {
        let after = base(held);
        if after != base(self.0[index(block)]) {
            hw.write(WriteReg::PioGpioBase(block), base_bits(after));
        }
        self.0[index(block)] = held;
    }

    /// `PadConfig`: sets the pad fields of `pins`; a pin keeps its isolation, off while a block holds it, and an
    /// isolated pin latches the fields.
    pub(super) fn configure(&self, hw: &mut impl Hardware, pins: Pins, fields: Fields) -> Answer {
        check_fixed(u64::from(pins))?;
        let held = self.0.iter().fold(0, |all, held| all | held);
        for pin in pins.iter() {
            let pad = PadControl {
                pull: fields.pull,
                drive: fields.drive,
                slew: fields.slew,
                schmitt: fields.schmitt,
                input: fields.input,
                isolation: Isolation::Off,
            };
            if held >> pin.get() & 1 == 1 {
                hw.pad(pin, pad);
            } else {
                latch(hw, pin, pad);
            }
        }
        Ok(OpResult::Done)
    }

    /// `StopAll`'s part: no block holds a pin, every GPIOBASE is 0, and every pin but the fixed pins is in the boot
    /// pad state, whether a block held it or not.
    pub(super) fn release_all(&mut self, hw: &mut impl Hardware) {
        self.0 = [0; 3];
        for block in BLOCKS {
            hw.write(WriteReg::PioGpioBase(block), base_bits(GpioBase::Gpio0));
        }
        for pin in Pins::ALL.iter().filter(|pin| FIXED >> pin.get() & 1 == 0) {
            boot(hw, pin);
        }
    }
}

/// Returns `pin` to the boot pad state: no function first, so the pad drives nothing, then the pad, latched.
fn boot(hw: &mut impl Hardware, pin: Pin) {
    hw.funcsel(pin, Function::Null);
    latch(hw, pin, BOOT_PAD);
}

/// Writes the fields of `pad` to an isolated pad and isolates it again: with `ISO` off first, since an isolated pad
/// keeps the controls it latched and ignores new ones, then with `ISO` on, which latches them (RP2350 Datasheet r8
/// §9.7, p. 544).
fn latch(hw: &mut impl Hardware, pin: Pin, pad: PadControl) {
    hw.pad(
        pin,
        PadControl {
            isolation: Isolation::Off,
            ..pad
        },
    );
    hw.pad(
        pin,
        PadControl {
            isolation: Isolation::On,
            ..pad
        },
    );
}

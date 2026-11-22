//! Minimal device behavior behind the Unicorn MMIO hooks.
//!
//! Just enough for the benchmark firmware (bench/firmware/targets/unicorn): a GPIO port and a USART at their
//! STM32U585 addresses. Pure logic, no Unicorn types, so it is unit-tested directly.

/// GPIOA base (STM32U585, non-secure alias).
pub(crate) const GPIOA_BASE: u64 = 0x4202_0000;
/// USART1 base (STM32U585, non-secure alias).
pub(crate) const USART1_BASE: u64 = 0x4001_3800;
/// Size of each MMIO window.
pub(crate) const WINDOW: usize = 0x400;

const GPIO_ODR: u64 = 0x14;
const GPIO_BSRR: u64 = 0x18;
const GPIO_BRR: u64 = 0x28;
const USART_ISR: u64 = 0x1C;
const USART_TDR: u64 = 0x28;
/// USART ISR as seen by the firmware: TXE (bit 7) and TC (bit 6) always set, the transmitter never stalls.
pub(crate) const USART_ISR_IDLE: u32 = (1 << 7) | (1 << 6);

const REGS: usize = 256; // WINDOW / 4

/// Register files of the two modeled peripherals plus everything written to the USART transmitter.
#[derive(Debug, Clone)]
pub(crate) struct Devices {
    gpio: [u32; REGS],
    usart: [u32; REGS],
    /// Bytes written to USART TDR.
    pub uart_out: Vec<u8>,
}

impl Default for Devices {
    fn default() -> Self {
        Self {
            gpio: [0; REGS],
            usart: [0; REGS],
            uart_out: Vec::new(),
        }
    }
}

fn idx(offset: u64) -> usize {
    usize::try_from(offset / 4).map_or(REGS - 1, |i| i.min(REGS - 1))
}

impl Devices {
    /// GPIO read: the stored register value; BSRR and BRR are write-only and read as 0.
    #[must_use]
    pub(crate) fn gpio_read(&self, offset: u64) -> u32 {
        match offset {
            GPIO_BSRR | GPIO_BRR => 0,
            _ => self.gpio[idx(offset)],
        }
    }

    /// GPIO write: BSRR sets (bits 15:0) and then resets (bits 31:16) ODR bits, BRR resets; others store.
    pub(crate) fn gpio_write(&mut self, offset: u64, value: u32) {
        let odr = idx(GPIO_ODR);
        match offset {
            GPIO_BSRR => self.gpio[odr] = (self.gpio[odr] | (value & 0xFFFF)) & !(value >> 16),
            GPIO_BRR => self.gpio[odr] &= !(value & 0xFFFF),
            _ => self.gpio[idx(offset)] = value,
        }
    }

    /// USART read: ISR reports an idle transmitter; others return the stored value.
    #[must_use]
    pub(crate) fn usart_read(&self, offset: u64) -> u32 {
        match offset {
            USART_ISR => USART_ISR_IDLE,
            _ => self.usart[idx(offset)],
        }
    }

    /// USART write: TDR transmits the low byte; others store.
    pub(crate) fn usart_write(&mut self, offset: u64, value: u32) {
        if offset == USART_TDR {
            self.uart_out.push(value.to_le_bytes()[0]);
        } else {
            self.usart[idx(offset)] = value;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpio_bsrr_brr_and_plain_registers() {
        let mut d = Devices::default();
        d.gpio_write(GPIO_BSRR, (1 << 5) | (1 << 3));
        assert_eq!(d.gpio_read(GPIO_ODR), (1 << 5) | (1 << 3));
        d.gpio_write(GPIO_BSRR, 1 << (5 + 16));
        assert_eq!(d.gpio_read(GPIO_ODR), 1 << 3);
        d.gpio_write(GPIO_BRR, 1 << 3);
        assert_eq!(d.gpio_read(GPIO_ODR), 0);
        assert_eq!(d.gpio_read(GPIO_BSRR), 0);
        assert_eq!(d.gpio_read(GPIO_BRR), 0);
        d.gpio_write(0, 0x5555);
        assert_eq!(d.gpio_read(0), 0x5555);
        d.gpio_write(0x408, 7); // beyond the window: clamps to the last register
        assert_eq!(d.gpio_read(0x3FC), 7);
        assert_eq!(d.gpio_read(u64::MAX), 7);
    }

    #[test]
    fn usart_transmits_and_stores() {
        let mut d = Devices::default();
        assert_eq!(d.usart_read(USART_ISR), USART_ISR_IDLE);
        d.usart_write(USART_TDR, 0x141);
        d.usart_write(0, 0x29);
        assert_eq!(d.uart_out, b"A");
        assert_eq!(d.usart_read(0), 0x29);
    }
}

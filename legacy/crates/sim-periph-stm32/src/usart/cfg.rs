//! The decoded configuration of the USART: prescaler, baud rate, frame format, and the instants of a frame
//! counted in whole kc (one `usart_ker_ck_pres` cycle).
//!
//! Every length is `tbit` kc times a rational number of bit times; the instants are the exact rational
//! (a multiple of 1/16 bit) rounded up to a whole kc, computed from the start of the character each time, so
//! rounding never accumulates (crates/sim-periph-stm32/spec/usart/spec.md "Timing").
//!
//! The decode is pure: the model reads the fields ([`Fields`]) in the module file, which alone sees the register
//! fields (`Model::cfg`).

use sim_iface::{BitTime, Format, Parity, StopBits};
use sim_periph::Freq;
use std::num::NonZeroU32;

/// The `PRESC.PRESCALER` divisors; the codes 12..15 are reserved and divide by 256
/// [RM0456 r7 §66.8.15 p.2842].
const PRESC_DIVISORS: [u32; 16] = [
    1, 2, 4, 6, 8, 10, 12, 16, 32, 64, 128, 256, 256, 256, 256, 256,
];

/// The center samples of a bit end at 10/16 of it with 16 samples per bit, at 6/8 (= 12/16) with 8 samples
/// [RM0456 r7 §66.5.7 p.2772, Table 678 p.2773].
const CENTER_END_16: u64 = 10;
/// See [`CENTER_END_16`].
const CENTER_END_8: u64 = 12;

/// The start bit is validated at the end of sample 10 of the 16-sample start-bit detection: 10/16 of a bit time
/// after the start edge with 16 and with 8 samples per bit [RM0456 r7 §66.5.7 p.2767; Fig.813 and note p.2768].
const START_VALIDATED: u64 = 10;

/// The registers of the USART decoded for the transmitter and the receiver.
#[derive(Clone, Copy, Debug)]
pub(super) struct Cfg {
    /// Kernel-clock cycles per kc [RM0456 r7 §66.8.15 p.2842].
    pub(super) div: u32,
    /// The kernel-clock count the prescaler started at (`UE` 0 → 1): the `usart_ker_ck_pres` cycles start at
    /// `origin` + n · `div` [RM0456 r7 §66.8.1 bit 0 p.2809 ("USART prescalers ... stopped"), Fig.814 p.2771]. The RM
    /// does not give the first cycle's position; the model starts one at the enabling write's kernel cycle.
    pub(super) origin: u64,
    /// The bit time in kc; 0 while `BRR` leaves the baud generator without a rate [RM0456 r7 §66.5.8 p.2774].
    pub(super) tbit: u32,
    /// `OVER8`: 8 samples per bit.
    pub(super) over8: bool,
    /// The frame data bits including the parity bit: 7, 8 or 9 [RM0456 r7 §66.8.1 p.2806].
    pub(super) n: u8,
    /// `PCE`: the last of the `n` bits is the parity bit.
    pub(super) pce: bool,
    /// `PS`: odd parity.
    pub(super) odd: bool,
    /// `STOP`.
    pub(super) stop: StopBits,
    /// The order and the inversion of the bits on the line.
    pub(super) order: Order,
}

/// The order and the inversion of the data bits on the line [RM0456 r7 §66.8.3 bits 19:18 pp.2814-2815].
#[derive(Clone, Copy, Debug)]
pub(super) struct Order {
    /// `MSBFIRST`: the data bits go most significant first.
    pub(super) msb_first: bool,
    /// `DATAINV`: the data bits and the parity bit are inverted.
    pub(super) inverted: bool,
}

/// The register fields the configuration decodes, as the model holds them.
#[derive(Clone, Copy, Debug)]
pub(super) struct Fields {
    /// `CR1.OVER8`.
    pub(super) over8: bool,
    /// `CR1.M1` and `CR1.M0`.
    pub(super) m: (bool, bool),
    /// `CR1.PCE` and `CR1.PS`.
    pub(super) parity: (bool, bool),
    /// `CR2.STOP`.
    pub(super) stop: u8,
    /// `CR2.MSBFIRST` and `CR2.DATAINV`.
    pub(super) order: Order,
    /// `BRR.BRR`.
    pub(super) brr: u16,
    /// `PRESC.PRESCALER`.
    pub(super) prescaler: u8,
    /// The kernel-clock count the prescaler started at (`Cfg::origin`).
    pub(super) origin: u64,
}

/// The instants of one received character in 1/16 bit times after its start edge.
#[derive(Clone, Copy, Debug)]
pub(super) struct RxMarks {
    /// The start bit is validated: BUSY [RM0456 r7 §66.8.10 bit 16 p.2830; §66.5.7 pp.2767-2768].
    pub(super) busy: u64,
    /// The character is complete: RXNE [RM0456 r7 §66.5.7 p.2769, p.2774].
    pub(super) done: u64,
    /// The end of the last stop bit: the idle frame and the timeout count start here.
    pub(super) end: u64,
    /// Where the receiver timeout count starts [RM0456 r7 §66.5.17 p.2789].
    pub(super) timeout: u64,
}

impl Cfg {
    /// The frame data bits without the parity bit (`uart.md` `Format.data_bits`).
    pub(super) fn data_bits(self) -> u8 {
        self.n - u8::from(self.pce)
    }

    /// The length of the stop bits in 1/16 bit [RM0456 r7 §66.8.3 p.2815].
    const fn stop16(self) -> u64 {
        match self.stop {
            StopBits::Half => 8,
            StopBits::One => 16,
            StopBits::OneAndHalf => 24,
            StopBits::Two => 32,
        }
    }

    /// The length of a frame (start bit, `n` bits, stop bits) in 1/16 bit.
    pub(super) fn frame16(self) -> u64 {
        (1 + u64::from(self.n)) * 16 + self.stop16()
    }

    /// The kernel-clock count `sixteenths`/16 bit times after count `t0`, rounded up to a whole kc.
    pub(super) fn at(self, t0: u64, sixteenths: u64) -> u64 {
        let kc = (u64::from(self.tbit) * sixteenths).div_ceil(16);
        t0 + u64::from(self.div) * kc
    }

    /// The first `usart_ker_ck_pres` cycle starting at or after kernel-clock count `count`.
    pub(super) fn edge_at_or_after(self, count: u64) -> u64 {
        let div = u64::from(self.div);
        self.origin + count.saturating_sub(self.origin).div_ceil(div) * div
    }

    /// The first `usart_ker_ck_pres` cycle starting after kernel-clock count `count`: the "next kc" of a logic
    /// change at `count` (timing convention item 1b).
    pub(super) fn edge_after(self, count: u64) -> u64 {
        self.edge_at_or_after(count + 1)
    }

    /// The kernel-clock count `kc` kc after count `t0`.
    pub(super) fn after_kc(self, t0: u64, kc: u64) -> u64 {
        t0 + u64::from(self.div) * kc
    }

    /// The `uart.md` format of a character the transmitter sends or the receiver expects, for the kernel clock
    /// `clock` (the actual bit time: `tbit` · `div` periods of it); `None` without a baud rate (`tbit` 0) or for a
    /// bit time past 64-bit fractions.
    pub(super) fn format(self, clock: Freq) -> Option<Format> {
        let cycles = NonZeroU32::new(self.tbit * self.div)?;
        let bit_time = BitTime::of_clock(clock, cycles).ok()?;
        let parity = match (self.pce, self.odd) {
            (false, _) => Parity::None,
            (true, false) => Parity::Even,
            (true, true) => Parity::Odd,
        };
        Some(Format {
            bit_time,
            data_bits: self.data_bits(),
            parity,
            stop: self.stop,
        })
    }

    /// The instants of a received character [RM0456 r7 §66.5.7 pp.2769-2774]: RXNE at the end of the last center
    /// sample of the stop bit (1 stop bit), the end of the first stop bit (2), the end of the stop bits (1.5 and
    /// 0.5, which sample no stop bit or the last of them).
    pub(super) fn rx_marks(self) -> RxMarks {
        let center = if self.over8 {
            CENTER_END_8
        } else {
            CENTER_END_16
        };
        let head = (1 + u64::from(self.n)) * 16;
        let end = head + self.stop16();
        let done = head
            + match self.stop {
                StopBits::One => center,
                StopBits::Two => 16,
                StopBits::Half | StopBits::OneAndHalf => self.stop16(),
            };
        let timeout = if self.stop == StopBits::Half {
            head
        } else {
            end
        };
        RxMarks {
            busy: START_VALIDATED,
            done,
            end,
            timeout,
        }
    }
}

impl Cfg {
    /// The configuration the register fields `f` select.
    pub(super) fn decode(f: Fields) -> Self {
        let brr = u32::from(f.brr);
        let n = match f.m {
            (false, true) => 9,
            (true, false) => 7,
            _ => 8,
        };
        let stop = match f.stop {
            0 => StopBits::One,
            1 => StopBits::Half,
            2 => StopBits::Two,
            _ => StopBits::OneAndHalf,
        };
        Self {
            div: PRESC_DIVISORS[usize::from(f.prescaler & 0xF)],
            origin: f.origin,
            tbit: if f.over8 {
                8 * (brr >> 4) + (brr & 7)
            } else {
                brr
            },
            over8: f.over8,
            n,
            pce: f.parity.0,
            odd: f.parity.1,
            stop,
            order: f.order,
        }
    }
}

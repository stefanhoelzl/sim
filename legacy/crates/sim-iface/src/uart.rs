//! UART character values and the receiver helper (docs/reference/interfaces/uart.md "Types").
//!
//! "rule N" is rule N of docs/reference/interfaces/uart.md "Rules"; "planned rule N" is rule N of
//! specs/planned/interfaces/uart.md "Rules"; "time points" is its section "Time points".

use crate::{BitTime, BusDrive, Level, NoReply};
use serde::{Deserialize, Serialize};
use sim_types::SimDuration;

/// Parity of a character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Parity {
    /// No parity bit.
    None,
    /// The parity bit makes the number of ones in data and parity even.
    Even,
    /// The parity bit makes the number of ones in data and parity odd.
    Odd,
}

/// Number of stop bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StopBits {
    /// ½ stop bit (STM32 STOP = 01; revision 2).
    Half,
    /// 1 stop bit.
    One,
    /// 1½ stop bits.
    OneAndHalf,
    /// 2 stop bits.
    Two,
}

impl StopBits {
    /// The length in half bit times.
    const fn halves(self) -> u64 {
        match self {
            Self::Half => 1,
            Self::One => 2,
            Self::OneAndHalf => 3,
            Self::Two => 4,
        }
    }
}

/// The sender's settings for one character (rule 1: settings travel with each character).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Format {
    /// The actual bit time the sender produces (exact, for example 16 MHz / 139), not the nominal one.
    pub bit_time: BitTime,
    /// Data bits: 6, 7, 8 or 9 (6: STM32 M = 10 with parity, revision 2). Bits beyond 16 do not fit the `u16`
    /// data of [`Symbol::Char`] and [`Received::Char`] and read as 0.
    pub data_bits: u8,
    /// Parity (a parity bit follows the data bits unless [`Parity::None`]).
    pub parity: Parity,
    /// Stop bits.
    pub stop: StopBits,
}

impl Format {
    /// The mask of the data bits in a `u16`.
    fn data_mask(&self) -> u16 {
        let bits = 1_u32
            .checked_shl(u32::from(self.data_bits))
            .unwrap_or(0)
            .wrapping_sub(1);
        u16::try_from(bits).unwrap_or(u16::MAX)
    }

    /// The parity bit for `data` (its data bits only), `None` without parity.
    fn parity_bit(&self, data: u16) -> Option<bool> {
        let odd_ones = (data & self.data_mask()).count_ones() % 2 == 1;
        match self.parity {
            Parity::None => None,
            Parity::Even => Some(odd_ones),
            Parity::Odd => Some(!odd_ones),
        }
    }

    /// The index of the first stop bit: start bit, data bits, parity bit before it.
    fn stop_index(&self) -> u64 {
        1 + u64::from(self.data_bits) + u64::from(self.parity != Parity::None)
    }
}

/// What a sender puts on the line: a character or a break.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Symbol {
    /// A character: start bit (Low), data bits LSB first, the parity bit, the stop bits (High).
    Char {
        /// The data bits as sent.
        data: u16,
        /// The parity bit as sent (`None` if the format has no parity).
        parity_bit: Option<bool>,
        /// `false`: broken stop bits, sent Low (error injection, rule 3).
        stop_ok: bool,
        /// The sender's settings for exactly this character.
        format: Format,
    },
    /// The line held Low for `bits` bit times of the sender.
    Break {
        /// Length in bit times.
        bits: u32,
        /// The sender's bit time.
        bit_time: BitTime,
    },
}

impl Symbol {
    /// A correct character: `data` cut to the format's data bits, the parity bit for it, intact stop bits.
    ///
    /// ```
    /// use std::num::NonZeroU32;
    /// use sim_iface::{BitTime, Format, Parity, StopBits, Symbol};
    /// use sim_types::Freq;
    /// let format = Format {
    ///     bit_time: BitTime::of_clock(Freq::hz(16_000_000).unwrap(), NonZeroU32::new(139).unwrap()).unwrap(),
    ///     data_bits: 7,
    ///     parity: Parity::Even,
    ///     stop: StopBits::One,
    /// };
    /// let Symbol::Char { data, parity_bit, .. } = Symbol::char(0x83, format) else { unreachable!() };
    /// assert_eq!((data, parity_bit), (0x03, Some(false)));
    /// ```
    #[must_use]
    pub fn char(data: u16, format: Format) -> Self {
        let data = data & format.data_mask();
        Self::Char {
            data,
            parity_bit: format.parity_bit(data),
            stop_ok: true,
            format,
        }
    }

    /// The time on the line: (1 + data + parity + stop) × bit time for a character (½ stop bit exact), `bits`
    /// × bit time for a break; exact and rounded once ([`BitTime`]); `None` if it exceeds the `SimDuration` range.
    #[must_use]
    pub fn duration(&self) -> Option<SimDuration> {
        match self {
            Self::Char { format, .. } => format.bit_time.span_parts(
                u128::from(2 * format.stop_index() + format.stop.halves()),
                BitTime::HALVES,
            ),
            Self::Break { bits, bit_time } => bit_time.span(u64::from(*bits)),
        }
    }

    /// The sender's bit time.
    const fn bit_time(&self) -> BitTime {
        match self {
            Self::Char { format, .. } => format.bit_time,
            Self::Break { bit_time, .. } => *bit_time,
        }
    }

    /// The level the sender puts on the line in its half bit `h` (counted from t0, the start of the start bit),
    /// without an abort; High (idle) after the end.
    fn level_at_half(&self, h: u128) -> Level {
        match *self {
            Self::Char {
                data,
                parity_bit,
                stop_ok,
                format,
            } => {
                let bit = h / 2;
                let stop = u128::from(format.stop_index());
                let data_end = 1 + u128::from(format.data_bits);
                if bit == 0 {
                    Level::Low
                } else if bit < data_end {
                    level(
                        u32::try_from(bit - 1)
                            .is_ok_and(|i| data.checked_shr(i).unwrap_or(0) & 1 == 1),
                    )
                } else if bit < stop {
                    level(parity_bit.unwrap_or(true))
                } else {
                    level(stop_ok || h >= 2 * stop + u128::from(format.stop.halves()))
                }
            }
            Self::Break { bits, .. } => level(h >= 2 * u128::from(bits)),
        }
    }
}

/// `true`: High.
const fn level(high: bool) -> Level {
    if high { Level::High } else { Level::Low }
}

/// The sender aborted the character in flight (planned rule 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Truncated {
    /// The bits whose middle (sampling point) lies at or before the abort instant; 0 only after an abort before
    /// the start-bit middle with the line Low there (planned rule 3).
    pub bits_sent: u32,
    /// The line level after the abort, sampled by the net at the abort time point (no routed pin: High).
    pub line: Level,
}

/// An item a UART receiver takes from its line.
///
/// The items come in the order the sender's characters and aborts reach the receiver: a [`Symbol`] at its
/// start-bit middle, or a [`Truncated`] where the sender aborted the character in flight (planned rule 3).
///
/// ```
/// use sim_iface::{Level, Truncated, UartRx};
///
/// let abort = UartRx::Truncated(Truncated { bits_sent: 3, line: Level::High });
/// assert_ne!(abort, UartRx::Truncated(Truncated { bits_sent: 4, line: Level::High }));
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UartRx {
    /// A character or a break, delivered at its start-bit middle.
    Symbol(Symbol),
    /// The sender aborted the character in flight.
    Truncated(Truncated),
}

/// A UART party's contribution to the line: `Start(Symbol)` = the character starts now; `Abort` = sender reset,
/// disabled or powered off (planned rule 3). No replies (stream net).
pub type UartDrive = BusDrive<Symbol, NoReply>;

/// What a receiver samples from one character ([`decode`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Received {
    /// A character.
    Char {
        /// The sampled data bits.
        data: u16,
        /// The sampled parity bit does not match the receiver's parity (always `false` without parity).
        parity_error: bool,
        /// The (first) stop bit was sampled Low; always `false` for a receiver with ½ stop bit, which does not
        /// sample it (RM0456 r7 §66.5.7 p.2774).
        framing_error: bool,
    },
    /// A whole frame of Low: data, parity and the (first) stop bit all sampled Low. Never for a receiver with
    /// ½ stop bit (no stop sample, RM0456 r7 §66.5.7 p.2774).
    Break,
}

/// What a receiver with settings `rx` samples from `sent` (docs/reference/interfaces/uart.md "Types"; rule 2 and
/// planned rule 3). Pure.
///
/// - The receiver samples at its own sampling points from t0 (the start of the start bit, time points): bit `k`
///   at (k + ½) × `rx.bit_time`. The start bit is not sampled: the net delivers a character only when its start
///   bit is valid (time points).
/// - The line carries `sent` at the sender's own bit time (rule 1), then idles High; mismatched settings (rule
///   2) thus give what the receiver samples within that one character (resynchronization over several
///   characters is not reproduced).
/// - After an abort (`aborted`), the sender's bit times from `bits_sent` on are sampled as `line` (planned rule 3).
/// - Only the first stop bit is checked (framing error); a frame sampled all Low is a [`Received::Break`]. A
///   receiver with ½ stop bit samples no stop bit: no framing error and no break (RM0456 r7 §66.5.7 p.2774:
///   "no sampling is done and no framing error or break is detected").
///
/// ```
/// use sim_iface::{decode, BitTime, Format, Parity, Received, StopBits, Symbol};
/// use sim_types::Freq;
/// let fmt = |data_bits| Format {
///     bit_time: BitTime::from_rate(Freq::hz(115_200).unwrap()),
///     data_bits,
///     parity: Parity::None,
///     stop: StopBits::One,
/// };
/// // 7-bit 0x7F into an 8N1 receiver: bit 7 samples the stop bit (High).
/// let rx = decode(&Symbol::char(0x7F, fmt(7)), &fmt(8), None);
/// assert_eq!(rx, Received::Char { data: 0xFF, parity_error: false, framing_error: false });
/// ```
#[must_use]
pub fn decode(sent: &Symbol, rx: &Format, aborted: Option<&Truncated>) -> Received {
    let tx_bit_time = sent.bit_time();
    let sample = |bit: u64| {
        // A sampling point past the time range lies after every half bit of the sender.
        let at = rx
            .bit_time
            .span_parts(u128::from(2 * bit + 1), BitTime::HALVES);
        let h = at.map_or(u128::MAX, |at| tx_bit_time.half_at(at));
        match aborted {
            Some(t) if h >= 2 * u128::from(t.bits_sent) => t.line,
            _ => sent.level_at_half(h),
        }
    };
    let mut data = 0_u16;
    for i in 0..rx.data_bits {
        if sample(1 + u64::from(i)) == Level::High {
            data |= 1_u16.checked_shl(u32::from(i)).unwrap_or(0);
        }
    }
    let stop_index = rx.stop_index();
    let parity = (rx.parity != Parity::None).then(|| sample(stop_index - 1) == Level::High);
    let stop_high = rx.stop == StopBits::Half || sample(stop_index) == Level::High;
    if data == 0 && parity != Some(true) && !stop_high {
        return Received::Break;
    }
    Received::Char {
        data,
        parity_error: parity != rx.parity_bit(data),
        framing_error: !stop_high,
    }
}

#[cfg(test)]
#[path = "uart_tests.rs"]
mod tests;

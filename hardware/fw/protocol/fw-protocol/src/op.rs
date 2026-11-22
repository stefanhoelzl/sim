//! The ops of a request (README "Ops") and the longest answer each can get.

use crate::{
    Block, Bytes, Channel, Channels, Count, Drive, Endpoint, Hz, I2cAddr, Input, Len, MAX_BUILD_ID,
    Micros, Pace, Pins, Pull, Schmitt, Size, Slew, Timer,
};
use serde::{Deserialize, Serialize};

/// One command of a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Op<'a> {
    /// Runs `StopAll` and opens a bridge session, if `protocol` is the firmware's.
    SessionStart {
        /// The host's protocol version.
        protocol: u16,
    },
    /// Runs `StopAll` and closes the bridge session.
    SessionStop,
    /// Undoes everything the host started.
    StopAll,
    /// Rebuilds the I2C1 driver at `speed`.
    I2cConfig {
        /// The bus clock.
        speed: Hz,
    },
    /// Writes `bytes` to the I2C target `addr`.
    I2cWrite {
        /// The target.
        addr: I2cAddr,
        /// The bytes.
        #[serde(borrow)]
        bytes: Bytes<'a>,
    },
    /// Reads `len` bytes from the I2C target `addr`.
    I2cRead {
        /// The target.
        addr: I2cAddr,
        /// The number of bytes.
        len: Len,
    },
    /// Writes `bytes` to the I2C target `addr`, then reads `len` bytes from it after a repeated start.
    I2cWriteRead {
        /// The target.
        addr: I2cAddr,
        /// The bytes to write.
        #[serde(borrow)]
        bytes: Bytes<'a>,
        /// The number of bytes to read.
        len: Len,
    },
    /// Copies `bytes` into the arena at `offset`.
    BufWrite {
        /// The byte offset into the arena.
        offset: u32,
        /// The bytes.
        #[serde(borrow)]
        bytes: Bytes<'a>,
    },
    /// Reads `len` bytes of the arena at `offset`.
    BufRead {
        /// The byte offset into the arena.
        offset: u32,
        /// The number of bytes.
        len: Len,
    },
    /// Gives `pins` to the PIO block `block`.
    PinAssign {
        /// The pins.
        pins: Pins,
        /// The block.
        block: Block,
    },
    /// Returns `pins` to the boot pad state.
    PinRelease {
        /// The pins.
        pins: Pins,
    },
    /// Sets the pad fields of `pins`.
    PadConfig {
        /// The pins.
        pins: Pins,
        /// The pull resistors.
        pull: Pull,
        /// The drive strength.
        drive: Drive,
        /// The slew rate.
        slew: Slew,
        /// The Schmitt trigger.
        schmitt: Schmitt,
        /// The input buffer.
        input: Input,
    },
    /// Sets the pacing timer `timer` to the fraction `x`/`y` of `clk_sys`.
    PaceTimer {
        /// The timer.
        timer: Timer,
        /// The numerator.
        x: u16,
        /// The denominator.
        y: u16,
    },
    /// Configures the bridge channel `ch` without starting it.
    Stream {
        /// The channel.
        ch: Channel,
        /// Where it reads.
        from: Endpoint,
        /// Where it writes.
        to: Endpoint,
        /// The number of transfers.
        count: Count,
        /// The size of each transfer.
        size: Size,
        /// What paces it.
        pace: Pace,
        /// The bridge channel it triggers when it finishes, if any.
        chain_to: Option<Channel>,
    },
    /// Starts `channels`.
    Start {
        /// The channels.
        channels: Channels,
    },
    /// Waits until `channels` finish, at most `timeout`.
    Wait {
        /// The channels.
        channels: Channels,
        /// The longest wait.
        timeout: Micros,
    },
    /// Aborts `channels` with the RP2350-E5 sequence.
    Abort {
        /// The channels.
        channels: Channels,
    },
    /// Reports the state of the PIO block `block`.
    PioStatus {
        /// The block.
        block: Block,
    },
    /// Reports the state of `channels`.
    DmaStatus {
        /// The channels.
        channels: Channels,
    },
}

/// The encoded length of a result's variant tag: `OpResult` has fewer than 128 variants.
const TAG: usize = 1;
/// The longest encoding of a `u16`, a varint.
const VARINT_U16: usize = 3;
/// The longest encoding of a `u32`, a varint.
const VARINT_U32: usize = 5;
/// The encoding of a `u8`, an enum of fewer than 128 variants, or the length of a list of at most 127 entries.
const BYTE: usize = 1;

/// The longest result that every op may answer: `Aborted` with its `u32`, longer than `ProtocolMismatch`,
/// `Malformed`, `Nack`, an I2C `Timeout`, and the results without fields.
const FAILURE: usize = TAG + VARINT_U32;
/// `Session`: the protocol version, the build ID with its length, `arena_bytes`, `max_request`, `max_response`, the
/// channels, and the timers.
const SESSION: usize = TAG + VARINT_U16 + BYTE + MAX_BUILD_ID + VARINT_U32 + 3 * VARINT_U16 + BYTE;
/// `PioStatus`: `FLEVEL`, `FDEBUG`, the IRQ flags, and four state machines of a PC and two enums each.
const PIO_STATUS: usize = TAG + 2 * VARINT_U32 + BYTE + 4 * 3 * BYTE;
/// One entry of `DmaStatus`: the channel, its state, its remaining count, and two error flags.
const CHANNEL_STATUS: usize = 2 * BYTE + VARINT_U32 + 2 * BYTE;
/// One entry of a `Wait`'s `Timeout`: the channel and its remaining count.
const CHANNEL_COUNT: usize = BYTE + VARINT_U32;

/// The length of the varint encoding of `value`: 7 bits per byte.
pub(crate) const fn varint_len(value: u16) -> usize {
    match value {
        0..=0x7F => 1,
        0x80..=0x3FFF => 2,
        _ => 3,
    }
}

/// The length of a `Data` result of `len` bytes.
fn data(len: Len) -> usize {
    TAG + varint_len(len.get()) + usize::from(len.get())
}

/// The length of a result that lists `channels` with `entry` bytes each.
fn list(channels: Channels, entry: usize) -> usize {
    TAG + BYTE + channels.len() * entry
}

impl Op<'_> {
    /// The length of the longest result this op can get, in bytes: decoding refuses a request whose results could
    /// together exceed `MAX_RESPONSE`, and a host splits its batches by it.
    ///
    /// ```
    /// use fw_protocol::{Len, Op};
    ///
    /// let read = Op::BufRead { offset: 0, len: Len::try_from(200)? };
    /// assert_eq!(read.worst_case_response(), 203);
    /// assert_eq!(Op::StopAll.worst_case_response(), 6);
    /// # Ok::<(), fw_protocol::OutOfRange>(())
    /// ```
    #[must_use]
    pub fn worst_case_response(&self) -> usize {
        let own = match self {
            Self::SessionStart { .. } => SESSION,
            Self::I2cRead { len, .. }
            | Self::I2cWriteRead { len, .. }
            | Self::BufRead { len, .. } => data(*len),
            Self::PioStatus { .. } => PIO_STATUS,
            Self::DmaStatus { channels } => list(*channels, CHANNEL_STATUS),
            Self::Wait { channels, .. } => list(*channels, CHANNEL_COUNT),
            Self::SessionStop
            | Self::StopAll
            | Self::I2cConfig { .. }
            | Self::I2cWrite { .. }
            | Self::BufWrite { .. }
            | Self::PinAssign { .. }
            | Self::PinRelease { .. }
            | Self::PadConfig { .. }
            | Self::PaceTimer { .. }
            | Self::Stream { .. }
            | Self::Start { .. }
            | Self::Abort { .. } => FAILURE,
        };
        own.max(FAILURE)
    }
}

#[cfg(test)]
mod tests;

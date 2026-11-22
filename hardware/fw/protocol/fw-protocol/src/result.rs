//! The result of an op (README "Ops"), and the reports that some results carry.

use crate::{BuildId, Channel, Channels, Timers};
use heapless::Vec;
use serde::{Deserialize, Serialize};

/// The number of DMA channels, so the most that a channel list holds.
pub const CHANNELS: usize = Channel::MAX.get() as usize + 1;

/// The answer to one op.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum OpResult<'a> {
    /// The op ran, and it answers nothing more.
    Done,
    /// The bytes that an `I2cRead`, `I2cWriteRead`, or `BufRead` read.
    Data(&'a [u8]),
    /// `SessionStart` opened a bridge session.
    #[serde(borrow)]
    Session(SessionInfo<'a>),
    /// The block's GPIOBASE after a `PinAssign`.
    GpioBase(GpioBase),
    /// The report of `PioStatus`.
    PioStatus(PioStatus),
    /// The report of `DmaStatus`, one entry per channel in ascending order.
    DmaStatus(Vec<ChannelStatus, CHANNELS>),
    /// `SessionStart` named another protocol version than the firmware's, `firmware`.
    ProtocolMismatch {
        /// The firmware's protocol version.
        firmware: u16,
    },
    /// The op came before a `SessionStart`.
    NoSession,
    /// An earlier op of the request failed.
    Skipped,
    /// The request ran nothing: the single result of its response.
    Malformed(MalformedReason),
    /// `I2cConfig` named a speed outside the I2C1 driver's range.
    InvalidSpeed,
    /// The I2C target didn't acknowledge.
    Nack(Nack),
    /// I2C1 lost the arbitration of the bus.
    ArbitrationLost,
    /// I2C1 aborted the transfer for another reason, with its `TX_ABRT_SOURCE` bits.
    Aborted {
        /// The `IC_TX_ABRT_SOURCE` register.
        source: u32,
    },
    /// The I2C driver refused the op without using the bus.
    Refused,
    /// An I2C op or a `Wait` didn't finish in time; a `Wait` lists each channel's remaining count, an I2C op none.
    Timeout {
        /// The remaining transfer count of each channel of the `Wait`, in ascending order.
        remaining: Vec<ChannelCount, CHANNELS>,
    },
    /// A bridge channel runs, so the arena belongs to DMA.
    Busy,
    /// The op reaches past the arena's end.
    OutOfArena,
    /// The op names a fixed pin: GPIO 2, 3, or 25.
    FixedPin,
    /// Another block holds the pin.
    PinTaken,
    /// The pins don't fit one window of the block together with its other pins.
    WindowConflict,
    /// The op would change the GPIOBASE of a block while one of its state machines is enabled.
    BlockRunning,
    /// `PaceTimer` with a y of 0 or an x above y.
    InvalidTimer,
    /// A stream outside the table of valid streams, a misaligned arena offset, or a `chain_to` that names the stream's
    /// own channel, closes a cycle of chains, or names a channel another configured stream already chains to.
    InvalidStream,
    /// The channel runs.
    ChannelBusy,
    /// No `Stream` configured the channel.
    NotConfigured,
    /// A `Wait` with a timeout above `MAX_WAIT`.
    TimeoutTooLong,
    /// The channel isn't a bridge channel.
    NoSuchChannel,
    /// `Start` would trigger a channel it reaches twice: it's the chain target of another channel it reaches, or a
    /// chain from a running channel reaches it.
    ChainConflict,
}

impl OpResult<'_> {
    /// Whether the result stops its request: every failure does, so the ops after it answer `Skipped` (README
    /// "Transport"); `Done` and the reports don't.
    ///
    /// ```
    /// use fw_protocol::OpResult;
    ///
    /// assert!(!OpResult::Done.stops_request());
    /// assert!(OpResult::Busy.stops_request());
    /// ```
    #[must_use]
    pub const fn stops_request(&self) -> bool {
        match self {
            Self::Done
            | Self::Data(_)
            | Self::Session(_)
            | Self::GpioBase(_)
            | Self::PioStatus(_)
            | Self::DmaStatus(_) => false,
            Self::ProtocolMismatch { .. }
            | Self::NoSession
            | Self::Skipped
            | Self::Malformed(_)
            | Self::InvalidSpeed
            | Self::Nack(_)
            | Self::ArbitrationLost
            | Self::Aborted { .. }
            | Self::Refused
            | Self::Timeout { .. }
            | Self::Busy
            | Self::OutOfArena
            | Self::FixedPin
            | Self::PinTaken
            | Self::WindowConflict
            | Self::BlockRunning
            | Self::InvalidTimer
            | Self::InvalidStream
            | Self::ChannelBusy
            | Self::NotConfigured
            | Self::TimeoutTooLong
            | Self::NoSuchChannel
            | Self::ChainConflict => true,
        }
    }
}

/// What `SessionStart` reports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionInfo<'a> {
    /// The protocol version, `PROTOCOL`.
    pub protocol: u16,
    /// The firmware's build ID.
    #[serde(borrow)]
    pub build_id: BuildId<'a>,
    /// The size of the arena in bytes.
    pub arena_bytes: u32,
    /// The longest request in bytes.
    pub max_request: u16,
    /// The longest response in bytes.
    pub max_response: u16,
    /// The bridge channels.
    pub channels: Channels,
    /// The pacing timers.
    pub timers: Timers,
}

/// The GPIOBASE of a PIO block: the first GPIO of its window of 32.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GpioBase {
    /// GPIO 0 to 31.
    Gpio0,
    /// GPIO 16 to 47.
    Gpio16,
}

/// What the I2C target didn't acknowledge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Nack {
    /// The address byte.
    Address,
    /// A data byte.
    Data,
}

/// Whether a state machine is enabled.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SmState {
    /// Disabled.
    Disabled,
    /// Enabled.
    Enabled,
}

/// Whether an instruction written to a state machine's `SMx_INSTR` is stalled (`EXEC_STALLED`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Exec {
    /// None is stalled.
    Clear,
    /// One is stalled.
    Stalled,
}

/// One state machine in a `PioStatus` report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SmStatus {
    /// The program counter (`SMx_ADDR`).
    pub pc: u8,
    /// Whether it's enabled.
    pub state: SmState,
    /// Its `EXEC_STALLED`.
    pub exec: Exec,
}

/// The report of `PioStatus` on one block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PioStatus {
    /// `FLEVEL`: the TX and RX FIFO levels of each state machine.
    pub flevel: u32,
    /// `FDEBUG`: the stall, overflow, and underflow flags of each state machine.
    pub fdebug: u32,
    /// `IRQ`: the block's IRQ flags.
    pub irq: u8,
    /// The state machines 0 to 3.
    pub sms: [SmStatus; 4],
}

/// Whether a DMA channel runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChannelState {
    /// It's idle.
    Idle,
    /// It's busy.
    Busy,
}

/// A DMA error flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ErrorFlag {
    /// No error.
    Clear,
    /// A bus error.
    Set,
}

/// One channel in a `DmaStatus` report.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChannelStatus {
    /// The channel.
    pub channel: Channel,
    /// Whether it runs.
    pub state: ChannelState,
    /// The remaining transfer count.
    pub remaining: u32,
    /// The read error flag.
    pub read_error: ErrorFlag,
    /// The write error flag.
    pub write_error: ErrorFlag,
}

/// The remaining transfer count of a channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChannelCount {
    /// The channel.
    pub channel: Channel,
    /// The remaining transfer count.
    pub remaining: u32,
}

/// Why a request ran nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, thiserror::Error)]
pub enum MalformedReason {
    /// The request is longer than `MAX_REQUEST`.
    #[error("the request is longer than max_request")]
    TooLong,
    /// The request has more than `MAX_OPS` ops.
    #[error("the request has more than MAX_OPS ops")]
    TooManyOps,
    /// The request ends inside a value.
    #[error("the request ends inside a value")]
    Truncated,
    /// A value doesn't decode, such as a number outside its type's range or an unknown op.
    #[error("a value of the request doesn't decode")]
    Invalid,
    /// Bytes follow the last op.
    #[error("bytes follow the last op of the request")]
    TrailingBytes,
    /// The answer could be longer than `MAX_RESPONSE`.
    #[error("the answer to the request could be longer than max_response")]
    ResponseTooLong,
}

#[cfg(test)]
mod tests {
    use crate::OpResult;
    use crate::tests::every_result;

    #[test]
    fn every_failure_stops_the_request_and_no_report_does() {
        for result in every_result() {
            let report = matches!(
                result,
                OpResult::Done
                    | OpResult::Data(_)
                    | OpResult::Session(_)
                    | OpResult::GpioBase(_)
                    | OpResult::PioStatus(_)
                    | OpResult::DmaStatus(_)
            );
            assert_eq!(result.stops_request(), !report, "{result:?}");
        }
    }
}

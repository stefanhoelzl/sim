#![doc = include_str!("../README.md")]
#![no_std]
#![forbid(unsafe_code)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

#[cfg(test)]
extern crate std;

mod hz;
mod op;
mod pad;
mod request;
mod response;
mod result;
mod sets;
mod stream;
pub mod usb;
mod values;

pub use hz::Hz;
pub use op::Op;
pub use pad::{Drive, Input, Pull, Schmitt, Slew};
pub use request::{EncodeError, Malformed, Request, decode_request, encode_request};
pub use response::{
    DataSlot, Response, ResponseError, ResponseWriter, decode_response, write_malformed,
};
pub use result::{
    CHANNELS, ChannelCount, ChannelState, ChannelStatus, ErrorFlag, Exec, GpioBase,
    MalformedReason, Nack, OpResult, PioStatus, SessionInfo, SmState, SmStatus,
};
pub use sets::{Channels, Pins, Timers};
pub use stream::{Block, Endpoint, Fifo, Pace, PioReg, Size, Step};
pub use values::{
    BuildId, Bytes, Channel, Count, I2cAddr, Len, MAX_BUILD_ID, Micros, OutOfRange, Pin, Slot, Sm,
    Timer,
};

/// The protocol version: `SessionStart` names it, and the firmware opens a bridge session only for its own.
pub const PROTOCOL: u16 = 1;

/// The most ops of one request.
pub const MAX_OPS: usize = 32;

/// The longest request, in bytes.
pub const MAX_REQUEST: u16 = 4096;

/// The longest response, in bytes: the size of the firmware's transmit buffer.
pub const MAX_RESPONSE: u16 = 4096;

/// The longest timeout of a `Wait`: it bounds the latency of `StopAll` after a USB loss and keeps one request from
/// holding the bridge session.
pub const MAX_WAIT: Micros = Micros::new(1_000_000);

#[cfg(test)]
mod cases;
#[cfg(test)]
mod tests;

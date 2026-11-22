//! Value types of the signed-off external interfaces that v1 models carry on their ports
//! (specs/architecture/external-interfaces.md "Concepts").
//!
//! Types only: the machine's pin nets (sim-machine `PinNet`, `HostPin`) are generic over the resolution the pin
//! drive defines here ([`sim_periph::Resolve`] for [`Drive`]); the UART nets (`UartLineNet`, `UartFlowNet`) and
//! the interface bundles come with v2 and build on these types unchanged. Contents:
//! - the shared types of specs/planned/interface-nets.md "Shared types": [`BitTime`] (exact bit time) and
//!   [`BusDrive`] (a bus party's contribution);
//! - [`Level`], the line level of docs/reference/interfaces/pin.md (the one `sim_types::Level` of signals and lines),
//!   as far as uart.md needs it ([`Truncated::line`]);
//! - docs/reference/interfaces/pin.md, the digital part: [`Drive`], [`DigitalLevel`] (with the resolution of the drives
//!   on a net, [`DigitalLevel::resolve`]) and [`Resolved`], the value types of a pin, re-exported from
//!   `sim_periph`;
//! - docs/reference/interfaces/uart.md "Types": [`Format`], [`Symbol`], [`Truncated`], [`UartDrive`], the received
//!   item [`UartRx`], and the pure receiver helper [`decode`] with its result [`Received`].
//! - [`Ready`], the value of the flow-control lines (`rts`, `cts`; uart.md "Types").
//! - [`DmaRequest`], the request of a DMA handshake (`Requester<DmaRequest>`, `Handshake<DmaRequest>`).
//!
//! A `#[model]` USART sends on a `Stream<UartDrive>` and receives through a `Sampled<Stream<UartRx>>` with one
//! `#[on(rx)]` reaction over its items: a [`Symbol`] at its start-bit middle, or a [`Truncated`] when the partner
//! aborts the character in flight.
#![forbid(unsafe_code)]

mod bit_time;
mod bus;
mod dma;
mod pin;
mod ready;
mod uart;

pub use bit_time::BitTime;
pub use bus::{BusDrive, NoReply};
pub use dma::DmaRequest;
pub use pin::{DigitalLevel, Drive, Resolved};
pub use ready::Ready;
pub use sim_types::Level;
pub use uart::{Format, Parity, Received, StopBits, Symbol, Truncated, UartDrive, UartRx, decode};

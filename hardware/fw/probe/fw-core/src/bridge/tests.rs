//! The bridge on the fake hardware and the fake time port: one rule per test.

mod buffers;
mod cancel;
#[path = "../../../../tests/cover.rs"]
mod cover;
mod dma;
mod fake;
mod framing;
mod i2c;
mod pin_model;
mod pins;
mod regs;
mod session;
mod status;
mod streams;

use super::{Bridge, Transmit};
use fake::{Clock, Event, FakeDelay, FakeHardware, block_on};
use fw_protocol::{Op, OpResult, PROTOCOL, Request, Response, decode_response, encode_request};
use std::boxed::Box;
use std::vec::Vec;

/// The arena of the tests, in bytes.
const ARENA: u32 = 8192;

/// A bridge with its fake ports on `clock`.
struct Rig<'c> {
    clock: &'c Clock,
    hw: FakeHardware<'c>,
    delay: FakeDelay<'c>,
    bridge: Bridge,
    /// The transmit buffer of the bridge, which the responses borrow.
    tx: Box<Transmit>,
    /// The length of the last response in `tx`.
    len: usize,
}

impl<'c> Rig<'c> {
    /// The bridge after boot, with the boot's calls taken from the log.
    fn boot(clock: &'c Clock) -> Self {
        let mut hw = FakeHardware::new(clock, ARENA as usize);
        let bridge = Bridge::boot(ARENA, &mut hw);
        hw.take();
        Self {
            clock,
            hw,
            delay: FakeDelay::new(clock),
            bridge,
            tx: Box::new([0; 4096]),
            len: 0,
        }
    }

    /// The bridge with a session open, its calls taken from the log.
    fn open(clock: &'c Clock) -> Self {
        let mut rig = Self::boot(clock);
        rig.run(&[Op::SessionStart { protocol: PROTOCOL }]);
        rig.hw.take();
        rig
    }

    /// The response to the request `bytes`, written into a cleared transmit buffer.
    fn serve_bytes(&mut self, bytes: &[u8]) -> &[u8] {
        self.tx.fill(0);
        self.len = block_on(
            self.clock,
            self.bridge
                .serve(&mut self.hw, &mut self.delay, bytes, &mut self.tx),
        );
        &self.tx[..self.len]
    }

    /// The first result of the last response.
    fn last(&self) -> OpResult<'_> {
        let response = decode_response(&self.tx[..self.len]).expect("the last response decodes");
        response
            .results
            .into_iter()
            .next()
            .expect("the last response has a result")
    }

    /// The response to a request of `ops` with the sequence number 1.
    fn response(&mut self, ops: &[Op<'_>]) -> Response<'_> {
        let request = Request {
            seq: 1,
            ops: ops.iter().copied().collect(),
        };
        let mut buf = std::vec![0; 8192];
        let bytes = encode_request(&request, &mut buf)
            .expect("the request fits 8192 bytes")
            .to_vec();
        decode_response(self.serve_bytes(&bytes)).expect("the response decodes")
    }

    /// The results of a request of `ops`.
    fn run(&mut self, ops: &[Op<'_>]) -> Vec<OpResult<'_>> {
        self.response(ops).results.into_iter().collect()
    }

    /// The result of `op` alone.
    fn one(&mut self, op: Op<'_>) -> OpResult<'_> {
        self.run(&[op]).remove(0)
    }
}

/// The bridge channel `n`.
fn bch(n: u8) -> super::BridgeChannel {
    super::BridgeChannel::try_from(fw_protocol::Channel::try_from(n).expect("channel n exists"))
        .expect("channel n is a bridge channel")
}

/// The pin `n`.
fn pin(n: u8) -> fw_protocol::Pin {
    fw_protocol::Pin::try_from(n).expect("pin n exists")
}

/// The set of the pins `ns`.
fn pins(ns: &[u8]) -> fw_protocol::Pins {
    ns.iter().map(|&n| pin(n)).collect()
}

/// The calls of `StopAll` with no channel configured, no channel running, and no state machine enabled.
fn stop_all_events() -> Vec<Event> {
    use super::hardware::BOOT_PAD;
    use super::{Function, Isolation, PadControl, ReadReg, WriteReg};
    let mut events = Vec::new();
    for n in 0..8 {
        events.push(Event::Read(ReadReg::DmaCtrl(bch(n))));
        events.push(Event::Write(WriteReg::DmaCtrl(bch(n)), u32::from(n) << 13));
    }
    events.push(Event::Write(WriteReg::DmaChanAbort, 0xFF));
    events.push(Event::Read(ReadReg::DmaChanAbort));
    for block in super::BLOCKS {
        events.push(Event::Write(WriteReg::PioCtrl(block), 0));
    }
    for block in super::BLOCKS {
        events.push(Event::Write(WriteReg::PioGpioBase(block), 0));
    }
    // Each pad gets its fields with ISO off, since an isolated pad keeps the controls it latched, then latches them
    // (RP2350 Datasheet r8 §9.7, p. 544).
    let open = PadControl {
        isolation: Isolation::Off,
        ..BOOT_PAD
    };
    for n in (0..48).filter(|n| ![2, 3, 25].contains(n)) {
        events.push(Event::Funcsel(n, Function::Null));
        events.push(Event::Pad(n, open));
        events.push(Event::Pad(n, BOOT_PAD));
    }
    events.push(Event::I2cConfigure(100_000));
    events
}

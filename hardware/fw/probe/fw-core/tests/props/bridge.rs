//! A bridge on a recording hardware fake whose registers read 0 and whose ops all return at once.

use fw_core::bridge::{
    Bridge, BridgeChannel, ChannelConfig, Function, Hardware, I2cFailure, I2cSpeed, I2cTransfer,
    PadControl, ReadReg, Transmit, WriteReg,
};
use fw_protocol::{
    Channels, Op, OpResult, PROTOCOL, Pin, Request, decode_response, encode_request,
};
use std::pin::pin;
use std::task::{Context, Poll, Waker};

/// The arena of the properties, in bytes.
pub(crate) const ARENA: u32 = 4096;

/// One call of the fake that changes the hardware.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Call {
    Configure(ChannelConfig),
    Pad(u8, PadControl),
    Funcsel(u8, Function),
    Write(WriteReg, u32),
}

/// The recording fake.
#[derive(Debug, Default)]
pub(crate) struct Fake {
    pub(crate) calls: Vec<Call>,
}

impl Hardware for Fake {
    fn i2c(&mut self, _: I2cTransfer<'_>) -> impl Future<Output = Result<(), I2cFailure>> {
        std::future::ready(Ok(()))
    }
    fn i2c_configure(&mut self, _: I2cSpeed) {}
    fn copy_in(&mut self, _: u32, _: &[u8]) {}
    fn copy_out(&mut self, _: u32, _: &mut [u8]) {}
    fn read(&mut self, _: ReadReg) -> u32 {
        0
    }
    fn write(&mut self, reg: WriteReg, value: u32) {
        self.calls.push(Call::Write(reg, value));
    }
    fn dma_configure(&mut self, _: BridgeChannel, config: &ChannelConfig) {
        self.calls.push(Call::Configure(*config));
    }
    fn dma_trigger(&mut self, _: Channels) {}
    fn pad(&mut self, pin: Pin, pad: PadControl) {
        self.calls.push(Call::Pad(pin.get(), pad));
    }
    fn funcsel(&mut self, pin: Pin, function: Function) {
        self.calls.push(Call::Funcsel(pin.get(), function));
    }
}

/// A delay that ends at once: no op of the properties waits.
struct NoDelay;

impl embedded_hal_async::delay::DelayNs for NoDelay {
    async fn delay_ns(&mut self, _: u32) {}
}

/// A bridge with a session open on a fresh fake, the fake's calls cleared, and a transmit buffer for its responses.
pub(crate) fn open() -> (Bridge, Fake, Box<Transmit>) {
    let mut fake = Fake::default();
    let mut bridge = Bridge::boot(ARENA, &mut fake);
    let mut tx = Box::new([0; 4096]);
    run(
        &mut bridge,
        &mut fake,
        &mut tx,
        Op::SessionStart { protocol: PROTOCOL },
    );
    fake.calls.clear();
    (bridge, fake, tx)
}

/// The result of `op` alone, its response written into the cleared buffer `tx`.
pub(crate) fn run<'t>(
    bridge: &mut Bridge,
    fake: &mut Fake,
    tx: &'t mut Transmit,
    op: Op<'_>,
) -> OpResult<'t> {
    let request = Request {
        seq: 1,
        ops: [op].into_iter().collect(),
    };
    let mut buf = [0; 256];
    let bytes = encode_request(&request, &mut buf).unwrap();
    tx.fill(0);
    let len = at_once(bridge.serve(fake, &mut NoDelay, bytes, tx));
    let tx: &'t [u8] = tx;
    decode_response(&tx[..len]).unwrap().results[0].clone()
}

/// The output of `fut`, which ends at its first poll.
#[expect(
    clippy::panic,
    reason = "a test helper: an op that waits fails the property"
)]
fn at_once<F: Future>(fut: F) -> F::Output {
    let mut fut = pin!(fut);
    let Poll::Ready(output) = fut.as_mut().poll(&mut Context::from_waker(Waker::noop())) else {
        panic!("an op of the properties waited");
    };
    output
}

//! The cancel path: `fw` drops a request in the middle of a `Wait` or an I2C op on a USB loss, then reports the loss.

use super::fake::{Clock, Event, Script, run_until};
use super::session::encode;
use super::{Rig, Transmit};
use crate::bridge::{I2cSpeed, Session};
use fw_protocol::Block;
use fw_protocol::{
    Bytes, Channel, Channels, Count, Endpoint, Hz, I2cAddr, Micros, Op, OpResult, PROTOCOL, Pace,
    Size, Sm, Step,
};

fn channels() -> Channels {
    [Channel::MIN].into_iter().collect()
}

/// Drops the request `ops` once the clock reaches `until_us`, then reports a USB loss.
fn cancel(rig: &mut Rig<'_>, ops: &[Op<'_>], until_us: u64) {
    let bytes = encode(ops);
    let mut tx: Transmit = [0; 4096];
    let serve = rig
        .bridge
        .serve(&mut rig.hw, &mut rig.delay, &bytes, &mut tx);
    run_until(rig.clock, serve, until_us * 1_000);
    rig.hw.take();
    rig.bridge.usb_loss(&mut rig.hw);
}

/// After a USB loss: no deadline left, the session closed, I2C1 reset at 100 kHz, and no channel configured.
fn assert_stopped(rig: &mut Rig<'_>) {
    assert!(
        !rig.clock.has_deadline(),
        "the dropped request left no deadline"
    );
    let events = rig.hw.take();
    assert_eq!(
        events.last(),
        Some(&Event::I2cConfigure(100_000)),
        "StopAll last"
    );
    assert_eq!(rig.bridge.i2c_speed, I2cSpeed::DEFAULT);
    assert_eq!(rig.bridge.session(), Session::Closed);
    assert_eq!(rig.one(Op::StopAll), OpResult::NoSession);
    let start = Op::Start {
        channels: channels(),
    };
    assert_eq!(
        rig.run(&[Op::SessionStart { protocol: PROTOCOL }, start])[1],
        OpResult::NotConfigured
    );
}

#[test]
fn a_usb_loss_in_the_middle_of_a_wait_runs_stop_all_and_closes_the_session() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.hw.stream_ns = 10_000_000_000;
    let stream = Op::Stream {
        ch: Channel::MIN,
        from: Endpoint::Arena {
            offset: 0,
            step: Step::Increment,
        },
        to: Endpoint::TxFifo {
            block: Block::Pio0,
            sm: Sm::MIN,
        },
        count: Count::MIN,
        size: Size::Word,
        pace: Pace::None,
        chain_to: None,
    };
    let wait = Op::Wait {
        channels: channels(),
        timeout: Micros::new(1_000_000),
    };
    cancel(
        &mut rig,
        &[
            stream,
            Op::Start {
                channels: channels(),
            },
            wait,
        ],
        500,
    );
    assert_stopped(&mut rig);
}

#[test]
fn a_usb_loss_in_the_middle_of_an_i2c_op_runs_stop_all_and_resets_i2c1_at_100_khz() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.hw.i2c.push_back(Script {
        us: 5_000,
        outcome: Ok(std::vec::Vec::new()),
    });
    let write = Op::I2cWrite {
        addr: I2cAddr::MIN,
        bytes: Bytes::try_from(&[1][..]).expect("one byte fits a Bytes"),
    };
    let config = Op::I2cConfig {
        speed: Hz::new(400_000),
    };
    cancel(&mut rig, &[config, write], 1_000);
    assert_stopped(&mut rig);
}

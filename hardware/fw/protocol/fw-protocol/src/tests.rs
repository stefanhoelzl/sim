//! The limits, and the samples the modules' tests share: one op of each kind, and one result of each kind with the
//! largest field values.

use super::*;
use heapless::Vec;

#[test]
fn the_limits_are_32_ops_4096_bytes_each_way_and_a_wait_of_1_s() {
    assert_eq!(PROTOCOL, 1);
    assert_eq!(MAX_OPS, 32);
    assert_eq!((MAX_REQUEST, MAX_RESPONSE), (4096, 4096));
    assert_eq!(MAX_WAIT, Micros::new(1_000_000));
}

/// `T`'s value `raw`, which is in its range.
pub(crate) fn v<R, T: TryFrom<R>>(raw: R) -> T {
    T::try_from(raw)
        .ok()
        .expect("the raw value is in the type's range")
}

/// A stream with the endpoints `from` and `to`.
pub(crate) fn stream(from: Endpoint, to: Endpoint) -> Op<'static> {
    Op::Stream {
        ch: Channel::MAX,
        from,
        to,
        count: Count::MAX,
        size: Size::Word,
        pace: Pace::Dreq(Block::Pio2, Sm::MAX, Fifo::Rx),
        chain_to: Some(Channel::MIN),
    }
}

/// One op of each kind, and each endpoint and pace.
pub(crate) fn every_op() -> std::vec::Vec<Op<'static>> {
    let bytes = v::<_, Bytes<'_>>(&b"\x00\xFF"[..]);
    let mut ops = std::vec![
        Op::SessionStart { protocol: u16::MAX },
        Op::SessionStop,
        Op::StopAll,
        Op::I2cConfig {
            speed: Hz::new(u32::MAX)
        },
        Op::I2cWrite {
            addr: I2cAddr::MAX,
            bytes
        },
        Op::I2cRead {
            addr: I2cAddr::MIN,
            len: v(1000)
        },
        Op::I2cWriteRead {
            addr: I2cAddr::MAX,
            bytes,
            len: Len::MIN
        },
        Op::BufWrite {
            offset: u32::MAX,
            bytes
        },
        Op::BufRead {
            offset: u32::MAX,
            len: v(1500)
        },
        Op::PinAssign {
            pins: v(u64::from(u32::MAX)),
            block: Block::Pio0
        },
        Op::PinRelease {
            pins: v((1 << 48) - 1)
        },
        Op::PaceTimer {
            timer: Timer::MAX,
            x: u16::MAX,
            y: u16::MAX
        },
        Op::Start {
            channels: Channels::from(u16::MAX)
        },
        Op::Wait {
            channels: Channels::from(1),
            timeout: Micros::new(u32::MAX)
        },
        Op::Abort {
            channels: Channels::default()
        },
        Op::PioStatus { block: Block::Pio2 },
        Op::DmaStatus {
            channels: Channels::from(0xFF)
        },
    ];
    ops.extend(pad_configs());
    ops.extend(streams());
    ops
}

/// A `PadConfig` with each value of each field.
fn pad_configs() -> std::vec::Vec<Op<'static>> {
    let mut ops = std::vec::Vec::new();
    for (pull, drive, slew, schmitt, input) in [
        (Pull::None, Drive::Ma2, Slew::Slow, Schmitt::Off, Input::Off),
        (Pull::Up, Drive::Ma4, Slew::Fast, Schmitt::On, Input::On),
        (Pull::Down, Drive::Ma8, Slew::Slow, Schmitt::Off, Input::On),
        (
            Pull::Keeper,
            Drive::Ma12,
            Slew::Fast,
            Schmitt::On,
            Input::Off,
        ),
    ] {
        ops.push(Op::PadConfig {
            pins: v(1 << 47),
            pull,
            drive,
            slew,
            schmitt,
            input,
        });
    }
    ops
}

/// A `Stream` with each endpoint, register, size, and pace.
fn streams() -> std::vec::Vec<Op<'static>> {
    let (block, sm) = (Block::Pio1, Sm::MAX);
    let mut ops = std::vec::Vec::new();
    let regs = [
        PioReg::Ctrl,
        PioReg::Fdebug,
        PioReg::IrqForce,
        PioReg::Irq,
        PioReg::InputSyncBypass,
    ];
    let sm_regs = [
        PioReg::ClkDiv(sm),
        PioReg::ExecCtrl(sm),
        PioReg::ShiftCtrl(sm),
        PioReg::PinCtrl(sm),
    ];
    for reg in regs.into_iter().chain(sm_regs) {
        ops.push(stream(
            Endpoint::Arena {
                offset: 0,
                step: Step::Fixed,
            },
            Endpoint::PioReg { block, reg },
        ));
    }
    for to in [
        Endpoint::TxFifo { block, sm },
        Endpoint::InstrMem {
            block,
            slot: Slot::MAX,
        },
        Endpoint::SmInstr { block, sm },
    ] {
        ops.push(stream(
            Endpoint::Arena {
                offset: u32::MAX,
                step: Step::Increment,
            },
            to,
        ));
    }
    ops.extend(paces(Endpoint::RxFifo { block, sm }));
    ops
}

/// A stream from `from` to the arena with each narrow size and each pace.
fn paces(from: Endpoint) -> std::vec::Vec<Op<'static>> {
    let mut ops = std::vec::Vec::new();
    for size in [Size::Byte, Size::Halfword] {
        for pace in [
            Pace::Timer(Timer::MAX),
            Pace::None,
            Pace::Dreq(Block::Pio0, Sm::MIN, Fifo::Tx),
        ] {
            ops.push(Op::Stream {
                ch: Channel::MIN,
                from,
                to: Endpoint::Arena {
                    offset: 4,
                    step: Step::Increment,
                },
                count: Count::MIN,
                size,
                pace,
                chain_to: None,
            });
        }
    }
    ops
}

/// The largest build ID.
pub(crate) const LONGEST_ID: &str =
    "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

/// The largest report of `PioStatus`.
pub(crate) const PIO_STATUS: PioStatus = PioStatus {
    flevel: u32::MAX,
    fdebug: u32::MAX,
    irq: u8::MAX,
    sms: [
        SmStatus {
            pc: u8::MAX,
            state: SmState::Enabled,
            exec: Exec::Stalled,
        },
        SmStatus {
            pc: 0,
            state: SmState::Disabled,
            exec: Exec::Clear,
        },
        SmStatus {
            pc: 31,
            state: SmState::Enabled,
            exec: Exec::Clear,
        },
        SmStatus {
            pc: 1,
            state: SmState::Disabled,
            exec: Exec::Stalled,
        },
    ],
};

/// The largest `DmaStatus` entry of `channel`.
pub(crate) fn channel_status(channel: Channel) -> ChannelStatus {
    ChannelStatus {
        channel,
        state: ChannelState::Busy,
        remaining: u32::MAX,
        read_error: ErrorFlag::Set,
        write_error: ErrorFlag::Clear,
    }
}

/// The largest `Timeout` entry of `channel`.
pub(crate) fn channel_count(channel: Channel) -> ChannelCount {
    ChannelCount {
        channel,
        remaining: u32::MAX,
    }
}

/// The largest session report.
pub(crate) fn session() -> SessionInfo<'static> {
    SessionInfo {
        protocol: u16::MAX,
        build_id: v(LONGEST_ID),
        arena_bytes: u32::MAX,
        max_request: u16::MAX,
        max_response: u16::MAX,
        channels: Channels::from(u16::MAX),
        timers: v(0b1111),
    }
}

/// The results without a field and the failures with one: every op may get each.
pub(crate) fn failures() -> std::vec::Vec<OpResult<'static>> {
    let mut results = std::vec![
        OpResult::Done,
        OpResult::GpioBase(GpioBase::Gpio0),
        OpResult::GpioBase(GpioBase::Gpio16),
        OpResult::ProtocolMismatch { firmware: u16::MAX },
        OpResult::NoSession,
        OpResult::Skipped,
        OpResult::InvalidSpeed,
        OpResult::Nack(Nack::Address),
        OpResult::Nack(Nack::Data),
        OpResult::ArbitrationLost,
        OpResult::Aborted { source: u32::MAX },
        OpResult::Refused,
        OpResult::Timeout {
            remaining: Vec::new()
        },
        OpResult::Busy,
        OpResult::OutOfArena,
        OpResult::FixedPin,
        OpResult::PinTaken,
        OpResult::WindowConflict,
        OpResult::BlockRunning,
        OpResult::InvalidTimer,
        OpResult::InvalidStream,
        OpResult::ChannelBusy,
        OpResult::NotConfigured,
        OpResult::TimeoutTooLong,
        OpResult::NoSuchChannel,
        OpResult::ChainConflict,
    ];
    for reason in [
        MalformedReason::TooLong,
        MalformedReason::TooManyOps,
        MalformedReason::Truncated,
        MalformedReason::Invalid,
        MalformedReason::TrailingBytes,
        MalformedReason::ResponseTooLong,
    ] {
        results.push(OpResult::Malformed(reason));
    }
    results
}

/// One result of each kind, with the largest field values.
pub(crate) fn every_result() -> std::vec::Vec<OpResult<'static>> {
    let all: std::vec::Vec<Channel> = Channels::from(u16::MAX).iter().collect();
    let mut results = failures();
    results.extend([
        OpResult::Data(&[0xFF; 300]),
        OpResult::Data(&[]),
        OpResult::Session(session()),
        OpResult::PioStatus(PIO_STATUS),
        OpResult::DmaStatus(all.iter().copied().map(channel_status).collect()),
        OpResult::DmaStatus(Vec::new()),
        OpResult::Timeout {
            remaining: all.iter().copied().map(channel_count).collect(),
        },
    ]);
    results.push(OpResult::DmaStatus(
        [ChannelStatus {
            state: ChannelState::Idle,
            ..channel_status(Channel::MIN)
        }]
        .into_iter()
        .collect(),
    ));
    results
}

/// The encoded length of `value`.
pub(crate) fn encoded_len(value: &impl serde::Serialize) -> usize {
    postcard::to_slice(value, &mut [0; 8192])
        .expect("the value fits 8192 bytes")
        .len()
}

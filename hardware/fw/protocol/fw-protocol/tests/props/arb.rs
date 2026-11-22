//! Arbitrary ops and results, built from owned seeds: a kind, some numbers, and the bytes an op or result borrows.

use fw_protocol::{
    Block, BuildId, Bytes, Channel, ChannelCount, ChannelState, ChannelStatus, Channels, Count,
    Drive, Endpoint, ErrorFlag, Exec, Fifo, GpioBase, Hz, I2cAddr, Input, Len, MalformedReason,
    Micros, Nack, Op, OpResult, Pace, Pins, PioReg, PioStatus, Pull, Schmitt, SessionInfo, Size,
    Slew, Slot, Sm, SmState, SmStatus, Step, Timer, Timers,
};
use proptest::prelude::*;

/// The owned seed of one op or result.
#[derive(Debug, Clone)]
pub(crate) struct Seed {
    kind: u8,
    n: [u32; 8],
    bytes: Vec<u8>,
    /// A build ID: one hex digit per byte of `bytes`, `bytes.len() % 65` of them.
    hex: String,
}

/// The hex digits of a build ID from `bytes`: one per byte, `bytes.len() % 65` of them, so 0 to `MAX_BUILD_ID`.
fn hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    bytes
        .iter()
        .take(bytes.len() % (fw_protocol::MAX_BUILD_ID + 1))
        .map(|b| char::from(DIGITS[usize::from(b % 16)]))
        .collect()
}

/// Arbitrary seeds, with 1 to 300 bytes each.
pub(crate) fn seed() -> impl Strategy<Value = Seed> {
    (
        any::<u8>(),
        any::<[u32; 8]>(),
        prop::collection::vec(any::<u8>(), 1..300),
    )
        .prop_map(|(kind, n, bytes)| Seed {
            kind,
            n,
            hex: hex(&bytes),
            bytes,
        })
}

/// The value of `T` at `raw` modulo `modulus`, plus `offset`.
fn pick<T: TryFrom<u32>>(raw: u32, modulus: u32, offset: u32) -> T {
    T::try_from(raw % modulus + offset).ok().unwrap()
}

fn small<T: TryFrom<u8>>(raw: u32, modulus: u32) -> T {
    T::try_from(u8::try_from(raw % modulus).unwrap())
        .ok()
        .unwrap()
}

fn block(raw: u32) -> Block {
    [Block::Pio0, Block::Pio1, Block::Pio2][(raw % 3) as usize]
}

fn len(raw: u32) -> Len {
    Len::try_from(u16::try_from(raw % 5000 + 1).unwrap()).unwrap()
}

fn endpoint(raw: u32, n: u32) -> Endpoint {
    let (block, sm) = (block(n), small::<Sm>(n >> 4, 4));
    let reg = [
        PioReg::Ctrl,
        PioReg::Fdebug,
        PioReg::IrqForce,
        PioReg::Irq,
        PioReg::InputSyncBypass,
        PioReg::ClkDiv(sm),
        PioReg::ExecCtrl(sm),
        PioReg::ShiftCtrl(sm),
        PioReg::PinCtrl(sm),
    ][(n % 9) as usize];
    let step = if n & 1 == 0 {
        Step::Fixed
    } else {
        Step::Increment
    };
    match raw % 6 {
        0 => Endpoint::Arena { offset: n, step },
        1 => Endpoint::TxFifo { block, sm },
        2 => Endpoint::RxFifo { block, sm },
        3 => Endpoint::InstrMem {
            block,
            slot: small::<Slot>(n, 32),
        },
        4 => Endpoint::SmInstr { block, sm },
        _ => Endpoint::PioReg { block, reg },
    }
}

fn pace(n: u32) -> Pace {
    match n % 3 {
        0 => Pace::Dreq(
            block(n >> 2),
            small::<Sm>(n >> 4, 4),
            if n & 0x40 == 0 { Fifo::Tx } else { Fifo::Rx },
        ),
        1 => Pace::Timer(small::<Timer>(n >> 2, 4)),
        _ => Pace::None,
    }
}

fn pins(n: [u32; 8]) -> Pins {
    Pins::try_from((u64::from(n[1]) << 32 | u64::from(n[2])) & ((1 << 48) - 1)).unwrap()
}

fn channels(raw: u32) -> Channels {
    Channels::from((raw & 0xFFFF) as u16)
}

/// The op of `seed`.
pub(crate) fn op(seed: &Seed) -> Op<'_> {
    let n = seed.n;
    let bytes = Bytes::try_from(&seed.bytes[..]).unwrap();
    let addr = small::<I2cAddr>(n[0], 0x80);
    match seed.kind % 19 {
        0 => Op::SessionStart {
            protocol: (n[0] & 0xFFFF) as u16,
        },
        1 => Op::SessionStop,
        2 => Op::StopAll,
        3 => Op::I2cConfig {
            speed: Hz::new(n[0]),
        },
        4 => Op::I2cWrite { addr, bytes },
        5 => Op::I2cRead {
            addr,
            len: len(n[1]),
        },
        6 => Op::I2cWriteRead {
            addr,
            bytes,
            len: len(n[1]),
        },
        7 => Op::BufWrite {
            offset: n[0],
            bytes,
        },
        8 => Op::BufRead {
            offset: n[0],
            len: len(n[1]),
        },
        9 => Op::PinAssign {
            pins: pins(n),
            block: block(n[3]),
        },
        10 => Op::PinRelease { pins: pins(n) },
        11 => pad_config(n),
        12 => Op::PaceTimer {
            timer: small(n[0], 4),
            x: (n[1] & 0xFFFF) as u16,
            y: (n[2] & 0xFFFF) as u16,
        },
        13 => stream(n),
        14 => Op::Start {
            channels: channels(n[0]),
        },
        15 => Op::Wait {
            channels: channels(n[0]),
            timeout: Micros::new(n[1]),
        },
        16 => Op::Abort {
            channels: channels(n[0]),
        },
        17 => Op::PioStatus { block: block(n[0]) },
        _ => Op::DmaStatus {
            channels: channels(n[0]),
        },
    }
}

fn pad_config(n: [u32; 8]) -> Op<'static> {
    Op::PadConfig {
        pins: pins(n),
        pull: [Pull::None, Pull::Up, Pull::Down, Pull::Keeper][(n[3] % 4) as usize],
        drive: [Drive::Ma2, Drive::Ma4, Drive::Ma8, Drive::Ma12][(n[4] % 4) as usize],
        slew: if n[5] & 1 == 0 {
            Slew::Slow
        } else {
            Slew::Fast
        },
        schmitt: if n[5] & 2 == 0 {
            Schmitt::Off
        } else {
            Schmitt::On
        },
        input: if n[5] & 4 == 0 { Input::Off } else { Input::On },
    }
}

fn stream(n: [u32; 8]) -> Op<'static> {
    Op::Stream {
        ch: small(n[0], 16),
        from: endpoint(n[1], n[2]),
        to: endpoint(n[3], n[4]),
        count: pick::<Count>(n[5], (1 << 28) - 1, 1),
        size: [Size::Byte, Size::Halfword, Size::Word][(n[6] % 3) as usize],
        pace: pace(n[7]),
        chain_to: (n[0] & 0x100 != 0).then(|| small(n[0] >> 12, 16)),
    }
}

fn flag(raw: u32) -> ErrorFlag {
    if raw & 1 == 0 {
        ErrorFlag::Clear
    } else {
        ErrorFlag::Set
    }
}

fn pio_status(n: [u32; 8]) -> PioStatus {
    let sm = |raw: u32| SmStatus {
        pc: (raw & 0x1F) as u8,
        state: if raw & 0x20 == 0 {
            SmState::Disabled
        } else {
            SmState::Enabled
        },
        exec: if raw & 0x40 == 0 {
            Exec::Clear
        } else {
            Exec::Stalled
        },
    };
    PioStatus {
        flevel: n[0],
        fdebug: n[1],
        irq: (n[2] & 0xFF) as u8,
        sms: [sm(n[3]), sm(n[4]), sm(n[5]), sm(n[6])],
    }
}

fn session(seed: &Seed) -> SessionInfo<'_> {
    let n = seed.n;
    SessionInfo {
        protocol: (n[0] & 0xFFFF) as u16,
        build_id: BuildId::try_from(seed.hex.as_str()).unwrap(),
        arena_bytes: n[1],
        max_request: (n[2] & 0xFFFF) as u16,
        max_response: (n[3] & 0xFFFF) as u16,
        channels: channels(n[4]),
        timers: Timers::try_from((n[5] & 0xF) as u8).unwrap(),
    }
}

/// The result of `seed`.
pub(crate) fn result(seed: &Seed) -> OpResult<'_> {
    let n = seed.n;
    let listed = channels(n[7]).iter().zip(n.iter().cycle());
    match seed.kind % 12 {
        0 => OpResult::Data(&seed.bytes),
        1 => OpResult::Session(session(seed)),
        2 => OpResult::GpioBase(if n[0] & 1 == 0 {
            GpioBase::Gpio0
        } else {
            GpioBase::Gpio16
        }),
        3 => OpResult::PioStatus(pio_status(n)),
        4 => OpResult::DmaStatus(
            listed
                .map(|(channel, &raw)| ChannelStatus {
                    channel,
                    state: if raw & 2 == 0 {
                        ChannelState::Idle
                    } else {
                        ChannelState::Busy
                    },
                    remaining: raw,
                    read_error: flag(raw >> 2),
                    write_error: flag(raw >> 3),
                })
                .collect(),
        ),
        5 => OpResult::Timeout {
            remaining: listed
                .map(|(channel, &remaining)| ChannelCount { channel, remaining })
                .collect(),
        },
        6 => OpResult::ProtocolMismatch {
            firmware: (n[0] & 0xFFFF) as u16,
        },
        7 => OpResult::Aborted { source: n[0] },
        8 => OpResult::Nack(if n[0] & 1 == 0 {
            Nack::Address
        } else {
            Nack::Data
        }),
        9 => OpResult::Malformed(
            [
                MalformedReason::TooLong,
                MalformedReason::TooManyOps,
                MalformedReason::Truncated,
                MalformedReason::Invalid,
                MalformedReason::TrailingBytes,
                MalformedReason::ResponseTooLong,
            ][(n[0] % 6) as usize],
        ),
        10 => unit_result(n[0]),
        _ => OpResult::Done,
    }
}

fn unit_result(raw: u32) -> OpResult<'static> {
    [
        OpResult::NoSession,
        OpResult::Skipped,
        OpResult::InvalidSpeed,
        OpResult::ArbitrationLost,
        OpResult::Refused,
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
    ][(raw % 18) as usize]
        .clone()
}

/// A channel, for tests that need one.
pub(crate) fn channel(raw: u32) -> Channel {
    small(raw, 16)
}

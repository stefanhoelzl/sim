//! The systematic cases of the encoding (README "Transport"): every op and result kind at the edges of its fields'
//! varints and with every value of its small enums, the stream's choices over a covering of their pairs, and the
//! edges of the limits. The request and response cases run them; the samples of the modules' tests are among them.

#[path = "../../../tests/cover.rs"]
mod cover;
mod request;
mod response;

use crate::tests::{LONGEST_ID, PIO_STATUS, every_op, every_result, v};
use crate::*;
use cover::{hash, pairs};
use std::vec::Vec as StdVec;

/// The values where a `u32` varint's length changes.
const U32_EDGES: [u32; 10] = [
    0,
    127,
    128,
    16_383,
    16_384,
    (1 << 21) - 1,
    1 << 21,
    (1 << 28) - 1,
    1 << 28,
    u32::MAX,
];
/// The values where a `u16` varint's length changes.
const U16_EDGES: [u16; 6] = [0, 127, 128, 16_383, 16_384, u16::MAX];
/// The lengths where a byte string's length prefix changes, up to the longest the cases need.
const LEN_EDGES: [u16; 6] = [1, 127, 128, 16_383, 16_384, u16::MAX];
/// The byte-string lengths of the ops that carry bytes: the length prefix's edge and a longer string.
const BYTES_EDGES: [usize; 4] = [1, 127, 128, 300];
/// Pin sets: none, the first, the last, the 32-bit edge, and all 48.
const PIN_EDGES: [u64; 5] = [0, 1, 1 << 47, 1 << 32, (1 << 48) - 1];
/// Channel sets: none, the first, the last, and all 16.
const CHANNEL_EDGES: [u16; 4] = [0, 1, 1 << 15, u16::MAX];
/// Transfer counts where the varint's length changes, up to the largest count.
const COUNT_EDGES: [u32; 8] = [
    1,
    127,
    128,
    16_383,
    16_384,
    (1 << 21) - 1,
    1 << 21,
    (1 << 28) - 1,
];
const BLOCKS: [Block; 3] = [Block::Pio0, Block::Pio1, Block::Pio2];

/// The bytes the cases borrow.
static FILL: [u8; 16_384] = [0xA5; 16_384];

fn bytes(len: usize) -> Bytes<'static> {
    v(&FILL[..len])
}

/// The value of `edges` that the hash of `identity` picks.
fn pick<T: Copy>(edges: &[T], identity: &[u64]) -> T {
    edges[usize::try_from(hash(identity) % edges.len() as u64).expect("the index fits a usize")]
}

/// Every op of the cases.
fn ops() -> StdVec<Op<'static>> {
    let mut ops = every_op();
    ops.extend(u32_ops());
    ops.extend(u16_ops());
    ops.extend(len_ops());
    ops.extend(set_ops());
    ops.extend(pad_configs());
    ops.extend(streams());
    ops
}

fn u32_ops() -> impl Iterator<Item = Op<'static>> {
    U32_EDGES.into_iter().flat_map(|n| {
        [
            Op::I2cConfig { speed: Hz::new(n) },
            Op::BufWrite {
                offset: n,
                bytes: bytes(1),
            },
            Op::BufRead {
                offset: n,
                len: Len::MIN,
            },
            Op::Wait {
                channels: Channels::from(u16::MAX),
                timeout: Micros::new(n),
            },
        ]
    })
}

fn u16_ops() -> impl Iterator<Item = Op<'static>> {
    U16_EDGES.into_iter().enumerate().flat_map(|(i, n)| {
        [
            Op::SessionStart { protocol: n },
            Op::PaceTimer {
                timer: v(u8::try_from(i % 4).expect("a timer below 4")),
                x: n,
                y: u16::MAX - n,
            },
        ]
    })
}

fn len_ops() -> impl Iterator<Item = Op<'static>> {
    let reads = LEN_EDGES.into_iter().enumerate().flat_map(|(i, n)| {
        let addr = v(u8::try_from(i * 25).expect("an address fits a byte"));
        [
            Op::I2cRead { addr, len: v(n) },
            Op::I2cWriteRead {
                addr,
                bytes: bytes(1),
                len: v(n),
            },
            Op::BufRead {
                offset: 0,
                len: v(n),
            },
        ]
    });
    let writes = BYTES_EDGES.into_iter().flat_map(|n| {
        [
            Op::I2cWrite {
                addr: I2cAddr::MAX,
                bytes: bytes(n),
            },
            Op::I2cWriteRead {
                addr: I2cAddr::MIN,
                bytes: bytes(n),
                len: Len::MIN,
            },
            Op::BufWrite {
                offset: u32::MAX,
                bytes: bytes(n),
            },
        ]
    });
    reads.chain(writes)
}

fn set_ops() -> impl Iterator<Item = Op<'static>> {
    let pins = PIN_EDGES
        .into_iter()
        .zip(BLOCKS.into_iter().cycle())
        .flat_map(|(set, block)| {
            [
                Op::PinAssign {
                    pins: v(set),
                    block,
                },
                Op::PinRelease { pins: v(set) },
            ]
        });
    let channels = CHANNEL_EDGES
        .into_iter()
        .map(Channels::from)
        .flat_map(|channels| {
            [
                Op::Start { channels },
                Op::Abort { channels },
                Op::DmaStatus { channels },
            ]
        });
    let status = BLOCKS.into_iter().map(|block| Op::PioStatus { block });
    pins.chain(channels).chain(status)
}

/// A `PadConfig` with every combination of its fields' values.
fn pad_configs() -> impl Iterator<Item = Op<'static>> {
    let rows = full_product(&[4, 4, 2, 2, 2]).into_iter().enumerate();
    rows.map(|(i, c)| Op::PadConfig {
        pins: v(PIN_EDGES[i % PIN_EDGES.len()]),
        pull: [Pull::None, Pull::Up, Pull::Down, Pull::Keeper][c[0]],
        drive: [Drive::Ma2, Drive::Ma4, Drive::Ma8, Drive::Ma12][c[1]],
        slew: [Slew::Slow, Slew::Fast][c[2]],
        schmitt: [Schmitt::Off, Schmitt::On][c[3]],
        input: [Input::Off, Input::On][c[4]],
    })
}

/// Every combination of values of columns of `levels` values each.
fn full_product(levels: &[usize]) -> StdVec<StdVec<usize>> {
    levels.iter().fold(std::vec![StdVec::new()], |rows, &n| {
        rows.iter()
            .flat_map(|row| (0..n).map(move |value| [&row[..], &[value]].concat()))
            .collect()
    })
}

/// The values of a stream's endpoint column: the arena with each step, the FIFOs, the instruction memory and
/// register, and each PIO register.
const ENDPOINTS: usize = 15;
/// The values of a stream's pace column: none, each timer, and each block, state machine, and FIFO of a DREQ.
const PACES: usize = 29;

/// Streams over a covering of every pair of their choices: from, to, size, pace, and chain; the block, state machine,
/// slot, offset, channel, and count of each from the hash of its row.
fn streams() -> impl Iterator<Item = Op<'static>> {
    let rows = pairs(&[ENDPOINTS, ENDPOINTS, 3, PACES, 17]);
    rows.into_iter().enumerate().map(|(r, c)| {
        let id = |column: u64| [0x5354, r as u64, column];
        Op::Stream {
            ch: v(pick(&(0..16).collect::<StdVec<u8>>(), &id(0))),
            from: endpoint(c[0], &id(1)),
            to: endpoint(c[1], &id(2)),
            count: v(pick(&COUNT_EDGES, &id(3))),
            size: [Size::Byte, Size::Halfword, Size::Word][c[2]],
            pace: pace(c[3]),
            chain_to: c[4]
                .checked_sub(1)
                .map(|n| v(u8::try_from(n).expect("a channel below 16"))),
        }
    })
}

fn endpoint(value: usize, identity: &[u64; 3]) -> Endpoint {
    let h = hash(identity);
    let block = BLOCKS[usize::try_from(h % 3).expect("a block index below 3")];
    let sm: Sm = v(u8::try_from(h / 3 % 4).expect("a state machine below 4"));
    let offset = pick(&U32_EDGES, identity);
    let regs = [
        PioReg::Ctrl,
        PioReg::Fdebug,
        PioReg::IrqForce,
        PioReg::Irq,
        PioReg::InputSyncBypass,
        PioReg::ClkDiv(sm),
        PioReg::ExecCtrl(sm),
        PioReg::ShiftCtrl(sm),
        PioReg::PinCtrl(sm),
    ];
    match value {
        0 => Endpoint::Arena {
            offset,
            step: Step::Fixed,
        },
        1 => Endpoint::Arena {
            offset,
            step: Step::Increment,
        },
        2 => Endpoint::TxFifo { block, sm },
        3 => Endpoint::RxFifo { block, sm },
        4 => Endpoint::InstrMem {
            block,
            slot: v(u8::try_from(h / 12 % 32).expect("a slot below 32")),
        },
        5 => Endpoint::SmInstr { block, sm },
        reg => Endpoint::PioReg {
            block,
            reg: regs[reg - 6],
        },
    }
}

fn pace(value: usize) -> Pace {
    match value {
        0 => Pace::None,
        1..=4 => Pace::Timer(v(u8::try_from(value - 1).expect("a timer below 4"))),
        dreq => {
            let n = dreq - 5;
            let fifo = if n % 2 == 0 { Fifo::Tx } else { Fifo::Rx };
            Pace::Dreq(
                BLOCKS[n / 8],
                v(u8::try_from(n / 2 % 4).expect("a state machine below 4")),
                fifo,
            )
        }
    }
}

/// Every result of the cases.
fn results() -> StdVec<OpResult<'static>> {
    let mut results = every_result();
    results.extend(u32_results());
    results.extend(u16_results());
    results.extend([0, 1, 127, 128, 16_383, 16_384].map(|len| OpResult::Data(&FILL[..len])));
    results.extend([0, 1, 15, 16].into_iter().flat_map(lists));
    results
}

fn u32_results() -> impl Iterator<Item = OpResult<'static>> {
    U32_EDGES
        .into_iter()
        .map(|n| OpResult::Aborted { source: n })
        .chain(U32_EDGES.into_iter().map(|n| {
            OpResult::PioStatus(PioStatus {
                flevel: n,
                fdebug: u32::MAX - n,
                irq: n.to_le_bytes()[0],
                ..PIO_STATUS
            })
        }))
}

fn u16_results() -> impl Iterator<Item = OpResult<'static>> {
    let ids = ["", "0", LONGEST_ID];
    U16_EDGES.into_iter().enumerate().flat_map(move |(i, n)| {
        let session = SessionInfo {
            protocol: n,
            build_id: v(ids[i % 3]),
            arena_bytes: U32_EDGES[i],
            max_request: n,
            max_response: u16::MAX - n,
            channels: Channels::from(n),
            timers: v(u8::try_from(i * 3).expect("a timer count fits a byte")),
        };
        [
            OpResult::ProtocolMismatch { firmware: n },
            OpResult::Session(session),
        ]
    })
}

/// A `DmaStatus` and a `Timeout` of the first `n` channels, their remaining counts at the varint edges.
fn lists(n: u8) -> [OpResult<'static>; 2] {
    let remaining = |c: u8| U32_EDGES[usize::from(c) % U32_EDGES.len()];
    let channels = (0..n).map(|c| (v::<_, Channel>(c), remaining(c)));
    let states = [ChannelState::Idle, ChannelState::Busy];
    let flags = [ErrorFlag::Clear, ErrorFlag::Set];
    [
        OpResult::DmaStatus(
            channels
                .clone()
                .map(|(channel, remaining)| ChannelStatus {
                    channel,
                    state: states[usize::from(channel.get() % 2)],
                    remaining,
                    read_error: flags[usize::from(channel.get() / 2 % 2)],
                    write_error: flags[usize::from(channel.get() / 4 % 2)],
                })
                .collect(),
        ),
        OpResult::Timeout {
            remaining: channels
                .map(|(channel, remaining)| ChannelCount { channel, remaining })
                .collect(),
        },
    ]
}

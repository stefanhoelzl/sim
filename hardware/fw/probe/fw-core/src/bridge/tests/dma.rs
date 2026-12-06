//! The DMA ops: the table of valid streams, alignment and bounds, configured channels, `Start`, `Wait`, `Abort`, and
//! the pacing timers.

use super::fake::{Clock, Event};
use super::{ARENA, Rig, bch};
use crate::bridge::{Address, ChannelConfig, ReadReg, WriteReg};
use fw_protocol::{
    Block, Channel, ChannelCount, Channels, Count, Endpoint, ErrorFlag, Fifo, MAX_WAIT, Micros, Op,
    OpResult, Pace, PioReg, Size, Slot, Sm, Step, Timer,
};
use std::vec::Vec;

/// `EN`, both error flags written 1, and `TREQ_SEL` `PERMANENT` (63): the bits of every unpaced stream.
const UNPACED: u32 = 1 | 0x6000_0000 | 63 << 17;
/// `DATA_SIZE` word.
const WORD: u32 = 2 << 2;
/// `INCR_READ`.
const INCR_READ: u32 = 1 << 4;
/// `INCR_WRITE`.
const INCR_WRITE: u32 = 1 << 6;
/// Each transfer size with its `DATA_SIZE` bits.
const SIZES: [(Size, u32); 3] = [
    (Size::Byte, 0),
    (Size::Halfword, 1 << 2),
    (Size::Word, WORD),
];

fn ch(n: u8) -> Channel {
    Channel::try_from(n).expect("channel n exists")
}

fn set(ns: &[u8]) -> Channels {
    ns.iter().map(|&n| ch(n)).collect()
}

fn sm(n: u8) -> Sm {
    Sm::try_from(n).expect("sm n exists")
}

fn arena(offset: u32) -> Endpoint {
    Endpoint::Arena {
        offset,
        step: Step::Increment,
    }
}

fn tx(block: Block, n: u8) -> Endpoint {
    Endpoint::TxFifo { block, sm: sm(n) }
}

fn rx(block: Block, n: u8) -> Endpoint {
    Endpoint::RxFifo { block, sm: sm(n) }
}

/// An unpaced, unchained `Stream` on channel `n`.
fn stream(n: u8, from: Endpoint, to: Endpoint, count: u32, size: Size) -> Op<'static> {
    Op::Stream {
        ch: ch(n),
        from,
        to,
        count: Count::try_from(count).expect("the count is in range"),
        size,
        pace: Pace::None,
        chain_to: None,
    }
}

/// A word stream of one transfer from the arena to PIO0's state machine 0 on channel `n`.
fn simple(n: u8) -> Op<'static> {
    one_word(n, Pace::None, None)
}

/// A word stream of one transfer from the arena to PIO0's state machine 0 on channel `n`, paced by `pace`, and
/// chained to `chain_to`.
fn one_word(n: u8, pace: Pace, chain_to: Option<u8>) -> Op<'static> {
    Op::Stream {
        ch: ch(n),
        from: arena(0),
        to: tx(Block::Pio0, 0),
        count: Count::MIN,
        size: Size::Word,
        pace,
        chain_to: chain_to.map(ch),
    }
}

/// `simple(n)` that triggers channel `to` when it finishes.
fn chained(n: u8, to: u8) -> Op<'static> {
    one_word(n, Pace::None, Some(to))
}

/// `simple(0)` paced by `pace`.
fn paced(pace: Pace) -> Op<'static> {
    one_word(0, pace, None)
}

/// The channel programming the last `Stream` wrote.
fn configured(rig: &mut Rig<'_>) -> ChannelConfig {
    rig.hw
        .take()
        .into_iter()
        .find_map(|e| match e {
            Event::DmaConfigure(_, config) => Some(config),
            _ => None,
        })
        .expect("the stream configured a channel")
}

/// `Stream`'s answer to `op` and, when it's done, the programming it wrote.
fn program<'r>(rig: &'r mut Rig<'_>, op: Op<'_>) -> Result<ChannelConfig, OpResult<'r>> {
    if rig.one(op) == OpResult::Done {
        Ok(configured(rig))
    } else {
        Err(rig.last())
    }
}

fn config(read: Address, write: Address, count: u32, ctrl: u32) -> ChannelConfig {
    ChannelConfig {
        read,
        write,
        count: Count::try_from(count).expect("the count is in range"),
        ctrl,
    }
}

#[test]
fn arena_to_tx_fifo_moves_8_16_or_32_bits_from_an_incrementing_arena() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    for (size, bits) in SIZES {
        let op = stream(0, arena(16), tx(Block::Pio0, 1), 4, size);
        let expected = config(
            Address::Arena(16),
            Address::Bus(0x5020_0014),
            4,
            UNPACED | bits | INCR_READ,
        );
        assert_eq!(program(&mut rig, op), Ok(expected), "{size:?}");
    }
    let fixed = Endpoint::Arena {
        offset: 16,
        step: Step::Fixed,
    };
    let neighbour = stream(0, fixed, tx(Block::Pio0, 1), 4, Size::Byte);
    assert_eq!(program(&mut rig, neighbour), Err(OpResult::InvalidStream));
}

#[test]
fn rx_fifo_to_arena_moves_8_16_or_32_bits_into_an_incrementing_arena() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    for (size, bits) in SIZES {
        let op = stream(2, rx(Block::Pio1, 3), arena(32), 8, size);
        let ctrl = UNPACED | bits | INCR_WRITE | 2 << 13;
        let expected = config(Address::Bus(0x5030_002C), Address::Arena(32), 8, ctrl);
        assert_eq!(program(&mut rig, op), Ok(expected), "{size:?}");
    }
    let fixed = Endpoint::Arena {
        offset: 32,
        step: Step::Fixed,
    };
    let neighbour = stream(2, rx(Block::Pio1, 3), fixed, 8, Size::Halfword);
    assert_eq!(program(&mut rig, neighbour), Err(OpResult::InvalidStream));
}

#[test]
fn arena_to_instr_mem_moves_words_with_both_addresses_incrementing() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let to = Endpoint::InstrMem {
        block: Block::Pio2,
        slot: Slot::try_from(5).expect("slot 5 exists"),
    };
    let ctrl = UNPACED | WORD | INCR_READ | INCR_WRITE | 1 << 13;
    let expected = config(Address::Arena(0), Address::Bus(0x5040_005C), 3, ctrl);
    assert_eq!(
        program(&mut rig, stream(1, arena(0), to, 3, Size::Word)),
        Ok(expected)
    );
    let neighbour = stream(1, arena(0), to, 3, Size::Halfword);
    assert_eq!(program(&mut rig, neighbour), Err(OpResult::InvalidStream));
    let fixed = Endpoint::Arena {
        offset: 0,
        step: Step::Fixed,
    };
    let neighbour = stream(1, fixed, to, 3, Size::Word);
    assert_eq!(
        program(&mut rig, neighbour),
        Err(OpResult::InvalidStream),
        "a fixed arena"
    );
}

#[test]
fn arena_to_sm_instr_moves_words_to_a_fixed_address() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let to = Endpoint::SmInstr {
        block: Block::Pio0,
        sm: sm(1),
    };
    let ctrl = UNPACED | WORD | INCR_READ;
    let expected = config(Address::Arena(8), Address::Bus(0x5020_00F0), 2, ctrl);
    assert_eq!(
        program(&mut rig, stream(0, arena(8), to, 2, Size::Word)),
        Ok(expected)
    );
    let neighbour = stream(0, arena(8), to, 2, Size::Byte);
    assert_eq!(program(&mut rig, neighbour), Err(OpResult::InvalidStream));
    let fixed = Endpoint::Arena {
        offset: 8,
        step: Step::Fixed,
    };
    let neighbour = stream(0, fixed, to, 2, Size::Word);
    assert_eq!(
        program(&mut rig, neighbour),
        Err(OpResult::InvalidStream),
        "a fixed arena"
    );
}

#[test]
fn arena_to_pio_reg_moves_words_from_a_fixed_or_incrementing_arena() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let to = Endpoint::PioReg {
        block: Block::Pio1,
        reg: PioReg::ClkDiv(sm(2)),
    };
    let fixed = Endpoint::Arena {
        offset: 4,
        step: Step::Fixed,
    };
    let reg = Address::Bus(0x5030_00F8);
    assert_eq!(
        program(&mut rig, stream(0, fixed, to, 10, Size::Word)),
        Ok(config(Address::Arena(4), reg, 10, UNPACED | WORD))
    );
    assert_eq!(
        program(&mut rig, stream(0, arena(4), to, 10, Size::Word)),
        Ok(config(
            Address::Arena(4),
            reg,
            10,
            UNPACED | WORD | INCR_READ
        ))
    );
    let neighbour = stream(0, arena(4), to, 10, Size::Halfword);
    assert_eq!(program(&mut rig, neighbour), Err(OpResult::InvalidStream));
}

#[test]
fn rx_fifo_to_tx_fifo_moves_words_between_fixed_addresses() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let op = stream(0, rx(Block::Pio0, 0), tx(Block::Pio1, 1), 5, Size::Word);
    let expected = config(
        Address::Bus(0x5020_0020),
        Address::Bus(0x5030_0014),
        5,
        UNPACED | WORD,
    );
    assert_eq!(program(&mut rig, op), Ok(expected));
    let neighbour = stream(0, rx(Block::Pio0, 0), tx(Block::Pio1, 1), 5, Size::Halfword);
    assert_eq!(program(&mut rig, neighbour), Err(OpResult::InvalidStream));
}

#[test]
fn rx_fifo_to_pio_reg_moves_words_between_fixed_addresses() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let to = Endpoint::PioReg {
        block: Block::Pio0,
        reg: PioReg::Ctrl,
    };
    let op = stream(0, rx(Block::Pio2, 2), to, 5, Size::Word);
    let expected = config(
        Address::Bus(0x5040_0028),
        Address::Bus(0x5020_0000),
        5,
        UNPACED | WORD,
    );
    assert_eq!(program(&mut rig, op), Ok(expected));
    let neighbour = stream(0, rx(Block::Pio2, 2), to, 5, Size::Byte);
    assert_eq!(program(&mut rig, neighbour), Err(OpResult::InvalidStream));
}

#[test]
fn a_stream_from_a_tx_fifo_or_between_two_arena_ends_is_invalid() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let from_tx = stream(0, tx(Block::Pio0, 0), arena(0), 1, Size::Word);
    assert_eq!(rig.one(from_tx), OpResult::InvalidStream);
    assert_eq!(
        rig.one(stream(0, arena(0), arena(64), 1, Size::Word)),
        OpResult::InvalidStream
    );
    assert_eq!(
        rig.one(stream(
            0,
            rx(Block::Pio0, 0),
            rx(Block::Pio0, 1),
            1,
            Size::Word
        )),
        OpResult::InvalidStream
    );
}

#[test]
fn an_arena_offset_is_a_multiple_of_the_transfer_size() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let to = tx(Block::Pio0, 0);
    assert_eq!(
        rig.one(stream(0, arena(1), to, 1, Size::Byte)),
        OpResult::Done
    );
    assert_eq!(
        rig.one(stream(0, arena(1), to, 1, Size::Halfword)),
        OpResult::InvalidStream
    );
    assert_eq!(
        rig.one(stream(0, arena(2), to, 1, Size::Halfword)),
        OpResult::Done
    );
    assert_eq!(
        rig.one(stream(0, arena(2), to, 1, Size::Word)),
        OpResult::InvalidStream
    );
    assert_eq!(
        rig.one(stream(0, arena(4), to, 1, Size::Word)),
        OpResult::Done
    );
    let from = rx(Block::Pio0, 0);
    assert_eq!(
        rig.one(stream(0, from, arena(6), 1, Size::Word)),
        OpResult::InvalidStream
    );
}

#[test]
fn an_incrementing_stream_reaches_the_arenas_end_and_not_one_transfer_past_it() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let to = tx(Block::Pio0, 0);
    assert_eq!(
        rig.one(stream(0, arena(ARENA - 16), to, 4, Size::Word)),
        OpResult::Done
    );
    assert_eq!(
        rig.one(stream(0, arena(ARENA - 16), to, 5, Size::Word)),
        OpResult::OutOfArena
    );
    let from = rx(Block::Pio0, 0);
    assert_eq!(
        rig.one(stream(0, from, arena(ARENA - 1), 1, Size::Byte)),
        OpResult::Done
    );
    assert_eq!(
        rig.one(stream(0, from, arena(ARENA - 1), 2, Size::Byte)),
        OpResult::OutOfArena
    );
}

#[test]
fn a_fixed_arena_end_needs_one_transfer_inside_the_arena() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let to = Endpoint::PioReg {
        block: Block::Pio0,
        reg: PioReg::Irq,
    };
    let fixed = |offset| Endpoint::Arena {
        offset,
        step: Step::Fixed,
    };
    assert_eq!(
        rig.one(stream(0, fixed(ARENA - 4), to, 1000, Size::Word)),
        OpResult::Done
    );
    assert_eq!(
        rig.one(stream(0, fixed(ARENA), to, 1, Size::Word)),
        OpResult::OutOfArena
    );
}

#[test]
fn a_program_reaches_the_last_instruction_slot_and_not_one_past_it() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let to = Endpoint::InstrMem {
        block: Block::Pio0,
        slot: Slot::try_from(30).expect("slot 30 exists"),
    };
    assert_eq!(
        rig.one(stream(0, arena(0), to, 2, Size::Word)),
        OpResult::Done
    );
    assert_eq!(
        rig.one(stream(0, arena(0), to, 3, Size::Word)),
        OpResult::InvalidStream
    );
}

#[test]
fn channel_7_is_a_bridge_channel_and_channel_8_isnt() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    assert_eq!(rig.one(simple(7)), OpResult::Done);
    assert_eq!(rig.one(simple(8)), OpResult::NoSuchChannel);
    assert_eq!(rig.one(chained(0, 7)), OpResult::Done);
    assert_eq!(rig.one(chained(0, 8)), OpResult::NoSuchChannel);
    let eight = set(&[8]);
    let wait = Micros::new(0);
    for op in [
        Op::Start { channels: eight },
        Op::Wait {
            channels: eight,
            timeout: wait,
        },
        Op::Abort { channels: eight },
        Op::DmaStatus { channels: eight },
    ] {
        assert_eq!(rig.one(op), OpResult::NoSuchChannel, "{op:?}");
    }
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[7])
        }),
        OpResult::Done
    );
}

#[test]
fn a_chain_to_an_unconfigured_channel_answers_not_configured() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    assert_eq!(rig.one(chained(0, 3)), OpResult::NotConfigured);
    rig.one(simple(3));
    assert_eq!(rig.one(chained(0, 3)), OpResult::Done);
    assert_eq!(configured(&mut rig).ctrl >> 13 & 0xF, 3, "CHAIN_TO");
}

#[test]
fn a_start_of_an_unconfigured_channel_answers_not_configured() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.one(simple(0));
    rig.hw.take();
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[0, 1])
        }),
        OpResult::NotConfigured
    );
    assert!(
        !rig.hw
            .take()
            .iter()
            .any(|e| matches!(e, Event::DmaTrigger(_)))
    );
}

#[test]
fn a_start_triggers_its_channels_at_once() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.run(&[simple(1), simple(4)]);
    rig.hw.take();
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[1, 4])
        }),
        OpResult::Done
    );
    assert_eq!(rig.hw.take().last(), Some(&Event::DmaTrigger(0b1_0010)));
}

#[test]
fn a_stream_or_start_on_a_running_channel_answers_channel_busy() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.hw.stream_ns = 1_000_000;
    rig.run(&[
        simple(2),
        Op::Start {
            channels: set(&[2]),
        },
    ]);
    assert_eq!(rig.one(simple(2)), OpResult::ChannelBusy);
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[2])
        }),
        OpResult::ChannelBusy
    );
}

/// A rig with channels 0 and 1 started, running for `ns` nanoseconds, with 9 and 3 transfers left.
fn running(clock: &Clock, ns: u64) -> Rig<'_> {
    let mut rig = Rig::open(clock);
    rig.hw.stream_ns = ns;
    rig.run(&[
        simple(0),
        simple(1),
        Op::Start {
            channels: set(&[0, 1]),
        },
    ]);
    rig.hw.channels[0].remaining = 9;
    rig.hw.channels[1].remaining = 3;
    rig.hw.take();
    rig
}

#[test]
fn a_wait_reads_its_channels_every_100_us_until_they_finish() {
    let clock = Clock::default();
    let mut rig = running(&clock, 250_000);
    let wait = Op::Wait {
        channels: set(&[0, 1]),
        timeout: Micros::new(1_000),
    };
    assert_eq!(rig.one(wait), OpResult::Done);
    assert_eq!(rig.delay.delays, [100_000; 3]);
    assert_eq!(clock.now_us(), 300);
}

#[test]
fn a_wait_past_its_timeout_answers_timeout_with_each_channels_remaining_count() {
    let clock = Clock::default();
    let mut rig = running(&clock, 10_000_000);
    let wait = Op::Wait {
        channels: set(&[0, 1]),
        timeout: Micros::new(250),
    };
    let remaining = [(0, 9), (1, 3)]
        .map(|(n, remaining)| ChannelCount {
            channel: ch(n),
            remaining,
        })
        .into_iter()
        .collect();
    assert_eq!(rig.one(wait), OpResult::Timeout { remaining });
    assert_eq!(
        rig.delay.delays,
        [100_000, 100_000, 50_000],
        "the last poll at the timeout"
    );
}

#[test]
fn a_wait_of_max_wait_waits_the_whole_second_and_one_ms_more_answers_timeout_too_long() {
    let clock = Clock::default();
    let mut rig = running(&clock, 2_000_000_000);
    let wait = |timeout| Op::Wait {
        channels: set(&[0]),
        timeout,
    };
    let remaining = [ChannelCount {
        channel: ch(0),
        remaining: 9,
    }]
    .into_iter()
    .collect();
    assert_eq!(rig.one(wait(MAX_WAIT)), OpResult::Timeout { remaining });
    assert_eq!(clock.now_us(), u64::from(MAX_WAIT.get()));
    let longer = Micros::new(MAX_WAIT.get() + 1_000);
    assert_eq!(rig.one(wait(longer)), OpResult::TimeoutTooLong);
    assert_eq!(clock.now_us(), u64::from(MAX_WAIT.get()), "no wait");
}

#[test]
fn a_start_programs_a_finished_channel_and_its_chain_target_again_before_the_trigger() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.run(&[simple(5), chained(1, 5)]);
    let programmed: Vec<Event> = rig
        .hw
        .take()
        .into_iter()
        .filter(|e| matches!(e, Event::DmaConfigure(..)))
        .collect();
    let [Event::DmaConfigure(5, _), Event::DmaConfigure(1, _)] = programmed.as_slice() else {
        panic!("the streams programmed {programmed:?}");
    };
    let mut expected = std::vec![programmed[1].clone(), programmed[0].clone()];
    expected.push(Event::DmaTrigger(0b10));
    let start = Op::Start {
        channels: set(&[1]),
    };
    for run in ["the first start", "a start after the channels finished"] {
        assert_eq!(rig.one(start), OpResult::Done, "{run}");
        let writes: Vec<Event> = rig
            .hw
            .take()
            .into_iter()
            .filter(|e| !matches!(e, Event::Read(_)))
            .collect();
        assert_eq!(writes, expected, "{run}");
    }
}

#[test]
fn a_start_whose_chain_target_an_abort_freed_answers_not_configured() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.run(&[
        simple(5),
        chained(1, 5),
        Op::Abort {
            channels: set(&[5]),
        },
    ]);
    rig.hw.take();
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[1])
        }),
        OpResult::NotConfigured
    );
    assert!(
        !rig.hw
            .take()
            .iter()
            .any(|e| matches!(e, Event::DmaConfigure(..) | Event::DmaTrigger(_)))
    );
}

#[test]
fn a_start_whose_chain_target_runs_answers_channel_busy() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.hw.stream_ns = 1_000_000;
    rig.run(&[
        simple(5),
        chained(1, 5),
        Op::Start {
            channels: set(&[5]),
        },
    ]);
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[1])
        }),
        OpResult::ChannelBusy
    );
}

#[test]
fn a_start_programs_every_channel_a_chain_reaches() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.run(&[simple(6), chained(5, 6), chained(1, 5)]);
    rig.hw.take();
    rig.one(Op::Start {
        channels: set(&[1]),
    });
    let programmed: Vec<u8> = rig
        .hw
        .take()
        .into_iter()
        .filter_map(|e| match e {
            Event::DmaConfigure(n, _) => Some(n),
            _ => None,
        })
        .collect();
    assert_eq!(programmed, [1, 5, 6]);
}

#[test]
fn a_chain_to_the_streams_own_channel_answers_invalid_stream() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.one(simple(3));
    rig.hw.take();
    assert_eq!(rig.one(chained(3, 3)), OpResult::InvalidStream);
    assert_eq!(rig.hw.take(), [], "nothing programmed");
}

#[test]
fn an_abort_clears_en_and_chain_to_on_the_channels_and_their_targets_then_writes_and_polls_chan_abort()
 {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.run(&[simple(5), chained(1, 5)]);
    let ctrl1 = rig.hw.channels[1].ctrl;
    let ctrl5 = rig.hw.channels[5].ctrl;
    rig.hw.abort_reads = 2;
    rig.hw.take();
    assert_eq!(
        rig.one(Op::Abort {
            channels: set(&[1])
        }),
        OpResult::Done
    );
    let alone = |ctrl: u32, n: u32| ctrl & !(1 | 0xF << 13) | n << 13;
    assert_eq!(
        rig.hw.take(),
        [
            Event::Read(ReadReg::DmaCtrl(bch(1))),
            Event::Write(WriteReg::DmaCtrl(bch(1)), alone(ctrl1, 1)),
            Event::Read(ReadReg::DmaCtrl(bch(5))),
            Event::Write(WriteReg::DmaCtrl(bch(5)), alone(ctrl5, 5)),
            Event::Write(WriteReg::DmaChanAbort, 0b10_0010),
            Event::Read(ReadReg::DmaChanAbort),
            Event::Read(ReadReg::DmaChanAbort),
            Event::Read(ReadReg::DmaChanAbort),
        ]
    );
}

#[test]
fn an_abort_writes_both_error_flags_0_so_a_bus_error_stays_reported() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.one(simple(1));
    // READ_ERROR and WRITE_ERROR, which a write of 1 clears.
    let errors = 1 << 30 | 1 << 29;
    rig.hw.channels[1].ctrl |= errors;
    rig.hw.take();
    rig.one(Op::Abort {
        channels: set(&[1]),
    });
    let written = rig.hw.take().into_iter().find_map(|e| match e {
        Event::Write(WriteReg::DmaCtrl(ch), value) if ch == bch(1) => Some(value),
        _ => None,
    });
    assert_eq!(written.map(|ctrl| ctrl & errors), Some(0));
    let OpResult::DmaStatus(status) = rig.one(Op::DmaStatus {
        channels: set(&[1]),
    }) else {
        panic!("DmaStatus answers the status");
    };
    assert_eq!(
        (status[0].read_error, status[0].write_error),
        (ErrorFlag::Set, ErrorFlag::Set),
        "the abort kept both flags"
    );
}

#[test]
fn an_abort_leaves_its_channels_and_their_targets_unconfigured() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.run(&[
        simple(5),
        chained(1, 5),
        simple(6),
        Op::Abort {
            channels: set(&[1]),
        },
    ]);
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[1])
        }),
        OpResult::NotConfigured
    );
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[5])
        }),
        OpResult::NotConfigured
    );
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[6])
        }),
        OpResult::Done
    );
}

#[test]
fn stop_all_leaves_no_channel_configured() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.run(&[simple(6), Op::StopAll]);
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[6])
        }),
        OpResult::NotConfigured
    );
}

#[test]
fn a_pace_timer_needs_y_at_least_1_and_x_at_most_y() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let timer = Timer::try_from(2).expect("timer 2 exists");
    let pace = |x, y| Op::PaceTimer { timer, x, y };
    assert_eq!(rig.one(pace(0, 0)), OpResult::InvalidTimer);
    assert_eq!(rig.one(pace(7, 7)), OpResult::Done);
    assert_eq!(
        rig.hw.take(),
        [Event::Write(WriteReg::DmaTimer(timer), 7 << 16 | 7)]
    );
    assert_eq!(rig.one(pace(8, 7)), OpResult::InvalidTimer);
    assert_eq!(rig.hw.take(), []);
}

#[test]
fn a_streams_pace_selects_its_transfer_request() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let treq = |rig: &mut Rig<'_>, pace| {
        rig.one(paced(pace));
        configured(rig).ctrl >> 17 & 0x3F
    };
    assert_eq!(
        treq(&mut rig, Pace::Dreq(Block::Pio2, sm(3), Fifo::Tx)),
        19,
        "PIO2_TX3"
    );
    assert_eq!(
        treq(&mut rig, Pace::Dreq(Block::Pio1, sm(1), Fifo::Rx)),
        13,
        "PIO1_RX1"
    );
    assert_eq!(treq(&mut rig, Pace::Timer(Timer::MAX)), 62, "TIMER3");
    assert_eq!(treq(&mut rig, Pace::None), 63, "PERMANENT");
}

#[test]
fn a_wait_with_no_channel_running_answers_done_at_once() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let wait = Op::Wait {
        channels: set(&[0, 7]),
        timeout: Micros::new(0),
    };
    assert_eq!(rig.one(wait), OpResult::Done);
    assert_eq!(rig.delay.delays, Vec::<u64>::new());
}

#[test]
fn a_start_of_a_channel_and_its_chain_source_answers_chain_conflict() {
    // (a): channel 5 would start from the trigger and again when channel 1 finishes.
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.run(&[simple(5), chained(1, 5)]);
    rig.hw.take();
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[1, 5])
        }),
        OpResult::ChainConflict
    );
    assert!(
        !rig.hw
            .take()
            .iter()
            .any(|e| matches!(e, Event::DmaConfigure(..) | Event::DmaTrigger(_)))
    );
}

#[test]
fn a_second_stream_chaining_to_the_same_channel_answers_invalid_stream() {
    // (b): fan-in.
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.run(&[simple(5), chained(1, 5)]);
    rig.hw.take();
    assert_eq!(rig.one(chained(2, 5)), OpResult::InvalidStream);
    assert_eq!(rig.hw.take(), [], "nothing programmed");
    assert_eq!(
        rig.one(chained(1, 5)),
        OpResult::Done,
        "the same stream again"
    );
}

#[test]
fn a_chain_that_closes_a_cycle_answers_invalid_stream() {
    // (c): 5 chains to 1, which chains to 5.
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.run(&[simple(5), chained(1, 5)]);
    rig.hw.take();
    assert_eq!(rig.one(chained(5, 1)), OpResult::InvalidStream);
    assert_eq!(rig.hw.take(), [], "nothing programmed");
}

#[test]
fn a_start_of_a_channel_that_a_running_channel_chains_to_answers_chain_conflict() {
    // (d): channel 1 runs and triggers channel 5 when it finishes.
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.hw.stream_ns = 1_000_000;
    rig.run(&[
        simple(5),
        chained(1, 5),
        Op::Start {
            channels: set(&[1]),
        },
    ]);
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[5])
        }),
        OpResult::ChainConflict
    );
    let wait = Op::Wait {
        channels: set(&[1, 5]),
        timeout: MAX_WAIT,
    };
    assert_eq!(rig.one(wait), OpResult::Done);
    assert_eq!(
        clock.now(),
        2_000_000,
        "channel 1's end started channel 5 through its CHAIN_TO"
    );
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[5])
        }),
        OpResult::Done,
        "channel 1 and the channel 5 it started finished"
    );
}

#[test]
fn a_start_of_a_channel_that_a_chain_from_a_running_channel_reaches_answers_chain_conflict() {
    // Channel 1 runs; when it finishes it triggers 2, and 2 then triggers 5.
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.hw.stream_ns = 1_000_000;
    rig.run(&[
        simple(5),
        chained(2, 5),
        chained(1, 2),
        Op::Start {
            channels: set(&[1]),
        },
    ]);
    assert_eq!(
        rig.one(Op::Start {
            channels: set(&[5])
        }),
        OpResult::ChainConflict
    );
}

#[test]
fn a_chain_that_closes_a_cycle_of_three_answers_invalid_stream() {
    // 6 would chain to 1, which chains to 5, which chains to 6.
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.run(&[simple(6), chained(5, 6), chained(1, 5)]);
    rig.hw.take();
    assert_eq!(rig.one(chained(6, 1)), OpResult::InvalidStream);
    assert_eq!(rig.hw.take(), [], "nothing programmed");
}

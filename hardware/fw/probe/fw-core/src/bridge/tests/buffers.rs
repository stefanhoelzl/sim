//! `BufWrite` and `BufRead`: the arena's bounds and `Busy`.

use super::fake::{Clock, Event};
use super::{ARENA, Rig};
use fw_protocol::{
    Block, Bytes, Channel, Channels, Count, Endpoint, Len, Op, OpResult, Pace, Size, Sm, Step,
};

fn write(offset: u32, bytes: &[u8]) -> Op<'_> {
    Op::BufWrite {
        offset,
        bytes: Bytes::try_from(bytes).expect("the bytes fit a Bytes"),
    }
}

fn read(offset: u32, len: u16) -> Op<'static> {
    Op::BufRead {
        offset,
        len: Len::try_from(len).expect("the length is in range"),
    }
}

#[test]
fn a_buf_write_copies_into_the_arena_and_a_buf_read_answers_it() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    assert_eq!(
        rig.run(&[write(100, b"abc"), read(101, 2)]),
        [OpResult::Done, OpResult::Data(b"bc")]
    );
    let copies: std::vec::Vec<_> = rig
        .hw
        .take()
        .into_iter()
        .filter(|e| matches!(e, Event::CopyIn(..) | Event::CopyOut(..)))
        .collect();
    assert_eq!(
        copies,
        [Event::CopyIn(100, b"abc".to_vec()), Event::CopyOut(101, 2)]
    );
}

#[test]
fn a_buf_write_reaches_the_arenas_last_byte_and_not_one_past_it() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    assert_eq!(rig.one(write(ARENA - 1, b"z")), OpResult::Done);
    assert_eq!(rig.one(write(ARENA - 1, b"zz")), OpResult::OutOfArena);
    assert_eq!(rig.one(write(u32::MAX, b"z")), OpResult::OutOfArena);
}

#[test]
fn a_buf_read_reaches_the_arenas_last_byte_and_not_one_past_it() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    assert_eq!(rig.one(read(ARENA - 1, 1)), OpResult::Data(&[0]));
    assert_eq!(rig.one(read(ARENA - 1, 2)), OpResult::OutOfArena);
}

#[test]
fn the_buffer_ops_answer_busy_while_any_bridge_channel_runs() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.hw.stream_ns = 1_000_000;
    let ch = Channel::try_from(7).expect("channel 7 exists");
    let sm = Sm::MIN;
    let stream = Op::Stream {
        ch,
        from: Endpoint::Arena {
            offset: 0,
            step: Step::Increment,
        },
        to: Endpoint::TxFifo {
            block: Block::Pio0,
            sm,
        },
        count: Count::MIN,
        size: Size::Word,
        pace: Pace::None,
        chain_to: None,
    };
    let start = Op::Start {
        channels: [ch].into_iter().collect::<Channels>(),
    };
    assert_eq!(rig.run(&[stream, start]), [OpResult::Done, OpResult::Done]);
    assert_eq!(rig.one(write(0, b"a")), OpResult::Busy);
    assert_eq!(rig.one(read(0, 1)), OpResult::Busy);
}

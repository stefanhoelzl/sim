use super::*;

fn lab() -> Lab {
    Lab {
        block: Block::Pio1,
        sm: Sm::try_from(2).expect("sm 2 exists"),
        tx: Channel::try_from(3).expect("channel 3 exists"),
        rx: Channel::try_from(5).expect("channel 5 exists"),
        timer: Timer::try_from(1).expect("timer 1 exists"),
        rx_at: 0x2000,
    }
}

/// The ops of `frame` on the lab, with `bytes` its arena bytes.
fn ops<'b>(frame: &Frame, bytes: &'b [u8]) -> Result<Vec<Op<'b>>, OutOfRange> {
    frame.ops(&lab(), bytes)
}

fn word(n: u32) -> Count {
    Count::try_from(n).expect("n words are a count")
}

#[test]
fn each_register_is_a_register_of_the_labs_block_and_state_machine() {
    let lab = lab();
    let sm = lab.sm;
    let mut frame = Frame::new();
    for (reg, pio_reg) in [
        (Reg::Ctrl, PioReg::Ctrl),
        (Reg::ClkDiv, PioReg::ClkDiv(sm)),
        (Reg::ExecCtrl, PioReg::ExecCtrl(sm)),
        (Reg::ShiftCtrl, PioReg::ShiftCtrl(sm)),
        (Reg::PinCtrl, PioReg::PinCtrl(sm)),
    ] {
        frame.write(&lab, &Write::Reg(reg, vec![9]));
        assert_eq!(
            frame.parts.last(),
            Some(&Part::Write {
                to: Endpoint::PioReg {
                    block: Block::Pio1,
                    reg: pio_reg
                },
                at: frame.words.len() - 1,
                count: 1,
                pace: Pace::None,
            })
        );
    }
}

#[test]
fn each_write_is_its_own_stream_start_and_wait_after_one_buf_write() {
    let lab = lab();
    let sm = lab.sm;
    let mut frame = Frame::new();
    frame.lead(Op::StopAll);
    frame.write(&lab, &Write::Reg(Reg::ShiftCtrl, vec![1, 2]));
    frame.write(&lab, &Write::Forced(vec![0xA042], Pacing::HalfBit));
    frame.op(Op::SessionStop);
    frame.load(&lab, &[0xE000, 0xE001]);
    let ch = Channels::from_iter([lab.tx]);
    let start = Op::Start { channels: ch };
    let wait = Op::Wait {
        channels: ch,
        timeout: WAIT,
    };
    let bytes = frame.bytes();
    let ops = ops(&frame, &bytes).expect("the frame's ops are in range");
    assert_eq!(ops[0], Op::StopAll, "a lead op runs before the BufWrite");
    assert!(
        matches!(ops[1], Op::BufWrite { offset: FRAME_AT, bytes } if bytes.get().len() == 4 * 5)
    );
    assert_eq!(
        ops[2..9],
        [
            stream(
                lab.tx,
                arena(0, Step::Increment),
                Endpoint::PioReg {
                    block: Block::Pio1,
                    reg: PioReg::ShiftCtrl(sm)
                },
                word(2),
                Pace::None
            ),
            start,
            wait,
            stream(
                lab.tx,
                arena(8, Step::Increment),
                Endpoint::SmInstr {
                    block: Block::Pio1,
                    sm
                },
                word(1),
                Pace::Timer(lab.timer)
            ),
            start,
            wait,
            Op::SessionStop,
        ]
    );
    assert_eq!(ops.len(), 2 + 3 + 3 + 1 + 3, "the load is a triple too");
}

#[test]
fn a_program_loads_from_slot_0_out_of_the_frames_words() {
    let lab = lab();
    let mut frame = Frame::new();
    frame.write(&lab, &Write::Reg(Reg::Ctrl, vec![1]));
    frame.load(&lab, &[0xE000, 0xE001]);
    let to = Endpoint::InstrMem {
        block: Block::Pio1,
        slot: Slot::MIN,
    };
    let load = stream(lab.tx, arena(4, Step::Increment), to, word(2), Pace::None);
    assert_eq!(
        ops(&frame, &frame.bytes()).expect("the frame's ops are in range")[4],
        load
    );
}

#[test]
fn a_batch_streams_its_words_to_the_tx_fifo_and_its_answers_to_the_arena() {
    let lab = lab();
    let both = Channels::from_iter([lab.tx, lab.rx]);
    let frame = Frame::batch(vec![1, 2, 3]);
    let bytes = frame.bytes();
    let ops = ops(&frame, &bytes).expect("the batch's ops are in range");
    let dreq = |fifo| Pace::Dreq(Block::Pio1, lab.sm, fifo);
    assert!(
        matches!(ops[0], Op::BufWrite { offset: FRAME_AT, bytes } if bytes.get()[..4] == [1, 0, 0, 0])
    );
    assert_eq!(
        ops[1..],
        [
            stream(
                lab.tx,
                arena(FRAME_AT, Step::Increment),
                Endpoint::TxFifo {
                    block: Block::Pio1,
                    sm: lab.sm
                },
                word(3),
                dreq(Fifo::Tx)
            ),
            stream(
                lab.rx,
                Endpoint::RxFifo {
                    block: Block::Pio1,
                    sm: lab.sm
                },
                arena(0x2000, Step::Increment),
                word(3),
                dreq(Fifo::Rx)
            ),
            Op::Start { channels: both },
            Op::Wait {
                channels: both,
                timeout: WAIT
            },
            Op::BufRead {
                offset: 0x2000,
                len: Len::try_from(12).expect("12 is a length")
            },
        ]
    );
}

#[test]
fn a_batch_after_other_steps_streams_only_its_own_words() {
    let lab = lab();
    let mut frame = Frame::new();
    frame.write(&lab, &Write::Reg(Reg::Ctrl, vec![0, 1]));
    frame.add_batch(vec![7, 8, 9]);
    let bytes = frame.bytes();
    let ops = ops(&frame, &bytes).expect("the two batches' ops are in range");
    assert!(
        matches!(ops[0], Op::BufWrite { offset: FRAME_AT, bytes } if bytes.get().len() == 4 * 5)
    );
    assert_eq!(
        ops[4],
        stream(
            lab.tx,
            arena(FRAME_AT + 8, Step::Increment),
            Endpoint::TxFifo {
                block: Block::Pio1,
                sm: lab.sm
            },
            word(3),
            Pace::Dreq(Block::Pio1, lab.sm, Fifo::Tx)
        )
    );
    assert_eq!(
        ops[8],
        Op::BufRead {
            offset: 0x2000,
            len: Len::try_from(12).expect("12 is a length")
        }
    );
    assert_eq!(ops.len(), 1 + 3 + 5);
}

#[test]
fn a_frame_without_words_or_with_an_empty_write_has_no_ops() {
    let empty = Frame::new();
    assert_eq!(
        ops(&empty, &empty.bytes()),
        Err(OutOfRange),
        "a BufWrite has at least one byte"
    );
    let mut frame = Frame::new();
    frame.write(&lab(), &Write::Reg(Reg::Ctrl, vec![1]));
    frame.write(&lab(), &Write::Forced(Vec::new(), Pacing::Now));
    assert_eq!(
        ops(&frame, &frame.bytes()),
        Err(OutOfRange),
        "a stream has at least one transfer"
    );
}

#[test]
fn a_batch_has_at_least_one_word_and_reads_at_most_65535_bytes() {
    assert_eq!(batch(&lab(), FRAME_AT, 0), Err(OutOfRange));
    assert_eq!(batch(&lab(), FRAME_AT, 16_384), Err(OutOfRange));
    assert_eq!(batch(&lab(), FRAME_AT, 16_383).map(|ops| ops.len()), Ok(5));
}

#[test]
fn a_wait_waits_twice_the_longest_batch_below_the_bridges_limit() {
    assert_eq!(WAIT, Micros::new(500_000));
    assert_eq!(u32::from(WAIT), 2 * 1000 * BATCH_MS);
    assert!(WAIT < fw_protocol::MAX_WAIT);
}

#[test]
fn a_word_offset_outside_a_u32_is_out_of_range() {
    assert_eq!(word_offset(1024, 0), Ok(1024));
    assert_eq!(word_offset(1024, 3), Ok(1024 + 12));
    assert_eq!(word_offset(0, 1 << 30), Err(OutOfRange), "4 GiB");
    assert_eq!(
        word_offset(1024, (1 << 30) - 256),
        Err(OutOfRange),
        "4 GiB with the offset"
    );
    assert_eq!(word_offset(1024, (1 << 30) - 257), Ok(u32::MAX - 3));
    assert_eq!(word_offset(0, usize::MAX), Err(OutOfRange));
}

#[test]
fn a_step_whose_words_start_past_a_u32_offset_is_out_of_range() {
    for part in [
        Part::Write {
            to: Endpoint::SmInstr {
                block: Block::Pio1,
                sm: Sm::MIN,
            },
            at: 1 << 30,
            count: 1,
            pace: Pace::None,
        },
        Part::Batch {
            at: 1 << 30,
            count: 1,
        },
    ] {
        let frame = Frame {
            lead: Vec::new(),
            at: FRAME_AT,
            words: vec![0],
            parts: vec![part],
        };
        assert_eq!(ops(&frame, &frame.bytes()), Err(OutOfRange), "{frame:?}");
    }
}

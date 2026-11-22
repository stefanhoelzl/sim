//! The requests of the driver as data: a frame puts its words into the arena with one `BufWrite`, then runs its
//! steps in order.
//!
//! Streams that one `Start` starts run at the same time, so every register write and every group of forced
//! instructions is its own `Stream`, `Start`, and `Wait` on one bridge channel: ops run in order and a `Wait` ends
//! before the next op, so the writes land in the order of the steps. A batch is the one step with two streams, the TX
//! words to the program's TX FIFO and its answers from the RX FIFO to the arena, both paced by the state machine's
//! DMA requests. A batch is a frame of its own, or the last step of a resubmission, after the resume's steps.

use super::program::{BATCH_MS, Pacing, Reg, Write};
use fw_protocol::{
    Block, Bytes, Channel, Channels, Count, Endpoint, Fifo, Len, Micros, Op, OutOfRange, Pace,
    PioReg, Size, Slot, Sm, Step, Timer,
};

/// Where every frame's words go in the arena, since frames run one at a time. A frame's words, a resubmission's with
/// the resume's and its batch's, are at most one request's bytes, so they end before a batch's answers.
pub(super) const FRAME_AT: u32 = 0;
/// How long a `Wait` waits: twice the longest batch, and below `MAX_WAIT`.
pub(super) const WAIT: Micros = Micros::new(2 * 1000 * BATCH_MS);

/// What the driver uses of the bridge session: a block's state machine, two bridge channels, a pacing timer, and
/// where a batch's answers go in the arena.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Lab {
    /// The block.
    pub(super) block: Block,
    /// The state machine.
    pub(super) sm: Sm,
    /// The channel of every write and of a batch's TX stream.
    pub(super) tx: Channel,
    /// The channel of a batch's RX stream.
    pub(super) rx: Channel,
    /// The timer that paces forced instructions at half bits.
    pub(super) timer: Timer,
    /// Where a batch's answers go in the arena: after the longest TX words a request carries.
    pub(super) rx_at: u32,
}

/// One step of a frame.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    /// A stream of `count` of the frame's words from word `at` on to `to`, then `Start` and `Wait`.
    Write {
        /// Where the words go.
        to: Endpoint,
        /// The first word.
        at: usize,
        /// The number of words.
        count: usize,
        /// What paces the stream.
        pace: Pace,
    },
    /// The batch of `count` of the frame's words from word `at` on: the TX and RX streams, `Start`, `Wait`, and
    /// `BufRead` of the answers.
    Batch {
        /// The first word.
        at: usize,
        /// The number of words.
        count: usize,
    },
    /// Another op.
    Op(Op<'static>),
}

/// A request of the driver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Frame {
    /// The ops before its `BufWrite`, which a running bridge channel would refuse.
    lead: Vec<Op<'static>>,
    /// Where its words go in the arena.
    at: u32,
    /// Its words.
    words: Vec<u32>,
    /// Its parts after the `BufWrite`.
    parts: Vec<Part>,
}

/// `T`'s value of the number `n`.
fn number<R: TryFrom<usize>, T: TryFrom<R, Error = OutOfRange>>(n: usize) -> Result<T, OutOfRange> {
    R::try_from(n).or(Err(OutOfRange)).and_then(T::try_from)
}

impl Frame {
    /// A frame whose words go to `FRAME_AT`.
    pub(super) const fn new() -> Self {
        Self {
            lead: Vec::new(),
            at: FRAME_AT,
            words: Vec::new(),
            parts: Vec::new(),
        }
    }

    /// The lone batch of the TX words `words`.
    pub(super) fn batch(words: Vec<u32>) -> Self {
        let mut frame = Self::new();
        frame.add_batch(words);
        frame
    }

    /// Adds the step of the batch of the TX words `words`.
    pub(super) fn add_batch(&mut self, words: Vec<u32>) {
        let at = self.words.len();
        let count = words.len();
        self.words.extend(words);
        self.parts.push(Part::Batch { at, count });
    }

    /// Adds `op` before the `BufWrite`.
    pub(super) fn lead(&mut self, op: Op<'static>) {
        self.lead.push(op);
    }

    /// Adds a step that streams `words` to `to`.
    fn stream(&mut self, to: Endpoint, words: impl IntoIterator<Item = u32>, pace: Pace) {
        let at = self.words.len();
        self.words.extend(words);
        let count = self.words.len() - at;
        self.parts.push(Part::Write {
            to,
            at,
            count,
            pace,
        });
    }

    /// Adds the step of `write` to the state machine of `lab`.
    pub(super) fn write(&mut self, lab: &Lab, write: &Write) {
        match write {
            Write::Reg(reg, values) => {
                let reg = match reg {
                    Reg::Ctrl => PioReg::Ctrl,
                    Reg::ClkDiv => PioReg::ClkDiv(lab.sm),
                    Reg::ExecCtrl => PioReg::ExecCtrl(lab.sm),
                    Reg::ShiftCtrl => PioReg::ShiftCtrl(lab.sm),
                    Reg::PinCtrl => PioReg::PinCtrl(lab.sm),
                };
                let to = Endpoint::PioReg {
                    block: lab.block,
                    reg,
                };
                self.stream(to, values.iter().copied(), Pace::None);
            }
            Write::Forced(instructions, pacing) => {
                let pace = match pacing {
                    Pacing::Now => Pace::None,
                    Pacing::HalfBit => Pace::Timer(lab.timer),
                };
                let to = Endpoint::SmInstr {
                    block: lab.block,
                    sm: lab.sm,
                };
                self.stream(to, instructions.iter().copied().map(u32::from), pace);
            }
        }
    }

    /// Adds the step that loads `code` into the instruction memory of `lab`'s block from slot 0.
    pub(super) fn load(&mut self, lab: &Lab, code: &[u16]) {
        let to = Endpoint::InstrMem {
            block: lab.block,
            slot: Slot::MIN,
        };
        self.stream(to, code.iter().copied().map(u32::from), Pace::None);
    }

    /// Adds `op`.
    pub(super) fn op(&mut self, op: Op<'static>) {
        self.parts.push(Part::Op(op));
    }

    /// The arena bytes of its words.
    pub(super) fn bytes(&self) -> Vec<u8> {
        self.words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    /// Its ops on `lab`, with `bytes` its arena bytes.
    ///
    /// # Errors
    ///
    /// [`OutOfRange`] for a frame without words, or with a stream count or a read length outside its type.
    pub(super) fn ops<'b>(&self, lab: &Lab, bytes: &'b [u8]) -> Result<Vec<Op<'b>>, OutOfRange> {
        let mut ops = self.lead.clone();
        ops.push(Op::BufWrite {
            offset: self.at,
            bytes: Bytes::try_from(bytes)?,
        });
        for part in &self.parts {
            ops.extend(self.part(lab, part)?);
        }
        Ok(ops)
    }

    /// The ops of `part`.
    fn part(&self, lab: &Lab, part: &Part) -> Result<Vec<Op<'static>>, OutOfRange> {
        match part {
            Part::Write {
                to,
                at,
                count,
                pace,
            } => {
                let from = arena(word_offset(self.at, *at)?, Step::Increment);
                let ch = Channels::from_iter([lab.tx]);
                number::<u32, Count>(*count).map(|count| {
                    vec![
                        stream(lab.tx, from, *to, count, *pace),
                        Op::Start { channels: ch },
                        Op::Wait {
                            channels: ch,
                            timeout: WAIT,
                        },
                    ]
                })
            }
            Part::Batch { at, count } => batch(lab, word_offset(self.at, *at)?, *count),
            Part::Op(op) => Ok(vec![*op]),
        }
    }
}

/// The arena offset of word `n` of words at the arena offset `at`.
///
/// # Errors
///
/// [`OutOfRange`] where the offset doesn't fit a `u32`.
fn word_offset(at: u32, n: usize) -> Result<u32, OutOfRange> {
    n.checked_mul(4)
        .and_then(|bytes| u32::try_from(bytes).ok())
        .and_then(|bytes| at.checked_add(bytes))
        .ok_or(OutOfRange)
}

/// The arena at `offset`.
const fn arena(offset: u32, step: Step) -> Endpoint {
    Endpoint::Arena { offset, step }
}

/// A stream of words on `ch`, without a chain.
const fn stream(
    ch: Channel,
    from: Endpoint,
    to: Endpoint,
    count: Count,
    pace: Pace,
) -> Op<'static> {
    Op::Stream {
        ch,
        from,
        to,
        count,
        size: Size::Word,
        pace,
        chain_to: None,
    }
}

/// The ops of a batch of `words` TX words at the arena offset `at`.
fn batch(lab: &Lab, at: u32, words: usize) -> Result<Vec<Op<'static>>, OutOfRange> {
    let both = Channels::from_iter([lab.tx, lab.rx]);
    let tx = Endpoint::TxFifo {
        block: lab.block,
        sm: lab.sm,
    };
    let rx = Endpoint::RxFifo {
        block: lab.block,
        sm: lab.sm,
    };
    let count = number::<u32, Count>(words)?;
    let len = number::<u16, Len>(words * 4)?;
    let dreq = |fifo| Pace::Dreq(lab.block, lab.sm, fifo);
    Ok(vec![
        stream(
            lab.tx,
            arena(at, Step::Increment),
            tx,
            count,
            dreq(Fifo::Tx),
        ),
        stream(
            lab.rx,
            rx,
            arena(lab.rx_at, Step::Increment),
            count,
            dreq(Fifo::Rx),
        ),
        Op::Start { channels: both },
        Op::Wait {
            channels: both,
            timeout: WAIT,
        },
        Op::BufRead {
            offset: lab.rx_at,
            len,
        },
    ])
}

#[cfg(test)]
mod tests;

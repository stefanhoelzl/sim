//! The checks as data, and the ops they share: loading a program, configuring a state machine, enabling state
//! machines, and streams between the arena and the PIO.
//!
//! A planned op holds its bounded values as raw numbers, and [`Line::op`] converts them when its batch runs, so the
//! plan has one place where a value can be outside its range.

use super::Lab;
use super::expect::Expect;
use crate::program::{FJOIN_RX, Placed, ctrl, jmp};
use fw_protocol::{
    Block, Bytes, Channel, Channels, Count, Drive, Endpoint, I2cAddr, Input, Len, Micros, Op,
    OutOfRange, Pace, Pins, PioReg, Pull, Schmitt, Size, Slew, Slot, Sm, Step,
};
use pio::Program;

/// Where a program's words go in the arena before their stream to the instruction memory.
const PROGRAM_AT: u32 = 0x000;
/// Where the register values of a state machine go: `CLKDIV`, `EXECCTRL`, `SHIFTCTRL` twice, and `PINCTRL`.
const CONFIG_AT: u32 = 0x080;
/// Where forced instructions go.
const FORCED_AT: u32 = 0x0C0;
/// Where a `CTRL` value goes.
const CTRL_AT: u32 = 0x0F0;
/// How long a `Wait` for streams that run at once waits.
pub(super) const SHORT: Micros = Micros::new(10_000);

/// A planned op, with its bounded values as raw numbers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Planned {
    /// An op without bounded values.
    Op(Op<'static>),
    /// `BufWrite`.
    Write {
        /// The arena offset.
        offset: u32,
        /// The bytes.
        bytes: Vec<u8>,
    },
    /// `BufRead`.
    Read {
        /// The arena offset.
        offset: u32,
        /// The number of bytes.
        len: usize,
    },
    /// `Stream`.
    Stream(Spec),
    /// `I2cWrite`.
    I2cWrite {
        /// The target's address.
        addr: u8,
        /// The bytes.
        bytes: Vec<u8>,
    },
    /// `I2cRead`.
    I2cRead {
        /// The target's address.
        addr: u8,
        /// The number of bytes.
        len: usize,
    },
    /// `PinAssign`.
    PinAssign {
        /// The pins, a bit each.
        pins: u64,
        /// The block.
        block: Block,
    },
    /// `PadConfig` with the pull-ups on, 4 mA, slow slew, the Schmitt trigger, and the input on.
    PullUp {
        /// The pins, a bit each.
        pins: u64,
    },
    /// A program that doesn't fit the instruction memory from this slot on; it has no op.
    Unplaced(Slot),
}

/// A planned `Stream`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Spec {
    /// The channel.
    pub(super) ch: Channel,
    /// Where it reads.
    pub(super) from: Endpoint,
    /// Where it writes.
    pub(super) to: Endpoint,
    /// The number of transfers.
    pub(super) count: usize,
    /// Their size.
    pub(super) size: Size,
    /// Its pace.
    pub(super) pace: Pace,
    /// The channel it triggers when it finishes.
    pub(super) chain_to: Option<Channel>,
}

impl Spec {
    /// A stream of `count` words from `from` to `to` on `ch`, as fast as the bus goes.
    pub(super) const fn words(ch: Channel, from: Endpoint, to: Endpoint, count: usize) -> Self {
        Self {
            ch,
            from,
            to,
            count,
            size: Size::Word,
            pace: Pace::None,
            chain_to: None,
        }
    }

    /// The stream paced by `pace`.
    pub(super) const fn paced(self, pace: Pace) -> Self {
        Self { pace, ..self }
    }

    /// The stream in transfers of `size`.
    pub(super) const fn sized(self, size: Size) -> Self {
        Self { size, ..self }
    }

    /// The stream triggering `ch` when it finishes.
    pub(super) const fn chained(self, ch: Channel) -> Self {
        Self {
            chain_to: Some(ch),
            ..self
        }
    }
}

/// `T`'s value `raw`.
fn value<R, T: TryFrom<R, Error = OutOfRange>>(raw: R) -> Result<T, OutOfRange> {
    T::try_from(raw)
}

/// `T`'s value of the length `n`, through its raw type `R`.
fn length<R: TryFrom<usize>, T: TryFrom<R, Error = OutOfRange>>(n: usize) -> Result<T, OutOfRange> {
    R::try_from(n).or(Err(OutOfRange)).and_then(T::try_from)
}

impl Planned {
    /// The op, with its raw numbers converted.
    fn op(&self) -> Result<Op<'_>, OutOfRange> {
        match self {
            Self::Op(op) => Ok(*op),
            Self::Write { offset, bytes } => {
                let offset = *offset;
                Bytes::try_from(bytes.as_slice()).map(|bytes| Op::BufWrite { offset, bytes })
            }
            Self::Read { offset, len } => {
                let offset = *offset;
                length::<u16, Len>(*len).map(|len| Op::BufRead { offset, len })
            }
            Self::Stream(spec) => length::<u32, Count>(spec.count).map(|count| Op::Stream {
                ch: spec.ch,
                from: spec.from,
                to: spec.to,
                count,
                size: spec.size,
                pace: spec.pace,
                chain_to: spec.chain_to,
            }),
            Self::I2cWrite { addr, bytes } => value(*addr).and_then(|addr: I2cAddr| {
                Bytes::try_from(bytes.as_slice()).map(|bytes| Op::I2cWrite { addr, bytes })
            }),
            Self::I2cRead { addr, len } => value(*addr)
                .and_then(|addr| length::<u16, Len>(*len).map(|len| Op::I2cRead { addr, len })),
            Self::PinAssign { pins, block } => {
                let block = *block;
                value(*pins).map(|pins: Pins| Op::PinAssign { pins, block })
            }
            Self::PullUp { pins } => value(*pins).map(|pins| Op::PadConfig {
                pins,
                pull: Pull::Up,
                drive: Drive::Ma4,
                slew: Slew::Slow,
                schmitt: Schmitt::On,
                input: Input::On,
            }),
            Self::Unplaced(_) => Err(OutOfRange),
        }
    }
}

/// A planned op and the result it must get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Line {
    /// The op.
    pub(super) planned: Planned,
    /// Its result.
    pub(super) expect: Expect,
}

impl Line {
    /// The op.
    pub(super) fn op(&self) -> Result<Op<'_>, OutOfRange> {
        self.planned.op()
    }
}

/// The lines of a batch that the host makes from data the module answered before.
pub(super) type FromRecorded = fn(&Lab, &[u8]) -> Vec<Line>;

/// A step of a check.
#[derive(Debug, Clone)]
pub(super) enum Action {
    /// Runs the ops as one batch.
    Run(Vec<Line>),
    /// Runs as one batch the lines that the function makes from the data of the last `Data` result of the action
    /// before it, or from none.
    Replay(FromRecorded),
    /// Resets the module's USB port.
    Reset,
    /// Opens a new bridge session.
    StartSession,
}

/// A check: its name, for a divergence, and its actions.
#[derive(Debug, Clone)]
pub(super) struct Check {
    /// The name.
    pub(super) name: &'static str,
    /// The actions, in order.
    pub(super) actions: Vec<Action>,
}

/// The little-endian bytes of `words`, as the arena holds them.
pub(super) fn bytes(words: &[u32]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// A state machine to configure: its block and number, its program and the slot it goes to, its register values,
/// and the instructions forced into it before its jump to the program's entry.
#[derive(Debug)]
pub(super) struct Setup {
    /// The block.
    pub(super) block: Block,
    /// The state machine.
    pub(super) sm: Sm,
    /// The program.
    pub(super) program: Program<32>,
    /// The slot the program goes to, which is also its entry.
    pub(super) slot: Slot,
    /// `SMx_CLKDIV`.
    pub(super) clkdiv: u32,
    /// The pin of `jmp pin`.
    pub(super) jmp_pin: u8,
    /// `SMx_SHIFTCTRL`.
    pub(super) shiftctrl: u32,
    /// `SMx_PINCTRL`.
    pub(super) pinctrl: u32,
    /// The instructions forced before the jump to the entry.
    pub(super) forced: Vec<u16>,
}

/// The lines of a batch, built in order.
#[derive(Debug)]
pub(super) struct Batch<'l> {
    /// The checks' share of the bridge session.
    pub(super) lab: &'l Lab,
    /// The lines so far.
    pub(super) lines: Vec<Line>,
}

impl<'l> Batch<'l> {
    /// An empty batch.
    pub(super) const fn new(lab: &'l Lab) -> Self {
        Self {
            lab,
            lines: Vec::new(),
        }
    }

    /// Adds `planned`, which must get `expect`.
    pub(super) fn line(&mut self, planned: Planned, expect: Expect) -> &mut Self {
        self.lines.push(Line { planned, expect });
        self
    }

    /// Adds `op`, which must get `expect`.
    pub(super) fn op(&mut self, op: Op<'static>, expect: Expect) -> &mut Self {
        self.line(Planned::Op(op), expect)
    }

    /// Adds `BufWrite` of `bytes` at `offset`.
    pub(super) fn write(&mut self, offset: u32, bytes: Vec<u8>) -> &mut Self {
        self.line(Planned::Write { offset, bytes }, Expect::DONE)
    }

    /// Adds `BufRead` at `offset`, which must answer `bytes`.
    pub(super) fn read(&mut self, offset: u32, bytes: Vec<u8>) -> &mut Self {
        let len = bytes.len();
        self.line(Planned::Read { offset, len }, Expect::Data(bytes))
    }

    /// Adds `Stream` of `spec`.
    pub(super) fn stream(&mut self, spec: Spec) -> &mut Self {
        self.line(Planned::Stream(spec), Expect::DONE)
    }

    /// Adds `Start` of `channels`, then `Wait` for them up to `timeout`.
    pub(super) fn run(&mut self, channels: &[Channel], timeout: Micros) -> &mut Self {
        let channels: Channels = channels.iter().copied().collect();
        self.op(Op::Start { channels }, Expect::DONE);
        self.op(Op::Wait { channels, timeout }, Expect::DONE)
    }

    /// Adds the ops that load and configure `setup`, or, for a program that doesn't fit from its slot on, a line
    /// that fails its batch before the batch is sent.
    pub(super) fn configure(&mut self, setup: &Setup) -> &mut Self {
        match Placed::new(&setup.program, setup.slot) {
            Ok(placed) => self.load(setup, &placed),
            Err(OutOfRange) => self.line(Planned::Unplaced(setup.slot), Expect::DONE),
        }
    }

    /// Adds the ops that load `placed` and configure `setup`'s state machine: the program, the registers
    /// (`SHIFTCTRL` twice, with `FJOIN_RX` changed and back, which flushes the FIFOs), and the forced instructions,
    /// ending with a jump to the program's entry.
    fn load(&mut self, setup: &Setup, placed: &Placed) -> &mut Self {
        let ch = self.lab.ch;
        let reg = |reg| Endpoint::PioReg {
            block: setup.block,
            reg,
        };
        let code: Vec<u32> = placed.code.iter().map(|&i| u32::from(i)).collect();
        let config = [
            setup.clkdiv,
            placed.execctrl(setup.jmp_pin),
            setup.shiftctrl ^ FJOIN_RX,
            setup.shiftctrl,
            setup.pinctrl,
        ];
        let mut forced: Vec<u32> = setup.forced.iter().map(|&i| u32::from(i)).collect();
        forced.push(u32::from(jmp(placed.origin.get())));
        let imem = Endpoint::InstrMem {
            block: setup.block,
            slot: placed.origin,
        };
        let sm = setup.sm;
        self.write(PROGRAM_AT, bytes(&code))
            .stream(Spec::words(ch[0], arena(PROGRAM_AT), imem, code.len()))
            .write(CONFIG_AT, bytes(&config))
            .stream(Spec::words(
                ch[1],
                arena(CONFIG_AT),
                reg(PioReg::ClkDiv(sm)),
                1,
            ))
            .stream(Spec::words(
                ch[2],
                arena(CONFIG_AT + 4),
                reg(PioReg::ExecCtrl(sm)),
                1,
            ))
            .stream(Spec::words(
                ch[3],
                arena(CONFIG_AT + 8),
                reg(PioReg::ShiftCtrl(sm)),
                2,
            ))
            .stream(Spec::words(
                ch[4],
                arena(CONFIG_AT + 16),
                reg(PioReg::PinCtrl(sm)),
                1,
            ))
            .run(&ch[..5], SHORT)
            .force(setup.block, sm, &forced)
    }

    /// Adds the ops that stream the instructions `words` to the state machine `sm` of `block`.
    pub(super) fn force(&mut self, block: Block, sm: Sm, words: &[u32]) -> &mut Self {
        let ch = self.lab.ch[0];
        let to = Endpoint::SmInstr { block, sm };
        self.write(FORCED_AT, bytes(words))
            .stream(Spec::words(ch, arena(FORCED_AT), to, words.len()))
            .run(&[ch], SHORT)
    }

    /// Adds the ops that enable the state machines of `mask` in `block`, restarting them, and disable the others.
    pub(super) fn enable(&mut self, block: Block, mask: u8) -> &mut Self {
        let ch = self.lab.ch[0];
        let to = Endpoint::PioReg {
            block,
            reg: PioReg::Ctrl,
        };
        self.write(CTRL_AT, bytes(&[ctrl(mask)]))
            .stream(Spec::words(ch, arena(CTRL_AT), to, 1))
            .run(&[ch], SHORT)
    }

    /// The batch as an action.
    pub(super) fn action(&mut self) -> Action {
        Action::Run(std::mem::take(&mut self.lines))
    }
}

/// The arena at `offset`, stepping on.
pub(super) const fn arena(offset: u32) -> Endpoint {
    Endpoint::Arena {
        offset,
        step: Step::Increment,
    }
}

/// The TX FIFO of `sm` in `block`.
pub(super) const fn tx(block: Block, sm: Sm) -> Endpoint {
    Endpoint::TxFifo { block, sm }
}

/// The RX FIFO of `sm` in `block`.
pub(super) const fn rx(block: Block, sm: Sm) -> Endpoint {
    Endpoint::RxFifo { block, sm }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::program::loopback;
    use fw_protocol::Timer;

    #[test]
    fn a_planned_value_outside_its_range_fails_its_conversion() {
        let bad = [
            Planned::Write {
                offset: 0,
                bytes: vec![],
            },
            Planned::Read { offset: 0, len: 0 },
            Planned::Stream(Spec::words(Channel::MIN, arena(0), arena(0), 0)),
            Planned::I2cWrite {
                addr: 0x80,
                bytes: vec![1],
            },
            Planned::I2cWrite {
                addr: 0x10,
                bytes: vec![],
            },
            Planned::I2cRead { addr: 0x80, len: 1 },
            Planned::I2cRead { addr: 0x10, len: 0 },
            Planned::PinAssign {
                pins: 1 << 48,
                block: Block::Pio0,
            },
            Planned::PullUp { pins: 1 << 48 },
            Planned::Unplaced(Slot::MAX),
        ];
        for planned in &bad {
            assert_eq!(planned.op(), Err(OutOfRange), "{planned:?}");
        }
    }

    #[test]
    fn a_length_past_its_raw_type_fails_its_conversion() {
        let read = Planned::Read {
            offset: 0,
            len: 70_000,
        };
        assert_eq!(read.op(), Err(OutOfRange), "past u16");
        let past_u32 = usize::try_from(u64::from(u32::MAX) + 1).expect("2 to the 32 fits a usize");
        let stream = Planned::Stream(Spec::words(Channel::MIN, arena(0), arena(0), past_u32));
        assert_eq!(stream.op(), Err(OutOfRange), "past u32");
    }

    #[test]
    fn each_builder_of_a_stream_sets_its_own_field_only() {
        let (a, b) = (Channel::MIN, Channel::MAX);
        let base = Spec::words(a, arena(4), arena(8), 3);
        let pace = Pace::Timer(Timer::MIN);
        assert_eq!(base.paced(pace), Spec { pace, ..base });
        assert_eq!(
            base.sized(Size::Byte),
            Spec {
                size: Size::Byte,
                ..base
            }
        );
        assert_eq!(
            base.chained(b),
            Spec {
                chain_to: Some(b),
                ..base
            }
        );
        assert_eq!(
            (base.size, base.pace, base.chain_to),
            (Size::Word, Pace::None, None)
        );
    }

    /// The register streams of state machine 3 of PIO1, each from its own arena word from 0x080 on.
    fn register_streams(batch: &mut Batch<'_>) {
        let reg = |reg| Endpoint::PioReg {
            block: Block::Pio1,
            reg,
        };
        let (sm, ch) = (Sm::MAX, batch.lab.ch);
        batch
            .stream(Spec::words(ch[1], arena(0x080), reg(PioReg::ClkDiv(sm)), 1))
            .stream(Spec::words(
                ch[2],
                arena(0x084),
                reg(PioReg::ExecCtrl(sm)),
                1,
            ))
            .stream(Spec::words(
                ch[3],
                arena(0x088),
                reg(PioReg::ShiftCtrl(sm)),
                2,
            ))
            .stream(Spec::words(
                ch[4],
                arena(0x090),
                reg(PioReg::PinCtrl(sm)),
                1,
            ));
    }

    #[test]
    fn configure_loads_the_program_then_writes_each_register_from_its_own_arena_word() {
        let lab = crate::hardware_test::tests::lab();
        let setup = Setup {
            block: Block::Pio1,
            sm: Sm::MAX,
            program: loopback(),
            slot: Slot::try_from(3).expect("slot 3 exists"),
            clkdiv: 0x11,
            jmp_pin: 7,
            shiftctrl: 0x33,
            pinctrl: 0x44,
            forced: vec![0xE020],
        };
        let mut batch = Batch::new(&lab);
        batch.configure(&setup);
        let placed = Placed::new(&loopback(), setup.slot).expect("the loopback fits from slot 3");
        let code: Vec<u32> = placed.code.iter().map(|&i| u32::from(i)).collect();
        let config = [0x11, placed.execctrl(7), 0x33 ^ FJOIN_RX, 0x33, 0x44];
        let sm = Sm::MAX;
        let ch = lab.ch;
        let mut expected = Batch::new(&lab);
        expected
            .write(0x000, bytes(&code))
            .stream(Spec::words(
                ch[0],
                arena(0x000),
                Endpoint::InstrMem {
                    block: Block::Pio1,
                    slot: setup.slot,
                },
                3,
            ))
            .write(0x080, bytes(&config));
        register_streams(&mut expected);
        expected
            .run(&ch[..5], SHORT)
            .write(0x0C0, bytes(&[0xE020, u32::from(jmp(3))]))
            .stream(Spec::words(
                ch[0],
                arena(0x0C0),
                Endpoint::SmInstr {
                    block: Block::Pio1,
                    sm,
                },
                2,
            ))
            .run(&ch[..1], SHORT);
        assert_eq!(batch.lines, expected.lines);
    }

    #[test]
    fn a_program_that_does_not_fit_from_its_slot_fails_its_batch() {
        let lab = crate::hardware_test::tests::lab();
        let setup = Setup {
            block: Block::Pio0,
            sm: Sm::MIN,
            program: loopback(),
            slot: Slot::MAX,
            clkdiv: 0,
            jmp_pin: 0,
            shiftctrl: 0,
            pinctrl: 0,
            forced: vec![],
        };
        let mut batch = Batch::new(&lab);
        batch.configure(&setup);
        assert_eq!(
            batch.lines,
            [Line {
                planned: Planned::Unplaced(Slot::MAX),
                expect: Expect::DONE
            }]
        );
    }
}

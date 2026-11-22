//! Step 2, the DMA checks (hardware-test.md "The hardware test"): the arena, an abort, `Busy`, each kind of stream, a
//! timer-paced stream, a chained pair, and a USB loss. Every check but the last starts with `StopAll`. The abort
//! stalls on a TX FIFO of the block PIO2, and the other PIO checks run on the block PIO1, with no pins.

use super::Lab;
use super::expect::Expect;
use super::plan::{Action, Batch, Check, Planned, SHORT, Setup, Spec, arena, bytes, rx, tx};
use crate::program::{MOV_ISR_X, PUSH, SHIFT_PLAIN, clkdiv, emitter, loopback, nop, pusher, set};
use fw_protocol::{
    Block, Channels, Endpoint, Fifo, Micros, Op, OpResult, Pace, PioReg, Size, Slot, Sm, Step,
};
use pio::{Program, SetDestination};

/// The block of the PIO checks, and its two state machines.
const BLOCK: Block = Block::Pio1;
const A: Sm = Sm::MIN;
const B: Sm = Sm::MAX;
/// The arena's source and destination of the streams.
const SRC_AT: u32 = 0x1000;
const DST_AT: u32 = 0x2000;
/// Where a word of 0 goes, and a clock divider for a stream from a FIFO.
const ZERO_AT: u32 = 0x300;
const CLKDIV_AT: u32 = 0x304;
/// A `Wait` short enough that a paced stream doesn't finish in it, and one long enough that it does.
const TOO_SHORT: Micros = Micros::new(5_000);
const LONG: Micros = Micros::new(500_000);
/// The data of a stream through the FIFOs, in bytes.
const FIFO_BYTES: usize = 16;
/// The data of a stream through the FIFOs, in words.
const FIFO_WORDS: usize = 4;
/// The data of the streams through two loopbacks in series, in words and in bytes: far more than the FIFOs hold.
const SERIES_WORDS: usize = 64;
const SERIES_BYTES: usize = 4 * SERIES_WORDS;
/// The clock divider of B when the stream into it is paced by its TX FIFO.
const SLOW_B: u16 = 16;

/// The checks of step 2.
pub(super) fn checks(lab: &Lab) -> Vec<Check> {
    vec![
        round_trip(lab),
        abort(lab),
        fifos(lab),
        instr_mem(lab),
        sm_instr(lab),
        pio_reg(lab),
        rx_to_reg(lab),
        rx_to_tx(lab),
        timer(lab),
        chained(lab),
        usb_loss(lab),
    ]
}

/// `n` bytes of a pattern that `seed` tells apart from the others.
fn pattern(n: usize, seed: u8) -> Vec<u8> {
    (0..=u8::MAX)
        .cycle()
        .take(n)
        .map(|b| b.wrapping_mul(37) ^ seed)
        .collect()
}

/// A state machine of `BLOCK` running `program` from `slot` at the full clock, without pins.
fn plain(sm: Sm, program: Program<32>, slot: Slot) -> Setup {
    Setup {
        block: BLOCK,
        sm,
        program,
        slot,
        clkdiv: clkdiv(1),
        jmp_pin: 0,
        shiftctrl: SHIFT_PLAIN,
        pinctrl: 0,
        forced: Vec::new(),
    }
}

/// A batch that starts with `StopAll`.
fn stopped(lab: &Lab) -> Batch<'_> {
    let mut batch = Batch::new(lab);
    batch.op(Op::StopAll, Expect::DONE);
    batch
}

/// The check `name` of the one batch `batch`.
fn one(name: &'static str, mut batch: Batch<'_>) -> Check {
    Check {
        name,
        actions: vec![batch.action()],
    }
}

/// Data through the arena, at its start (offset 0) and at its end.
fn round_trip(lab: &Lab) -> Check {
    let end = lab.arena_bytes - 256;
    let mut batch = stopped(lab);
    batch
        .write(0, pattern(256, 1))
        .read(0, pattern(256, 1))
        .write(end, pattern(256, 2))
        .read(end, pattern(256, 2));
    one("the arena round trip", batch)
}

/// A stream into the TX FIFO of a stopped state machine, which stalls when the FIFO is full: its `Wait` times out,
/// the buffer ops answer `Busy`, and `Abort` stops it.
fn abort(lab: &Lab) -> Check {
    let ch = lab.ch[0];
    let channels = Channels::from_iter([ch]);
    let fifo = tx(Block::Pio2, Sm::MAX);
    let mut stall = stopped(lab);
    stall
        .write(SRC_AT, pattern(256, 3))
        .stream(Spec::words(ch, arena(SRC_AT), fifo, 64).paced(Pace::Dreq(
            Block::Pio2,
            Sm::MAX,
            Fifo::Tx,
        )))
        .op(Op::Start { channels }, Expect::DONE)
        .op(
            Op::Wait {
                channels,
                timeout: TOO_SHORT,
            },
            Expect::Timeout(channels),
        );
    let mut busy = Batch::new(lab);
    busy.line(
        Planned::Write {
            offset: SRC_AT,
            bytes: vec![1],
        },
        Expect::Is(OpResult::Busy),
    );
    let mut stop = Batch::new(lab);
    stop.op(Op::Abort { channels }, Expect::DONE)
        .op(Op::DmaStatus { channels }, Expect::Idle(channels))
        .write(SRC_AT, vec![1]);
    Check {
        name: "an abort midway, and Busy",
        actions: vec![stall.action(), busy.action(), stop.action()],
    }
}

/// From the arena to a TX FIFO and from an RX FIFO to the arena, through a loopback, in each transfer size.
fn fifos(lab: &Lab) -> Check {
    let [c0, c1, ..] = lab.ch;
    let mut batch = stopped(lab);
    batch
        .configure(&plain(A, loopback(), Slot::MIN))
        .enable(BLOCK, 1 << A.get());
    for (size, width, seed) in [
        (Size::Word, 4_usize, 4),
        (Size::Halfword, 2, 5),
        (Size::Byte, 1, 6),
    ] {
        let n = 64 / width;
        batch
            .write(SRC_AT, pattern(64, seed))
            .stream(
                Spec::words(c0, arena(SRC_AT), tx(BLOCK, A), n)
                    .sized(size)
                    .paced(Pace::Dreq(BLOCK, A, Fifo::Tx)),
            )
            .stream(
                Spec::words(c1, rx(BLOCK, A), arena(DST_AT), n)
                    .sized(size)
                    .paced(Pace::Dreq(BLOCK, A, Fifo::Rx)),
            )
            .run(&[c0, c1], SHORT)
            .read(DST_AT, pattern(64, seed));
    }
    one("the arena to a TX FIFO and an RX FIFO to the arena", batch)
}

/// A program loaded to `InstrMem` runs and pushes its word.
fn instr_mem(lab: &Lab) -> Check {
    let c1 = lab.ch[1];
    let mut batch = stopped(lab);
    batch
        .configure(&plain(A, emitter(), Slot::MIN))
        .enable(BLOCK, 1 << A.get())
        .stream(
            Spec::words(c1, rx(BLOCK, A), arena(DST_AT), 1).paced(Pace::Dreq(BLOCK, A, Fifo::Rx)),
        )
        .run(&[c1], SHORT)
        .read(DST_AT, bytes(&[0xFFFF_FFEA]));
    one("a program loaded to InstrMem", batch)
}

/// `set` and `push` instructions streamed to `SmInstr` push their values.
fn sm_instr(lab: &Lab) -> Check {
    let c1 = lab.ch[1];
    let set_x = |n| u32::from(set(SetDestination::X, n));
    let instructions = [
        set_x(7),
        MOV_ISR_X.into(),
        PUSH.into(),
        set_x(9),
        MOV_ISR_X.into(),
        PUSH.into(),
    ];
    let mut batch = stopped(lab);
    batch
        .configure(&plain(B, nop(), Slot::MAX))
        .enable(BLOCK, 1 << B.get())
        .force(BLOCK, B, &instructions)
        .stream(
            Spec::words(c1, rx(BLOCK, B), arena(DST_AT), 2).paced(Pace::Dreq(BLOCK, B, Fifo::Rx)),
        )
        .run(&[c1], SHORT)
        .read(DST_AT, bytes(&[7, 9]));
    one("instructions streamed to SmInstr", batch)
}

/// A state machine configured through `PioReg` streams runs at its wrap's one slot.
fn pio_reg(lab: &Lab) -> Check {
    let mut batch = stopped(lab);
    batch
        .configure(&plain(B, nop(), Slot::MAX))
        .enable(BLOCK, 1 << B.get())
        .op(
            Op::PioStatus { block: BLOCK },
            Expect::Running {
                sm: B,
                pc: Some(Slot::MAX.get()),
            },
        );
    one("a state machine configured through PioReg", batch)
}

/// A state machine changes another one's clock divider through a stream from its RX FIFO to `PioReg`. The other's
/// stream of 200 words takes about 91 ms at the slowest clock, `clk_sys` / 65536: it doesn't finish in 5 ms, and
/// after the change it finishes within 10 ms, which the slow clock can't meet.
fn rx_to_reg(lab: &Lab) -> Check {
    let [c0, c1, c2, ..] = lab.ch;
    let slowed = Channels::from_iter([c2]);
    let slow = Setup {
        clkdiv: clkdiv(0),
        ..plain(B, pusher(), Slot::MAX)
    };
    let divider = Endpoint::PioReg {
        block: BLOCK,
        reg: PioReg::ClkDiv(B),
    };
    let mut before = stopped(lab);
    before
        .configure(&plain(A, loopback(), Slot::MIN))
        .configure(&slow)
        .write(CLKDIV_AT, bytes(&[clkdiv(1)]))
        .enable(BLOCK, 1 << A.get() | 1 << B.get())
        .stream(
            Spec::words(c2, rx(BLOCK, B), arena(DST_AT), 200).paced(Pace::Dreq(BLOCK, B, Fifo::Rx)),
        )
        .op(Op::Start { channels: slowed }, Expect::DONE)
        .op(
            Op::Wait {
                channels: slowed,
                timeout: TOO_SHORT,
            },
            Expect::Timeout(slowed),
        );
    let mut after = Batch::new(lab);
    after
        .stream(
            Spec::words(c0, arena(CLKDIV_AT), tx(BLOCK, A), 1).paced(Pace::Dreq(
                BLOCK,
                A,
                Fifo::Tx,
            )),
        )
        .stream(Spec::words(c1, rx(BLOCK, A), divider, 1).paced(Pace::Dreq(BLOCK, A, Fifo::Rx)))
        .op(
            Op::Start {
                channels: Channels::from_iter([c0, c1]),
            },
            Expect::DONE,
        )
        .op(
            Op::Wait {
                channels: Channels::from_iter([c0, c1, c2]),
                timeout: SHORT,
            },
            Expect::DONE,
        );
    Check {
        name: "an RX FIFO to PioReg",
        actions: vec![before.action(), after.action()],
    }
}

/// Two loopbacks in series through a stream from A's RX FIFO to B's TX FIFO, once paced by each DMA request. The
/// streams run together with far more words than the FIFOs hold, the one into A started first. Paced by A's RX
/// FIFO, the stream between them waits for A's output; paced by B's TX FIFO, it waits for B, which runs at a
/// sixteenth of the clock, so that its TX FIFO fills.
fn rx_to_tx(lab: &Lab) -> Check {
    let [c0, c1, c2, ..] = lab.ch;
    let mut batch = stopped(lab);
    for (pace, divider, seed) in [
        (Pace::Dreq(BLOCK, A, Fifo::Rx), 1, 7),
        (Pace::Dreq(BLOCK, B, Fifo::Tx), SLOW_B, 8),
    ] {
        let b = Setup {
            clkdiv: clkdiv(divider),
            ..plain(B, loopback(), Slot::MIN)
        };
        batch
            .configure(&plain(A, loopback(), Slot::MIN))
            .configure(&b)
            .enable(BLOCK, 1 << A.get() | 1 << B.get())
            .write(SRC_AT, pattern(SERIES_BYTES, seed))
            .stream(
                Spec::words(c0, arena(SRC_AT), tx(BLOCK, A), SERIES_WORDS).paced(Pace::Dreq(
                    BLOCK,
                    A,
                    Fifo::Tx,
                )),
            )
            .stream(Spec::words(c1, rx(BLOCK, A), tx(BLOCK, B), SERIES_WORDS).paced(pace))
            .stream(
                Spec::words(c2, rx(BLOCK, B), arena(DST_AT), SERIES_WORDS).paced(Pace::Dreq(
                    BLOCK,
                    B,
                    Fifo::Rx,
                )),
            )
            .op(
                Op::Start {
                    channels: Channels::from_iter([c0]),
                },
                Expect::DONE,
            )
            .op(
                Op::Start {
                    channels: Channels::from_iter([c1, c2]),
                },
                Expect::DONE,
            )
            .op(
                Op::Wait {
                    channels: Channels::from_iter([c0, c1, c2]),
                    timeout: SHORT,
                },
                Expect::DONE,
            )
            .read(DST_AT, pattern(SERIES_BYTES, seed));
    }
    one("an RX FIFO to a TX FIFO", batch)
}

/// A stream paced by a timer at `clk_sys` / 65535, about 2.2 kHz: 100 transfers don't finish in 5 ms and do in
/// 500 ms.
fn timer(lab: &Lab) -> Check {
    let ch = lab.ch[0];
    let channels = Channels::from_iter([ch]);
    let zero = Endpoint::Arena {
        offset: ZERO_AT,
        step: Step::Fixed,
    };
    let irq_force = Endpoint::PioReg {
        block: BLOCK,
        reg: PioReg::IrqForce,
    };
    let mut paced = stopped(lab);
    paced
        .op(
            Op::PaceTimer {
                timer: lab.timer,
                x: 1,
                y: u16::MAX,
            },
            Expect::DONE,
        )
        .write(ZERO_AT, bytes(&[0]))
        .stream(Spec::words(ch, zero, irq_force, 100).paced(Pace::Timer(lab.timer)))
        .op(Op::Start { channels }, Expect::DONE)
        .op(
            Op::Wait {
                channels,
                timeout: TOO_SHORT,
            },
            Expect::Timeout(channels),
        );
    let mut finish = Batch::new(lab);
    finish.op(
        Op::Wait {
            channels,
            timeout: LONG,
        },
        Expect::DONE,
    );
    Check {
        name: "a timer-paced stream",
        actions: vec![paced.action(), finish.action()],
    }
}

/// A stream into a loopback that triggers, when it finishes, the stream out of it.
fn chained(lab: &Lab) -> Check {
    let [c0, c1, ..] = lab.ch;
    let mut batch = stopped(lab);
    batch
        .configure(&plain(A, loopback(), Slot::MIN))
        .enable(BLOCK, 1 << A.get())
        .write(SRC_AT, pattern(FIFO_BYTES, 9))
        .stream(
            Spec::words(c1, rx(BLOCK, A), arena(DST_AT), FIFO_WORDS).paced(Pace::Dreq(
                BLOCK,
                A,
                Fifo::Rx,
            )),
        )
        .stream(
            Spec::words(c0, arena(SRC_AT), tx(BLOCK, A), FIFO_WORDS)
                .paced(Pace::Dreq(BLOCK, A, Fifo::Tx))
                .chained(c1),
        )
        .op(
            Op::Start {
                channels: Channels::from_iter([c0]),
            },
            Expect::DONE,
        )
        .op(
            Op::Wait {
                channels: Channels::from_iter([c0, c1]),
                timeout: SHORT,
            },
            Expect::DONE,
        )
        .read(DST_AT, pattern(FIFO_BYTES, 9));
    one("a chained pair", batch)
}

/// A USB port reset while the loopback of the chained pair runs closes the bridge session: the next op answers
/// `NoSession`, and the new session finds every state machine of PIO1 disabled and the checks' eight channels idle.
/// The test ends the session.
fn usb_loss(lab: &Lab) -> Check {
    let status = Op::PioStatus { block: BLOCK };
    let mut before = Batch::new(lab);
    before.op(status, Expect::Running { sm: A, pc: None });
    let mut lost = Batch::new(lab);
    lost.op(status, Expect::Is(OpResult::NoSession));
    let channels: Channels = lab.ch.into_iter().collect();
    let mut after = Batch::new(lab);
    after
        .op(status, Expect::Stopped)
        .op(Op::DmaStatus { channels }, Expect::Idle(channels))
        .op(Op::SessionStop, Expect::DONE);
    Check {
        name: "a USB loss",
        actions: vec![
            before.action(),
            Action::Reset,
            lost.action(),
            Action::StartSession,
            after.action(),
        ],
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hardware_test::tests;
    use crate::program::ctrl;

    /// The words that the batches of `check` write to the arena at `offset`, in order.
    fn written(check: &Check, offset: u32) -> Vec<Vec<u32>> {
        tests::written(&tests::lines(check), offset)
    }

    /// The `CTRL` values a check writes, from the arena word of a `CTRL` stream.
    fn ctrls(check: &Check) -> Vec<u32> {
        written(check, 0x0F0).concat()
    }

    /// The `CLKDIV` values a check configures, the first word of each register block.
    fn clkdivs(check: &Check) -> Vec<u32> {
        written(check, 0x080)
            .iter()
            .map(|config| config[0])
            .collect()
    }

    /// The paces of the streams from `from` in `check`.
    fn paces(check: &Check, from: Endpoint) -> Vec<Pace> {
        let mut paces = Vec::new();
        for line in tests::lines(check) {
            if let Planned::Stream(spec) = line.planned
                && spec.from == from
            {
                paces.push(spec.pace);
            }
        }
        paces
    }

    #[test]
    fn sm_instr_enables_and_restarts_state_machine_3_only() {
        assert_eq!(ctrls(&sm_instr(&tests::lab())), [ctrl(1 << 3)]);
        assert_eq!(ctrl(1 << 3), 0x88);
    }

    #[test]
    fn rx_to_reg_runs_both_state_machines_and_b_from_the_slowest_clock_to_divider_1() {
        let check = rx_to_reg(&tests::lab());
        assert_eq!(ctrls(&check), [ctrl(0b1001)]);
        assert_eq!(ctrl(0b1001), 0x99);
        assert_eq!(
            clkdivs(&check),
            [clkdiv(1), clkdiv(0)],
            "A, then B at 65536"
        );
        assert_eq!(
            written(&check, CLKDIV_AT),
            [[clkdiv(1)]],
            "the divider A hands to B"
        );
    }

    #[test]
    fn rx_to_tx_runs_both_state_machines_and_slows_b_for_the_pass_paced_by_its_tx_fifo() {
        let check = rx_to_tx(&tests::lab());
        assert_eq!(ctrls(&check), [ctrl(0b1001), ctrl(0b1001)]);
        assert_eq!(
            clkdivs(&check),
            [clkdiv(1), clkdiv(1), clkdiv(1), clkdiv(SLOW_B)],
            "A, B, then A, B at a sixteenth"
        );
        assert_eq!(
            paces(&check, rx(BLOCK, A)),
            [
                Pace::Dreq(BLOCK, A, Fifo::Rx),
                Pace::Dreq(BLOCK, B, Fifo::Tx)
            ]
        );
    }
}

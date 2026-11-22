//! The table of valid streams (protocol README "Valid streams") over arbitrary streams: a `Stream` runs exactly when
//! its pair, size, and steps are a row of the table, its arena offset is aligned, and it stays inside the arena and
//! the instruction memory.

use crate::bridge::{ARENA, Call, open, run};
use fw_protocol::{
    Block, Channel, Count, Endpoint, Op, OpResult, Pace, PioReg, Size, Slot, Sm, Step,
};
use proptest::prelude::*;

fn step(raw: u8) -> Step {
    if raw.is_multiple_of(2) {
        Step::Fixed
    } else {
        Step::Increment
    }
}

/// An arbitrary endpoint, with arena offsets near the arena's end and small slots.
fn endpoint() -> impl Strategy<Value = Endpoint> {
    (
        0..6_u8,
        0..ARENA + 8,
        any::<u8>(),
        0..3_u8,
        0..4_u8,
        0..32_u8,
    )
        .prop_map(|(kind, offset, raw, block, sm, slot)| {
            let block = [Block::Pio0, Block::Pio1, Block::Pio2][usize::from(block)];
            let sm = Sm::try_from(sm).unwrap();
            match kind {
                0 => {
                    let offset = if raw % 2 == 0 {
                        offset % 64
                    } else {
                        ARENA - 64 + offset % 72
                    };
                    Endpoint::Arena {
                        offset,
                        step: step(raw >> 1),
                    }
                }
                1 => Endpoint::TxFifo { block, sm },
                2 => Endpoint::RxFifo { block, sm },
                3 => Endpoint::InstrMem {
                    block,
                    slot: Slot::try_from(slot).unwrap(),
                },
                4 => Endpoint::SmInstr { block, sm },
                _ => Endpoint::PioReg {
                    block,
                    reg: PioReg::ExecCtrl(sm),
                },
            }
        })
}

fn size(raw: u8) -> Size {
    [Size::Byte, Size::Halfword, Size::Word][usize::from(raw % 3)]
}

/// The kind of an endpoint for the table, with an arena's step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Arena(Step),
    Tx,
    Rx,
    InstrMem,
    SmInstr,
    PioReg,
}

fn kind(end: Endpoint) -> Kind {
    match end {
        Endpoint::Arena { step, .. } => Kind::Arena(step),
        Endpoint::TxFifo { .. } => Kind::Tx,
        Endpoint::RxFifo { .. } => Kind::Rx,
        Endpoint::InstrMem { .. } => Kind::InstrMem,
        Endpoint::SmInstr { .. } => Kind::SmInstr,
        Endpoint::PioReg { .. } => Kind::PioReg,
    }
}

/// The table's rows: from, to, and whether narrower sizes than 32 bits pass.
const ROWS: [(Kind, Kind, bool); 8] = [
    (Kind::Arena(Step::Increment), Kind::Tx, true),
    (Kind::Rx, Kind::Arena(Step::Increment), true),
    (Kind::Arena(Step::Increment), Kind::InstrMem, false),
    (Kind::Arena(Step::Increment), Kind::SmInstr, false),
    (Kind::Arena(Step::Increment), Kind::PioReg, false),
    (Kind::Arena(Step::Fixed), Kind::PioReg, false),
    (Kind::Rx, Kind::Tx, false),
    (Kind::Rx, Kind::PioReg, false),
];

/// The answer the table, the alignment, and the bounds give.
fn expected(from: Endpoint, to: Endpoint, size: Size, count: u32) -> OpResult<'static> {
    let bytes = [1, 2, 4][match size {
        Size::Byte => 0,
        Size::Halfword => 1,
        Size::Word => 2,
    }];
    let row = ROWS
        .iter()
        .any(|&(f, t, narrow)| f == kind(from) && t == kind(to) && (narrow || size == Size::Word));
    if !row {
        return OpResult::InvalidStream;
    }
    let arena = [from, to].into_iter().find_map(|end| match end {
        Endpoint::Arena { offset, step } => Some((offset, step)),
        _ => None,
    });
    let (offset, step) = arena.unwrap_or((0, Step::Fixed));
    if offset % bytes != 0 {
        return OpResult::InvalidStream;
    }
    if let Endpoint::InstrMem { slot, .. } = to
        && u32::from(slot.get()) + count > 32
    {
        return OpResult::InvalidStream;
    }
    let span = if step == Step::Increment {
        bytes * count
    } else {
        bytes
    };
    if u64::from(offset) + u64::from(span) > u64::from(ARENA) {
        return OpResult::OutOfArena;
    }
    OpResult::Done
}

proptest! {
    #![proptest_config(ProptestConfig { rng_seed: proptest::test_runner::RngSeed::Fixed(1), cases: 2048, ..ProptestConfig::default() })]

    #[test]
    fn a_stream_runs_exactly_when_the_table_its_alignment_and_its_bounds_allow_it(
        from in endpoint(), to in endpoint(), raw_size in any::<u8>(), count in 1..40_u32,
    ) {
        let (mut bridge, mut fake, mut tx) = open();
        let size = size(raw_size);
        let op = Op::Stream {
            ch: Channel::MIN,
            from,
            to,
            count: Count::try_from(count).unwrap(),
            size,
            pace: Pace::None,
            chain_to: None,
        };
        let result = run(&mut bridge, &mut fake, &mut tx, op);
        prop_assert_eq!(&result, &expected(from, to, size, count));
        let configured = fake.calls.iter().any(|c| matches!(c, Call::Configure(_)));
        prop_assert_eq!(configured, result == OpResult::Done);
    }
}

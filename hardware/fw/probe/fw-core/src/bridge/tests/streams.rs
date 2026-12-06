//! The table of valid streams (protocol README "Valid streams") over every pair of endpoint kinds and every size, and
//! the edges of the alignment, the arena's bound, and the instruction memory's bound: a `Stream` runs exactly when its
//! pair, size, and steps are a row of the table, its arena offset is aligned, and it stays inside the arena and the
//! instruction memory; it configures its channel exactly when it runs.

use super::cover::hash;
use super::fake::{Clock, Event};
use super::{ARENA, Rig};
use fw_protocol::{
    Block, Channel, Count, Endpoint, Op, OpResult, Pace, PioReg, Size, Slot, Sm, Step,
};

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

const KINDS: [Kind; 7] = [
    Kind::Arena(Step::Increment),
    Kind::Arena(Step::Fixed),
    Kind::Tx,
    Kind::Rx,
    Kind::InstrMem,
    Kind::SmInstr,
    Kind::PioReg,
];

const SIZES: [Size; 3] = [Size::Byte, Size::Halfword, Size::Word];

/// The table's rows: from, to, and whether sizes narrower than 32 bits pass.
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

fn bytes(size: Size) -> u32 {
    match size {
        Size::Byte => 1,
        Size::Halfword => 2,
        Size::Word => 4,
    }
}

/// One stream of the cases: its endpoints' kinds, the arena offset and instruction slot they use, size, and count.
#[derive(Debug, Clone, Copy)]
struct Case {
    from: Kind,
    to: Kind,
    offset: u32,
    slot: u8,
    size: Size,
    count: u32,
}

impl Case {
    /// A case at offset 0 and slot 0 with one transfer.
    const fn of(from: Kind, to: Kind, size: Size) -> Self {
        Self {
            from,
            to,
            offset: 0,
            slot: 0,
            size,
            count: 1,
        }
    }

    /// The endpoint of `kind`, its block and state machine from the hash of the case and its side, which never change
    /// the answer.
    fn endpoint(&self, kind: Kind, side: u64) -> Endpoint {
        let h = hash(&[0x5743, u64::from(self.offset), u64::from(self.count), side]);
        let block = [Block::Pio0, Block::Pio1, Block::Pio2]
            [usize::try_from(h % 3).expect("a block index below 3")];
        let sm = Sm::try_from(u8::try_from(h / 3 % 4).expect("a state machine below 4"))
            .expect("a state machine below 4");
        match kind {
            Kind::Arena(step) => Endpoint::Arena {
                offset: self.offset,
                step,
            },
            Kind::Tx => Endpoint::TxFifo { block, sm },
            Kind::Rx => Endpoint::RxFifo { block, sm },
            Kind::InstrMem => Endpoint::InstrMem {
                block,
                slot: Slot::try_from(self.slot).expect("the case's slot is a valid slot"),
            },
            Kind::SmInstr => Endpoint::SmInstr { block, sm },
            Kind::PioReg => Endpoint::PioReg {
                block,
                reg: PioReg::ExecCtrl(sm),
            },
        }
    }

    /// The answer that the table, the alignment, and the bounds give.
    fn expected(&self) -> OpResult<'static> {
        let narrow = self.size != Size::Word;
        let row = ROWS
            .iter()
            .any(|&(f, t, any_size)| f == self.from && t == self.to && (any_size || !narrow));
        if !row || !self.offset.is_multiple_of(bytes(self.size)) {
            return OpResult::InvalidStream;
        }
        if self.to == Kind::InstrMem && u32::from(self.slot) + self.count > 32 {
            return OpResult::InvalidStream;
        }
        let step = [self.from, self.to]
            .into_iter()
            .find_map(|kind| match kind {
                Kind::Arena(step) => Some(step),
                _ => None,
            });
        let span = match step {
            Some(Step::Increment) => u64::from(bytes(self.size)) * u64::from(self.count),
            _ => u64::from(bytes(self.size)),
        };
        if u64::from(self.offset) + span > u64::from(ARENA) {
            return OpResult::OutOfArena;
        }
        OpResult::Done
    }

    /// Runs the stream on a fresh session: its answer is the expected one, and it configures its channel exactly when
    /// it runs.
    fn check(&self) {
        let clock = Clock::default();
        let mut rig = Rig::open(&clock);
        let op = Op::Stream {
            ch: Channel::MIN,
            from: self.endpoint(self.from, 0),
            to: self.endpoint(self.to, 1),
            count: Count::try_from(self.count).expect("the case's count is a valid count"),
            size: self.size,
            pace: Pace::None,
            chain_to: None,
        };
        let expected = self.expected();
        assert_eq!(rig.one(op), expected, "{self:?}");
        let configured = rig
            .hw
            .take()
            .iter()
            .any(|e| matches!(e, Event::DmaConfigure(..)));
        assert_eq!(configured, expected == OpResult::Done, "{self:?}");
    }
}

/// The rows of the table with an arena endpoint, with each size they pass.
fn arena_rows() -> impl Iterator<Item = Case> {
    ROWS.into_iter()
        .filter(|&(f, t, _)| matches!(f, Kind::Arena(_)) || matches!(t, Kind::Arena(_)))
        .flat_map(|(f, t, any_size)| {
            SIZES
                .into_iter()
                .filter(move |&size| any_size || size == Size::Word)
                .map(move |size| Case::of(f, t, size))
        })
}

#[test]
fn a_stream_runs_exactly_for_the_tables_rows_over_every_pair_of_kinds_and_size() {
    let pairs = KINDS
        .into_iter()
        .flat_map(|from| KINDS.into_iter().map(move |to| (from, to)));
    for (from, to) in pairs {
        for size in SIZES {
            Case::of(from, to, size).check();
        }
    }
}

#[test]
fn a_stream_refuses_every_misaligned_arena_offset() {
    for case in arena_rows() {
        for offset in 64..64 + bytes(case.size) {
            Case { offset, ..case }.check();
        }
    }
}

#[test]
fn a_stream_runs_up_to_the_arenas_last_byte_and_not_one_transfer_past_it() {
    for case in arena_rows() {
        let incremented = [case.from, case.to].contains(&Kind::Arena(Step::Increment));
        for count in [1, 8] {
            let span = bytes(case.size) * if incremented { count } else { 1 };
            for offset in [ARENA - span, ARENA - span + bytes(case.size)] {
                Case {
                    offset,
                    count,
                    ..case
                }
                .check();
            }
        }
    }
}

#[test]
fn a_stream_of_the_longest_count_from_the_arenas_start_is_out_of_the_arena() {
    let count = Count::MAX.get();
    Case {
        count,
        ..Case::of(Kind::Arena(Step::Increment), Kind::Tx, Size::Word)
    }
    .check();
    Case {
        count,
        ..Case::of(Kind::Arena(Step::Fixed), Kind::PioReg, Size::Word)
    }
    .check();
}

#[test]
fn a_stream_into_the_instruction_memory_ends_at_its_last_slot() {
    let into = Case::of(Kind::Arena(Step::Increment), Kind::InstrMem, Size::Word);
    for slot in [0, 31] {
        for count in [32 - u32::from(slot), 33 - u32::from(slot)] {
            Case {
                slot,
                count,
                ..into
            }
            .check();
        }
    }
    // Past the last slot and past the arena: the slot decides first.
    Case {
        slot: 31,
        count: 2,
        offset: ARENA - 4,
        ..into
    }
    .check();
}

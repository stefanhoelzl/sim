//! Responses over the cases (README "Transport"): what the firmware's writer writes, the host decodes to the same
//! results, and each result fits the worst case of an op that may get it. One module per result kind.

use super::{StdVec, U16_EDGES, results};
use crate::*;
use core::mem::discriminant;

/// The response `seq` of `results`, as the writer writes it, decodes to them.
fn decodes_to_its_results(seq: u16, results: &[OpResult<'_>]) {
    let request = Request {
        seq,
        ops: results.iter().map(|_| Op::StopAll).collect(),
    };
    let mut buf = std::vec![0; 64 * 1024];
    let mut writer = ResponseWriter::new(&mut buf, &request);
    for result in results {
        writer.answer(result);
    }
    let len = writer.finish();
    let response = decode_response(&buf[..len]).expect("the written response decodes");
    assert_eq!(response.seq, seq);
    assert_eq!(response.results.as_slice(), results);
}

/// An op that may get `result`, or `StopAll` where every op may.
fn op_for(result: &OpResult<'_>) -> Op<'static> {
    let first = |n: usize| {
        (0..u8::try_from(n).expect("a channel count fits a byte"))
            .map(tests::v::<_, Channel>)
            .collect::<Channels>()
    };
    match result {
        OpResult::Data(bytes) => {
            Len::try_from(u16::try_from(bytes.len()).expect("a data length fits a u16"))
                .map_or(Op::StopAll, |len| Op::BufRead { offset: 0, len })
        }
        OpResult::Session(_) => Op::SessionStart { protocol: 1 },
        OpResult::PioStatus(_) => Op::PioStatus { block: Block::Pio0 },
        OpResult::DmaStatus(list) => Op::DmaStatus {
            channels: first(list.len()),
        },
        OpResult::Timeout { remaining } => Op::Wait {
            channels: first(remaining.len()),
            timeout: Micros::new(0),
        },
        _ => Op::StopAll,
    }
}

/// The first result of each kind.
fn one_of_each_kind() -> StdVec<OpResult<'static>> {
    let mut firsts: StdVec<OpResult<'static>> = StdVec::new();
    for result in results() {
        if !firsts
            .iter()
            .any(|first| discriminant(first) == discriminant(&result))
        {
            firsts.push(result);
        }
    }
    firsts
}

/// The cases of one kind, which `is_kind` picks.
fn of_kind(is_kind: fn(&OpResult<'_>) -> bool) -> StdVec<OpResult<'static>> {
    let cases: StdVec<_> = results()
        .into_iter()
        .filter(|result| is_kind(result))
        .collect();
    assert_ne!(cases.len(), 0, "no case of the kind");
    cases
}

/// Each case of a kind alone under a sequence number at a varint edge, and its first case after and before the first
/// case of every kind.
fn round_trips(is_kind: fn(&OpResult<'_>) -> bool) {
    let cases = of_kind(is_kind);
    for (i, result) in cases.iter().enumerate() {
        decodes_to_its_results(
            U16_EDGES[i % U16_EDGES.len()],
            core::slice::from_ref(result),
        );
    }
    for other in one_of_each_kind() {
        decodes_to_its_results(1, &[other.clone(), cases[0].clone()]);
        decodes_to_its_results(1, &[cases[0].clone(), other]);
    }
}

/// Each case of a kind is no longer than the worst case of an op that may get it.
fn fit(is_kind: fn(&OpResult<'_>) -> bool) {
    for result in of_kind(is_kind) {
        let worst = op_for(&result).worst_case_response();
        let len = postcard::to_slice(&result, &mut std::vec![0; 32 * 1024])
            .expect("the result encodes")
            .len();
        assert!(len <= worst, "{result:?}: {len} > {worst}");
    }
}

macro_rules! each_result_kind {
    ($($kind:ident: $pattern:pat),* $(,)?) => {$(
        mod $kind {
            use crate::OpResult;

            fn is_kind(result: &OpResult<'_>) -> bool {
                matches!(result, $pattern)
            }

            #[test]
            fn decodes_from_what_the_writer_wrote_alone_and_beside_every_kind() {
                super::round_trips(is_kind);
            }

            #[test]
            fn fits_the_worst_case_of_an_op_that_may_get_it() {
                super::fit(is_kind);
            }
        }
    )*};
}

each_result_kind! {
    done: OpResult::Done,
    data: OpResult::Data(_),
    session: OpResult::Session(_),
    gpio_base: OpResult::GpioBase(_),
    pio_status: OpResult::PioStatus(_),
    dma_status: OpResult::DmaStatus(_),
    protocol_mismatch: OpResult::ProtocolMismatch { .. },
    aborted: OpResult::Aborted { .. },
    nack: OpResult::Nack(_),
    timeout: OpResult::Timeout { .. },
    malformed: OpResult::Malformed(_),
    unit: OpResult::NoSession
        | OpResult::Skipped
        | OpResult::InvalidSpeed
        | OpResult::ArbitrationLost
        | OpResult::Refused
        | OpResult::Busy
        | OpResult::OutOfArena
        | OpResult::FixedPin
        | OpResult::PinTaken
        | OpResult::WindowConflict
        | OpResult::BlockRunning
        | OpResult::InvalidTimer
        | OpResult::InvalidStream
        | OpResult::ChannelBusy
        | OpResult::NotConfigured
        | OpResult::TimeoutTooLong
        | OpResult::NoSuchChannel
        | OpResult::ChainConflict,
}

#[test]
fn there_are_29_result_kinds_and_a_module_for_each_or_for_the_units() {
    assert_eq!(one_of_each_kind().len(), 29);
}

#[test]
fn no_result_and_max_ops_results_of_each_kind_decode_under_each_sequence_number() {
    for seq in U16_EDGES {
        decodes_to_its_results(seq, &[]);
        for result in one_of_each_kind() {
            decodes_to_its_results(seq, &std::vec![result; MAX_OPS]);
        }
    }
}

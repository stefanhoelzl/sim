//! Requests over the cases (README "Transport"): a request that the host encodes decodes to itself, unless it's longer
//! than `MAX_REQUEST` or its answer could exceed `MAX_RESPONSE`, which decoding refuses with that reason, the length
//! first; and no request decodes from a cut of its bytes. One module per op kind.

use super::{StdVec, U16_EDGES, ops};
use crate::*;
use core::mem::discriminant;

/// The bytes of `request`.
fn encoded(request: &Request<'_>) -> StdVec<u8> {
    encode_request(request, &mut std::vec![0; 64 * 1024])
        .expect("the request encodes")
        .to_vec()
}

/// Decoding `ops` as request `seq` gives the request, or the reason of the first limit it passes.
fn decodes_within_the_limits(seq: u16, ops: &[Op<'_>]) {
    let request = Request {
        seq,
        ops: ops.iter().copied().collect(),
    };
    let bytes = encoded(&request);
    let refused = |reason| Err(Malformed { seq, reason });
    let expected = if bytes.len() > usize::from(MAX_REQUEST) {
        refused(MalformedReason::TooLong)
    } else if request.worst_case_response() > usize::from(MAX_RESPONSE) {
        refused(MalformedReason::ResponseTooLong)
    } else {
        Ok(request.clone())
    };
    assert_eq!(decode_request(&bytes), expected, "{ops:?}");
}

/// The first op of each kind.
fn one_of_each_kind() -> StdVec<Op<'static>> {
    let mut seen = StdVec::new();
    let mut firsts = StdVec::new();
    for op in ops() {
        if !seen.contains(&discriminant(&op)) {
            seen.push(discriminant(&op));
            firsts.push(op);
        }
    }
    firsts
}

/// The cases of one kind, which `is_kind` picks.
fn of_kind(is_kind: fn(&Op<'_>) -> bool) -> StdVec<Op<'static>> {
    let cases: StdVec<_> = ops().into_iter().filter(|op| is_kind(op)).collect();
    assert_ne!(cases.len(), 0, "no case of the kind");
    cases
}

/// Each case of a kind alone under a sequence number at a varint edge, and its first case after and before the first
/// case of every kind.
fn round_trips(is_kind: fn(&Op<'_>) -> bool) {
    let cases = of_kind(is_kind);
    for (i, op) in cases.iter().enumerate() {
        decodes_within_the_limits(U16_EDGES[i % U16_EDGES.len()], &[*op]);
    }
    for other in one_of_each_kind() {
        decodes_within_the_limits(1, &[other, cases[0]]);
        decodes_within_the_limits(1, &[cases[0], other]);
    }
}

/// No cut of a request of one case of a kind decodes.
fn cuts_fail(is_kind: fn(&Op<'_>) -> bool) {
    for op in of_kind(is_kind) {
        let bytes = encoded(&Request {
            seq: u16::MAX,
            ops: [op].into_iter().collect(),
        });
        for cut in 0..bytes.len() {
            assert!(
                decode_request(&bytes[..cut]).is_err(),
                "{op:?} cut at {cut}"
            );
        }
    }
}

macro_rules! each_op_kind {
    ($($kind:ident: $pattern:pat),* $(,)?) => {$(
        mod $kind {
            use crate::Op;

            fn is_kind(op: &Op<'_>) -> bool {
                matches!(op, $pattern)
            }

            #[test]
            fn decodes_to_itself_within_the_limits_alone_and_beside_every_kind() {
                super::round_trips(is_kind);
            }

            #[test]
            fn never_decodes_from_a_cut() {
                super::cuts_fail(is_kind);
            }
        }
    )*};
}

each_op_kind! {
    session_start: Op::SessionStart { .. },
    session_stop: Op::SessionStop,
    stop_all: Op::StopAll,
    i2c_config: Op::I2cConfig { .. },
    i2c_write: Op::I2cWrite { .. },
    i2c_read: Op::I2cRead { .. },
    i2c_write_read: Op::I2cWriteRead { .. },
    buf_write: Op::BufWrite { .. },
    buf_read: Op::BufRead { .. },
    pin_assign: Op::PinAssign { .. },
    pin_release: Op::PinRelease { .. },
    pad_config: Op::PadConfig { .. },
    pace_timer: Op::PaceTimer { .. },
    stream: Op::Stream { .. },
    start: Op::Start { .. },
    wait: Op::Wait { .. },
    abort: Op::Abort { .. },
    pio_status: Op::PioStatus { .. },
    dma_status: Op::DmaStatus { .. },
}

#[test]
fn there_are_19_op_kinds_and_a_module_for_each() {
    assert_eq!(one_of_each_kind().len(), 19);
}

#[test]
fn no_op_and_max_ops_of_each_kind_decode_within_the_limits_under_each_sequence_number() {
    for seq in U16_EDGES {
        decodes_within_the_limits(seq, &[]);
        for op in one_of_each_kind() {
            decodes_within_the_limits(seq, &[op; MAX_OPS]);
        }
    }
}

/// The response header's length under each sequence number of `U16_EDGES`: postcard's varint holds 7 bits per byte,
/// so 0 and 127 take 1 byte, 128 and 16 383 take 2, 16 384 and 65 535 take 3; the op count adds 1.
const HEADERS: [u16; 6] = [1 + 1, 1 + 1, 2 + 1, 2 + 1, 3 + 1, 3 + 1];

/// A `BufRead` whose request's worst case is `MAX_RESPONSE` plus `over` under the sequence number `U16_EDGES[edge]`.
fn read_to_the_response_limit(edge: usize, over: u16) -> Op<'static> {
    // The result: its tag, the 2-byte length, the bytes.
    let header = HEADERS[edge];
    Op::BufRead {
        offset: 0,
        len: tests::v(MAX_RESPONSE - header - 3 + over),
    }
}

#[test]
fn a_worst_case_of_max_response_decodes_and_one_byte_more_is_refused_under_each_sequence_number() {
    for (edge, seq) in U16_EDGES.into_iter().enumerate() {
        let at = Request {
            seq,
            ops: [read_to_the_response_limit(edge, 0)].into_iter().collect(),
        };
        assert_eq!(at.worst_case_response(), usize::from(MAX_RESPONSE));
        decodes_within_the_limits(seq, &[read_to_the_response_limit(edge, 0)]);
        decodes_within_the_limits(seq, &[read_to_the_response_limit(edge, 1)]);
    }
}

#[test]
fn a_request_past_both_limits_is_too_long() {
    let long = [0; 5000];
    let op = Op::BufWrite {
        offset: 0,
        bytes: tests::v(&long[..]),
    };
    let request = Request {
        seq: 3,
        ops: [op, read_to_the_response_limit(0, 1)].into_iter().collect(),
    };
    assert!(request.worst_case_response() > usize::from(MAX_RESPONSE));
    assert_eq!(
        decode_request(&encoded(&request)),
        Err(Malformed {
            seq: 3,
            reason: MalformedReason::TooLong
        })
    );
    decodes_within_the_limits(3, &request.ops);
}

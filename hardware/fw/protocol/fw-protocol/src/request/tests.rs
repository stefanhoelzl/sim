use super::*;
use crate::tests::{every_op, v};
use crate::{Bytes, Len};
use std::string::ToString;
use std::vec::Vec as StdVec;

/// The request `seq` of `ops`.
fn request<'a>(seq: u16, ops: &[Op<'a>]) -> Request<'a> {
    Request {
        seq,
        ops: ops.iter().copied().collect(),
    }
}

/// The encoding of `request`.
fn encoded(request: &Request<'_>) -> StdVec<u8> {
    encode_request(request, &mut [0; 8192])
        .expect("the request fits 8192 bytes")
        .to_vec()
}

fn malformed(seq: u16, reason: MalformedReason) -> Result<Request<'static>, Malformed> {
    Err(Malformed { seq, reason })
}

#[test]
fn every_op_survives_a_round_trip() {
    for op in every_op() {
        let request = request(u16::MAX, &[op]);
        assert_eq!(decode_request(&encoded(&request)), Ok(request), "{op:?}");
    }
    for ops in every_op().chunks(MAX_OPS) {
        let request = request(0, ops);
        assert_eq!(decode_request(&encoded(&request)), Ok(request));
    }
}

#[test]
fn a_request_is_its_sequence_number_its_op_count_and_its_ops() {
    let request = request(0x80, &[Op::StopAll, Op::SessionStart { protocol: 1 }]);
    assert_eq!(encoded(&request), [0x80, 0x01, 2, 2, 0, 1]);
}

/// A request of `len` bytes: request 5 with one `BufWrite`.
fn of_len(len: usize) -> StdVec<u8> {
    // seq, count, the op's tag, offset, and a two-byte byte count before the bytes.
    let bytes = std::vec![0xA5; len - 6];
    let bytes = encoded(&request(
        5,
        &[Op::BufWrite {
            offset: 0,
            bytes: v::<_, Bytes<'_>>(&bytes[..]),
        }],
    ));
    assert_eq!(bytes.len(), len);
    bytes
}

#[test]
fn a_request_of_max_request_bytes_decodes_and_one_byte_more_is_too_long() {
    assert!(decode_request(&of_len(usize::from(MAX_REQUEST))).is_ok());
    assert_eq!(
        decode_request(&of_len(usize::from(MAX_REQUEST) + 1)),
        malformed(5, MalformedReason::TooLong)
    );
}

#[test]
fn a_request_of_max_ops_decodes_and_one_op_more_is_too_many() {
    let ops = [Op::StopAll; MAX_OPS + 1];
    assert!(decode_request(&encoded(&request(9, &ops[..MAX_OPS]))).is_ok());
    let mut bytes = std::vec![9, 33];
    bytes.extend([2; 33]);
    assert_eq!(
        decode_request(&bytes),
        malformed(9, MalformedReason::TooManyOps)
    );
}

#[test]
fn a_request_that_ends_inside_a_value_is_truncated() {
    let bytes = encoded(&request(
        3,
        &[
            Op::StopAll,
            Op::I2cConfig {
                speed: crate::Hz::new(400_000),
            },
        ],
    ));
    assert_eq!(
        decode_request(&bytes[..bytes.len() - 1]),
        malformed(3, MalformedReason::Truncated)
    );
    assert_eq!(
        decode_request(&[3]),
        malformed(3, MalformedReason::Truncated)
    );
    assert_eq!(
        decode_request(&[]),
        malformed(0, MalformedReason::Truncated)
    );
    assert_eq!(
        decode_request(&[0x80]),
        malformed(0, MalformedReason::Truncated)
    );
}

#[test]
fn a_value_that_does_not_decode_is_invalid() {
    // A sequence number of more than 16 bits.
    assert_eq!(
        decode_request(&[0xFF, 0xFF, 0x7F]),
        malformed(0, MalformedReason::Invalid)
    );
    // An op count of more than 64 bits.
    assert_eq!(
        decode_request(&[
            1, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF
        ]),
        malformed(1, MalformedReason::Invalid)
    );
    // No op 200.
    assert_eq!(
        decode_request(&[1, 1, 200, 1]),
        malformed(1, MalformedReason::Invalid)
    );
    // PinRelease of pin 48.
    let pin_48 = [1, 1, 10, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x40];
    assert_eq!(
        decode_request(&pin_48),
        malformed(1, MalformedReason::Invalid)
    );
    assert!(decode_request(&[1, 1, 10, 0x80, 0x80, 0x80, 0x80, 0x80, 0x80, 0x20]).is_ok());
    // An I2C read of no byte.
    assert_eq!(
        decode_request(&[1, 1, 5, 0x50, 0]),
        malformed(1, MalformedReason::Invalid)
    );
}

#[test]
fn bytes_after_the_last_op_are_trailing() {
    let mut bytes = encoded(&request(4, &[Op::StopAll]));
    bytes.push(2);
    assert_eq!(
        decode_request(&bytes),
        malformed(4, MalformedReason::TrailingBytes)
    );
}

/// Request 1 of one `BufRead` of `len` bytes.
fn read(len: u16) -> Request<'static> {
    request(
        1,
        &[Op::BufRead {
            offset: 0,
            len: v::<_, Len>(len),
        }],
    )
}

#[test]
fn a_request_whose_answer_could_reach_max_response_decodes_and_one_byte_more_is_refused() {
    // The response's header of 2 bytes, then the result's tag and its two-byte length before the data.
    let fits = read(MAX_RESPONSE - 5);
    assert_eq!(fits.worst_case_response(), usize::from(MAX_RESPONSE));
    assert_eq!(decode_request(&encoded(&fits)), Ok(fits));
    let over = read(MAX_RESPONSE - 4);
    assert_eq!(over.worst_case_response(), usize::from(MAX_RESPONSE) + 1);
    assert_eq!(
        decode_request(&encoded(&over)),
        malformed(1, MalformedReason::ResponseTooLong)
    );
}

#[test]
fn the_worst_case_response_counts_the_header_and_each_op() {
    assert_eq!(request(0x7F, &[]).worst_case_response(), 2);
    assert_eq!(
        request(0x80, &[Op::StopAll; 2]).worst_case_response(),
        2 + 1 + 12
    );
}

#[test]
fn a_request_that_does_not_fit_its_buffer_is_an_encode_error() {
    let error = encode_request(&request(1, &[Op::StopAll]), &mut [0; 2])
        .expect_err("a 2-byte buffer is too small for the request");
    assert_eq!(error, EncodeError(postcard::Error::SerializeBufferFull));
    assert!(
        error
            .to_string()
            .starts_with("the request doesn't fit its buffer: ")
    );
}

#[test]
fn a_malformed_request_says_its_number_and_reason() {
    let error = Malformed {
        seq: 7,
        reason: MalformedReason::TooManyOps,
    };
    assert_eq!(
        error.to_string(),
        "request 7 is malformed: the request has more than MAX_OPS ops"
    );
}

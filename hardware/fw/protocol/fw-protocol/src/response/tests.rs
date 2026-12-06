use super::*;
use crate::tests::{encoded_len, every_result, v};
use crate::{MAX_RESPONSE, MalformedReason, Op};
use std::string::ToString;

/// Request `seq` of `n` ops.
fn request(seq: u16, n: usize) -> Request<'static> {
    Request {
        seq,
        ops: core::iter::repeat_n(Op::StopAll, n).collect(),
    }
}

#[test]
fn every_result_survives_a_round_trip() {
    for result in every_result() {
        let mut buf = [0; MAX_RESPONSE as usize];
        let mut writer = ResponseWriter::new(&mut buf, &request(u16::MAX, 1));
        writer.answer(&result);
        let len = writer.finish();
        let response = decode_response(&buf[..len]).expect("the written response decodes");
        assert_eq!(
            (response.seq, response.results.as_slice()),
            (u16::MAX, &[result][..])
        );
    }
}

#[test]
fn a_response_is_its_sequence_number_its_result_count_and_its_results() {
    let mut buf = [0; 16];
    let mut writer = ResponseWriter::new(&mut buf, &request(0x80, 2));
    writer.answer(&OpResult::Done);
    writer.answer(&OpResult::Aborted { source: 0x81 });
    let len = writer.finish();
    let aborted = 13;
    assert_eq!(buf[..len], [0x80, 0x01, 2, 0, aborted, 0x81, 0x01]);
}

#[test]
fn the_ops_without_a_result_answer_skipped() {
    let mut buf = [0; 16];
    let mut writer = ResponseWriter::new(&mut buf, &request(1, 3));
    writer.answer(&OpResult::Busy);
    let len = writer.finish();
    let response = decode_response(&buf[..len]).expect("the written response decodes");
    assert_eq!(
        response.results,
        [OpResult::Busy, OpResult::Skipped, OpResult::Skipped]
    );
}

#[test]
fn a_committed_data_slot_is_the_answer_with_its_bytes() {
    let mut buf = [0; 400];
    let mut writer = ResponseWriter::new(&mut buf, &request(2, 2));
    let mut slot = writer.data(v(300));
    slot.bytes().fill(0x5A);
    slot.commit();
    writer.answer(&OpResult::Done);
    let len = writer.finish();
    assert_eq!(len, 2 + encoded_len(&OpResult::Data(&[0x5A; 300])) + 1);
    let response = decode_response(&buf[..len]).expect("the written response decodes");
    assert_eq!(
        response.results,
        [OpResult::Data(&[0x5A; 300]), OpResult::Done]
    );
}

#[test]
fn a_data_slot_without_a_commit_leaves_the_writer_as_it_was() {
    let mut buf = [0; 16];
    let mut writer = ResponseWriter::new(&mut buf, &request(2, 1));
    let mut slot = writer.data(v(3));
    slot.bytes().copy_from_slice(b"abc");
    writer.answer(&OpResult::Nack(crate::Nack::Address));
    let len = writer.finish();
    let response = decode_response(&buf[..len]).expect("the written response decodes");
    assert_eq!(response.results, [OpResult::Nack(crate::Nack::Address)]);
}

#[test]
fn a_malformed_request_answers_its_sequence_number_and_the_single_result_malformed() {
    let mut buf = [0; 6];
    let malformed = Malformed {
        seq: u16::MAX,
        reason: MalformedReason::ResponseTooLong,
    };
    let len = write_malformed(&mut buf, &malformed);
    assert_eq!(len, 6);
    let response = decode_response(&buf[..len]).expect("the malformed response decodes");
    assert_eq!(response.seq, u16::MAX);
    assert_eq!(
        response.results,
        [OpResult::Malformed(MalformedReason::ResponseTooLong)]
    );
}

#[test]
#[should_panic(expected = "the response fits its buffer")]
fn a_buffer_shorter_than_the_response_panics() {
    let mut buf = [0; 3];
    let mut writer = ResponseWriter::new(&mut buf, &request(1, 1));
    writer.answer(&OpResult::Aborted { source: 1 });
}

#[test]
fn a_response_that_does_not_decode_is_a_decode_error() {
    assert_eq!(
        decode_response(&[1, 1]),
        Err(ResponseError::Decode(
            postcard::Error::DeserializeUnexpectedEnd
        ))
    );
    // 33 results `Done`, one more than the result list holds: heapless refuses the 33rd through serde's custom error.
    let mut over = std::vec![1, 33];
    over.extend([0; 33]);
    assert_eq!(
        decode_response(&over),
        Err(ResponseError::Decode(postcard::Error::SerdeDeCustom))
    );
}

#[test]
fn a_response_with_bytes_after_its_last_result_is_an_error() {
    assert_eq!(
        decode_response(&[1, 1, 0, 0]),
        Err(ResponseError::TrailingBytes)
    );
}

#[test]
fn a_response_error_says_why() {
    assert_eq!(
        ResponseError::TrailingBytes.to_string(),
        "bytes follow the last result of the response"
    );
    assert!(
        ResponseError::Decode(postcard::Error::DeserializeUnexpectedEnd)
            .to_string()
            .starts_with("the response doesn't decode: ")
    );
}

#[test]
fn every_malformed_reason_says_why() {
    for (reason, text) in [
        (
            MalformedReason::TooLong,
            "the request is longer than max_request",
        ),
        (
            MalformedReason::TooManyOps,
            "the request has more than MAX_OPS ops",
        ),
        (
            MalformedReason::Truncated,
            "the request ends inside a value",
        ),
        (
            MalformedReason::Invalid,
            "a value of the request doesn't decode",
        ),
        (
            MalformedReason::TrailingBytes,
            "bytes follow the last op of the request",
        ),
        (
            MalformedReason::ResponseTooLong,
            "the answer to the request could be longer than max_response",
        ),
    ] {
        assert_eq!(reason.to_string(), text);
    }
}

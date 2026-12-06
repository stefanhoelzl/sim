use super::*;
use crate::fake::{Fake, response};
use fw_protocol::{BuildId, Bytes, Len, MAX_OPS, decode_request};

fn client() -> Client<Fake> {
    Client::new(Fake::default())
}

fn info(max_request: u16, max_response: u16) -> OpResult<'static> {
    OpResult::Session(SessionInfo {
        protocol: PROTOCOL,
        build_id: BuildId::new("tree").expect("tree is a build ID"),
        arena_bytes: 1024,
        max_request,
        max_response,
        channels: Channels::from(0xFF),
        timers: [0, 1]
            .into_iter()
            .map(|t| t.try_into().expect("timers 0 and 1 exist"))
            .collect(),
    })
}

/// Sevens, as many as a request holds, of which [`write`] takes its bytes.
static SEVENS: [u8; fw_protocol::MAX_REQUEST as usize] = [7; fw_protocol::MAX_REQUEST as usize];

fn write(len: usize) -> Op<'static> {
    Op::BufWrite {
        offset: 0,
        bytes: Bytes::try_from(&SEVENS[..len]).expect("the sevens fit a Bytes"),
    }
}

fn read(len: u16) -> Op<'static> {
    Op::BufRead {
        offset: 0,
        len: Len::try_from(len).expect("the length is in range"),
    }
}

/// The number of ops of each request `client`'s fake got.
fn requests(client: &Client<Fake>) -> Vec<usize> {
    client
        .transport
        .requests
        .iter()
        .map(|r| {
            decode_request(r)
                .expect("each sent request decodes")
                .ops
                .len()
        })
        .collect()
}

fn run(client: &mut Client<Fake>, ops: &[Op<'_>]) -> Result<Vec<String>, ClientError> {
    let mut responses = Responses::default();
    let results = client.run(ops, &mut responses)?;
    Ok(results.iter().map(|r| format!("{r:?}")).collect())
}

fn done(n: usize) -> Vec<String> {
    vec!["Done".to_owned(); n]
}

#[test]
fn a_session_reports_the_firmware_and_its_limits_hold_for_the_batches_after_it() {
    let mut client = client();
    client.transport.results.push_back(info(64, 200));
    let session = client.start_session().expect("the session starts");
    assert_eq!(
        session,
        Session {
            protocol: PROTOCOL,
            build_id: "tree".to_owned(),
            arena_bytes: 1024,
            max_request: 64,
            max_response: 200,
            channels: Channels::from(0xFF),
            timers: [0, 1]
                .into_iter()
                .map(|t| t.try_into().expect("timers 0 and 1 exist"))
                .collect(),
        }
    );
    let start = decode_request(&client.transport.requests[0])
        .expect("the session start request decodes")
        .ops
        .to_vec();
    assert_eq!(start, [Op::SessionStart { protocol: PROTOCOL }]);
    client
        .transport
        .results
        .extend([OpResult::Done, OpResult::Done]);
    assert_eq!(run(&mut client, &[write(40), write(40)]), Ok(done(2)));
    assert_eq!(
        requests(&client)[1..],
        [1, 1],
        "two writes of 40 bytes exceed max_request 64 together"
    );
}

#[test]
fn the_session_max_response_splits_batches_and_sizes_the_receive_buffer() {
    // A response: the sequence number and the count (1 byte each); a `Data` of `len` bytes: its tag, the length (2
    // bytes), and the bytes. So read(9) needs 14 bytes, and read(1) 4 more, past max_response 16.
    let mut client = client();
    client.transport.results.push_back(info(MAX_REQUEST, 16));
    client.start_session().expect("the session starts");
    client
        .transport
        .results
        .extend([OpResult::Data(&[1]), OpResult::Data(&[2])]);
    assert_eq!(
        run(&mut client, &[read(9), read(1)]),
        Ok(vec!["Data([1])".to_owned(), "Data([2])".to_owned()])
    );
    assert_eq!(requests(&client)[1..], [1, 1]);
    assert_eq!(
        client.transport.buffers,
        [4160, 64, 64],
        "the protocol's receive length for SessionStart, then the session's"
    );
}

#[test]
fn a_protocol_mismatch_opens_no_session() {
    let mut client = client();
    client
        .transport
        .results
        .push_back(OpResult::ProtocolMismatch { firmware: 9 });
    assert_eq!(
        client.start_session(),
        Err(ClientError::ProtocolMismatch {
            host: PROTOCOL,
            firmware: 9
        })
    );
}

#[test]
fn session_start_with_another_result_is_an_unexpected_answer() {
    let mut client = client();
    client.transport.results.push_back(OpResult::Busy);
    assert_eq!(
        client.start_session(),
        Err(ClientError::UnexpectedSessionAnswer(
            "Some(Busy)".to_owned()
        ))
    );
}

#[test]
fn a_failing_session_start_is_its_error() {
    let mut client = client();
    client.transport.results.push_back(info(64, 64));
    client.transport.fail_receive = Some(TransportError::Timeout);
    assert_eq!(
        client.start_session(),
        Err(ClientError::Transport(TransportError::Timeout))
    );
}

#[test]
fn max_ops_fit_one_request_and_one_more_needs_a_second() {
    let mut client = client();
    client
        .transport
        .results
        .extend(vec![OpResult::Done; MAX_OPS]);
    assert_eq!(run(&mut client, &[Op::StopAll; MAX_OPS]), Ok(done(MAX_OPS)));
    client
        .transport
        .results
        .extend(vec![OpResult::Done; MAX_OPS + 1]);
    assert_eq!(
        run(&mut client, &[Op::StopAll; MAX_OPS + 1]),
        Ok(done(MAX_OPS + 1))
    );
    assert_eq!(requests(&client), [MAX_OPS, MAX_OPS, 1]);
}

#[test]
fn a_request_of_exactly_max_request_bytes_is_sent_and_one_byte_more_is_too_large() {
    // The request: the sequence number and the count (1 byte each), the op's tag and offset (1 byte each), the
    // length of its bytes (2 bytes), and the bytes.
    let mut client = client();
    client.transport.results.push_back(OpResult::Done);
    assert_eq!(run(&mut client, &[write(4090)]), Ok(done(1)));
    assert_eq!(client.transport.requests[0].len(), 4096);
    assert_eq!(
        run(&mut client, &[Op::StopAll, write(4091)]),
        Err(ClientError::OpTooLarge { index: 1 })
    );
}

#[test]
fn two_ops_over_max_request_together_go_in_two_requests() {
    let mut client = client();
    client
        .transport
        .results
        .extend([OpResult::Done, OpResult::Done]);
    assert_eq!(run(&mut client, &[write(2045), write(2045)]), Ok(done(2)));
    assert_eq!(requests(&client), [1, 1]);
}

#[test]
fn a_worst_case_response_over_max_response_splits_the_batch() {
    // A response: the sequence number and the count (1 byte each); a `Data` of `len` bytes: its tag, the length (2
    // bytes), and the bytes.
    let mut client = client();
    client
        .transport
        .results
        .extend([OpResult::Data(&[1]), OpResult::Data(&[2])]);
    assert_eq!(
        run(&mut client, &[read(4091), read(1)]),
        Ok(vec!["Data([1])".to_owned(), "Data([2])".to_owned()])
    );
    assert_eq!(
        requests(&client),
        [1, 1],
        "4096 bytes for the first read, 3 more for the second"
    );
    assert_eq!(
        run(&mut client, &[read(4092)]),
        Err(ClientError::OpTooLarge { index: 0 })
    );
}

#[test]
fn a_request_of_64_bytes_is_followed_by_a_zero_length_packet() {
    let mut client = client();
    client.transport.results.push_back(OpResult::Done);
    assert_eq!(run(&mut client, &[write(59)]), Ok(done(1)));
    assert_eq!(
        client
            .transport
            .sent
            .iter()
            .map(Vec::len)
            .collect::<Vec<_>>(),
        [64, 0]
    );
}

#[test]
fn no_ops_send_nothing() {
    let mut client = client();
    assert_eq!(run(&mut client, &[]), Ok(vec![]));
    assert_eq!(client.transport.sent, Vec::<Vec<u8>>::new());
}

#[test]
fn a_failing_op_skips_the_rest_and_the_requests_after_it_are_not_sent() {
    let mut client = client();
    client.transport.results.push_back(OpResult::NoSession);
    let results = run(&mut client, &[Op::StopAll; MAX_OPS + 1])
        .expect("a failing op still answers each request");
    assert_eq!(results[0], "NoSession");
    assert_eq!(results[1..], vec!["Skipped".to_owned(); MAX_OPS]);
    assert_eq!(requests(&client), [MAX_OPS]);
}

#[test]
fn a_malformed_answer_is_an_error() {
    let mut client = client();
    client.transport.raw.push_back(response(
        0,
        &[OpResult::Malformed(MalformedReason::TooLong)],
    ));
    assert_eq!(
        run(&mut client, &[Op::StopAll]),
        Err(ClientError::Malformed(MalformedReason::TooLong))
    );
}

#[test]
fn a_response_with_another_sequence_number_is_an_error() {
    let mut client = client();
    client
        .transport
        .raw
        .push_back(response(5, &[OpResult::Done]));
    assert_eq!(
        run(&mut client, &[Op::StopAll]),
        Err(ClientError::Sequence {
            sent: 0,
            received: 5
        })
    );
}

#[test]
fn the_sequence_number_counts_up_and_wraps() {
    let mut client = client();
    client.seq = u16::MAX;
    client
        .transport
        .results
        .extend([OpResult::Done, OpResult::Done]);
    assert_eq!(run(&mut client, &[Op::StopAll]), Ok(done(1)));
    assert_eq!(run(&mut client, &[Op::StopAll]), Ok(done(1)));
    let seqs: Vec<u16> = client
        .transport
        .requests
        .iter()
        .map(|r| decode_request(r).expect("each sent request decodes").seq)
        .collect();
    assert_eq!(seqs, [u16::MAX, 0]);
}

#[test]
fn a_response_with_another_number_of_results_is_an_error() {
    let mut client = client();
    client
        .transport
        .raw
        .push_back(response(0, &[OpResult::Done, OpResult::Done]));
    assert_eq!(
        run(&mut client, &[Op::StopAll]),
        Err(ClientError::ResultCount { ops: 1, results: 2 })
    );
}

#[test]
fn a_response_that_does_not_decode_is_an_error() {
    let mut client = client();
    let mut trailing = response(0, &[OpResult::Done]);
    trailing.push(0);
    client.transport.raw.extend([vec![0xFF, 0xFF], trailing]);
    assert!(matches!(
        run(&mut client, &[Op::StopAll]),
        Err(ClientError::Response(ResponseError::Decode(_)))
    ));
    assert_eq!(
        run(&mut client, &[Op::StopAll]),
        Err(ClientError::Response(ResponseError::TrailingBytes))
    );
}

#[test]
fn a_receive_timeout_and_a_module_gone_at_the_send_are_errors() {
    let mut client = client();
    client.transport.results.push_back(OpResult::Done);
    client.transport.fail_receive = Some(TransportError::Timeout);
    assert_eq!(
        run(&mut client, &[Op::StopAll]),
        Err(ClientError::Transport(TransportError::Timeout))
    );
    client.transport.fail_send = Some(TransportError::Disconnected);
    assert_eq!(
        run(&mut client, &[Op::StopAll]),
        Err(ClientError::Transport(TransportError::Disconnected))
    );
}

#[test]
fn a_reset_closes_the_session_and_restores_the_protocol_limits() {
    let mut client = client();
    client.transport.results.push_back(info(64, 64));
    client.start_session().expect("the session starts");
    assert_eq!(client.reset(), Ok(()));
    assert_eq!(
        (client.transport.resets, client.limits),
        (1, Limits::PROTOCOL)
    );
    client.transport.fail_reset = Some(TransportError::Failed("gone".to_owned()));
    assert_eq!(
        client.reset(),
        Err(ClientError::Transport(TransportError::Failed(
            "gone".to_owned()
        )))
    );
}

/// The sequence number and the op count of each request `client`'s fake got, or `None` for one that doesn't decode.
fn opening(client: &Client<Fake>) -> Vec<Option<(u16, usize)>> {
    client
        .transport
        .requests
        .iter()
        .map(|r| decode_request(r).ok().map(|r| (r.seq, r.ops.len())))
        .collect()
}

/// The requests of an opening without a reset: the request without ops, then `SessionStart`.
const CLEAN: [Option<(u16, usize)>; 2] = [Some((0, 0)), Some((1, 1))];

#[test]
fn a_clean_open_skips_the_answer_to_a_request_without_ops_and_starts_the_session_without_a_reset() {
    let mut client = client();
    client.transport.results.push_back(info(64, 64));
    assert_eq!(client.open_session().map(|s| s.max_request), Ok(64));
    assert_eq!(client.transport.resets, 0);
    assert_eq!(opening(&client), CLEAN);
    let start = decode_request(&client.transport.requests[1]).expect("the second request decodes");
    assert_eq!(start.ops[..], [Op::SessionStart { protocol: PROTOCOL }]);
    assert_eq!(
        client.transport.buffers,
        [4160, 4160],
        "the protocol's receive length for both"
    );
}

/// A fake module with what a killed host left behind: the response to its request `seq`, which it never read. It
/// answers both `SessionStart`s; the reset drops the first answer.
fn left_behind(seq: u16) -> Client<Fake> {
    let mut client = client();
    client
        .transport
        .pending
        .push_back(response(seq, &[info(32, 32)]));
    client
        .transport
        .results
        .extend([info(32, 32), info(64, 64)]);
    client
}

#[test]
fn a_left_answer_with_the_sequence_number_of_session_start_would_pass_as_its_answer() {
    let mut client = left_behind(0);
    assert_eq!(
        client.start_session().map(|s| s.max_request),
        Ok(32),
        "the answer an earlier host left"
    );
    assert_eq!(
        run(&mut client, &[Op::StopAll]),
        Err(ClientError::Sequence {
            sent: 1,
            received: 0
        })
    );
}

#[test]
fn a_left_answer_with_any_sequence_number_resets_the_usb_port_once_and_starts_again() {
    // 0 and 1: the numbers of a killed host's opening, and of any request after its sequence numbers wrapped.
    for seq in [0, 1, 2, 2025, u16::MAX] {
        let mut client = left_behind(seq);
        assert_eq!(
            client.open_session().map(|s| s.max_request),
            Ok(64),
            "{seq}"
        );
        assert_eq!(client.transport.resets, 1, "{seq}");
        assert_eq!(
            opening(&client),
            [Some((0, 0)), Some((1, 1)), Some((2, 0)), Some((3, 1))],
            "{seq}"
        );
        assert!(client.transport.pending.is_empty(), "{seq}");
    }
}

#[test]
fn a_half_request_an_earlier_host_left_joins_the_request_without_ops_and_needs_no_reset() {
    // The module takes the half request and the request without ops as one request, and answers it as malformed
    // with the half request's sequence number.
    let mut client = client();
    client
        .transport
        .send(&[0xAA; 64])
        .expect("the fake transport takes the half request");
    client.transport.raw.push_back(response(
        0xAAAA,
        &[OpResult::Malformed(MalformedReason::TooLong)],
    ));
    client.transport.results.push_back(info(64, 64));
    assert_eq!(client.open_session().map(|s| s.max_request), Ok(64));
    assert_eq!(client.transport.resets, 0);
    assert_eq!(opening(&client), [None, Some((1, 1))]);
}

#[test]
fn an_answer_to_session_start_that_does_not_decode_resets_the_usb_port_once_and_starts_again() {
    let mut client = client();
    client
        .transport
        .raw
        .extend([response(0, &[]), vec![0xFF, 0xFF]]);
    client.transport.results.push_back(info(64, 64));
    assert_eq!(client.open_session().map(|s| s.max_request), Ok(64));
    assert_eq!(client.transport.resets, 1);
    assert_eq!(
        opening(&client),
        [Some((0, 0)), Some((1, 1)), Some((2, 0)), Some((3, 1))]
    );
}

#[test]
fn a_failure_after_the_reset_is_the_error_of_the_open() {
    let mut client = client();
    client.transport.raw.extend([
        response(0, &[]),
        vec![0xFF, 0xFF],
        response(2, &[]),
        response(2025, &[OpResult::Done]),
    ]);
    assert_eq!(
        client.open_session(),
        Err(ClientError::Sequence {
            sent: 3,
            received: 2025
        })
    );
    assert_eq!(client.transport.resets, 1, "one reset only");
    let mut client = left_behind(1);
    client.transport.fail_reset = Some(TransportError::Failed("gone".to_owned()));
    assert_eq!(
        client.open_session(),
        Err(ClientError::Transport(TransportError::Failed(
            "gone".to_owned()
        )))
    );
    assert_eq!(opening(&client), CLEAN, "no second opening");
}

#[test]
fn other_failures_of_the_opening_reset_nothing() {
    let mut client = client();
    client.transport.fail_send = Some(TransportError::Disconnected);
    assert_eq!(
        client.open_session(),
        Err(ClientError::Transport(TransportError::Disconnected)),
        "the request without ops"
    );
    client.transport.fail_receive = Some(TransportError::Timeout);
    assert_eq!(
        client.open_session(),
        Err(ClientError::Transport(TransportError::Timeout)),
        "its answer"
    );
    client.transport.results.push_back(info(64, 64));
    client.transport.fail_receive_at = Some((2, TransportError::Timeout));
    assert_eq!(
        client.open_session(),
        Err(ClientError::Transport(TransportError::Timeout)),
        "the answer to SessionStart"
    );
    client
        .transport
        .results
        .push_back(OpResult::ProtocolMismatch { firmware: 9 });
    assert_eq!(
        client.open_session(),
        Err(ClientError::ProtocolMismatch {
            host: PROTOCOL,
            firmware: 9
        })
    );
    assert_eq!(client.transport.resets, 0);
}

//! Sessions, the order of ops, and `StopAll` (README "Requests and sessions").

use super::fake::{Clock, FakeHardware};
use super::{ARENA, Rig, stop_all_events};
use crate::bridge::{Bridge, Session};
use crate::usb_identity::BUILD_ID;
use fw_protocol::{
    Channels, Len, MAX_REQUEST, MAX_RESPONSE, MalformedReason, Op, OpResult, PROTOCOL, SessionInfo,
    Timers,
};

#[test]
fn before_a_session_start_every_other_op_answers_no_session_and_stops_the_request() {
    let clock = Clock::default();
    let mut rig = Rig::boot(&clock);
    let start = Op::SessionStart { protocol: PROTOCOL };
    assert_eq!(
        rig.run(&[Op::StopAll, start]),
        [OpResult::NoSession, OpResult::Skipped]
    );
    assert_eq!(rig.hw.take(), [], "nothing ran");
    assert_eq!(rig.bridge.session(), Session::Closed);
}

#[test]
fn a_session_start_with_another_protocol_answers_protocol_mismatch_and_opens_no_session() {
    let clock = Clock::default();
    let mut rig = Rig::boot(&clock);
    let other = Op::SessionStart {
        protocol: PROTOCOL + 1,
    };
    assert_eq!(
        rig.one(other),
        OpResult::ProtocolMismatch { firmware: PROTOCOL }
    );
    assert_eq!(rig.hw.take(), [], "no StopAll");
    assert_eq!(rig.one(Op::StopAll), OpResult::NoSession);
}

#[test]
fn a_session_start_reports_the_firmwares_protocol_build_id_and_limits() {
    let clock = Clock::default();
    let mut rig = Rig::boot(&clock);
    let info = SessionInfo {
        protocol: PROTOCOL,
        build_id: BUILD_ID,
        arena_bytes: ARENA,
        max_request: MAX_REQUEST,
        max_response: MAX_RESPONSE,
        channels: Channels::from(0x00FF),
        timers: Timers::try_from(0b1111).expect("four timers are a timer set"),
    };
    assert_eq!(
        rig.one(Op::SessionStart { protocol: PROTOCOL }),
        OpResult::Session(info)
    );
    assert_eq!(rig.bridge.session(), Session::Open);
}

#[test]
fn a_session_start_runs_stop_all_first() {
    let clock = Clock::default();
    let mut rig = Rig::boot(&clock);
    rig.one(Op::SessionStart { protocol: PROTOCOL });
    assert_eq!(rig.hw.take(), stop_all_events());
}

#[test]
fn stop_all_aborts_every_bridge_channel_disables_every_state_machine_releases_every_pin_and_resets_i2c1()
 {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    assert_eq!(rig.one(Op::StopAll), OpResult::Done);
    assert_eq!(rig.hw.take(), stop_all_events());
    assert_eq!(
        rig.bridge.session(),
        Session::Open,
        "the session stays open"
    );
}

#[test]
fn boot_runs_stop_all() {
    let clock = Clock::default();
    let mut hw = FakeHardware::new(&clock, ARENA as usize);
    let bridge = Bridge::boot(ARENA, &mut hw);
    assert_eq!(hw.take(), stop_all_events());
    assert_eq!(bridge.session(), Session::Closed);
}

#[test]
fn a_session_stop_runs_stop_all_and_closes_the_session() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    assert_eq!(rig.one(Op::SessionStop), OpResult::Done);
    assert_eq!(rig.hw.take(), stop_all_events());
    assert_eq!(rig.bridge.session(), Session::Closed);
    assert_eq!(rig.one(Op::StopAll), OpResult::NoSession);
}

#[test]
fn a_usb_loss_runs_stop_all_and_closes_the_session() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.bridge.usb_loss(&mut rig.hw);
    assert_eq!(rig.hw.take(), stop_all_events());
    assert_eq!(rig.bridge.session(), Session::Closed);
}

#[test]
fn the_first_op_that_fails_stops_the_request_and_later_ops_answer_skipped() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let past_end = Op::BufRead {
        offset: ARENA,
        len: Len::MIN,
    };
    assert_eq!(
        rig.run(&[
            Op::PioStatus {
                block: fw_protocol::Block::Pio0
            },
            past_end,
            Op::StopAll
        ]),
        [idle_pio_status(), OpResult::OutOfArena, OpResult::Skipped]
    );
}

/// The `PioStatus` of a block whose registers all read 0.
fn idle_pio_status() -> OpResult<'static> {
    use fw_protocol::{Exec, PioStatus, SmState, SmStatus};
    let sm = SmStatus {
        pc: 0,
        state: SmState::Disabled,
        exec: Exec::Clear,
    };
    OpResult::PioStatus(PioStatus {
        flevel: 0,
        fdebug: 0,
        irq: 0,
        sms: [sm; 4],
    })
}

#[test]
fn a_request_that_does_not_decode_runs_nothing_and_answers_malformed() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let bytes = rig.serve_bytes(&[5, 1, 0x7F]).to_vec();
    let response = fw_protocol::decode_response(&bytes).expect("the malformed response decodes");
    assert_eq!(
        (response.seq, response.results.as_slice()),
        (5, &[OpResult::Malformed(MalformedReason::Invalid)][..])
    );
    assert_eq!(rig.hw.take(), []);
}

#[test]
fn a_request_whose_worst_case_response_is_exactly_max_response_runs() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    rig.hw
        .arena
        .iter_mut()
        .enumerate()
        .for_each(|(n, b)| *b = u8::try_from(n % 256).expect("n modulo 256 fits a byte"));
    // The response: seq 1 and the count, one byte each, and `Data`: its tag, a 2-byte length, and 4091 bytes.
    let read = Op::BufRead {
        offset: 0,
        len: Len::try_from(4091).expect("4091 is a length"),
    };
    let bytes = rig.serve_bytes(&encode(&[read])).to_vec();
    assert_eq!(bytes.len(), usize::from(MAX_RESPONSE));
    let response = fw_protocol::decode_response(&bytes).expect("the longest response decodes");
    assert_eq!(
        response.results.as_slice(),
        [OpResult::Data(&rig.hw.arena[..4091])]
    );
}

#[test]
fn a_request_whose_worst_case_response_is_one_byte_over_max_response_answers_malformed() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let read = Op::BufRead {
        offset: 0,
        len: Len::try_from(4092).expect("4092 is a length"),
    };
    assert_eq!(
        rig.run(&[read]),
        [OpResult::Malformed(MalformedReason::ResponseTooLong)]
    );
    assert_eq!(rig.hw.take(), []);
}

/// The encoding of a request of `ops` with the sequence number 1.
pub(super) fn encode(ops: &[Op<'_>]) -> std::vec::Vec<u8> {
    let request = fw_protocol::Request {
        seq: 1,
        ops: ops.iter().copied().collect(),
    };
    let mut buf = std::vec![0; 8192];
    fw_protocol::encode_request(&request, &mut buf)
        .expect("the request fits 8192 bytes")
        .to_vec()
}

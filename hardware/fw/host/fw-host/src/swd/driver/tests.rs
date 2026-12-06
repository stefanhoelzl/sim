//! The driver on the scripted fake module: the op lists of its requests in their order and request boundaries,
//! its batches, and its errors.

use super::*;
use crate::fake::{Answer, Fake, Shared};
use crate::swd::program::sequence;
use crate::swd::target::ran;
use crate::swd::traits::RESET_PULSE;
use crate::transport::TransportError;
use fw_protocol::{
    BuildId, Endpoint, MAX_REQUEST, MAX_RESPONSE, PROTOCOL, Pace, SessionInfo, Timers,
    decode_request,
};
use probe_rs::CoreStatus;
use probe_rs::architecture::arm::RawDapAccess;
use probe_rs::architecture::arm::dp::{DPIDR, SelectV1};
use probe_rs::architecture::arm::sequences::DefaultArmSequence;
use probe_rs::probe::{DebugProbe, WireProtocol};

const DPIDR_ADDRESS: RegisterAddress = RegisterAddress::DpRegister(DPIDR::ADDRESS);
const SELECT: RegisterAddress = RegisterAddress::DpRegister(SelectV1::ADDRESS);
const DRW: RegisterAddress = RegisterAddress::ApRegister(0x0C);
/// DPIDR of the STM32U575, with odd parity.
const ID: u32 = 0x0BE1_2477;
/// The nRESET bit of `swj_pins`.
const NRESET: u32 = 1 << 7;
/// The setup's ops: `BufWrite`, 12 triples, `PinAssign`, `PadConfig`, and the enable triple.
const SETUP_OPS: usize = 42;
/// The index of `PinAssign` among them.
const PIN_ASSIGN: usize = 37;

fn info(channels: u16, timers: u8, arena_bytes: u32, max_request: u16) -> OpResult<'static> {
    OpResult::Session(SessionInfo {
        protocol: PROTOCOL,
        build_id: BuildId::new("tree").expect("tree is a build ID"),
        arena_bytes,
        max_request,
        max_response: MAX_RESPONSE,
        channels: Channels::from(channels),
        timers: Timers::try_from(timers).expect("the timers are a timer set"),
    })
}

/// A session with the bridge channels 2 and 3, the pacing timer 2, and 64 KiB of arena.
fn session() -> OpResult<'static> {
    info(0b1100, 0b100, 1 << 16, MAX_REQUEST)
}

/// The setup's results, with `pin_assign` for `PinAssign`, up to it where it stops the request.
fn setup_results(pin_assign: OpResult<'static>) -> Vec<OpResult<'static>> {
    let mut results = vec![OpResult::Done; SETUP_OPS];
    if pin_assign.stops_request() {
        results.truncate(PIN_ASSIGN + 1);
    }
    results[PIN_ASSIGN] = pin_assign;
    results
}

/// A module that opens a session and answers the setup with `pin_assign` for `PinAssign`.
fn module_with(session: OpResult<'static>, pin_assign: OpResult<'static>) -> Shared {
    let results = [session].into_iter().chain(setup_results(pin_assign));
    Shared::new(Fake::answering(results.collect()))
}

/// The driver, open, and its module with no request recorded yet.
fn opened(settings: SwdSettings) -> (SwdProbe<Shared>, Shared) {
    let module = module_with(session(), OpResult::GpioBase(GpioBase::Gpio0));
    let probe = SwdProbe::connect(module.handle(), settings)
        .expect("the driver connects to the fake module");
    module.fake().requests.clear();
    (probe, module)
}

fn open() -> (SwdProbe<Shared>, Shared) {
    opened(SwdSettings::default())
}

/// Queues `n` results `Done`.
fn done(module: &Shared, n: usize) {
    module.fake().results.extend(vec![OpResult::Done; n]);
}

/// Queues the results of a batch whose RX words are `rx`.
fn batch(module: &Shared, rx: &[u32]) {
    done(module, 5);
    let bytes = rx.iter().flat_map(|w| w.to_le_bytes()).collect();
    module.fake().results.push_back(Answer::Data(bytes));
}

/// Queues the results of a batch whose first transfer gets `ack` and of the resume after it, for `words` TX words.
fn failed(module: &Shared, ack: u32, words: usize) {
    let mut rx = vec![u32::MAX; words];
    rx[0] = ack << 29;
    batch(module, &rx);
    done(module, RESUME_OPS);
}

/// The ops of the resume and of the other frames at half-bit pace.
const RESUME_OPS: usize = 11;
/// The ops of the recovery path: `Abort`, `BufWrite`, and five triples.
const RECOVERY_OPS: usize = 17;

/// `result` with its error as text: `ArmError` has no `PartialEq`.
fn text<T>(result: Result<T, ArmError>) -> Result<T, String> {
    result.map_err(|error| format!("{error:?}"))
}

/// The text of the error `error`.
fn dap<T>(error: DapError) -> Result<T, String> {
    Err(format!("{:?}", ArmError::Dap(error)))
}

/// Whether `error` names `what`.
fn mentions(error: &ArmError, what: &str) -> bool {
    format!("{error:?}").contains(what)
}

/// An endpoint, short.
fn name(endpoint: Endpoint) -> String {
    match endpoint {
        Endpoint::Arena { offset, .. } => format!("Arena {offset}"),
        Endpoint::TxFifo { .. } => "TxFifo".to_owned(),
        Endpoint::RxFifo { .. } => "RxFifo".to_owned(),
        Endpoint::InstrMem { .. } => "InstrMem".to_owned(),
        Endpoint::SmInstr { .. } => "SmInstr".to_owned(),
        Endpoint::PioReg { reg, .. } => format!("{reg:?}"),
    }
}

/// A pace, short.
fn pace(pace: Pace) -> &'static str {
    match pace {
        Pace::None => "",
        Pace::Timer(_) => " paced",
        Pace::Dreq(..) => " dreq",
    }
}

/// `op` as text: a stream from the arena with the words it carries, out of the last `BufWrite`.
fn describe(op: &Op<'_>, arena: &mut (u32, Vec<u8>)) -> String {
    match *op {
        Op::BufWrite { offset, bytes } => {
            *arena = (offset, bytes.get().to_vec());
            format!("BufWrite {offset} {}", bytes.get().len())
        }
        Op::Stream {
            from: Endpoint::Arena { offset, .. },
            to,
            count,
            pace: paced,
            ..
        } => {
            let at = usize::try_from(offset - arena.0)
                .expect("the stream starts within the written arena");
            let len = usize::try_from(count.get()).expect("a stream's word count fits a usize") * 4;
            let words = arena.1[at..at + len]
                .as_chunks::<4>()
                .0
                .iter()
                .map(|word| u32::from_le_bytes(*word))
                .collect::<Vec<_>>();
            format!("{} {words:x?}{}", name(to), pace(paced))
        }
        Op::Stream { from, to, .. } => format!("{} -> {}", name(from), name(to)),
        Op::Start { .. } => "Start".to_owned(),
        Op::Wait { .. } => "Wait".to_owned(),
        other => format!("{other:?}"),
    }
}

/// The ops of every request the module got since the last `clear`, one list per request.
fn requests(module: &Shared) -> Vec<Vec<String>> {
    let mut arena = (0, Vec::new());
    module
        .fake()
        .requests
        .iter()
        .map(|bytes| {
            let request = decode_request(bytes).expect("each sent request decodes");
            request
                .ops
                .iter()
                .map(|op| describe(op, &mut arena))
                .collect()
        })
        .collect()
}

/// `stream` and its `Start` and `Wait`.
fn triple(stream: &str) -> Vec<String> {
    vec![stream.to_owned(), "Start".to_owned(), "Wait".to_owned()]
}

/// The ops of a frame of `writes`, after its `BufWrite` of `bytes`.
fn frame(bytes: usize, writes: &[&str]) -> Vec<String> {
    let mut ops = vec![format!("BufWrite 0 {bytes}")];
    ops.extend(writes.iter().flat_map(|write| triple(write)));
    ops
}

/// The ops of a batch of `tx`, the words of its packets.
fn batch_ops(tx: &[u32]) -> Vec<String> {
    vec![
        format!("BufWrite 0 {}", tx.len() * 4),
        format!("TxFifo {tx:x?} dreq"),
        "RxFifo -> Arena 4096".to_owned(),
        "Start".to_owned(),
        "Wait".to_owned(),
        format!("BufRead {{ offset: 4096, len: Len({}) }}", tx.len() * 4),
    ]
}

/// The TX words of `packets`.
fn tx(packets: &[Packet]) -> Vec<u32> {
    packets.iter().flat_map(|packet| packet.words()).collect()
}

/// The ops of the resume.
fn resume_ops() -> Vec<String> {
    let mut ops = vec!["BufWrite 0 24".to_owned()];
    ops.extend(triple("Ctrl [0]"));
    ops.push("PaceTimer { timer: Timer(2), x: 1, y: 72 }".to_owned());
    ops.extend(triple("SmInstr [b842, b042, a0c3, 2] paced"));
    ops.extend(triple("Ctrl [1]"));
    ops
}

/// The ops of the close: the state machine disabled and `SessionStop`.
fn stop_ops() -> Vec<String> {
    let mut ops = frame(4, &["Ctrl [0]"]);
    ops.push("SessionStop".to_owned());
    ops
}

/// The ops of a resubmission of `tx`, the words of its packets, at 1 MHz: the resume's, then the batch's.
fn resubmission_ops(tx: &[u32]) -> Vec<String> {
    let mut ops = resume_ops();
    ops[0] = format!("BufWrite 0 {}", 24 + tx.len() * 4);
    ops.extend(batch_ops(tx).into_iter().skip(1));
    ops
}

/// Queues the results of a resubmission whose batch's RX words are `rx`.
fn resubmitted(module: &Shared, rx: &[u32]) {
    done(module, RESUME_OPS - 1);
    batch(module, rx);
}

/// The idle packet of d cycles.
fn idle(d: u32) -> Packet {
    Packet::Idle(Idle::within(d).expect("d cycles fit one idle packet"))
}

/// The trailing idle packet.
const TRAILING: Packet = Packet::Idle(Idle::TRAILING);

/// The RX words of a read of `data` with the wrong parity.
fn bad_parity(data: u32) -> [u32; 2] {
    let [a, b] = ran(data);
    [a, b ^ 1 << 31]
}

/// d after `waits` WAITs with the limit `limit`.
fn d_after(waits: u32, limit: u32) -> u32 {
    (32 << (waits - 1).min(8)).min(limit)
}

/// The RX words of a batch of an idle packet of `idle` TX words, then a transfer that gets WAIT.
fn waiting(idle: usize) -> Vec<u32> {
    let mut rx = vec![0; idle];
    rx.extend([0b010 << 29, u32::MAX]);
    rx
}

/// Queues and runs a DPIDR read that meets `waits` WAITs, then OK, with d's limit `limit`, and clears the requests.
fn learn(probe: &mut SwdProbe<Shared>, module: &Shared, waits: u32, limit: u32) {
    batch(module, &waiting(0));
    for wait in 1..waits {
        resubmitted(module, &waiting(idle(d_after(wait, limit)).len()));
    }
    let mut rx = vec![0; idle(d_after(waits, limit)).len()];
    rx.extend(ran(ID));
    resubmitted(module, &rx);
    assert_eq!(text(probe.raw_read_register(DPIDR_ADDRESS)), Ok(ID));
    assert!(module.fake().results.is_empty());
    module.fake().requests.clear();
}

#[test]
fn open_sends_the_setup_in_its_order_in_two_requests_after_the_session() {
    let module = module_with(session(), OpResult::GpioBase(GpioBase::Gpio0));
    let _probe = SwdProbe::connect(module.handle(), SwdSettings::default())
        .expect("the driver connects to the fake module");
    let requests = requests(&module);
    assert_eq!(
        requests.iter().map(Vec::len).collect::<Vec<_>>(),
        [0, 1, 32, 10],
        "the request without ops, SessionStart, and the setup"
    );
    assert_eq!(requests[1], ["SessionStart { protocol: 1 }"]);
    let program = program::program()
        .code
        .iter()
        .map(|&w| u32::from(w))
        .collect::<Vec<_>>();
    let mut expected = frame(
        4 * (32 + 16),
        &[
            &format!("InstrMem {program:x?}"),
            "ClkDiv(Sm(0)) [240000]",
            "ExecCtrl(Sm(0)) [4001b080]",
            "ShiftCtrl(Sm(0)) [f0000]",
            "PinCtrl(Sm(0)) [4468c231]",
            "SmInstr [a003, a063]",
            "PinCtrl(Sm(0)) [4468c211]",
            "SmInstr [e000, e081]",
            "PinCtrl(Sm(0)) [4468c231]",
            "ShiftCtrl(Sm(0)) [800f0000, f0000]",
            "Ctrl [10]",
            "SmInstr [2, e044]",
        ],
    );
    expected.push(format!(
        "{:?}",
        Op::PinAssign {
            pins: swd_pins(),
            block: fw_protocol::Block::Pio0
        }
    ));
    expected.push(format!(
        "{:?}",
        Op::PadConfig {
            pins: swd_pins(),
            pull: Pull::None,
            drive: Drive::Ma4,
            slew: Slew::Fast,
            schmitt: Schmitt::On,
            input: Input::On,
        }
    ));
    expected.extend(triple("Ctrl [1]"));
    assert_eq!(requests[2..].concat(), expected);
    assert_eq!(u64::from(swd_pins()), 1 << 16 | 1 << 17 | 1 << 22);
    assert!(module.fake().results.is_empty());
}

#[test]
fn open_resets_the_usb_port_once_where_a_response_an_earlier_host_left_answers_session_start() {
    let (_probe, module) = opened(SwdSettings::default());
    assert_eq!(module.fake().resets, 0, "a clean open resets nothing");
    let results = [session(), session()]
        .into_iter()
        .chain(setup_results(OpResult::GpioBase(GpioBase::Gpio0)));
    let module = Shared::new(Fake::answering(results.collect()));
    module
        .fake()
        .pending
        .push_back(crate::fake::response(2025, &[OpResult::Done]));
    assert!(SwdProbe::connect(module.handle(), SwdSettings::default()).is_ok());
    assert_eq!(module.fake().resets, 1);
    assert!(
        module.fake().results.is_empty(),
        "the reset dropped the first session's answer"
    );
}

#[test]
fn open_answers_a_probe_rs_probe_on_the_driver() {
    let module = module_with(session(), OpResult::GpioBase(GpioBase::Gpio0));
    let probe = SwdProbe::open(module.handle(), SwdSettings::default())
        .expect("the driver opens on the fake module");
    assert_eq!(probe.get_name(), "fw-host SWD");
}

#[test]
fn open_refuses_a_clock_below_2_khz_before_any_request() {
    let module = module_with(session(), OpResult::Done);
    let settings = SwdSettings {
        khz: 1,
        ..SwdSettings::default()
    };
    assert_eq!(
        SwdProbe::connect(module.handle(), settings).expect_err("a 1 kHz clock fails the connect"),
        SwdError::Speed(1)
    );
    assert_eq!(module.fake().requests, [] as [Vec<u8>; 0]);
    assert_eq!(
        SwdError::Speed(1).to_string(),
        "an SWD clock of 1 kHz is below the 2 kHz the driver supports"
    );
}

#[test]
fn open_fails_on_a_failed_reset_or_transfer_in_the_session_or_the_setup() {
    let module = module_with(session(), OpResult::Done);
    module
        .fake()
        .pending
        .push_back(crate::fake::response(2025, &[OpResult::Done]));
    module.fake().fail_reset = Some(TransportError::Failed("gone".to_owned()));
    assert_eq!(
        SwdProbe::connect(module.handle(), SwdSettings::default())
            .expect_err("a failed reset fails the connect"),
        SwdError::Transport("the USB transfer failed: gone".to_owned())
    );
    assert_eq!(module.fake().requests.len(), 2, "the first opening only");
    let module = module_with(session(), OpResult::Done);
    module.fake().fail_send = Some(TransportError::Disconnected);
    assert_eq!(
        SwdProbe::connect(module.handle(), SwdSettings::default())
            .expect_err("a module that left the USB fails the connect"),
        SwdError::Transport("the module left the USB".to_owned())
    );
    let module = module_with(session(), OpResult::GpioBase(GpioBase::Gpio0));
    module.fake().fail_receive_at = Some((2, TransportError::Timeout));
    assert_eq!(
        SwdProbe::connect(module.handle(), SwdSettings::default())
            .expect_err("a timed-out receive fails the connect"),
        SwdError::Transport("the USB transfer timed out".to_owned())
    );
}

#[test]
fn open_needs_two_channels_a_timer_the_arena_and_a_request_that_carries_a_transfer() {
    let arena = u32::from(MAX_REQUEST) + u32::from(MAX_RESPONSE);
    for session in [
        info(0b1000, 0b1, arena, MAX_REQUEST),
        info(0b11, 0, arena, MAX_REQUEST),
        info(0b11, 0b1, arena - 1, MAX_REQUEST),
    ] {
        let module = module_with(session, OpResult::Done);
        let error = SwdProbe::connect(module.handle(), SwdSettings::default())
            .expect_err("a session short of a channel, the timer, or arena fails the connect");
        assert!(matches!(error, SwdError::Limits(_)), "{error}");
        assert_eq!(
            requests(&module)[2..],
            [["SessionStop".to_owned()]],
            "the opening, then its close"
        );
    }
    assert!(
        SwdProbe::connect(
            module_with(
                info(0b11, 0b1, arena, MAX_REQUEST),
                OpResult::GpioBase(GpioBase::Gpio0)
            ),
            SwdSettings::default()
        )
        .is_ok()
    );
    let module = module_with(info(0b11, 0b1, arena, 32), OpResult::Done);
    assert_eq!(
        SwdProbe::connect(module.handle(), SwdSettings::default()).expect_err("a 32-byte request fails the connect"),
        SwdError::Limits(
            "a request of 32 bytes and a response of 4096 bytes carry no SWD transfer with its trailing idle \
             packet"
                .to_owned()
        )
    );
}

#[test]
fn open_fails_on_a_refused_pin_assign_and_on_the_other_window() {
    let module = module_with(session(), OpResult::PinTaken);
    let error = SwdProbe::connect(module.handle(), SwdSettings::default())
        .expect_err("a refused pin assign fails the connect");
    let op = format!(
        "{:?}",
        Op::PinAssign {
            pins: swd_pins(),
            block: fw_protocol::Block::Pio0
        }
    );
    assert_eq!(
        error,
        SwdError::Refused {
            op: op.clone(),
            result: "PinTaken".to_owned()
        }
    );
    assert_eq!(
        error.to_string(),
        format!("the module answered {op} with PinTaken")
    );
    assert_eq!(
        requests(&module).last(),
        Some(&stop_ops()),
        "the failed open closes the session it opened"
    );
    let module = module_with(session(), OpResult::GpioBase(GpioBase::Gpio16));
    assert_eq!(
        SwdProbe::connect(module.handle(), SwdSettings::default())
            .expect_err("the other GPIO window fails the connect"),
        SwdError::WrongBase(GpioBase::Gpio16)
    );
}

#[test]
fn a_frame_without_words_fails_before_it_is_sent() {
    let (mut probe, module) = open();
    let stop = probe
        .exchange(&Frame::new())
        .expect_err("a frame without words fails");
    assert!(matches!(stop.into_error(), SwdError::Limits(_)));
    assert_eq!(module.fake().requests, [] as [Vec<u8>; 0]);
}

#[test]
fn writes_queue_until_a_flush_and_a_read_sends_them_in_its_batch() {
    let (mut probe, module) = open();
    probe
        .raw_write_register(SELECT, 1)
        .expect("the write of SELECT queues");
    probe
        .raw_write_block(SELECT, &[2, 3])
        .expect("the block write of SELECT queues");
    assert_eq!(module.fake().requests, [] as [Vec<u8>; 0]);
    batch(&module, &[ran(1), ran(2), ran(3)].concat());
    probe
        .raw_flush()
        .expect("the flush sends the queued writes");
    let writes = [
        Packet::write(SELECT, 1),
        Packet::write(SELECT, 2),
        Packet::write(SELECT, 3),
    ];
    assert_eq!(requests(&module), [batch_ops(&tx(&writes))]);
    module.fake().requests.clear();
    probe
        .raw_write_register(SELECT, 4)
        .expect("the write of SELECT queues");
    batch(&module, &[ran(4), ran(ID)].concat());
    assert_eq!(text(probe.raw_read_register(DPIDR_ADDRESS)), Ok(ID));
    assert_eq!(
        requests(&module),
        [batch_ops(&tx(&[
            Packet::write(SELECT, 4),
            Packet::read(DPIDR_ADDRESS)
        ]))]
    );
}

#[test]
fn ap_reads_end_with_rdbuff_and_answer_the_reads_after_the_first() {
    let (mut probe, module) = open();
    batch(&module, &[ran(0xBAD), ran(1), ran(2), ran(3)].concat());
    let mut values = [0; 3];
    probe
        .raw_read_block(DRW, &mut values)
        .expect("the block read of DRW runs");
    assert_eq!(values, [1, 2, 3]);
    let rdbuff = Packet::read(RdBuff::ADDRESS.into());
    let packets = [
        Packet::read(DRW),
        Packet::read(DRW),
        Packet::read(DRW),
        rdbuff,
    ];
    assert_eq!(requests(&module), [batch_ops(&tx(&packets))]);
}

#[test]
fn a_read_with_a_wrong_parity_fails() {
    let (mut probe, module) = open();
    batch(&module, &bad_parity(ID));
    assert_eq!(
        text(probe.raw_read_register(DPIDR_ADDRESS)),
        dap(DapError::IncorrectParity)
    );
    assert_eq!(
        requests(&module).len(),
        1,
        "no resume: the program didn't drain"
    );
}

#[test]
fn a_wrong_parity_before_a_failed_packet_fails_after_the_resume() {
    let (mut probe, module) = open();
    batch(&module, &[bad_parity(ID), [0b010 << 29, u32::MAX]].concat());
    done(&module, RESUME_OPS);
    let mut values = [0; 2];
    assert_eq!(
        text(probe.raw_read_block(DPIDR_ADDRESS, &mut values)),
        dap(DapError::IncorrectParity)
    );
    assert_eq!(requests(&module)[1], resume_ops());
}

/// A `max_request` that carries a lone batch of one transfer and its trailing idle packet, but no resubmission of one
/// with its idle packets: one byte less than the 153 of the smallest resubmission at 2 kHz, in postcard bytes 3 of
/// `seq` at its widest, 1 of the op count, and 149 of its 16 ops: the `BufWrite` of the resume's 6 words and the
/// batch's 4 TX words, 43; the resume's three writes, 12 + 2 + 5, `PaceTimer` 6 with 13 + 2 + 5, and 12 + 2 + 5; and
/// the batch's two streams, `Start`, `Wait`, and `BufRead`, 15 + 16 + 2 + 5 + 4 (the answers at 1176, two bytes).
const TOO_SMALL: u16 = 152;

#[test]
fn a_fault_no_acknowledgment_or_a_protocol_error_fails_after_the_resume_alone() {
    for (ack, error) in [
        (0b100, DapError::FaultResponse),
        (0b111, DapError::NoAcknowledge),
        (0b000, DapError::Protocol(WireProtocol::Swd)),
    ] {
        let (mut probe, module) = open();
        failed(&module, ack, 2);
        assert_eq!(text(probe.raw_read_register(DPIDR_ADDRESS)), dap(error));
        let requests = requests(&module);
        assert_eq!(
            requests,
            [batch_ops(&tx(&[Packet::read(DPIDR_ADDRESS)])), resume_ops()]
        );
        assert!(module.fake().results.is_empty());
    }
}

#[test]
fn a_wait_is_resubmitted_in_the_request_of_the_resume_up_to_wait_retries_times_in_a_row() {
    let (mut probe, module) = open();
    batch(&module, &waiting(0));
    for wait in 1..100 {
        resubmitted(&module, &waiting(idle(d_after(wait, 2048)).len()));
    }
    let mut rx = vec![0; idle(2048).len()];
    rx.extend(ran(ID));
    resubmitted(&module, &rx);
    assert_eq!(text(probe.raw_read_register(DPIDR_ADDRESS)), Ok(ID));
    let requests = requests(&module);
    assert_eq!(requests.len(), 101, "one request per WAIT");
    let read = Packet::read(DPIDR_ADDRESS);
    assert_eq!(requests[0], batch_ops(&tx(&[read])));
    assert_eq!(
        requests[1],
        resubmission_ops(&tx(&[idle(32), read])),
        "the resume, then the same packet after 32 idle cycles"
    );
    assert_eq!(requests[2], resubmission_ops(&tx(&[idle(64), read])));
    assert_eq!(requests[100], resubmission_ops(&tx(&[idle(2048), read])));
}

#[test]
fn the_wait_past_wait_retries_fails_after_the_resume_alone() {
    let (mut probe, module) = open();
    batch(&module, &waiting(0));
    for wait in 1..=100 {
        resubmitted(&module, &waiting(idle(d_after(wait, 2048)).len()));
    }
    done(&module, RESUME_OPS);
    assert_eq!(
        text(probe.raw_read_register(DPIDR_ADDRESS)),
        dap(DapError::WaitResponse)
    );
    let sent = requests(&module);
    assert_eq!(sent.len(), 102);
    assert_eq!(sent[101], resume_ops(), "the last request a lone resume");
    assert!(module.fake().results.is_empty());
    let settings = SwdSettings {
        wait_retries: 0,
        ..SwdSettings::default()
    };
    let (mut probe, module) = opened(settings);
    failed(&module, 0b010, 2);
    assert_eq!(
        text(probe.raw_read_register(DPIDR_ADDRESS)),
        dap(DapError::WaitResponse)
    );
    assert_eq!(requests(&module)[1], resume_ops());
}

#[test]
fn a_wait_after_packets_that_ran_counts_from_one_and_resubmits_only_the_rest() {
    let settings = SwdSettings {
        wait_retries: 1,
        ..SwdSettings::default()
    };
    let (mut probe, module) = opened(settings);
    probe
        .raw_write_register(SELECT, 1)
        .expect("the write of SELECT queues");
    batch(&module, &[1, 1 << 31, 0b010 << 29, u32::MAX]);
    resubmitted(&module, &[[0].as_slice(), &ran(ID)].concat());
    assert_eq!(text(probe.raw_read_register(DPIDR_ADDRESS)), Ok(ID));
    assert_eq!(
        requests(&module)[1],
        resubmission_ops(&tx(&[idle(32), Packet::read(DPIDR_ADDRESS)]))
    );
    batch(&module, &[1, 1 << 31, 0b010 << 29, u32::MAX]);
    resubmitted(&module, &waiting(idle(64).len()));
    done(&module, RESUME_OPS);
    probe
        .raw_write_register(SELECT, 1)
        .expect("the write of SELECT queues");
    assert_eq!(
        text(probe.raw_read_register(DPIDR_ADDRESS)),
        dap(DapError::WaitResponse),
        "two WAITs of the same packet"
    );
}

#[test]
fn a_wait_after_a_resubmitted_packet_ran_counts_from_one_again() {
    let settings = SwdSettings {
        wait_retries: 1,
        ..SwdSettings::default()
    };
    let (mut probe, module) = opened(settings);
    batch(&module, &[0b010 << 29, u32::MAX, u32::MAX, u32::MAX]);
    resubmitted(
        &module,
        &[[0].as_slice(), &ran(ID), &[0b010 << 29, u32::MAX]].concat(),
    );
    resubmitted(
        &module,
        &[vec![0; idle(64).len()], ran(ID).to_vec()].concat(),
    );
    let mut values = [0; 2];
    assert_eq!(
        text(probe.raw_read_block(DPIDR_ADDRESS, &mut values)),
        Ok(())
    );
    assert_eq!(values, [ID, ID]);
    let read = Packet::read(DPIDR_ADDRESS);
    assert_eq!(
        requests(&module),
        [
            batch_ops(&tx(&[read, read])),
            resubmission_ops(&tx(&[idle(32), read, read])),
            resubmission_ops(&tx(&[idle(64), read])),
        ],
        "the second WAIT is the first in a row, since the first read of the resubmission ran"
    );
}

#[test]
fn the_levels_are_the_last_value_of_a_run_and_an_empty_run_answers_an_error() {
    assert_eq!(text(levels(&[1, 2, 1 << 22])), Ok(1 << 22));
    assert!(mentions(
        &levels(&[]).expect_err("a run without a pins packet has no levels"),
        "no pins packet"
    ));
}

#[test]
fn d_carries_over_and_each_ap_access_or_dp_write_after_an_ap_access_gets_an_idle_packet() {
    let (mut probe, module) = open();
    learn(&mut probe, &module, 1, 2048);
    batch(
        &module,
        &[&ran(0xBAD)[..], &[0], &ran(1), &[0], &ran(2), &[0], &ran(3)].concat(),
    );
    let mut values = [0; 3];
    probe
        .raw_read_block(DRW, &mut values)
        .expect("the block read of DRW runs");
    assert_eq!(values, [1, 2, 3]);
    let (read, rdbuff) = (Packet::read(DRW), Packet::read(RdBuff::ADDRESS.into()));
    let packets = [read, idle(32), read, idle(32), read, idle(32), rdbuff];
    assert_eq!(
        requests(&module),
        [batch_ops(&tx(&packets))],
        "none before the first AP read, one before each AP read and the read of RDBUFF after it"
    );
    module.fake().requests.clear();
    probe
        .raw_write_block(DRW, &[1, 2])
        .expect("the block write of DRW queues");
    probe
        .raw_write_register(SELECT, 0)
        .expect("the write of SELECT queues");
    batch(
        &module,
        &[&ran(1)[..], &[0], &ran(2), &[0], &ran(0), &ran(ID)].concat(),
    );
    assert_eq!(text(probe.raw_read_register(DPIDR_ADDRESS)), Ok(ID));
    assert_eq!(
        requests(&module),
        [batch_ops(&tx(&[
            Packet::write(DRW, 1),
            idle(32),
            Packet::write(DRW, 2),
            idle(32),
            Packet::write(SELECT, 0),
            Packet::read(DPIDR_ADDRESS)
        ]))],
        "one before the AP write and the DP write after an AP write, none before the DP read after a DP write"
    );
}

#[test]
fn ap_writes_after_ap_writes_fill_one_request_with_their_idle_packets_and_one_more_takes_a_second()
{
    let (mut probe, module) = open();
    learn(&mut probe, &module, 1, 2048);
    done(&module, 4);
    assert_eq!(probe.set_speed(10_000).ok(), Some(9000));
    let pair = idle(32).len() + 2;
    let writes = (probe.lone_words - 2 - TRAILING.len()) / pair + 1;
    module.fake().requests.clear();
    batch(&module, &vec![0; 2 + pair * (writes - 1) + 1]);
    batch(&module, &[0, 0, 0, 0]);
    probe
        .raw_write_block(DRW, &vec![0; writes + 1])
        .expect("the block write of DRW queues");
    probe
        .raw_flush()
        .expect("the flush sends the queued writes");
    let fake = module.fake();
    assert_eq!(fake.requests.len(), 2);
    assert!(fake.requests[0].len() <= usize::from(MAX_REQUEST));
    drop(fake);
    let mut first = vec![Packet::write(DRW, 0)];
    for _ in 1..writes {
        first.extend([idle(32), Packet::write(DRW, 0)]);
    }
    let more = [&first[..], &[idle(32), Packet::write(DRW, 0), TRAILING]].concat();
    first.push(TRAILING);
    assert!(
        !probe.bounds.fits(&probe.lab, &Frame::batch(tx(&more))),
        "one more write with its idle packet doesn't fit the first request"
    );
    let ops = requests(&module);
    assert_eq!(ops[0], batch_ops(&tx(&first)));
    assert_eq!(
        ops[1],
        batch_ops(&tx(&[idle(32), Packet::write(DRW, 0), TRAILING])),
        "more than 64 clean transfers keep d at its floor 32; each batch ends with its trailing idle packet"
    );
}

#[test]
fn at_2_khz_an_ap_write_and_its_idle_packet_after_an_ap_write_take_a_batch_of_their_own() {
    let (mut probe, module) = open();
    at_2_khz(&mut probe, &module);
    learn(&mut probe, &module, 6, 404);
    batch(&module, &[0, 0, 0]);
    batch(&module, &[0, 0, 0, 0]);
    probe
        .raw_write_block(DRW, &[1, 2])
        .expect("the block write of DRW queues");
    probe
        .raw_flush()
        .expect("the flush sends the queued writes");
    assert_eq!(
        requests(&module),
        [
            batch_ops(&tx(&[Packet::write(DRW, 1), TRAILING])),
            batch_ops(&tx(&[idle(404), Packet::write(DRW, 2), TRAILING]))
        ],
        "1 + 196 + 4 * 404 + 4 + 196 + 4 * 44 + 4 PIO cycles are above 2000; 1 + 4 * 404 + 4 + 196 + 180 aren't"
    );
    assert!(module.fake().results.is_empty());
}

#[test]
fn d_carries_an_ap_access_over_to_the_first_packet_of_the_next_run() {
    let (mut probe, module) = open();
    learn(&mut probe, &module, 2, 2048);
    for (address, value, rx) in [
        (DRW, 1, [&ran(1)[..], &[0]].concat()),
        (DRW, 2, [&[0][..], &ran(2), &[0]].concat()),
        (SELECT, 0, [&[0][..], &ran(0)].concat()),
        (SELECT, 1, ran(1).to_vec()),
    ] {
        probe
            .raw_write_register(address, value)
            .expect("the register write queues");
        batch(&module, &rx);
        probe.raw_flush().expect("the flush sends the queued write");
    }
    assert_eq!(
        requests(&module),
        [
            batch_ops(&tx(&[Packet::write(DRW, 1), TRAILING])),
            batch_ops(&tx(&[idle(64), Packet::write(DRW, 2), TRAILING])),
            batch_ops(&tx(&[idle(64), Packet::write(SELECT, 0)])),
            batch_ops(&tx(&[Packet::write(SELECT, 1)])),
        ],
        "an AP write and a DP write after an AP write of the flush before, none after a DP write"
    );
}

/// Runs an AP write with d at 32, then `frame`, a frame that clocks the wire without transfer packets, then a write
/// to `address`: it gets no idle packet, since the driver forgets the AP write.
fn forgets_the_ap_access(
    frame: impl FnOnce(&mut SwdProbe<Shared>, &Shared),
    address: RegisterAddress,
) {
    let (mut probe, module) = open();
    learn(&mut probe, &module, 1, 2048);
    probe
        .raw_write_register(DRW, 1)
        .expect("the write of DRW queues");
    batch(&module, &[&ran(1)[..], &[0]].concat());
    probe.raw_flush().expect("the flush sends the queued write");
    frame(&mut probe, &module);
    assert!(module.fake().results.is_empty());
    module.fake().requests.clear();
    let after = Packet::write(address, 1);
    let rx = [
        &ran(1)[..],
        &vec![0; after.trailing_idle().map_or(0, Packet::len)],
    ]
    .concat();
    batch(&module, &rx);
    probe
        .raw_write_register(address, 1)
        .expect("the register write queues");
    probe.raw_flush().expect("the flush sends the queued write");
    let packets = [after].into_iter().chain(after.trailing_idle());
    assert_eq!(
        requests(&module),
        [batch_ops(&tx(&packets.collect::<Vec<_>>()))],
        "no idle packet before {after:?}"
    );
}

#[test]
fn an_swj_sequence_or_line_reset_forgets_the_ap_access_before_it() {
    forgets_the_ap_access(
        |probe, module| {
            done(module, RESUME_OPS);
            probe
                .swj_sequence(51, u64::MAX)
                .expect("the SWJ sequence of 51 ones runs");
        },
        SELECT,
    );
}

#[test]
fn the_attach_restart_forgets_the_ap_access_before_it() {
    forgets_the_ap_access(
        |probe, module| {
            done(module, 7);
            probe.attach().expect("the attach runs");
        },
        DRW,
    );
}

#[test]
fn a_recovery_forgets_the_ap_access_before_it() {
    forgets_the_ap_access(
        |probe, module| {
            done(module, 4);
            module.fake().results.push_back(OpResult::Timeout {
                remaining: heapless::Vec::new(),
            });
            done(module, RECOVERY_OPS);
            assert_eq!(
                text(probe.raw_read_register(DPIDR_ADDRESS)),
                Err(format!("{:?}", ArmError::Timeout))
            );
        },
        DRW,
    );
}

#[test]
fn a_clock_change_forgets_the_ap_access_before_it() {
    forgets_the_ap_access(
        |probe, module| {
            done(module, 4);
            assert_eq!(probe.set_speed(1000).ok(), Some(1000));
        },
        SELECT,
    );
}

#[test]
fn the_resume_alone_forgets_the_ap_access_before_it() {
    forgets_the_ap_access(
        |probe, module| {
            failed(module, 0b100, 2);
            assert_eq!(
                text(probe.raw_read_register(DPIDR_ADDRESS)),
                dap(DapError::FaultResponse)
            );
        },
        DRW,
    );
}

#[test]
fn a_resubmitted_dp_write_after_an_ap_access_gets_one_idle_packet_not_two() {
    let (mut probe, module) = open();
    learn(&mut probe, &module, 1, 2048);
    probe
        .raw_write_register(DRW, 7)
        .expect("the write of DRW queues");
    probe
        .raw_write_register(SELECT, 0)
        .expect("the write of SELECT queues");
    batch(
        &module,
        &[&ran(7)[..], &[0, 0b010 << 29, u32::MAX]].concat(),
    );
    resubmitted(&module, &[&[0][..], &ran(0)].concat());
    probe
        .raw_flush()
        .expect("the flush sends the queued writes");
    let requests = requests(&module);
    assert_eq!(
        requests[0],
        batch_ops(&tx(&[
            Packet::write(DRW, 7),
            idle(32),
            Packet::write(SELECT, 0)
        ]))
    );
    assert_eq!(
        requests[1],
        resubmission_ops(&tx(&[idle(64), Packet::write(SELECT, 0)]))
    );
}

#[test]
fn a_resubmitted_rdbuff_gets_one_idle_packet_not_two() {
    let (mut probe, module) = open();
    learn(&mut probe, &module, 1, 2048);
    batch(
        &module,
        &[&ran(7)[..], &[0, 0b010 << 29, u32::MAX]].concat(),
    );
    resubmitted(&module, &[&[0][..], &ran(9)].concat());
    let mut values = [0];
    probe
        .raw_read_block(DRW, &mut values)
        .expect("the read of DRW runs");
    assert_eq!(values, [9]);
    let rdbuff = Packet::read(RdBuff::ADDRESS.into());
    let requests = requests(&module);
    assert_eq!(
        requests[0],
        batch_ops(&tx(&[Packet::read(DRW), idle(32), rdbuff]))
    );
    assert_eq!(
        requests[1],
        resubmission_ops(&tx(&[idle(64), rdbuff])),
        "the resubmission's idle packet only"
    );
}

#[test]
fn d_halves_after_64_clean_transfer_packets_down_to_32_and_idle_packets_dont_count() {
    let (mut probe, module) = open();
    learn(&mut probe, &module, 2, 2048);
    probe
        .raw_write_block(SELECT, &[0; 62])
        .expect("the 62 writes of SELECT queue");
    batch(&module, &[0; 124]);
    probe
        .raw_flush()
        .expect("the flush sends the queued writes");
    assert_eq!(
        probe.backoff.idle().map(Packet::Idle),
        Some(idle(64)),
        "63 transfers so far"
    );
    probe
        .raw_write_register(SELECT, 0)
        .expect("the write of SELECT queues");
    batch(&module, &[0; 2]);
    probe.raw_flush().expect("the flush sends the queued write");
    assert_eq!(
        probe.backoff.idle().map(Packet::Idle),
        Some(idle(32)),
        "the 64th: d halves to 32"
    );
    probe
        .raw_write_block(SELECT, &[0; 64])
        .expect("the 64 writes of SELECT queue");
    batch(&module, &[0; 128]);
    probe
        .raw_flush()
        .expect("the flush sends the queued writes");
    assert_eq!(
        probe.backoff.idle().map(Packet::Idle),
        Some(idle(32)),
        "after the first WAIT of the session, d stays at 32"
    );
}

#[test]
fn a_resubmission_carries_the_resume_first_and_its_batch_to_the_max_request_edge() {
    let (mut probe, module) = open();
    let writes = (probe.resumed_words - idle(32).len()) / 2;
    assert!(writes < probe.lone_words / 2);
    probe
        .raw_write_block(SELECT, &vec![0; writes])
        .expect("the writes of SELECT queue");
    let mut rx = vec![u32::MAX; 2 * writes];
    rx[0] = 0b010 << 29;
    batch(&module, &rx);
    resubmitted(&module, &vec![0; idle(32).len() + 2 * writes]);
    probe
        .raw_flush()
        .expect("the flush sends the queued writes");
    let ops = requests(&module);
    assert_eq!(ops.len(), 2);
    assert_eq!(ops[1][1..11], resume_ops()[1..], "the resume first");
    let len = module.fake().requests[1].len();
    assert!(
        len <= usize::from(MAX_REQUEST) && len + 8 > usize::from(MAX_REQUEST),
        "{len}"
    );
    let mut more = vec![Packet::write(SELECT, 0); writes + 1];
    more.insert(0, idle(32));
    let frame = resubmission(&probe.lab, probe.divider, tx(&more));
    assert!(
        !probe.bounds.fits(&probe.lab, &frame),
        "one write more doesn't fit"
    );
}

/// Sets the clock to 2 kHz.
fn at_2_khz(probe: &mut SwdProbe<Shared>, module: &Shared) {
    done(module, 4);
    assert_eq!(probe.set_speed(2).ok(), Some(2));
    module.fake().requests.clear();
}

/// Reads one DRW at 2 kHz with d at 404: the read and its trailing idle packet, then the idle packet and `RDBUFF` in
/// a batch of their own.
fn read_drw_at_2_khz(probe: &mut SwdProbe<Shared>, module: &Shared) {
    batch(module, &[&ran(5)[..], &[0]].concat());
    batch(module, &[&[0][..], &ran(6)].concat());
    let mut values = [0];
    probe
        .raw_read_block(DRW, &mut values)
        .expect("the read of DRW runs");
    assert_eq!(values, [6]);
    let rdbuff = Packet::read(RdBuff::ADDRESS.into());
    assert_eq!(
        requests(module),
        [
            batch_ops(&tx(&[Packet::read(DRW), TRAILING])),
            batch_ops(&tx(&[idle(404), rdbuff]))
        ],
        "1 + 193 + 4 * 404 + 4 + 193 PIO cycles are above 2000"
    );
    assert!(module.fake().results.is_empty());
}

#[test]
fn at_2_khz_d_stops_at_the_clock_limit_and_a_batch_at_its_pio_cycles() {
    let (mut probe, module) = open();
    at_2_khz(&mut probe, &module);
    learn(&mut probe, &module, 6, 404);
    read_drw_at_2_khz(&mut probe, &module);
}

#[test]
fn set_speed_lowers_d_to_the_clock_limit() {
    let (mut probe, module) = open();
    learn(&mut probe, &module, 5, 2048);
    assert_eq!(probe.backoff.idle().map(Packet::Idle), Some(idle(512)));
    at_2_khz(&mut probe, &module);
    read_drw_at_2_khz(&mut probe, &module);
}

#[test]
fn max_wait_idle_0_resubmits_without_idle_cycles_and_14_with_14() {
    let settings = SwdSettings {
        max_wait_idle: 0,
        ..SwdSettings::default()
    };
    let (mut probe, module) = opened(settings);
    batch(&module, &waiting(0));
    resubmitted(&module, &ran(ID));
    assert_eq!(text(probe.raw_read_register(DPIDR_ADDRESS)), Ok(ID));
    let read = Packet::read(DPIDR_ADDRESS);
    assert_eq!(requests(&module)[1], resubmission_ops(&tx(&[read])));
    let settings = SwdSettings {
        max_wait_idle: 14,
        ..SwdSettings::default()
    };
    let (mut probe, module) = opened(settings);
    batch(&module, &waiting(0));
    resubmitted(&module, &[&[0][..], &ran(ID)].concat());
    assert_eq!(text(probe.raw_read_register(DPIDR_ADDRESS)), Ok(ID));
    assert_eq!(
        requests(&module)[1],
        resubmission_ops(&tx(&[idle(14), read]))
    );
}

#[test]
fn open_refuses_max_wait_idle_above_2_to_the_27_before_any_request() {
    for max_wait_idle in [(1 << 27) + 1, u32::MAX] {
        let module = module_with(session(), OpResult::Done);
        let settings = SwdSettings {
            max_wait_idle,
            ..SwdSettings::default()
        };
        assert_eq!(
            SwdProbe::connect(module.handle(), settings)
                .expect_err("a max_wait_idle above 2 to the 27 fails the connect"),
            SwdError::WaitIdle(max_wait_idle)
        );
        assert_eq!(module.fake().requests, [] as [Vec<u8>; 0]);
    }
    assert_eq!(
        SwdError::WaitIdle(u32::MAX).to_string(),
        "a max_wait_idle of 4294967295 cycles is above the 134217728 of the longest idle packet"
    );
    for max_wait_idle in [1, 1 << 27] {
        let settings = SwdSettings {
            max_wait_idle,
            ..SwdSettings::default()
        };
        let (probe, _module) = opened(settings);
        assert_eq!(
            probe.backoff,
            Backoff::new(
                Idle::within(max_wait_idle),
                Idle::clock_limit(probe.divider)
            )
        );
    }
}

#[test]
fn open_takes_max_wait_idle_and_refuses_a_request_without_a_resubmission_with_its_idle_packets() {
    let arena = u32::from(MAX_REQUEST) + u32::from(MAX_RESPONSE);
    let (probe, _module) = open();
    assert_eq!(
        probe.backoff,
        Backoff::new(Idle::within(2048), Idle::clock_limit(probe.divider))
    );
    let module = module_with(info(0b11, 0b1, arena, TOO_SMALL), OpResult::Done);
    assert_eq!(
        SwdProbe::connect(module.handle(), SwdSettings::default())
            .expect_err("a request too small for the resume fails the connect"),
        SwdError::Limits(format!(
            "a request of {TOO_SMALL} bytes and a response of 4096 bytes carry no resume with an idle packet and an \
             SWD transfer with its trailing idle packet"
        ))
    );
    assert_eq!(
        requests(&module)[2..],
        [["SessionStop".to_owned()]],
        "the opening, then its close"
    );
    let module = module_with(
        info(0b11, 0b1, arena, TOO_SMALL + 1),
        OpResult::GpioBase(GpioBase::Gpio0),
    );
    assert_eq!(
        SwdProbe::connect(module.handle(), SwdSettings::default())
            .expect_err("a request too small for the setup fails the connect"),
        SwdError::Limits(format!(
            "a request of {} bytes and a response of 4096 bytes carry no BufWrite of the setup with the program",
            TOO_SMALL + 1
        )),
        "one byte more carries the resubmission, but not the setup's program"
    );
    assert_eq!(
        requests(&module)[2..],
        [["SessionStop".to_owned()]],
        "the opening, then its close"
    );
}

#[test]
fn a_failed_resume_fails_the_transfer() {
    let (mut probe, module) = open();
    batch(&module, &[0b100 << 29, u32::MAX]);
    module.fake().results.push_back(OpResult::OutOfArena);
    let error = probe
        .raw_read_register(DPIDR_ADDRESS)
        .expect_err("a failed resume fails the read");
    assert!(mentions(&error, "OutOfArena"), "{error:?}");
}

#[test]
fn a_batch_whose_answers_are_short_fails() {
    let (mut probe, module) = open();
    batch(&module, &[ID]);
    let error = probe
        .raw_read_register(DPIDR_ADDRESS)
        .expect_err("short answers fail the read");
    assert!(matches!(
        error,
        ArmError::Probe(DebugProbeError::ProbeSpecific(_))
    ));
    assert!(mentions(&error, "4 bytes"), "{error:?}");
}

#[test]
fn a_batch_whose_wait_times_out_takes_the_recovery_path() {
    let (mut probe, module) = open();
    done(&module, 4);
    module.fake().results.push_back(OpResult::Timeout {
        remaining: heapless::Vec::new(),
    });
    done(&module, RECOVERY_OPS);
    assert_eq!(
        text(probe.raw_read_register(DPIDR_ADDRESS)),
        Err(format!("{:?}", ArmError::Timeout))
    );
    let requests = requests(&module);
    let mut recovery = vec![
        format!("Abort {{ channels: {:?} }}", Channels::from(0b1100)),
        "BufWrite 0 28".to_owned(),
    ];
    for write in [
        "Ctrl [0]",
        "ShiftCtrl(Sm(0)) [800f0000, f0000]",
        "Ctrl [10]",
        "SmInstr [2, e044]",
        "Ctrl [1]",
    ] {
        recovery.extend(triple(write));
    }
    assert_eq!(requests[1], recovery);
    assert!(module.fake().results.is_empty());
}

#[test]
fn a_failed_recovery_fails_the_transfer() {
    let (mut probe, module) = open();
    done(&module, 4);
    module.fake().results.push_back(OpResult::Timeout {
        remaining: heapless::Vec::new(),
    });
    module.fake().results.push_back(OpResult::NoSuchChannel);
    let error = probe
        .raw_read_register(DPIDR_ADDRESS)
        .expect_err("a failed recovery fails the read");
    assert!(mentions(&error, "NoSuchChannel"), "{error:?}");
}

#[test]
fn a_block_fills_one_request_and_one_packet_more_takes_a_second_at_10_mhz() {
    let (mut probe, module) = open();
    done(&module, 4);
    assert_eq!(probe.set_speed(10_000).ok(), Some(9000));
    assert_eq!(requests(&module), [frame(4, &["ClkDiv(Sm(0)) [40000]"])]);
    let packets = probe.lone_words / 2;
    for extra in [0, 1] {
        module.fake().requests.clear();
        batch(&module, &vec![0; 2 * packets]);
        if extra == 1 {
            batch(&module, &[0, 0]);
        }
        probe
            .raw_write_block(SELECT, &vec![0; packets + extra])
            .expect("the block write of SELECT queues");
        probe
            .raw_flush()
            .expect("the flush sends the queued writes");
        let fake = module.fake();
        assert_eq!(fake.requests.len(), 1 + extra);
        let len = fake.requests[0].len();
        assert!(
            len <= usize::from(MAX_REQUEST) && len + 8 > usize::from(MAX_REQUEST),
            "{len}"
        );
    }
}

#[test]
fn a_batch_runs_ten_packets_at_2_khz() {
    let (mut probe, module) = open();
    done(&module, 4);
    assert_eq!(probe.set_speed(2).ok(), Some(2));
    assert_eq!(
        probe.divider.batch_cycles(),
        2000,
        "10 writes of 196 PIO cycles and the refill"
    );
    for writes in [10, 11] {
        module.fake().requests.clear();
        batch(&module, &[0; 20]);
        if writes == 11 {
            batch(&module, &[0, 0]);
        }
        probe
            .raw_write_block(SELECT, &vec![0; writes])
            .expect("the block write of SELECT queues");
        probe
            .raw_flush()
            .expect("the flush sends the queued writes");
        assert_eq!(module.fake().requests.len(), writes - 9);
    }
}

#[test]
fn set_speed_refuses_below_2_khz_and_rounds_down() {
    let (mut probe, module) = open();
    assert!(matches!(
        probe.set_speed(1),
        Err(DebugProbeError::UnsupportedSpeed(1))
    ));
    assert_eq!(module.fake().requests, [] as [Vec<u8>; 0]);
    done(&module, 4);
    assert_eq!(probe.set_speed(36_001).ok(), Some(36_000));
    assert_eq!(probe.speed_khz(), 36_000);
    module.fake().results.push_back(OpResult::Busy);
    assert!(probe.set_speed(1000).is_err());
    assert_eq!(probe.speed_khz(), 36_000, "the clock stays");
}

#[test]
fn swj_pins_asserts_or_releases_nrst_and_answers_swdio_and_nrst() {
    let (mut probe, module) = open();
    for (answer, pins) in [
        (0, 0),
        (1, 0b10),
        (1 << 5, NRESET),
        (0x3F, NRESET | 0b10),
        (!0x21, 0),
    ] {
        module.fake().requests.clear();
        batch(&module, &[answer]);
        assert_eq!(probe.swj_pins(0, NRESET, 0).ok(), Some(pins));
        assert_eq!(
            requests(&module),
            [batch_ops(&tx(&[Packet::Pins(Nrst::Asserted)]))]
        );
    }
    module.fake().requests.clear();
    batch(&module, &[1 << 5]);
    assert_eq!(probe.swj_pins(NRESET, NRESET, 0).ok(), Some(NRESET));
    assert_eq!(
        requests(&module),
        [batch_ops(&tx(&[Packet::Pins(Nrst::Released)]))]
    );
}

#[test]
fn swj_pins_supports_only_nreset() {
    let (mut probe, module) = open();
    for select in [0, NRESET | 1, 0b10] {
        assert!(matches!(
            probe.swj_pins(0, select, 0),
            Err(DebugProbeError::NotImplemented { .. })
        ));
    }
    assert_eq!(module.fake().requests, [] as [Vec<u8>; 0]);
    module.fake().results.push_back(OpResult::Busy);
    assert!(probe.swj_pins(0, NRESET, 0).is_err());
}

#[test]
fn swj_pins_works_before_attach_and_attach_keeps_nrst_asserted() {
    let (mut probe, module) = open();
    batch(&module, &[0]);
    probe
        .swj_pins(0, NRESET, 0)
        .expect("swj_pins asserts nRESET before the attach");
    done(&module, 7);
    probe.attach().expect("the attach runs");
    let requests = requests(&module);
    assert_eq!(
        requests[1],
        frame(12, &["Ctrl [11]", "SmInstr [2, e044]"]),
        "no pin changes"
    );
    module.fake().results.push_back(OpResult::Busy);
    assert!(probe.attach().is_err());
}

#[test]
#[expect(
    clippy::disallowed_types,
    reason = "the test measures the wall-clock pulse of `target_reset`, which sleeps; no model runs here"
)]
fn target_reset_pulses_nrst_low_and_releases_it() {
    let (mut probe, module) = open();
    batch(&module, &[0]);
    probe.target_reset_assert().expect("the reset assert runs");
    batch(&module, &[1 << 5]);
    probe
        .target_reset_deassert()
        .expect("the reset deassert runs");
    batch(&module, &[0]);
    batch(&module, &[1 << 5]);
    let start = std::time::Instant::now();
    probe.target_reset().expect("the reset pulse runs");
    assert!(start.elapsed() >= RESET_PULSE, "NRST low for 100 ms");
    let assert = batch_ops(&tx(&[Packet::Pins(Nrst::Asserted)]));
    let release = batch_ops(&tx(&[Packet::Pins(Nrst::Released)]));
    assert_eq!(
        requests(&module),
        [assert.clone(), release.clone(), assert, release]
    );
    module.fake().results.push_back(OpResult::Busy);
    assert!(probe.target_reset().is_err());
}

#[test]
fn detach_flushes_disables_the_state_machine_and_stops_the_session() {
    let (mut probe, module) = open();
    probe
        .raw_write_register(SELECT, 1)
        .expect("the write of SELECT queues");
    batch(&module, &[1, 1 << 31]);
    done(&module, 5);
    probe
        .detach()
        .expect("the detach flushes and stops the session");
    assert_eq!(
        requests(&module),
        [batch_ops(&tx(&[Packet::write(SELECT, 1)])), stop_ops()]
    );
    module.fake().requests.clear();
    probe.detach().expect("a second detach does nothing");
    drop(probe);
    assert_eq!(
        module.fake().requests,
        [] as [Vec<u8>; 0],
        "a closed session isn't closed again, by detach or by the drop"
    );
}

#[test]
fn after_detach_the_driver_sends_nothing() {
    let (mut probe, module) = open();
    done(&module, 5);
    probe.detach().expect("the detach stops the session");
    module.fake().requests.clear();
    let closed = format!("{:?}", ArmError::from(DebugProbeError::NotAttached));
    assert_eq!(text(probe.raw_read_register(DPIDR_ADDRESS)), Err(closed));
    assert!(matches!(probe.attach(), Err(DebugProbeError::NotAttached)));
    assert!(matches!(
        probe.set_speed(1000),
        Err(DebugProbeError::NotAttached)
    ));
    probe
        .raw_write_register(SELECT, 1)
        .expect("a write after the detach queues");
    assert!(matches!(
        probe.swj_sequence(8, 0xFF),
        Err(DebugProbeError::NotAttached)
    ));
    drop(probe);
    assert_eq!(module.fake().requests, [] as [Vec<u8>; 0]);
}

#[test]
fn a_failed_detach_fails_and_the_drop_closes_the_session() {
    let (mut probe, module) = open();
    module.fake().results.push_back(OpResult::NoSession);
    assert!(matches!(probe.detach(), Err(probe_rs::Error::Arm(_))));
    done(&module, 5);
    drop(probe);
    assert_eq!(requests(&module), [stop_ops(), stop_ops()]);
    assert!(module.fake().results.is_empty());
}

#[test]
fn a_detach_whose_queued_write_fails_fails_before_the_close_and_the_drop_closes_the_session() {
    let (mut probe, module) = open();
    probe
        .raw_write_register(SELECT, 1)
        .expect("the write of SELECT queues");
    failed(&module, 0b100, 2);
    assert!(matches!(probe.detach(), Err(probe_rs::Error::Arm(_))));
    assert_eq!(requests(&module).len(), 2, "the write and its resume");
    done(&module, 5);
    drop(probe);
    let requests = requests(&module);
    assert_eq!(requests.len(), 3);
    assert_eq!(requests[2], stop_ops());
    assert!(module.fake().results.is_empty());
}

#[test]
fn the_drop_runs_the_queued_writes_and_closes_the_session() {
    let (mut probe, module) = open();
    probe
        .raw_write_register(SELECT, 1)
        .expect("the write of SELECT queues");
    batch(&module, &ran(1));
    done(&module, 5);
    drop(probe);
    assert_eq!(
        requests(&module),
        [batch_ops(&tx(&[Packet::write(SELECT, 1)])), stop_ops()]
    );
    assert!(module.fake().results.is_empty());
}

#[test]
fn the_drop_ignores_a_failed_write_and_a_module_that_left_the_usb() {
    let (mut probe, module) = open();
    probe
        .raw_write_register(SELECT, 1)
        .expect("the write of SELECT queues");
    failed(&module, 0b100, 2);
    drop(probe);
    let requests = requests(&module);
    assert_eq!(requests.len(), 3, "the write, its resume, and the close");
    assert_eq!(requests[2], stop_ops());
    assert!(
        module.fake().results.is_empty(),
        "the module answered no close"
    );
}

#[test]
fn swj_sequence_sends_up_to_64_bits_at_half_bit_pace() {
    let (mut probe, module) = open();
    assert_eq!(
        probe.swj_sequence(0, u64::MAX).map_err(|e| e.to_string()),
        Ok(())
    );
    assert_eq!(module.fake().requests, [] as [Vec<u8>; 0]);
    let error = probe
        .swj_sequence(65, 0)
        .expect_err("65 bits fail the SWJ sequence");
    assert!(matches!(error, DebugProbeError::ProbeSpecific(_)));
    assert_eq!(
        std::error::Error::source(&error).map(ToString::to_string),
        Some("an SWJ sequence of 65 bits is longer than the 64 bits it carries".to_owned())
    );
    done(&module, RESUME_OPS);
    probe
        .swj_sequence(64, 0xE79E)
        .expect("the SWJ sequence of 64 bits runs");
    let words = sequence(
        SequenceLen::try_from(64).expect("64 is a sequence length"),
        0xE79E,
    )
    .iter()
    .map(|&w| u32::from(w))
    .collect::<Vec<_>>();
    let mut ops = vec![format!("BufWrite 0 {}", 4 * (words.len() + 2))];
    ops.extend(triple("Ctrl [0]"));
    ops.push("PaceTimer { timer: Timer(2), x: 1, y: 72 }".to_owned());
    ops.extend(triple(&format!("SmInstr {words:x?} paced")));
    ops.extend(triple("Ctrl [1]"));
    assert_eq!(requests(&module), [ops]);
}

#[test]
fn swj_sequence_after_a_failed_queued_write_or_a_timeout_fails() {
    let (mut probe, module) = open();
    probe
        .raw_write_register(SELECT, 1)
        .expect("the write of SELECT queues");
    failed(&module, 0b100, 2);
    let error = probe
        .swj_sequence(8, 0)
        .expect_err("a failed queued write fails the SWJ sequence");
    assert!(matches!(error, DebugProbeError::Other(_)), "{error:?}");
    // The `Wait` of the frame's first write, `Ctrl` disabled, times out.
    done(&module, 3);
    module.fake().results.push_back(OpResult::Timeout {
        remaining: heapless::Vec::new(),
    });
    done(&module, RECOVERY_OPS);
    assert!(matches!(
        probe.swj_sequence(8, 0),
        Err(DebugProbeError::Timeout)
    ));
    assert!(module.fake().results.is_empty());
}

#[test]
fn the_driver_speaks_swd_only() {
    let (mut probe, _module) = open();
    assert!(probe.select_protocol(WireProtocol::Swd).is_ok());
    assert!(matches!(
        probe.select_protocol(WireProtocol::Jtag),
        Err(DebugProbeError::UnsupportedProtocol(WireProtocol::Jtag))
    ));
    assert_eq!(probe.active_protocol(), Some(WireProtocol::Swd));
    assert!(matches!(
        probe.jtag_sequence(5, true, 0),
        Err(DebugProbeError::NotImplemented { .. })
    ));
}

#[test]
fn the_driver_is_an_arm_dap_probe_at_its_clock() {
    let (mut probe, _module) = open();
    assert!(probe.has_arm_interface());
    assert!(probe.core_status_notification(CoreStatus::Running).is_ok());
    assert_eq!((probe.get_name(), probe.speed_khz()), ("fw-host SWD", 1000));
    assert!(probe.try_as_dap_probe().is_some());
}

#[test]
fn the_driver_boxes_into_a_probe_and_an_arm_interface() {
    let (probe, _module) = open();
    assert_eq!(
        DebugProbe::into_probe(Box::new(probe)).get_name(),
        "fw-host SWD"
    );
    let (probe, _module) = open();
    assert_eq!(
        RawDapAccess::into_probe(Box::new(probe)).get_name(),
        "fw-host SWD"
    );
    let (probe, _module) = open();
    assert!(
        Box::new(probe)
            .try_get_arm_debug_interface(DefaultArmSequence::create())
            .is_ok()
    );
}

#[test]
fn arm_errors_map_to_probe_errors() {
    assert!(matches!(
        probe_error(ArmError::Timeout),
        DebugProbeError::Timeout
    ));
    assert!(matches!(
        probe_error(arm(SwdError::Limits(String::new()))),
        DebugProbeError::ProbeSpecific(_)
    ));
    assert!(matches!(
        probe_error(ArmError::Dap(DapError::FaultResponse)),
        DebugProbeError::Other(_)
    ));
    assert!(matches!(
        Stop::Timeout(SwdError::Speed(0)).into_error(),
        SwdError::Speed(0)
    ));
}

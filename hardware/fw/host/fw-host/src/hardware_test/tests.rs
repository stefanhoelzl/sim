//! The hardware test against the fake module: a module that answers each op as its check expects passes, and each
//! kind of failure ends the test with its step.

use super::expect::Expect;
use super::plan::Planned;
use super::*;
use crate::fake::{Answer, Fake, Results, Shared};
use crate::transport::TransportError;
use fw_protocol::{
    BuildId, ChannelCount, ChannelState, ChannelStatus, Channels, ErrorFlag, Exec, MAX_REQUEST,
    MAX_RESPONSE, PROTOCOL, PioStatus, SessionInfo, SmState, SmStatus, Timers,
};

/// The lines of the batches of `check`, in order.
pub(crate) fn lines(check: &Check) -> Vec<&Line> {
    check
        .actions
        .iter()
        .filter_map(|action| match action {
            Action::Run(lines) => Some(lines),
            _ => None,
        })
        .flatten()
        .collect()
}

/// The words of each `BufWrite` at `offset` among `lines`, in order.
pub(crate) fn written(lines: &[&Line], offset: u32) -> Vec<Vec<u32>> {
    lines
        .iter()
        .filter_map(|line| match &line.planned {
            Planned::Write { offset: at, bytes } if *at == offset => Some(
                bytes
                    .chunks(4)
                    .map(|word| {
                        u32::from_le_bytes(
                            word.try_into().expect("a write's bytes are whole words"),
                        )
                    })
                    .collect(),
            ),
            _ => None,
        })
        .collect()
}

/// The checks' share of a session with 8 channels, the timer 0, and 64 KiB of arena.
pub(crate) fn lab() -> Lab {
    Lab {
        ch: Channels::from(0xFF)
            .iter()
            .collect::<Vec<_>>()
            .try_into()
            .expect("the session has 8 channels"),
        timer: Timer::MIN,
        arena_bytes: 1 << 16,
    }
}

fn info(channels: u16, timers: u8, arena_bytes: u32) -> SessionInfo<'static> {
    SessionInfo {
        protocol: PROTOCOL,
        build_id: BuildId::new("tree").expect("tree is a build ID"),
        arena_bytes,
        max_request: MAX_REQUEST,
        max_response: MAX_RESPONSE,
        channels: Channels::from(channels),
        timers: Timers::try_from(timers).expect("the timers are a timer set"),
    }
}

fn session() -> OpResult<'static> {
    OpResult::Session(info(0xFFFF, 0b1111, 1 << 16))
}

/// A result that `expect` holds for.
fn example(expect: &Expect) -> Answer {
    let sm = |state, pc| SmStatus {
        pc,
        state,
        exec: Exec::Clear,
    };
    let status = |sms| {
        OpResult::PioStatus(PioStatus {
            flevel: 0,
            fdebug: 0,
            irq: 0,
            sms,
        })
    };
    let result = match expect {
        Expect::Is(result) => result.clone(),
        Expect::Data(bytes) => return Answer::Data(bytes.clone()),
        Expect::Timeout(channels) => OpResult::Timeout {
            remaining: channels
                .iter()
                .map(|channel| ChannelCount {
                    channel,
                    remaining: 1,
                })
                .collect(),
        },
        Expect::Running { sm: n, pc } => {
            let mut sms = [sm(SmState::Disabled, 0); 4];
            sms[usize::from(n.get())] = sm(SmState::Enabled, pc.unwrap_or(0));
            status(sms)
        }
        Expect::Stopped => status([sm(SmState::Disabled, 0); 4]),
        Expect::Idle(channels) => OpResult::DmaStatus(
            channels
                .iter()
                .map(|channel| ChannelStatus {
                    channel,
                    state: ChannelState::Idle,
                    remaining: 0,
                    read_error: ErrorFlag::Clear,
                    write_error: ErrorFlag::Clear,
                })
                .collect(),
        ),
    };
    result.into()
}

/// The results of a module that passes: the session, each line's example, a replay's lines made from the examples
/// of the action before it, and a session at each `StartSession`.
fn passing() -> Results {
    let lab = lab();
    let mut results: Results = [session()].into_iter().collect();
    for check in i2c::checks(&lab).iter().chain(&dma::checks(&lab)) {
        let mut recorded = Vec::new();
        for action in &check.actions {
            let lines = match action {
                Action::Run(lines) => lines.clone(),
                Action::Replay(build) => build(&lab, &recorded),
                Action::StartSession => {
                    results.push_back(session());
                    Vec::new()
                }
                Action::Reset => Vec::new(),
            };
            let examples: Vec<_> = lines.iter().map(|l| example(&l.expect)).collect();
            let views: Vec<_> = examples.iter().map(Answer::result).collect();
            recorded = last_data(&views);
            results.extend(examples);
        }
    }
    results
}

/// Runs the test on `fake`, writing to `out`; its failure as text, and the fake.
fn run_on(fake: Fake, out: &mut impl Write) -> (Result<(), String>, Shared) {
    let shared = Shared::new(fake);
    let result = run(shared.handle(), out).map_err(|failure| failure.to_string());
    (result, shared)
}

fn module(results: Results) -> Fake {
    Fake::answering(results)
}

/// `results` with the first result that `pick` selects replaced by `with`.
fn replaced(
    mut results: Results,
    pick: impl Fn(&OpResult<'_>) -> bool,
    with: OpResult<'static>,
) -> Results {
    let at = results
        .iter()
        .position(|result| pick(&result))
        .expect("the passing results have one that pick selects");
    results.set(at, with);
    results
}

#[test]
fn a_module_that_answers_as_expected_passes_with_one_line_per_step() {
    let mut out = Vec::new();
    let (result, fake) = run_on(module(passing()), &mut out);
    assert_eq!(result, Ok(()));
    assert_eq!(
        String::from_utf8(out).expect("the output is UTF-8"),
        "session: build ID tree, protocol 1, arena 65536 bytes\n\
         step 1, the I2C loopback at 10 kHz: passed\n\
         step 2, the DMA checks: passed\n"
    );
    let fake = fake.fake();
    assert!(fake.results.is_empty());
    assert_eq!(fake.resets, 1, "in step 2 only");
}

#[test]
fn the_first_divergence_ends_the_test_with_its_check_op_and_results() {
    let results = replaced(
        passing(),
        |r| matches!(r, OpResult::Data(_)),
        OpResult::Data(&[0; 8]),
    );
    let (result, _) = run_on(module(results), &mut Vec::new());
    let failure = result.expect_err("a wrong read of the I2C loopback fails the test");
    assert!(
        failure.starts_with(
            "step 1, the I2C loopback at 10 kHz: a write to the register file and a read of it: op 20, \
             BufRead { offset: 512, len: Len(8) }, answered 8 bytes, from byte 0: [00, 00, 00, 00, 00, 00, 00, 00]; \
             expected 8 bytes, from byte 0: ["
        ),
        "{failure}"
    );
    let results = replaced(
        passing(),
        |r| *r == OpResult::Data(&[0xA5, 0x3C, 0x00, 0xFF]),
        OpResult::Data(&[0xA5, 0x3C, 0x00, 0xFE]),
    );
    let (result, _) = run_on(module(results), &mut Vec::new());
    let failure = result.expect_err("a wrong byte of the register file fails the test");
    assert!(
        failure.starts_with(
            "step 1, the I2C loopback at 10 kHz: a write to the register file and a read of it: op 12, \
             I2cRead { addr: I2cAddr(29), len: Len(4) }, answered 4 bytes, from byte 3: [fe]; expected 4 bytes, \
             from byte 3: [ff]"
        ),
        "the read of the register file: {failure}"
    );
    let results = replaced(
        passing(),
        |r| matches!(r, OpResult::Timeout { .. }),
        OpResult::Done,
    );
    let (result, _) = run_on(module(results), &mut Vec::new());
    assert!(result.expect_err("Done in place of Timeout fails the test").starts_with(
        "step 2, the DMA checks: an abort midway, and Busy: op 4, Wait { channels: Channels(1), timeout: Micros(5000) }, \
         answered Done; expected Timeout"
    ));
}

#[test]
fn a_session_that_fails_or_offers_too_little_ends_the_test_at_the_session() {
    let mut fake = module(passing());
    fake.fail_receive = Some(TransportError::Timeout);
    assert_eq!(
        run_on(fake, &mut Vec::new()).0,
        Err("session: the USB transfer timed out".to_owned())
    );
    let small = OpResult::Session(info(0x0F, 0b1, 1 << 16));
    let mut out = Vec::new();
    let (result, _) = run_on(module([small].into_iter().collect()), &mut out);
    assert_eq!(
        result,
        Err("session: the bridge session offers the channels Channels(15), the timers Timers(1), and 65536 bytes \
             of arena; the checks need 8 bridge channels, a pacing timer, and 16 KiB of arena"
            .to_owned())
    );
    assert!(
        String::from_utf8(out)
            .expect("the output is UTF-8")
            .starts_with("session: build ID tree")
    );
}

#[test]
fn the_checks_need_eight_channels_a_timer_and_16_kib_of_arena() {
    let session = |channels, timers, arena_bytes| Session {
        protocol: PROTOCOL,
        build_id: String::new(),
        arena_bytes,
        max_request: MAX_REQUEST,
        max_response: MAX_RESPONSE,
        channels: Channels::from(channels),
        timers: Timers::try_from(timers).expect("the timers are a timer set"),
    };
    assert!(Lab::new(&session(0xFF, 0b1000, MIN_ARENA)).is_ok());
    assert!(Lab::new(&session(0x7F, 0b1000, MIN_ARENA)).is_err());
    assert!(Lab::new(&session(0xFF, 0, MIN_ARENA)).is_err());
    assert!(Lab::new(&session(0xFF, 0b1000, MIN_ARENA - 1)).is_err());
}

/// A writer that takes `left` bytes, then fails.
pub(super) struct Limited {
    /// The bytes it still takes.
    pub(super) left: usize,
}

impl Write for Limited {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.len() > self.left {
            return Err(io::Error::other("full"));
        }
        self.left -= buf.len();
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[test]
fn output_that_fails_ends_the_test_at_its_line() {
    let (result, _) = run_on(module(passing()), &mut Limited { left: 0 });
    assert_eq!(
        result,
        Err("session: writing the test's output failed: full".to_owned())
    );
    let (result, _) = run_on(module(passing()), &mut Limited { left: 55 });
    assert_eq!(
        result,
        Err(
            "step 1, the I2C loopback at 10 kHz: writing the test's output failed: full".to_owned()
        )
    );
}

#[test]
fn a_failing_transfer_reset_or_new_session_ends_the_test_in_its_step() {
    let mut fake = module(passing());
    fake.fail_receive_at = Some((2, TransportError::Disconnected));
    assert_eq!(
        run_on(fake, &mut Vec::new()).0,
        Err("step 1, the I2C loopback at 10 kHz: the module left the USB".to_owned())
    );
    let mut fake = module(passing());
    fake.fail_reset = Some(TransportError::Failed("gone".to_owned()));
    assert_eq!(
        run_on(fake, &mut Vec::new()).0,
        Err("step 2, the DMA checks: the USB transfer failed: gone".to_owned())
    );
    let mut results = passing();
    let second = results
        .iter()
        .rposition(|r| matches!(r, OpResult::Session(_)))
        .expect("the passing results have a second session");
    results.set(second, OpResult::ProtocolMismatch { firmware: 9 });
    assert_eq!(
        run_on(module(results), &mut Vec::new()).0,
        Err("step 2, the DMA checks: the module speaks protocol 9, the host protocol 1".to_owned())
    );
}

#[test]
fn a_planned_value_outside_its_range_fails_its_batch_before_it_is_sent() {
    // The same instantiation as the other tests, so that its regions count with theirs.
    let mut client = Client::new(Shared::default());
    let lines = [Line {
        planned: Planned::Read { offset: 0, len: 0 },
        expect: Expect::DONE,
    }];
    assert!(matches!(
        run_lines(&mut client, "c", &lines),
        Err(Cause::Value(OutOfRange))
    ));
}

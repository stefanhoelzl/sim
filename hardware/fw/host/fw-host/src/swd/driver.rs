//! The driver's state, its requests, and its batches.

use super::backoff::{self, Backoff};
use super::frame::{FRAME_AT, Frame, Lab};
use super::packet::{Answer, Idle, Nrst, Packet};
use super::program::{
    self, Divider, NRST, Pacing, REFILL_CYCLES, Reg, SWCLK, SWDIO, SequenceLen, Write, ctrl,
    ctrl_restart, ctrl_run,
};
use super::{SwdError, SwdSettings};
use crate::client::{Client, ClientError, Responses, Session};
use crate::transport::Transport;
use fw_protocol::{
    Channels, Drive, GpioBase, Input, Op, OpResult, Pins, Pull, Request, Schmitt, Slew,
    encode_request,
};
use heapless::Vec as Ops;
use probe_rs::architecture::arm::dp::{DpRegister, RdBuff};
use probe_rs::architecture::arm::{ArmError, DapError, RegisterAddress};
use probe_rs::probe::DebugProbeError;
use probe_rs::probe::Probe;
use std::fmt::Debug;
use std::mem::take;

/// The SWD driver: a probe-rs debug probe over the SWD packet program of one module's PIO bridge.
///
/// ```
/// use fw_host::swd::{SwdError, SwdProbe, SwdSettings};
/// use fw_host::{Transport, TransportError};
///
/// /// A module that has left the USB.
/// #[derive(Debug)]
/// struct Gone;
///
/// impl Transport for Gone {
///     fn send(&mut self, _bytes: &[u8]) -> Result<(), TransportError> {
///         Err(TransportError::Disconnected)
///     }
///     fn receive<'b>(&mut self, _buf: &'b mut [u8]) -> Result<&'b [u8], TransportError> {
///         Err(TransportError::Disconnected)
///     }
///     fn reset(&mut self) -> Result<(), TransportError> {
///         Err(TransportError::Disconnected)
///     }
/// }
///
/// let error = SwdProbe::open(Gone, SwdSettings::default()).expect_err("a module that left the USB fails the open");
/// assert_eq!(error, SwdError::Transport("the module left the USB".to_owned()));
/// ```
#[derive(Debug)]
pub struct SwdProbe<T: Transport> {
    /// The bridge client.
    client: Client<T>,
    /// What it uses of the bridge session.
    pub(super) lab: Lab,
    /// The bridge session's request and response sizes.
    bounds: Bounds,
    /// The divider of the SWD clock.
    pub(super) divider: Divider,
    /// The most TX words of a lone batch.
    lone_words: usize,
    /// The most TX words of a resubmission's batch, after the resume, at the SWD clock.
    resumed_words: usize,
    /// How many times in a row a WAIT of the same packet is resubmitted.
    wait_retries: u32,
    /// The idle cycles of the WAIT handling.
    backoff: Backoff,
    /// The writes that wait for a read or a flush.
    queue: Vec<Packet>,
    /// The last packet that ran, the one before the next run's first; none after a frame that clocks the wire without
    /// transfer packets.
    last: Option<Packet>,
    /// Whether the bridge session is open.
    link: Link,
}

/// Whether the driver's bridge session is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Link {
    /// Open: the driver closes it on `detach` or when it drops.
    Open,
    /// Closed by the driver.
    Closed,
}

/// The TX words of the smallest lone batch: a transfer packet and its trailing idle packet.
const LONE_WORDS: usize = 3;
/// The TX words of the smallest resubmission's batch: an idle packet, a transfer packet, and its trailing idle
/// packet.
const RESUMED_WORDS: usize = 4;

/// The bridge session's `max_request` and `max_response`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Bounds {
    /// `max_request`.
    max_request: u16,
    /// `max_response`.
    max_response: u16,
}

impl Bounds {
    /// Whether `frame` on `lab` fits one request and its response.
    fn fits(self, lab: &Lab, frame: &Frame) -> bool {
        let bytes = frame.bytes();
        frame.ops(lab, &bytes).is_ok_and(|ops| self.carries(&ops))
    }

    /// Whether each op of `frame` on `lab` fits a request and its response on its own.
    fn fits_each(self, lab: &Lab, frame: &Frame) -> bool {
        let bytes = frame.bytes();
        frame
            .ops(lab, &bytes)
            .is_ok_and(|ops| ops.iter().all(|op| self.carries(std::slice::from_ref(op))))
    }

    /// Whether a request of `ops` fits `max_request` and its worst-case response `max_response`.
    fn carries(self, ops: &[Op<'_>]) -> bool {
        Ops::from_slice(ops).is_ok_and(|ops| {
            let request = Request { seq: u16::MAX, ops };
            let mut buf = vec![0; usize::from(self.max_request)];
            request.worst_case_response() <= usize::from(self.max_response)
                && encode_request(&request, &mut buf).is_ok()
        })
    }

    /// The most TX words of the batch in `frame`, the frame of a batch's words, that fit.
    fn words(self, lab: &Lab, frame: impl Fn(Vec<u32>) -> Frame) -> usize {
        let mut words = usize::from(self.max_request) / 4;
        while words > 0 && !self.fits(lab, &frame(vec![0; words])) {
            words -= 1;
        }
        words
    }

    /// The error of a bridge session whose request and response carry no `what`.
    fn too_small(self, what: &str) -> SwdError {
        SwdError::Limits(format!(
            "a request of {} bytes and a response of {} bytes carry no {what}",
            self.max_request, self.max_response
        ))
    }
}

/// The frame that runs `forced` on `lab` at half-bit pace of `divider` with the state machine disabled.
fn paced(lab: &Lab, divider: Divider, forced: Vec<u16>) -> Frame {
    let mut frame = Frame::new();
    frame.write(lab, &ctrl(program::CTRL_STOP));
    frame.op(Op::PaceTimer {
        timer: lab.timer,
        x: 1,
        y: divider.half_bit(),
    });
    frame.write(lab, &Write::Forced(forced, Pacing::HalfBit));
    frame.write(lab, &ctrl(ctrl_run(lab.sm.get())));
    frame
}

/// The resubmission of the TX words `words` at `divider`: the resume, then the batch, in one request.
fn resubmission(lab: &Lab, divider: Divider, words: Vec<u32>) -> Frame {
    let mut frame = paced(lab, divider, program::resume().to_vec());
    frame.add_batch(words);
    frame
}

/// The setup on `lab` at `divider`: the program loaded, setup steps 1 to 4, the pins assigned and their pads
/// configured, and the state machine enabled.
fn setup(lab: &Lab, divider: Divider) -> Frame {
    let mut frame = Frame::new();
    frame.load(lab, &program::program().code);
    for write in program::setup(divider, lab.sm.get()) {
        frame.write(lab, &write);
    }
    frame.op(Op::PinAssign {
        pins: swd_pins(),
        block: lab.block,
    });
    frame.op(Op::PadConfig {
        pins: swd_pins(),
        pull: Pull::None,
        drive: Drive::Ma4,
        slew: Slew::Fast,
        schmitt: Schmitt::On,
        input: Input::On,
    });
    frame.write(lab, &ctrl(ctrl_run(lab.sm.get())));
    frame
}

/// The most TX words of a lone batch, if they carry the smallest one.
fn lone_words(lab: &Lab, bounds: Bounds) -> Result<usize, SwdError> {
    let words = bounds.words(lab, Frame::batch);
    if words < LONE_WORDS {
        return Err(bounds.too_small("SWD transfer with its trailing idle packet"));
    }
    Ok(words)
}

/// What the driver uses of `session`, its bounds, and the most TX words of a lone batch, if the session is large
/// enough. A session that isn't gets its `SessionStop` from `connect`, with no state machine to disable: the program
/// isn't loaded yet, and `SessionStart` stopped every state machine.
fn fitting(
    session: &Session,
    settings: SwdSettings,
    divider: Divider,
) -> Result<(Lab, Bounds, usize), SwdError> {
    let lab = lab(session, settings)?;
    let bounds = Bounds {
        max_request: session.max_request,
        max_response: session.max_response,
    };
    let lone_words = lone_words(&lab, bounds)?;
    check_resumed(&lab, bounds)?;
    if !bounds.fits_each(&lab, &setup(&lab, divider)) {
        return Err(bounds.too_small("BufWrite of the setup with the program"));
    }
    Ok((lab, bounds, lone_words))
}

/// Checks that one request carries the resume with the smallest resubmission's batch at every clock.
fn check_resumed(lab: &Lab, bounds: Bounds) -> Result<(), SwdError> {
    let words = bounds.words(lab, |words| resubmission(lab, Divider::SLOWEST, words));
    if words < RESUMED_WORDS {
        return Err(bounds.too_small(
            "resume with an idle packet and an SWD transfer with its trailing idle packet",
        ));
    }
    Ok(())
}

/// Why a request stopped.
#[derive(Debug)]
pub(super) enum Stop {
    /// A `Wait` timed out, with the op and its result.
    Timeout(SwdError),
    /// Anything else.
    Failed(SwdError),
}

impl Stop {
    /// The driver's error.
    fn into_error(self) -> SwdError {
        match self {
            Self::Timeout(error) | Self::Failed(error) => error,
        }
    }
}

/// The SWD pins: SWCLK, SWDIO, and NRST.
pub(super) fn swd_pins() -> Pins {
    [SWCLK, SWDIO, NRST].into_iter().collect()
}

/// The levels of a run that ended with a pins packet: its last value. A run answers one value per packet, so an
/// empty run answers no levels, which is an error rather than an invented value.
fn levels(done: &[u32]) -> Result<u32, ArmError> {
    done.last()
        .copied()
        .ok_or_else(|| DebugProbeError::Other("the run answered no pins packet".to_owned()).into())
}

/// The driver's error of a client's.
fn bridge_error(error: &ClientError) -> SwdError {
    SwdError::Transport(error.to_string())
}

/// The driver's error for `op`, which got `result`.
fn refused(op: &Op<'_>, result: &OpResult<'_>) -> SwdError {
    SwdError::Refused {
        op: format!("{op:?}"),
        result: format!("{result:?}"),
    }
}

/// probe-rs's error of the driver's.
pub(super) fn arm(error: SwdError) -> ArmError {
    ArmError::from(DebugProbeError::from(error))
}

/// What the driver uses of `session`.
fn lab(session: &Session, settings: SwdSettings) -> Result<Lab, SwdError> {
    let rx_at = FRAME_AT + u32::from(session.max_request).next_multiple_of(4);
    let arena = rx_at + u32::from(session.max_response);
    let mut channels = session.channels.iter();
    match (
        channels.next(),
        channels.next(),
        session.timers.iter().next(),
    ) {
        (Some(tx), Some(rx), Some(timer)) if session.arena_bytes >= arena => Ok(Lab {
            block: settings.block,
            sm: settings.sm,
            tx,
            rx,
            timer,
            rx_at,
        }),
        _ => Err(SwdError::Limits(format!(
            "it offers the bridge channels {:?}, the pacing timers {:?}, and {} bytes of arena; the driver uses two \
             bridge channels, a pacing timer, and {arena} bytes",
            session.channels, session.timers, session.arena_bytes
        ))),
    }
}

/// Checks each op's result: `Done`, the window from GPIO 0 for `PinAssign`, and the data of `BufRead`; answers that
/// data.
fn check(ops: &[Op<'_>], results: &[OpResult<'_>]) -> Result<Vec<u8>, Stop> {
    let mut data = Vec::new();
    for (op, result) in ops.iter().zip(results) {
        match (op, result) {
            (Op::PinAssign { .. }, OpResult::GpioBase(GpioBase::Gpio0)) | (_, OpResult::Done) => {}
            (Op::PinAssign { .. }, &OpResult::GpioBase(base)) => {
                return Err(Stop::Failed(SwdError::WrongBase(base)));
            }
            (Op::BufRead { .. }, OpResult::Data(bytes)) => data = bytes.to_vec(),
            (Op::Wait { .. }, OpResult::Timeout { .. }) => {
                return Err(Stop::Timeout(refused(op, result)));
            }
            _ => return Err(Stop::Failed(refused(op, result))),
        }
    }
    Ok(data)
}

/// The answers of `packets` to the RX words `rx`, each with its packet, up to the first failed packet; idle packets
/// answer nothing. A word past the end of `rx` reads 0: the batch checks that `rx` holds one word per TX word.
fn answers(packets: &[Packet], rx: &[u32]) -> Vec<(Packet, Answer)> {
    let mut at = 0;
    let mut answers = Vec::with_capacity(packets.len());
    for &packet in packets {
        let word = |at: usize| rx.get(at).copied().unwrap_or_default();
        let answer = packet.answer(word(at), word(at + 1));
        at += packet.len();
        answers.extend(answer.map(|answer| (packet, answer)));
        if matches!(answer, Some(Answer::Failed(_))) {
            break;
        }
    }
    answers
}

/// The TX words and the PIO cycles of `packets`.
fn cost(packets: impl Iterator<Item = Packet>) -> (usize, u32) {
    packets.fold((0, 0), |(words, cycles), packet| {
        (words + packet.len(), cycles + packet.cycles())
    })
}

/// The first error of `answers`.
fn failure(answers: &[(Packet, Answer)]) -> Option<DapError> {
    answers.iter().find_map(|(_, answer)| match answer {
        Answer::Failed(error) => Some(*error),
        Answer::Done(_) | Answer::Parity => None,
    })
}

/// The last packet of `answers` that ran.
fn last_ran(answers: &[(Packet, Answer)]) -> Option<Packet> {
    answers
        .iter()
        .rev()
        .find(|(_, answer)| !matches!(answer, Answer::Failed(_)))
        .map(|&(packet, _)| packet)
}

/// The transfer packets of `answers` that ran.
fn ran(answers: &[(Packet, Answer)]) -> usize {
    answers
        .iter()
        .filter(|(packet, answer)| packet.is_transfer() && !matches!(answer, Answer::Failed(_)))
        .count()
}

impl<T: Transport + Send + Debug + 'static> SwdProbe<T> {
    /// Opens a bridge session on the module behind `transport`, after one USB port reset if the answer to its
    /// `SessionStart` shows that an earlier host left something behind, loads the SWD packet program, configures its
    /// state machine from whatever the last session left, assigns it the SWD pins, GPIO 16 to SWCLK, 17 to SWDIO, and
    /// 22 to NRST, with their pull resistors off, and starts it; answers the probe-rs probe.
    ///
    /// # Errors
    ///
    /// [`SwdError::Speed`] for an initial clock below 2 kHz, [`SwdError::WaitIdle`] for a `max_wait_idle` above 2^27,
    /// [`SwdError::Transport`] if the reset or a transfer fails,
    /// [`SwdError::Limits`] if the bridge session is too small, [`SwdError::WrongBase`] if the SWD pins get another
    /// window, and [`SwdError::Refused`] for any other result a setup op shouldn't get.
    pub fn open(transport: T, settings: SwdSettings) -> Result<Probe, SwdError> {
        Self::connect(transport, settings).map(|probe| Probe::from_specific_probe(Box::new(probe)))
    }
}

impl<T: Transport> SwdProbe<T> {
    /// [`Self::open`] without the probe-rs probe around the driver.
    pub(super) fn connect(transport: T, settings: SwdSettings) -> Result<Self, SwdError> {
        let divider = Divider::new(settings.khz).ok_or(SwdError::Speed(settings.khz))?;
        let wait_idle = backoff::setting(settings.max_wait_idle)?;
        let mut client = Client::new(transport);
        let session = client
            .open_session()
            .map_err(|error| bridge_error(&error))?;
        let (lab, bounds, lone_words) = match fitting(&session, settings, divider) {
            Ok(fit) => fit,
            Err(error) => {
                // The session's limits are the error to report; a failed `SessionStop` changes nothing for the
                // caller, since the next `SessionStart` and a USB loss both run `StopAll` anyway.
                let _ = client.run(&[Op::SessionStop], &mut Responses::default());
                return Err(error);
            }
        };
        let mut probe = Self {
            client,
            lab,
            bounds,
            divider,
            lone_words,
            resumed_words: bounds.words(&lab, |words| resubmission(&lab, divider, words)),
            wait_retries: settings.wait_retries,
            backoff: Backoff::new(wait_idle, Idle::clock_limit(divider)),
            queue: Vec::new(),
            last: None,
            link: Link::Open,
        };
        probe
            .exchange(&setup(&lab, divider))
            .map_err(Stop::into_error)?;
        Ok(probe)
    }

    /// Sends `frame` and checks its results; answers the data of its `BufRead`.
    pub(super) fn exchange(&mut self, frame: &Frame) -> Result<Vec<u8>, Stop> {
        let bytes = frame.bytes();
        let ops = frame
            .ops(&self.lab, &bytes)
            .map_err(|error| Stop::Failed(SwdError::Limits(error.to_string())))?;
        let mut responses = Responses::default();
        let results = self
            .client
            .run(&ops, &mut responses)
            .map_err(|error| Stop::Failed(bridge_error(&error)))?;
        check(&ops, &results)
    }

    /// Sends `frame` while the bridge session is open: a `Wait` that times out takes the recovery path. After the
    /// driver closed the session, it sends nothing and fails with `NotAttached`.
    pub(super) fn send(&mut self, frame: &Frame) -> Result<Vec<u8>, ArmError> {
        if self.link == Link::Closed {
            return Err(DebugProbeError::NotAttached.into());
        }
        match self.exchange(frame) {
            Ok(data) => Ok(data),
            Err(Stop::Failed(error)) => Err(arm(error)),
            Err(Stop::Timeout(_)) => {
                let recovery = self.recovery();
                self.exchange(&recovery)
                    .map_err(|stop| arm(stop.into_error()))?;
                self.last = None;
                Err(ArmError::Timeout)
            }
        }
    }

    /// The recovery path: the batch's channels aborted; the state machine disabled first, so that no word it pushes
    /// lands in the flushed RX FIFO; both FIFOs flushed; the state machine restarted, its program counter at the entry;
    /// and the state machine enabled again.
    fn recovery(&self) -> Frame {
        let lab = &self.lab;
        let sm = lab.sm.get();
        let mut frame = Frame::new();
        frame.lead(Op::Abort {
            channels: Channels::from_iter([lab.tx, lab.rx]),
        });
        frame.write(lab, &ctrl(program::CTRL_STOP));
        frame.write(lab, &program::flush());
        frame.write(lab, &ctrl(ctrl_restart(sm)));
        frame.write(
            lab,
            &Write::Forced(program::restart().to_vec(), Pacing::Now),
        );
        frame.write(lab, &ctrl(ctrl_run(sm)));
        frame
    }

    /// Restarts the state machine at the program's entry; the pin latches stay, so NRST keeps its state.
    pub(super) fn restart(&mut self) -> Result<(), ArmError> {
        let lab = self.lab;
        let sm = lab.sm.get();
        let mut frame = Frame::new();
        frame.write(&lab, &ctrl(ctrl_run(sm) | ctrl_restart(sm)));
        frame.write(
            &lab,
            &Write::Forced(program::restart().to_vec(), Pacing::Now),
        );
        self.flushed(&frame)
    }

    /// Runs the queued writes, then disables the state machine and closes the bridge session, which returns the pins to
    /// their boot pad state; once closed, it sends nothing.
    pub(super) fn stop(&mut self) -> Result<(), ArmError> {
        self.flush()?;
        self.close()
    }

    /// Disables the state machine and closes the bridge session, unless it's closed.
    fn close(&mut self) -> Result<(), ArmError> {
        if self.link == Link::Closed {
            return Ok(());
        }
        let mut frame = Frame::new();
        frame.write(&self.lab, &ctrl(program::CTRL_STOP));
        frame.op(Op::SessionStop);
        self.send(&frame)?;
        self.link = Link::Closed;
        Ok(())
    }

    /// Sets the SWD clock to the fastest at most `khz`; answers it.
    pub(super) fn set_clock(&mut self, khz: u32) -> Result<u32, DebugProbeError> {
        let divider = Divider::new(khz).ok_or(DebugProbeError::UnsupportedSpeed(khz))?;
        let mut frame = Frame::new();
        frame.write(&self.lab, &Write::Reg(Reg::ClkDiv, vec![divider.clkdiv()]));
        self.flushed(&frame).map_err(probe_error)?;
        self.divider = divider;
        let lab = self.lab;
        self.resumed_words = self
            .bounds
            .words(&lab, |words| resubmission(&lab, divider, words));
        self.backoff.set_clock(Idle::clock_limit(divider));
        Ok(divider.khz())
    }

    /// Sends the SWJ sequence of the `len` lowest bits of `bits`.
    pub(super) fn sequence(&mut self, len: SequenceLen, bits: u64) -> Result<(), ArmError> {
        let frame = paced(&self.lab, self.divider, program::sequence(len, bits));
        self.flushed(&frame)
    }

    /// Sends `frame`, which clocks the wire without transfer packets, after the queued writes.
    fn flushed(&mut self, frame: &Frame) -> Result<(), ArmError> {
        self.flush()?;
        self.clocked(frame)
    }

    /// Sends `frame`, which clocks the wire without transfer packets: the next run's first packet follows none.
    fn clocked(&mut self, frame: &Frame) -> Result<(), ArmError> {
        self.send(frame)?;
        self.last = None;
        Ok(())
    }

    /// Runs a pins packet after the queued writes; answers its levels.
    pub(super) fn pins(&mut self, nrst: Nrst) -> Result<u32, ArmError> {
        let mut packets = take(&mut self.queue);
        packets.push(Packet::Pins(nrst));
        levels(&self.run(&packets)?)
    }

    /// Queues writes of `values` to `address`.
    pub(super) fn queue_writes(&mut self, address: RegisterAddress, values: &[u32]) {
        self.queue
            .extend(values.iter().map(|&value| Packet::write(address, value)));
    }

    /// Runs the queued writes.
    pub(super) fn flush(&mut self) -> Result<(), ArmError> {
        let queue = take(&mut self.queue);
        self.run(&queue).map(drop)
    }

    /// Reads `values` from `address` after the queued writes. An AP read answers the result of the AP read before
    /// it, so AP reads end with a read of `RDBUFF`.
    pub(super) fn read_block(
        &mut self,
        address: RegisterAddress,
        values: &mut [u32],
    ) -> Result<(), ArmError> {
        let mut packets = take(&mut self.queue);
        let first = packets.len() + usize::from(address.is_ap());
        packets.extend(std::iter::repeat_n(Packet::read(address), values.len()));
        if address.is_ap() {
            packets.push(Packet::read(RdBuff::ADDRESS.into()));
        }
        let done = self.run(&packets)?;
        for (value, done) in values.iter_mut().zip(done.iter().skip(first)) {
            *value = *done;
        }
        Ok(())
    }

    /// Runs `packets` in batches and answers what each answered. A batch that met a WAIT is resubmitted from the
    /// failed packet, in the request of the resume, up to `wait_retries` times in a row for the same packet.
    fn run(&mut self, packets: &[Packet]) -> Result<Vec<u32>, ArmError> {
        let mut done = Vec::with_capacity(packets.len());
        let mut waits = 0;
        let mut submission = Submission::Batch;
        while done.len() < packets.len() {
            let start = done.len();
            let batch = self.plan(packets, start, submission);
            let answers = self.batch(&batch, submission)?;
            self.last = last_ran(&answers).or(self.last);
            done.extend(answers.iter().filter_map(|(_, answer)| match answer {
                Answer::Done(value) => Some(*value),
                Answer::Parity | Answer::Failed(_) => None,
            }));
            let in_a_row = if done.len() > start { 0 } else { waits };
            waits = self.after(&answers, in_a_row)?;
            submission = if waits > 0 {
                Submission::Resubmission
            } else {
                Submission::Batch
            };
        }
        Ok(done)
    }

    /// The WAITs in a row after a batch that answered `answers`, with `in_a_row` before it, whose resume goes with
    /// the resubmission; d updated. An error for a failure other than WAIT, for a WAIT past `wait_retries`, and for a
    /// wrong parity, after the resume alone where the batch drained.
    fn after(&mut self, answers: &[(Packet, Answer)], in_a_row: u32) -> Result<u32, ArmError> {
        self.backoff.ran(ran(answers));
        let failure = failure(answers);
        if failure == Some(DapError::WaitResponse) {
            self.backoff.waited();
        }
        let parity = answers.iter().any(|(_, answer)| *answer == Answer::Parity);
        match (failure, parity) {
            (None, false) => Ok(0),
            (Some(DapError::WaitResponse), false) if in_a_row < self.wait_retries => {
                Ok(in_a_row + 1)
            }
            (None, true) => Err(DapError::IncorrectParity.into()),
            (Some(error), parity) => {
                self.resume()?;
                let error = if parity {
                    DapError::IncorrectParity
                } else {
                    error
                };
                Err(error.into())
            }
        }
    }

    /// The batch from `packets[start..]` on: the packets that fit its request and its time, at least the first, each
    /// after its idle packet where it needs one, and the trailing idle packet of the last.
    fn plan(&self, packets: &[Packet], start: usize, submission: Submission) -> Vec<Packet> {
        let room = match submission {
            Submission::Batch => self.lone_words,
            Submission::Resubmission => self.resumed_words,
        };
        let budget = self.divider.batch_cycles();
        let (mut words, mut cycles) = (0, REFILL_CYCLES);
        let mut batch = Vec::new();
        for (i, &packet) in packets.iter().enumerate().skip(start) {
            let resubmitted = i == start && submission == Submission::Resubmission;
            let before = i
                .checked_sub(1)
                .map_or(self.last, |before| packets.get(before).copied());
            let follows = before.is_some_and(|before| packet.follows_ap_access(before));
            let idle = self.backoff.idle().filter(|_| resubmitted || follows);
            let more = idle.map(Packet::Idle).into_iter().chain([packet]);
            let (w, c) = cost(more.clone().chain(packet.trailing_idle()));
            if i > start && (words + w > room || cycles + c > budget) {
                break;
            }
            let (w, c) = cost(more.clone());
            (words, cycles) = (words + w, cycles + c);
            batch.extend(more);
        }
        batch.extend(batch.last().and_then(|last| last.trailing_idle()));
        batch
    }

    /// Runs the batch of `packets`, after the resume for a resubmission; answers what each packet that ran answered.
    fn batch(
        &mut self,
        packets: &[Packet],
        submission: Submission,
    ) -> Result<Vec<(Packet, Answer)>, ArmError> {
        let words = packets
            .iter()
            .flat_map(|packet| packet.words())
            .collect::<Vec<_>>();
        let len = words.len();
        let frame = match submission {
            Submission::Batch => Frame::batch(words),
            Submission::Resubmission => resubmission(&self.lab, self.divider, words),
        };
        let rx = self.send(&frame)?;
        if rx.len() != len * 4 {
            return Err(arm(SwdError::Refused {
                op: format!("the BufRead of a batch of {len} words"),
                result: format!("{} bytes", rx.len()),
            }));
        }
        let rx = rx
            .as_chunks::<4>()
            .0
            .iter()
            .map(|word| u32::from_le_bytes(*word))
            .collect::<Vec<_>>();
        Ok(answers(packets, &rx))
    }

    /// Resumes the program after a drain, in a request of its own.
    fn resume(&mut self) -> Result<(), ArmError> {
        let frame = paced(&self.lab, self.divider, program::resume().to_vec());
        self.clocked(&frame)
    }
}

/// Closes the bridge session as probe-rs's CMSIS-DAP driver closes its probe when it drops: probe-rs's `Session`
/// never calls `detach`. It runs the queued writes, disables the state machine, and sends `SessionStop`, each within
/// the transport's timeouts, and ignores their errors, which nothing can handle here.
impl<T: Transport> Drop for SwdProbe<T> {
    fn drop(&mut self) {
        if self.link == Link::Open {
            let _ = self.flush();
            let _ = self.close();
        }
    }
}

/// How a batch goes to the module.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Submission {
    /// In a request of its own.
    Batch,
    /// After a WAIT, in the request of the resume.
    Resubmission,
}

/// probe-rs's probe error of an ARM error.
pub(super) fn probe_error(error: ArmError) -> DebugProbeError {
    match error {
        ArmError::Probe(error) => error,
        ArmError::Timeout => DebugProbeError::Timeout,
        other => DebugProbeError::Other(other.to_string()),
    }
}

#[cfg(test)]
mod tests;

//! The fake transport of the unit tests: a module that answers each request from a queue of results, one per op, and
//! stops a request at its first failing result as the firmware does; it records every transfer and reset. Once its
//! results run out, it has left the USB: it records the next requests and answers none. Its responses wait in order
//! until a receive takes them, and a failed receive loses one. What an earlier host left behind, a response it never
//! read and a request it sent only in part, stays until a reset drops it, as a USB loss does on the module.

use crate::transport::{Transport, TransportError};
use fw_protocol::usb::PACKET;
use fw_protocol::{MAX_RESPONSE, OpResult, Request, ResponseWriter, decode_request};
use std::collections::VecDeque;
use std::sync::{Arc, Mutex, MutexGuard};

/// The fake module.
#[derive(Debug, Default)]
pub(crate) struct Fake {
    /// Every bulk OUT transfer, in order.
    pub(crate) sent: Vec<Vec<u8>>,
    /// Every request, assembled from its transfers.
    pub(crate) requests: Vec<Vec<u8>>,
    /// The results the module answers, one per op, in order.
    pub(crate) results: Results,
    /// Whole responses that the next requests get instead of their results.
    pub(crate) raw: VecDeque<Vec<u8>>,
    /// The error of the next `send`.
    pub(crate) fail_send: Option<TransportError>,
    /// The error of the next `receive`.
    pub(crate) fail_receive: Option<TransportError>,
    /// The error of the `receive` with this index, counting from 0.
    pub(crate) fail_receive_at: Option<(usize, TransportError)>,
    /// The error of the next `reset`.
    pub(crate) fail_reset: Option<TransportError>,
    /// The responses no receive took yet, in order; a test puts the ones an earlier host never read first.
    pub(crate) pending: VecDeque<Vec<u8>>,
    /// The length of each receive's buffer, in order.
    pub(crate) buffers: Vec<usize>,
    /// The number of resets.
    pub(crate) resets: usize,
    /// The request's transfers so far.
    partial: Vec<u8>,
}

/// A response of `seq` with `results`, encoded as the firmware does.
pub(crate) fn response(seq: u16, results: &[OpResult<'_>]) -> Vec<u8> {
    let ops = results.iter().map(|_| fw_protocol::Op::StopAll).collect();
    let mut buf = vec![0; usize::from(MAX_RESPONSE)];
    let mut writer = ResponseWriter::new(&mut buf, &Request { seq, ops });
    for result in results {
        writer.answer(result);
    }
    let len = writer.finish();
    buf.truncate(len);
    buf
}

/// A result the fake answers: one that borrows only statics, or the bytes of a `Data` that it owns, so that a test's
/// computed bytes need no `'static` borrow.
#[derive(Clone, Debug)]
pub(crate) enum Answer {
    Result(OpResult<'static>),
    Data(Vec<u8>),
}

impl Answer {
    /// The result it answers.
    pub(crate) fn result(&self) -> OpResult<'_> {
        match self {
            Self::Result(result) => result.clone(),
            Self::Data(bytes) => OpResult::Data(bytes),
        }
    }
}

impl From<OpResult<'static>> for Answer {
    fn from(result: OpResult<'static>) -> Self {
        Self::Result(result)
    }
}

/// The answers of the fake, one per op, in order.
#[derive(Clone, Debug, Default)]
pub(crate) struct Results(VecDeque<Answer>);

impl Results {
    /// Queues `answer` last.
    pub(crate) fn push_back(&mut self, answer: impl Into<Answer>) {
        self.0.push_back(answer.into());
    }

    /// Whether every answer has been given.
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Replaces the answer at `at` with `answer`.
    pub(crate) fn set(&mut self, at: usize, answer: impl Into<Answer>) {
        self.0[at] = answer.into();
    }

    /// The results, in order.
    pub(crate) fn iter(&self) -> impl DoubleEndedIterator<Item = OpResult<'_>> + ExactSizeIterator {
        self.0.iter().map(Answer::result)
    }
}

impl<A: Into<Answer>> Extend<A> for Results {
    fn extend<I: IntoIterator<Item = A>>(&mut self, answers: I) {
        self.0.extend(answers.into_iter().map(Into::into));
    }
}

impl<A: Into<Answer>> FromIterator<A> for Results {
    fn from_iter<I: IntoIterator<Item = A>>(answers: I) -> Self {
        Self(answers.into_iter().map(Into::into).collect())
    }
}

impl Fake {
    /// A module that answers `results`.
    pub(crate) fn answering(results: Results) -> Self {
        Self {
            results,
            ..Self::default()
        }
    }

    /// The answer to the request `bytes`: the next raw response, or one result per op from `results` up to the first
    /// failure, then `Skipped`; none once the results have run out.
    fn answer(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
        if let Some(raw) = self.raw.pop_front() {
            return Some(raw);
        }
        if self.results.is_empty() {
            return None;
        }
        let request = decode_request(bytes).expect("the host's request decodes");
        let mut buf = vec![0; usize::from(MAX_RESPONSE)];
        let mut writer = ResponseWriter::new(&mut buf, &request);
        for _ in &request.ops {
            let answer = self
                .results
                .0
                .pop_front()
                .expect("the fake has a result for each op");
            let result = answer.result();
            writer.answer(&result);
            if result.stops_request() {
                break;
            }
        }
        let len = writer.finish();
        buf.truncate(len);
        Some(buf)
    }
}

impl Transport for Fake {
    fn send(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        if let Some(error) = self.fail_send.take() {
            return Err(error);
        }
        self.sent.push(bytes.to_vec());
        self.partial.extend_from_slice(bytes);
        if bytes.is_empty() || !bytes.len().is_multiple_of(PACKET) {
            let request = std::mem::take(&mut self.partial);
            let response = self.answer(&request);
            self.pending.extend(response);
            self.requests.push(request);
        }
        Ok(())
    }

    fn receive<'b>(&mut self, buf: &'b mut [u8]) -> Result<&'b [u8], TransportError> {
        let index = self.buffers.len();
        self.buffers.push(buf.len());
        let response = self.pending.pop_front();
        if let Some(error) = self.fail_receive.take() {
            return Err(error);
        }
        if let Some((_, error)) = self.fail_receive_at.take_if(|(at, _)| *at == index) {
            return Err(error);
        }
        let response = response.ok_or(TransportError::Disconnected)?;
        let filled = &mut buf[..response.len()];
        filled.copy_from_slice(&response);
        Ok(filled)
    }

    fn reset(&mut self) -> Result<(), TransportError> {
        if let Some(error) = self.fail_reset.take() {
            return Err(error);
        }
        self.resets += 1;
        self.pending.clear();
        self.partial.clear();
        Ok(())
    }
}

/// A [`Fake`] that a test keeps a handle to while the code under test owns the transport. It is `Send`, as a probe-rs
/// probe must be.
///
/// The `Arc` has two owners whose lifetimes no single structure bounds: the test and the code under test, which may
/// box the transport into a probe-rs probe.
#[derive(Debug, Default)]
pub(crate) struct Shared(Arc<Mutex<Fake>>);

impl Shared {
    /// A handle to `fake`.
    pub(crate) fn new(fake: Fake) -> Self {
        Self(Arc::new(Mutex::new(fake)))
    }

    /// Another handle to the same fake.
    pub(crate) fn handle(&self) -> Self {
        Self(Arc::clone(&self.0))
    }

    /// The fake.
    pub(crate) fn fake(&self) -> MutexGuard<'_, Fake> {
        self.0.lock().expect("the fake's lock isn't poisoned")
    }
}

impl Transport for Shared {
    fn send(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        self.fake().send(bytes)
    }

    fn receive<'b>(&mut self, buf: &'b mut [u8]) -> Result<&'b [u8], TransportError> {
        self.fake().receive(buf)
    }

    fn reset(&mut self) -> Result<(), TransportError> {
        self.fake().reset()
    }
}

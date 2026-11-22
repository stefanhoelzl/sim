//! The bridge client: it splits a batch of ops into requests within the bridge session's limits, sends each over the
//! [`Transport`], checks each response, and stops the batch at the first op that fails, as the firmware stops a
//! request (protocol README "Transport").

use crate::framing::{receive_len, transfers};
use crate::transport::{Transport, TransportError};
use fw_protocol::{
    Channels, MAX_REQUEST, MAX_RESPONSE, MalformedReason, Op, OpResult, PROTOCOL, Request,
    ResponseError, SessionInfo, Timers, decode_response, encode_request,
};
use heapless::Vec as Ops;

/// A batch that the client can't run, or a response it can't accept.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ClientError {
    /// A transfer or the reset failed.
    #[error(transparent)]
    Transport(#[from] TransportError),
    /// The op with this index doesn't fit a request on its own, within the bridge session's `max_request` and
    /// `max_response`.
    #[error("op {index} doesn't fit a request within the bridge session's limits")]
    OpTooLarge {
        /// The op's index in its batch.
        index: usize,
    },
    /// The response doesn't decode.
    #[error(transparent)]
    Response(#[from] ResponseError),
    /// The response repeats another sequence number than its request's.
    #[error("the module answered request {sent} with the sequence number {received}")]
    Sequence {
        /// The request's sequence number.
        sent: u16,
        /// The response's.
        received: u16,
    },
    /// The firmware refused the request as malformed.
    #[error("the module refused a request as malformed: {0}")]
    Malformed(MalformedReason),
    /// The response has another number of results than its request has ops.
    #[error("the module answered a request of {ops} ops with {results} results")]
    ResultCount {
        /// The request's ops.
        ops: usize,
        /// The response's results.
        results: usize,
    },
    /// The firmware speaks another protocol version, and opened no bridge session.
    #[error("the module speaks protocol {firmware}, the host protocol {host}")]
    ProtocolMismatch {
        /// The host's protocol version.
        host: u16,
        /// The firmware's.
        firmware: u16,
    },
    /// `SessionStart` got another result than a session or a protocol mismatch.
    #[error("the module answered SessionStart with {0}")]
    UnexpectedSessionAnswer(String),
}

/// What `SessionStart` reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Session {
    /// The firmware's protocol version.
    pub(crate) protocol: u16,
    /// The firmware's build ID.
    pub(crate) build_id: String,
    /// The size of the arena in bytes.
    pub(crate) arena_bytes: u32,
    /// The longest request in bytes.
    pub(crate) max_request: u16,
    /// The longest response in bytes.
    pub(crate) max_response: u16,
    /// The bridge channels.
    pub(crate) channels: Channels,
    /// The pacing timers.
    pub(crate) timers: Timers,
}

/// The longest request and the longest response, in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Limits {
    /// `max_request`.
    request: u16,
    /// `max_response`.
    response: u16,
}

impl Limits {
    /// The protocol's limits, which hold until `SessionStart` reports the bridge session's.
    const PROTOCOL: Self = Self {
        request: MAX_REQUEST,
        response: MAX_RESPONSE,
    };
}

/// The receive buffers of one batch's responses, which its results borrow.
#[derive(Debug, Default)]
pub(crate) struct Responses(Vec<u8>);

/// A request of a batch: its ops, as many as fit, and its encoding.
#[derive(Debug)]
struct Planned {
    /// The sequence number.
    seq: u16,
    /// The number of ops.
    ops: usize,
    /// The encoded request.
    bytes: Vec<u8>,
}

/// The bridge client of one module.
#[derive(Debug)]
pub(crate) struct Client<T> {
    /// The module's transport.
    transport: T,
    /// The sequence number of the next request.
    seq: u16,
    /// The limits of the bridge session, or the protocol's outside one.
    limits: Limits,
}

impl<T: Transport> Client<T> {
    /// The client of the module behind `transport`, before a bridge session.
    pub(crate) const fn new(transport: T) -> Self {
        Self {
            transport,
            seq: 0,
            limits: Limits::PROTOCOL,
        }
    }

    /// Opens a bridge session with the host's protocol version and takes its limits.
    pub(crate) fn start_session(&mut self) -> Result<Session, ClientError> {
        self.limits = Limits::PROTOCOL;
        let mut responses = Responses::default();
        let results = self.run(&[Op::SessionStart { protocol: PROTOCOL }], &mut responses)?;
        match results.first() {
            Some(OpResult::Session(info)) => Ok(self.take(info)),
            Some(&OpResult::ProtocolMismatch { firmware }) => Err(ClientError::ProtocolMismatch {
                host: PROTOCOL,
                firmware,
            }),
            other => Err(ClientError::UnexpectedSessionAnswer(format!("{other:?}"))),
        }
    }

    /// Takes the limits of the bridge session `info` reports.
    fn take(&mut self, info: &SessionInfo<'_>) -> Session {
        self.limits = Limits {
            request: info.max_request,
            response: info.max_response,
        };
        Session {
            protocol: info.protocol,
            build_id: info.build_id.get().to_owned(),
            arena_bytes: info.arena_bytes,
            max_request: info.max_request,
            max_response: info.max_response,
            channels: info.channels,
            timers: info.timers,
        }
    }

    /// Opens a bridge session as [`Self::start_session`] does, after a request without ops whose answer it skips.
    /// An earlier host can leave one thing behind, since one request is in flight at a time: a response it never
    /// read, or a request it sent only in part, which the module joins with the next request and answers once. The
    /// skipped answer is either that or the answer to the request without ops, so the answer to `SessionStart` is its
    /// own or the one to the request without ops, whatever sequence number the earlier host used. If the answer to
    /// `SessionStart` doesn't decode or carries another request's sequence number, the client resets the module's USB
    /// port once, whose USB loss drops what is left and closes that host's bridge session, and starts again.
    ///
    /// A receive timeout fails the open without a reset: the module ends a request at its first packet shorter than
    /// 64 bytes, and both requests fit one, so a half request never makes the module wait for more.
    pub(crate) fn open_session(&mut self) -> Result<Session, ClientError> {
        match self.skip_and_start_session() {
            Err(ClientError::Response(_) | ClientError::Sequence { .. }) => {
                self.reset()?;
                self.skip_and_start_session()
            }
            opened => opened,
        }
    }

    /// Sends a request without ops and receives the next response without checking it, then starts the session.
    fn skip_and_start_session(&mut self) -> Result<Session, ClientError> {
        self.limits = Limits::PROTOCOL;
        let request = self.fill(&[]);
        for transfer in transfers(&request.bytes) {
            self.transport.send(transfer)?;
        }
        self.transport
            .receive(&mut vec![0; receive_len(MAX_RESPONSE)])?;
        self.start_session()
    }

    /// Resets the module's USB port, which closes the bridge session; the protocol's limits hold until the next
    /// `SessionStart`.
    pub(crate) fn reset(&mut self) -> Result<(), ClientError> {
        self.limits = Limits::PROTOCOL;
        self.transport.reset()?;
        Ok(())
    }

    /// Runs `ops` in order, in as many requests as the limits need, and answers one result per op. After the first
    /// op that fails, the requests that follow aren't sent, and their ops answer `Skipped`, as in a request.
    pub(crate) fn run<'b>(
        &mut self,
        ops: &[Op<'_>],
        responses: &'b mut Responses,
    ) -> Result<Vec<OpResult<'b>>, ClientError> {
        let planned = self.plan(ops)?;
        let len = receive_len(self.limits.response);
        responses.0.clear();
        responses.0.resize(planned.len() * len, 0);
        let mut results = Vec::with_capacity(ops.len());
        for (request, buf) in planned.iter().zip(responses.0.chunks_mut(len)) {
            if results.iter().any(OpResult::stops_request) {
                results.extend((0..request.ops).map(|_| OpResult::Skipped));
            } else {
                results.extend(self.exchange(request, buf)?);
            }
        }
        Ok(results)
    }

    /// Splits `ops` into requests, each with as many ops as fit.
    fn plan(&mut self, ops: &[Op<'_>]) -> Result<Vec<Planned>, ClientError> {
        let mut planned = Vec::new();
        let mut start = 0;
        while start < ops.len() {
            let request = self.fill(&ops[start..]);
            if request.ops == 0 {
                return Err(ClientError::OpTooLarge { index: start });
            }
            start += request.ops;
            planned.push(request);
        }
        Ok(planned)
    }

    /// The request of the first of `ops` that fit together: at most `MAX_OPS`, encoded within `max_request`, and
    /// with a worst-case response within `max_response`. With no ops, it's the request without ops.
    fn fill(&mut self, ops: &[Op<'_>]) -> Planned {
        let seq = self.seq;
        self.seq = self.seq.wrapping_add(1);
        let mut buf = vec![0; usize::from(self.limits.request)];
        let mut request = Request {
            seq,
            ops: Ops::new(),
        };
        let mut accepted = Vec::new();
        let mut next = ops.iter();
        loop {
            match encode_request(&request, &mut buf) {
                Ok(bytes) if request.worst_case_response() <= usize::from(self.limits.response) => {
                    accepted.clear();
                    accepted.extend_from_slice(bytes);
                }
                _ => {
                    request.ops.pop();
                    break;
                }
            }
            let Some(op) = next.next() else { break };
            if request.ops.push(*op).is_err() {
                break;
            }
        }
        Planned {
            seq,
            ops: request.ops.len(),
            bytes: accepted,
        }
    }

    /// Sends `request`, receives its response into `buf`, and checks it.
    fn exchange<'b>(
        &mut self,
        request: &Planned,
        buf: &'b mut [u8],
    ) -> Result<Ops<OpResult<'b>, { fw_protocol::MAX_OPS }>, ClientError> {
        for transfer in transfers(&request.bytes) {
            self.transport.send(transfer)?;
        }
        let response = decode_response(self.transport.receive(buf)?)?;
        if response.seq != request.seq {
            return Err(ClientError::Sequence {
                sent: request.seq,
                received: response.seq,
            });
        }
        if let [OpResult::Malformed(reason)] = response.results.as_slice() {
            return Err(ClientError::Malformed(*reason));
        }
        if response.results.len() != request.ops {
            return Err(ClientError::ResultCount {
                ops: request.ops,
                results: response.results.len(),
            });
        }
        Ok(response.results)
    }
}

#[cfg(test)]
mod tests;

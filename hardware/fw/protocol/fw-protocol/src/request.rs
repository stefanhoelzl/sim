//! A request: its encoding on the host and its decoding in the firmware, which refuses a malformed request before
//! its first op runs (README "Transport").

use crate::op::varint_len;
use crate::{MAX_OPS, MAX_REQUEST, MAX_RESPONSE, MalformedReason, Op};
use heapless::Vec;
use postcard::take_from_bytes;
use serde::Serialize;

/// A sequence number and the ops to run in order.
///
/// ```
/// use fw_protocol::{Op, Request, decode_request, encode_request};
///
/// let request = Request { seq: 7, ops: [Op::StopAll].into_iter().collect() };
/// let mut buf = [0; 16];
/// let bytes = encode_request(&request, &mut buf)?;
/// assert_eq!(decode_request(bytes), Ok(request));
/// # Ok::<(), fw_protocol::EncodeError>(())
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Request<'a> {
    /// The sequence number, which the response repeats.
    pub seq: u16,
    /// The ops.
    pub ops: Vec<Op<'a>, MAX_OPS>,
}

/// A request that runs nothing, with the sequence number its response repeats: the request's, or 0 if even that
/// doesn't decode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("request {seq} is malformed: {reason}")]
pub struct Malformed {
    /// The sequence number.
    pub seq: u16,
    /// Why it runs nothing.
    pub reason: MalformedReason,
}

/// A request that doesn't fit the buffer it's encoded into.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("the request doesn't fit its buffer: {0}")]
pub struct EncodeError(postcard::Error);

/// Encodes `request` into `buf` and returns the encoded bytes.
///
/// # Errors
///
/// [`EncodeError`] if the encoding doesn't fit `buf`.
pub fn encode_request<'b>(
    request: &Request<'_>,
    buf: &'b mut [u8],
) -> Result<&'b [u8], EncodeError> {
    match postcard::to_slice(request, buf) {
        Ok(bytes) => Ok(bytes),
        Err(error) => Err(EncodeError(error)),
    }
}

/// The reason of a postcard error while decoding.
fn reason(error: &postcard::Error) -> MalformedReason {
    match error {
        postcard::Error::DeserializeUnexpectedEnd => MalformedReason::Truncated,
        _ => MalformedReason::Invalid,
    }
}

/// Decodes the request `bytes`, which are one bulk transfer.
///
/// # Errors
///
/// [`Malformed`] if `bytes` is longer than [`MAX_REQUEST`], holds more than [`MAX_OPS`] ops, ends inside a value,
/// holds a value that doesn't decode, has bytes after its last op, or could get an answer longer than
/// [`MAX_RESPONSE`] ([`Op::worst_case_response`]).
pub fn decode_request(bytes: &[u8]) -> Result<Request<'_>, Malformed> {
    let (seq, rest) = take_from_bytes::<u16>(bytes).map_err(|error| Malformed {
        seq: 0,
        reason: reason(&error),
    })?;
    let malformed = |reason| Malformed { seq, reason };
    if bytes.len() > usize::from(MAX_REQUEST) {
        return Err(malformed(MalformedReason::TooLong));
    }
    let (count, mut rest) =
        take_from_bytes::<usize>(rest).map_err(|error| malformed(reason(&error)))?;
    if count > MAX_OPS {
        return Err(malformed(MalformedReason::TooManyOps));
    }
    let ops: Vec<Op<'_>, MAX_OPS> = (0..count)
        .take(MAX_OPS)
        .map(|_| {
            let (op, tail) = take_from_bytes::<Op<'_>>(rest)?;
            rest = tail;
            Ok(op)
        })
        .collect::<Result<_, postcard::Error>>()
        .map_err(|error| malformed(reason(&error)))?;
    if !rest.is_empty() {
        return Err(malformed(MalformedReason::TrailingBytes));
    }
    let request = Request { seq, ops };
    if request.worst_case_response() > usize::from(MAX_RESPONSE) {
        return Err(malformed(MalformedReason::ResponseTooLong));
    }
    Ok(request)
}

impl Request<'_> {
    /// The length of the longest response to this request, in bytes: its header, the sequence number and the count
    /// (one byte, as `MAX_OPS` is below 128), and each op's [`Op::worst_case_response`].
    ///
    /// ```
    /// use fw_protocol::{Op, Request};
    ///
    /// let request = Request { seq: 1, ops: [Op::StopAll, Op::SessionStop].into_iter().collect() };
    /// assert_eq!(request.worst_case_response(), 2 + 6 + 6);
    /// ```
    #[must_use]
    pub fn worst_case_response(&self) -> usize {
        varint_len(self.seq) + 1 + self.ops.iter().map(Op::worst_case_response).sum::<usize>()
    }
}

#[cfg(test)]
mod tests;

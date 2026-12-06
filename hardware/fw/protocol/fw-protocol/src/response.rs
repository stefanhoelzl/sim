//! A response: the firmware writes it straight into its transmit buffer, and the host decodes it (README
//! "Transport").

use crate::{Len, MAX_OPS, Malformed, OpResult, Request};
use heapless::Vec;
use postcard::take_from_bytes;
use serde::{Deserialize, Serialize};

/// The sequence number of a request and one result per op, or the single result `Malformed`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Response<'a> {
    /// The request's sequence number.
    pub seq: u16,
    /// The results.
    #[serde(borrow)]
    pub results: Vec<OpResult<'a>, MAX_OPS>,
}

/// A response that doesn't decode.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ResponseError {
    /// A value doesn't decode, or the bytes end inside one.
    #[error("the response doesn't decode: {0}")]
    Decode(postcard::Error),
    /// Bytes follow the last result.
    #[error("bytes follow the last result of the response")]
    TrailingBytes,
}

/// Decodes the response `bytes`, which are one bulk transfer.
///
/// # Errors
///
/// [`ResponseError`] if `bytes` doesn't decode or has bytes after the last result.
pub fn decode_response(bytes: &[u8]) -> Result<Response<'_>, ResponseError> {
    let (response, rest) = take_from_bytes(bytes).map_err(ResponseError::Decode)?;
    if rest.is_empty() {
        Ok(response)
    } else {
        Err(ResponseError::TrailingBytes)
    }
}

/// Encodes `value` at the start of `buf` and returns its length.
///
/// # Panics
///
/// If the encoding doesn't fit `buf`, which decoding rules out for a buffer of `MAX_RESPONSE` bytes (the
/// driver-module firmware's README, `fw-response-fits`).
fn encode(buf: &mut [u8], value: &impl Serialize) -> usize {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: fw-response-fits (decode_request bounds every response by MAX_RESPONSE, \
                  and a Malformed response is at most 6 bytes)"
    )]
    let len = postcard::to_slice(value, buf)
        .expect("the response fits its buffer")
        .len();
    len
}

/// Writes the response to a decoded request into a transmit buffer of `MAX_RESPONSE` bytes, one result per op in
/// order.
///
/// ```
/// use fw_protocol::{Len, Op, OpResult, Request, ResponseWriter, decode_response};
///
/// let len = Len::try_from(2)?;
/// let request = Request { seq: 9, ops: [Op::StopAll, Op::BufRead { offset: 0, len }, Op::StopAll].into_iter().collect() };
/// let mut buf = [0; 64];
/// let mut writer = ResponseWriter::new(&mut buf, &request);
/// writer.answer(&OpResult::Done);
/// let mut slot = writer.data(len);
/// slot.bytes().copy_from_slice(b"ok");
/// slot.commit();
/// let written = writer.finish();
/// let response = decode_response(&buf[..written]).expect("the response decodes");
/// assert_eq!(response.results, [OpResult::Done, OpResult::Data(b"ok"), OpResult::Skipped]);
/// # Ok::<(), fw_protocol::OutOfRange>(())
/// ```
#[derive(Debug)]
pub struct ResponseWriter<'b> {
    /// The transmit buffer.
    buf: &'b mut [u8],
    /// The bytes written.
    len: usize,
    /// The number of ops of the request.
    ops: usize,
    /// The number of results written.
    answered: usize,
}

impl<'b> ResponseWriter<'b> {
    /// A writer of the response to `request` into `buf`, with the response's header written.
    ///
    /// # Panics
    ///
    /// If `buf` is shorter than the response, which [`decode_request`](crate::decode_request) rules out for a buffer
    /// of `MAX_RESPONSE` bytes.
    #[must_use]
    pub fn new(buf: &'b mut [u8], request: &Request<'_>) -> Self {
        let ops = request.ops.len();
        let len = encode(buf, &(request.seq, ops));
        Self {
            buf,
            len,
            ops,
            answered: 0,
        }
    }

    /// Writes `result` as the answer to the next op.
    ///
    /// # Panics
    ///
    /// As [`ResponseWriter::new`].
    pub fn answer(&mut self, result: &OpResult<'_>) {
        self.len += encode(&mut self.buf[self.len..], result);
        self.answered += 1;
    }

    /// A `Data` result of `len` bytes as the answer to the next op, to be filled in place; it counts once committed.
    ///
    /// # Panics
    ///
    /// As [`ResponseWriter::new`].
    pub fn data(&mut self, len: Len) -> DataSlot<'_, 'b> {
        // An empty `Data` is its tag and the byte count 0, one byte; the count `len` goes after the tag.
        let tag = encode(&mut self.buf[self.len..], &OpResult::Data(&[])) - 1;
        let header = tag + encode(&mut self.buf[self.len + tag..], &usize::from(len.get()));
        DataSlot {
            writer: self,
            header,
            len: usize::from(len.get()),
        }
    }

    /// Answers `Skipped` to every op without a result and returns the length of the response.
    ///
    /// # Panics
    ///
    /// As [`ResponseWriter::new`].
    #[must_use]
    pub fn finish(mut self) -> usize {
        for _ in self.answered..self.ops {
            self.answer(&OpResult::Skipped);
        }
        self.len
    }
}

/// A `Data` result being filled in a [`ResponseWriter`]: without [`DataSlot::commit`], the writer stays as it was.
#[derive(Debug)]
pub struct DataSlot<'w, 'b> {
    /// The writer.
    writer: &'w mut ResponseWriter<'b>,
    /// The length of the result's tag and byte count.
    header: usize,
    /// The number of bytes.
    len: usize,
}

impl DataSlot<'_, '_> {
    /// The result's bytes, to be filled.
    ///
    /// # Panics
    ///
    /// As [`ResponseWriter::new`].
    pub fn bytes(&mut self) -> &mut [u8] {
        let start = self.writer.len + self.header;
        // invariant-not-enforced: fw-response-fits (decode_request bounds every response by MAX_RESPONSE)
        &mut self.writer.buf[start..start + self.len]
    }

    /// Counts the result as the answer to the op.
    pub fn commit(self) {
        self.writer.len += self.header + self.len;
        self.writer.answered += 1;
    }
}

/// Writes the response to the malformed request `malformed` into `buf` and returns its length: its sequence number
/// and the single result `Malformed`.
///
/// ```
/// use fw_protocol::{Malformed, MalformedReason, OpResult, decode_response, write_malformed};
///
/// let mut buf = [0; 8];
/// let len = write_malformed(&mut buf, &Malformed { seq: 3, reason: MalformedReason::TooManyOps });
/// let response = decode_response(&buf[..len]).expect("the malformed response decodes");
/// assert_eq!((response.seq, response.results.as_slice()), (3, &[OpResult::Malformed(MalformedReason::TooManyOps)][..]));
/// ```
///
/// # Panics
///
/// If `buf` is shorter than the response, at most 6 bytes.
pub fn write_malformed(buf: &mut [u8], malformed: &Malformed) -> usize {
    let header = encode(buf, &(malformed.seq, 1_usize));
    header + encode(&mut buf[header..], &OpResult::Malformed(malformed.reason))
}

#[cfg(test)]
mod tests;

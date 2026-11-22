//! The framing of requests and responses in bulk transfers (protocol README "Transport"): a transfer ends at its
//! first packet shorter than 64 bytes, so a transfer of 64 x n bytes ends with a zero-length packet.

use fw_protocol::MAX_REQUEST;
use fw_protocol::usb::{PACKET, needs_zero_length};

/// The bytes the assembler keeps: one more than [`MAX_REQUEST`], so that decoding sees a longer transfer as too long
/// and answers `Malformed` with the request's sequence number.
const KEPT: usize = MAX_REQUEST as usize + 1;

/// The assembler of the bulk OUT packets of one request.
///
/// ```
/// use fw_core::bridge::Assembler;
///
/// let mut assembler = Assembler::new();
/// assert_eq!(assembler.push(&[0; 64]), None);
/// assert_eq!(assembler.push(&[1, 2]).map(<[u8]>::len), Some(66));
/// ```
#[derive(Debug)]
pub struct Assembler {
    /// The transfer's first bytes.
    buf: [u8; KEPT],
    /// The number of bytes kept.
    len: usize,
    /// Whether the last packet ended a transfer, so the next starts a new one.
    ended: bool,
}

impl Assembler {
    /// An assembler before the first packet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            buf: [0; KEPT],
            len: 0,
            ended: false,
        }
    }

    /// Adds `packet`, the next bulk OUT packet; returns the transfer when `packet` ends it. A transfer longer than
    /// `MAX_REQUEST` keeps only its first `MAX_REQUEST` + 1 bytes: the rest drains to its short packet.
    pub fn push(&mut self, packet: &[u8]) -> Option<&[u8]> {
        if self.ended {
            self.len = 0;
            self.ended = false;
        }
        let kept = packet.len().min(KEPT - self.len);
        self.buf[self.len..self.len + kept].copy_from_slice(&packet[..kept]);
        self.len += kept;
        self.ended = packet.len() < PACKET;
        self.ended.then_some(&self.buf[..self.len])
    }
}

impl Default for Assembler {
    fn default() -> Self {
        Self::new()
    }
}

/// The bulk IN packets of `response`: 64 bytes each, and a short or zero-length packet last.
///
/// ```
/// use fw_core::bridge::packets;
///
/// assert_eq!(packets(&[7; 64]).map(<[u8]>::len).collect::<Vec<_>>(), [64, 0]);
/// assert_eq!(packets(&[7; 65]).map(<[u8]>::len).collect::<Vec<_>>(), [64, 1]);
/// ```
pub fn packets(response: &[u8]) -> impl Iterator<Item = &[u8]> {
    let zero_length = needs_zero_length(response.len()).then_some(&[][..]);
    response.chunks(PACKET).chain(zero_length)
}

//! The host's framing of requests and responses in bulk transfers (protocol README "Transport"): a transfer ends at
//! its first packet shorter than 64 bytes, so a request of 64 x n bytes needs a zero-length packet after it, and a
//! response is received into a buffer longer than any response, so that its last packet ends the transfer.

use fw_protocol::usb::{PACKET, needs_zero_length};
use std::iter::once;

/// The bulk OUT transfers of `request`: the request, then a zero-length packet if its length is a multiple of 64.
pub(crate) fn transfers(request: &[u8]) -> impl Iterator<Item = &[u8]> {
    let zero_length = needs_zero_length(request.len()).then_some(&[][..]);
    once(request).chain(zero_length)
}

/// The length of the bulk IN transfer that receives a response of at most `max_response` bytes: the next multiple
/// of 64 above it, so that a response of 64 x n bytes ends with its zero-length packet inside the transfer.
pub(crate) fn receive_len(max_response: u16) -> usize {
    (usize::from(max_response) / PACKET + 1) * PACKET
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lengths(request: &[u8]) -> Vec<usize> {
        transfers(request).map(<[u8]>::len).collect()
    }

    #[test]
    fn a_request_of_64_x_n_bytes_ends_with_a_zero_length_packet() {
        assert_eq!(lengths(&[0; 64]), [64, 0]);
        assert_eq!(lengths(&[0; 4096]), [4096, 0]);
    }

    #[test]
    fn a_shorter_last_packet_ends_a_request_by_itself() {
        assert_eq!(lengths(&[0; 63]), [63]);
        assert_eq!(lengths(&[0; 65]), [65]);
    }

    #[test]
    fn a_response_buffer_holds_the_longest_response_and_its_zero_length_packet() {
        assert_eq!(receive_len(4096), 4160);
        assert_eq!(receive_len(4095), 4096);
        assert_eq!(receive_len(63), 64);
    }
}

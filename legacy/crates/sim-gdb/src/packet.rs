//! RSP framing [GDB manual, Overview]: a packet is `$payload#cs` with `cs` the payload's
//! byte sum modulo 256 as two hex digits; the receiver acknowledges each packet with `+` (good checksum) or `-`
//! (bad, retransmit). Between packets the debugger sends `0x03` to interrupt a running target. Binary data in
//! a reply escapes `#`, `$`, `}` and `*` as `}` followed by the byte XOR 0x20 [GDB manual, Overview,
//! Binary Data]. The decoder keeps a partial packet across host requests, so a packet may arrive in pieces.

/// What the decoder found in the incoming bytes.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Frame {
    /// A packet with a good checksum: its payload.
    Packet(Vec<u8>),
    /// A packet whose checksum does not match (or is not hex).
    BadChecksum,
    /// `+`: the debugger received the last reply.
    Ack,
    /// `-`: the debugger asks for the last reply again.
    Nak,
    /// `0x03` outside a packet: interrupt the running target.
    Interrupt,
}

/// Where the decoder is in the byte stream.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    /// Between packets.
    #[default]
    Idle,
    /// After `$`, collecting the payload.
    Payload,
    /// After `#`: the first checksum digit once it came.
    Checksum(Option<u8>),
}

/// The incoming byte stream's framing state: the packet in progress.
#[derive(Debug, Default)]
pub(crate) struct Decoder {
    state: State,
    payload: Vec<u8>,
}

impl Decoder {
    /// Takes the next incoming byte; a complete frame once it ends one. A `$` inside a payload starts the
    /// packet again (the debugger gave up on the garbled one); other bytes between packets are noise.
    pub(crate) fn push(&mut self, b: u8) -> Option<Frame> {
        match (self.state, b) {
            (State::Idle | State::Payload, b'$') => {
                self.payload.clear();
                self.state = State::Payload;
                None
            }
            (State::Idle, b'+') => Some(Frame::Ack),
            (State::Idle, b'-') => Some(Frame::Nak),
            (State::Idle, 0x03) => Some(Frame::Interrupt),
            (State::Idle, _) => None,
            (State::Payload, b'#') => {
                self.state = State::Checksum(None);
                None
            }
            (State::Payload, _) => {
                self.payload.push(b);
                None
            }
            (State::Checksum(None), _) => {
                self.state = State::Checksum(Some(b));
                None
            }
            (State::Checksum(Some(hi)), lo) => {
                self.state = State::Idle;
                let payload = std::mem::take(&mut self.payload);
                if parse_hex(&[hi, lo]) == Some(u64::from(checksum(&payload))) {
                    Some(Frame::Packet(payload))
                } else {
                    Some(Frame::BadChecksum)
                }
            }
        }
    }
}

/// The payload's checksum: its byte sum modulo 256.
fn checksum(payload: &[u8]) -> u8 {
    payload.iter().fold(0, |s, &b| s.wrapping_add(b))
}

/// `payload` framed as a packet: `$payload#cs`.
pub(crate) fn frame(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 4);
    out.push(b'$');
    out.extend_from_slice(payload);
    out.push(b'#');
    push_hex(&mut out, &[checksum(payload)]);
    out
}

/// Appends `data` with the four special bytes escaped.
pub(crate) fn push_escaped(out: &mut Vec<u8>, data: &[u8]) {
    for &b in data {
        if matches!(b, b'#' | b'$' | b'}' | b'*') {
            out.extend_from_slice(&[b'}', b ^ 0x20]);
        } else {
            out.push(b);
        }
    }
}

/// The value of one hex digit.
const fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// A big-endian hex number of 1 to 16 digits (addresses, lengths, register numbers, checksums).
pub(crate) fn parse_hex(s: &[u8]) -> Option<u64> {
    if s.is_empty() || s.len() > 16 {
        return None;
    }
    s.iter()
        .try_fold(0, |v, &b| Some(v << 4 | u64::from(hex_digit(b)?)))
}

/// A hex number that fits 32 bits (an address or a length).
pub(crate) fn parse_u32(s: &[u8]) -> Option<u32> {
    parse_hex(s).and_then(|v| u32::try_from(v).ok())
}

/// Bytes from pairs of hex digits.
pub(crate) fn parse_bytes(s: &[u8]) -> Option<Vec<u8>> {
    if !s.len().is_multiple_of(2) {
        return None;
    }
    s.chunks(2)
        .map(|pair| Some(hex_digit(pair[0])? << 4 | hex_digit(pair[1])?))
        .collect()
}

/// Appends `data` as pairs of lower-case hex digits.
pub(crate) fn push_hex(out: &mut Vec<u8>, data: &[u8]) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    for &b in data {
        out.extend_from_slice(&[DIGITS[usize::from(b >> 4)], DIGITS[usize::from(b & 0xF)]]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decode(d: &mut Decoder, bytes: &[u8]) -> Vec<Frame> {
        bytes.iter().filter_map(|&b| d.push(b)).collect()
    }

    #[test]
    fn packets_acks_and_interrupts_are_found_between_noise() {
        let mut d = Decoder::default();
        let frames = decode(&mut d, b"x+$g#67-\x03$m0,4#fd");
        assert_eq!(
            frames,
            [
                Frame::Ack,
                Frame::Packet(b"g".to_vec()),
                Frame::Nak,
                Frame::Interrupt,
                Frame::Packet(b"m0,4".to_vec()),
            ]
        );
    }

    #[test]
    fn a_packet_split_anywhere_is_one_frame() {
        let whole = b"$qSupported#37";
        for cut in 0..whole.len() {
            let mut d = Decoder::default();
            let mut frames = decode(&mut d, &whole[..cut]);
            frames.extend(decode(&mut d, &whole[cut..]));
            assert_eq!(frames, [Frame::Packet(b"qSupported".to_vec())], "cut {cut}");
        }
    }

    #[test]
    fn a_wrong_or_non_hex_checksum_is_a_bad_frame() {
        let mut d = Decoder::default();
        assert_eq!(decode(&mut d, b"$g#00"), [Frame::BadChecksum]);
        assert_eq!(decode(&mut d, b"$g#$7"), [Frame::BadChecksum]);
        assert_eq!(decode(&mut d, b"$g#67"), [Frame::Packet(b"g".to_vec())]);
    }

    #[test]
    fn a_dollar_inside_a_payload_starts_the_packet_again() {
        let mut d = Decoder::default();
        assert_eq!(decode(&mut d, b"$m0$g#67"), [Frame::Packet(b"g".to_vec())]);
        assert_eq!(decode(&mut d, b"$#00"), [Frame::Packet(Vec::new())]);
    }

    #[test]
    fn frames_carry_their_checksum() {
        assert_eq!(frame(b"OK"), b"$OK#9a");
        assert_eq!(frame(b""), b"$#00");
        assert_eq!(frame(b"S05"), b"$S05#b8");
    }

    #[test]
    fn the_four_special_bytes_are_escaped() {
        let mut out = Vec::new();
        push_escaped(&mut out, b"a#$}*b");
        assert_eq!(out, b"a}\x03}\x04}]}\x0ab");
    }

    #[test]
    fn hex_numbers_parse_in_both_cases() {
        assert_eq!(parse_hex(b"1aF"), Some(0x1AF));
        assert_eq!(parse_hex(b""), None);
        assert_eq!(parse_hex(b"12345678123456781"), None);
        assert_eq!(parse_hex(b"1g"), None);
        assert_eq!(parse_u32(b"ffffffff"), Some(u32::MAX));
        assert_eq!(parse_u32(b"100000000"), None);
    }

    #[test]
    fn hex_bytes_parse_and_print() {
        assert_eq!(parse_bytes(b"00a5FF"), Some(vec![0, 0xA5, 0xFF]));
        assert_eq!(parse_bytes(b"0"), None);
        assert_eq!(parse_bytes(b"0x"), None);
        assert_eq!(parse_bytes(b"x0"), None);
        let mut out = Vec::new();
        push_hex(&mut out, &[0x0F, 0xA0]);
        assert_eq!(out, b"0fa0");
    }
}

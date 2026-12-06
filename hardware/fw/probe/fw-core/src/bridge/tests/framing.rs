//! The framing of requests and responses in 64-byte packets.

use super::Rig;
use super::fake::Clock;
use super::session::encode;
use crate::bridge::{Assembler, packets};
use fw_protocol::{Len, MalformedReason, Op, OpResult, decode_response};
use std::vec::Vec;

/// The transfer that `bytes` arrives in: full packets, then a short or zero-length one.
fn transfer(bytes: &[u8]) -> Vec<&[u8]> {
    packets(bytes).collect()
}

#[test]
fn a_request_ends_at_its_first_short_packet() {
    let mut assembler = Assembler::default();
    assert_eq!(assembler.push(&[1; 64]), None);
    let request = assembler
        .push(&[2; 10])
        .expect("the short packet ends the request");
    assert_eq!((request.len(), request[63], request[64]), (74, 1, 2));
}

#[test]
fn a_request_of_4096_bytes_ends_at_a_zero_length_packet() {
    let mut assembler = Assembler::new();
    let bytes = [7; 4096];
    let packets = transfer(&bytes);
    assert_eq!(packets.len(), 65);
    for packet in &packets[..64] {
        assert_eq!(assembler.push(packet), None);
    }
    assert_eq!(assembler.push(packets[64]), Some(&bytes[..]));
}

#[test]
fn a_transfer_of_4097_bytes_answers_malformed_too_long_with_its_sequence_number() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    let mut bytes = std::vec![0; 4097];
    bytes[0] = 9;
    let mut assembler = Assembler::new();
    let request = transfer(&bytes)
        .into_iter()
        .find_map(|packet| assembler.push(packet).map(<[u8]>::to_vec))
        .expect("a packet of the transfer ends the request");
    assert_eq!(request.len(), 4097);
    let response = decode_response(rig.serve_bytes(&request)).expect("the response decodes");
    assert_eq!(
        (response.seq, response.results.as_slice()),
        (9, &[OpResult::Malformed(MalformedReason::TooLong)][..])
    );
}

#[test]
fn a_longer_transfer_drains_to_its_short_packet_and_the_next_starts_afresh() {
    let mut assembler = Assembler::new();
    let long = [3; 5000];
    let ends: Vec<_> = transfer(&long)
        .into_iter()
        .filter_map(|packet| assembler.push(packet).map(<[u8]>::len))
        .collect();
    assert_eq!(ends, [4097], "only the short packet ends it");
    assert_eq!(assembler.push(&[4]), Some(&[4][..]));
}

#[test]
fn a_response_of_64_x_n_bytes_ends_with_a_zero_length_packet() {
    let clock = Clock::default();
    let mut rig = Rig::open(&clock);
    // seq and count, one byte each, and `Data` with its tag, a 1-byte length, and 124 bytes: 128 bytes.
    let read = Op::BufRead {
        offset: 0,
        len: Len::try_from(124).expect("124 is a length"),
    };
    let response = rig.serve_bytes(&encode(&[read]));
    assert_eq!(response.len(), 128);
    let lens: Vec<_> = packets(response).map(<[u8]>::len).collect();
    assert_eq!(lens, [64, 64, 0]);
}

#[test]
fn a_shorter_response_ends_with_its_short_packet() {
    let lens: Vec<_> = packets(&[0; 130]).map(<[u8]>::len).collect();
    assert_eq!(lens, [64, 64, 2]);
}

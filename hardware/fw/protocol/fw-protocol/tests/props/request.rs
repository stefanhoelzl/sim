//! Requests over arbitrary ops (README "Transport"): a request that the host encodes decodes to itself, unless it's
//! longer than `MAX_REQUEST` or its answer could exceed `MAX_RESPONSE`, which decoding refuses with that reason.

use crate::arb::{op, seed};
use fw_protocol::{
    MAX_OPS, MAX_REQUEST, MAX_RESPONSE, Malformed, MalformedReason, Request, decode_request,
    encode_request,
};
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { rng_seed: proptest::test_runner::RngSeed::Fixed(1), ..ProptestConfig::default() })]

    #[test]
    fn an_encoded_request_decodes_to_itself_within_the_limits(
        seq in any::<u16>(),
        seeds in prop::collection::vec(seed(), 0..=MAX_OPS),
    ) {
        let request = Request { seq, ops: seeds.iter().map(op).collect() };
        let mut buf = vec![0; 64 * 1024];
        let bytes = encode_request(&request, &mut buf).unwrap();
        let expected = if bytes.len() > usize::from(MAX_REQUEST) {
            Err(Malformed { seq, reason: MalformedReason::TooLong })
        } else if request.worst_case_response() > usize::from(MAX_RESPONSE) {
            Err(Malformed { seq, reason: MalformedReason::ResponseTooLong })
        } else {
            Ok(request.clone())
        };
        prop_assert_eq!(decode_request(bytes), expected);
    }

    #[test]
    fn a_cut_request_never_decodes(seq in any::<u16>(), seeds in prop::collection::vec(seed(), 1..4), cut in any::<prop::sample::Index>()) {
        let request = Request { seq, ops: seeds.iter().map(op).collect() };
        let mut buf = vec![0; 64 * 1024];
        let bytes = encode_request(&request, &mut buf).unwrap();
        prop_assert!(decode_request(&bytes[..cut.index(bytes.len())]).is_err());
    }
}

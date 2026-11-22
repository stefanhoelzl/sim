//! Responses over arbitrary results (README "Transport"): what the firmware's writer writes, the host decodes to the
//! same results, and each result fits the worst case of an op that may get it.

use crate::arb::{channel, result, seed};
use fw_protocol::{
    Channels, Len, MAX_OPS, Micros, Op, OpResult, Request, ResponseWriter, decode_response,
};
use proptest::prelude::*;

/// An op that may get `result`, or `None` if every op may.
fn op_for(result: &OpResult<'_>) -> Option<Op<'static>> {
    let listed = |n: usize| {
        (0..u32::try_from(n).unwrap())
            .map(channel)
            .collect::<Channels>()
    };
    match result {
        OpResult::Data(bytes) => Len::try_from(u16::try_from(bytes.len()).unwrap())
            .ok()
            .map(|len| Op::BufRead { offset: 0, len }),
        OpResult::Session(_) => Some(Op::SessionStart { protocol: 1 }),
        OpResult::PioStatus(_) => Some(Op::PioStatus {
            block: fw_protocol::Block::Pio0,
        }),
        OpResult::DmaStatus(list) => Some(Op::DmaStatus {
            channels: listed(list.len()),
        }),
        OpResult::Timeout { remaining } => Some(Op::Wait {
            channels: listed(remaining.len()),
            timeout: Micros::new(0),
        }),
        _ => None,
    }
}

proptest! {
    #![proptest_config(ProptestConfig { rng_seed: proptest::test_runner::RngSeed::Fixed(1), ..ProptestConfig::default() })]

    #[test]
    fn a_written_response_decodes_to_its_results(
        seq in any::<u16>(),
        seeds in prop::collection::vec(seed(), 0..=MAX_OPS),
    ) {
        let results: Vec<OpResult<'_>> = seeds.iter().map(result).collect();
        let request = Request { seq, ops: results.iter().map(|_| Op::StopAll).collect() };
        let mut buf = vec![0; 64 * 1024];
        let mut writer = ResponseWriter::new(&mut buf, &request);
        for result in &results {
            writer.answer(result);
        }
        let len = writer.finish();
        let response = decode_response(&buf[..len]).unwrap();
        prop_assert_eq!(response.seq, seq);
        prop_assert_eq!(response.results.as_slice(), results.as_slice());
    }

    #[test]
    fn every_result_fits_the_worst_case_of_an_op_that_may_get_it(seed in seed()) {
        let result = result(&seed);
        let op = op_for(&result).unwrap_or(Op::StopAll);
        let len = postcard::to_slice(&result, &mut [0; 8192]).unwrap().len();
        prop_assert!(len <= op.worst_case_response(), "{:?}: {} > {}", result, len, op.worst_case_response());
    }
}

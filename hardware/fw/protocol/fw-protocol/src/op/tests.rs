use super::*;
use crate::OpResult;
use crate::tests::{
    PIO_STATUS, channel_count, channel_status, encoded_len, every_op, failures, session,
};

/// The longest result `op` can get, encoded with the largest field values.
fn largest_result(op: &Op<'_>) -> usize {
    let failure = encoded_len(&OpResult::Aborted { source: u32::MAX });
    let own = match op {
        Op::SessionStart { .. } => encoded_len(&OpResult::Session(session())),
        Op::I2cRead { len, .. } | Op::I2cWriteRead { len, .. } | Op::BufRead { len, .. } => {
            encoded_len(&OpResult::Data(&std::vec![0xFF; usize::from(len.get())]))
        }
        Op::PioStatus { .. } => encoded_len(&OpResult::PioStatus(PIO_STATUS)),
        Op::DmaStatus { channels } => encoded_len(&OpResult::DmaStatus(
            channels.iter().map(channel_status).collect(),
        )),
        Op::Wait { channels, .. } => encoded_len(&OpResult::Timeout {
            remaining: channels.iter().map(channel_count).collect(),
        }),
        _ => failure,
    };
    own.max(failure)
}

#[test]
fn each_ops_worst_case_is_its_longest_result() {
    for op in every_op() {
        assert_eq!(op.worst_case_response(), largest_result(&op), "{op:?}");
    }
}

#[test]
fn a_read_of_one_byte_and_a_wait_of_no_channel_get_a_failure_at_worst() {
    let one = Len::MIN;
    assert_eq!(
        Op::BufRead {
            offset: 0,
            len: one
        }
        .worst_case_response(),
        FAILURE
    );
    let none = Channels::default();
    assert_eq!(
        Op::Wait {
            channels: none,
            timeout: Micros::new(0)
        }
        .worst_case_response(),
        FAILURE
    );
}

#[test]
fn a_dma_status_of_every_channel_lists_16_entries() {
    // The tag, the count, and 16 entries of 9 bytes each.
    assert_eq!(
        Op::DmaStatus {
            channels: Channels::from(u16::MAX)
        }
        .worst_case_response(),
        2 + 16 * 9
    );
}

#[test]
fn every_failure_fits_the_failure_bound_and_a_tag_is_one_byte() {
    for result in failures() {
        assert!(encoded_len(&result) <= FAILURE, "{result:?}");
    }
    assert_eq!(encoded_len(&OpResult::NoSuchChannel), TAG);
}

#[test]
fn a_varint_holds_7_bits_per_byte() {
    for (value, len) in [
        (0, 1),
        (0x7F, 1),
        (0x80, 2),
        (0x3FFF, 2),
        (0x4000, 3),
        (u16::MAX, 3),
    ] {
        assert_eq!(varint_len(value), len, "{value}");
        assert_eq!(encoded_len(&value), len, "{value}");
    }
}

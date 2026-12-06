//! What an op of a check must answer, and how a result that diverges is shown: for data, from its first byte that
//! differs.

use fw_protocol::{ChannelState, Channels, OpResult, Sm, SmState};

/// The bytes a divergence of data shows from its first differing byte.
const SHOWN: usize = 8;

/// The result an op must get.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Expect {
    /// Exactly this result.
    Is(OpResult<'static>),
    /// `Data` with exactly these bytes.
    Data(Vec<u8>),
    /// A `Wait`'s `Timeout` that lists exactly these channels, each with a nonzero remaining count.
    Timeout(Channels),
    /// A `PioStatus` in which the state machine `sm` is enabled, at the slot `pc` if one is given.
    Running {
        /// The state machine.
        sm: Sm,
        /// Its slot.
        pc: Option<u8>,
    },
    /// A `PioStatus` in which no state machine is enabled.
    Stopped,
    /// A `DmaStatus` that lists exactly these channels, each idle.
    Idle(Channels),
}

impl Expect {
    /// `Done`.
    pub(super) const DONE: Self = Self::Is(OpResult::Done);

    /// Whether `result` is what the op must get.
    pub(super) fn holds(&self, result: &OpResult<'_>) -> bool {
        match (self, result) {
            (Self::Is(expected), _) => expected == result,
            (Self::Data(expected), OpResult::Data(found)) => expected == found,
            (Self::Timeout(channels), OpResult::Timeout { remaining }) => {
                remaining.iter().map(|c| c.channel).collect::<Channels>() == *channels
                    && remaining.iter().all(|c| c.remaining > 0)
            }
            (Self::Running { sm, pc }, OpResult::PioStatus(status)) => status
                .sms
                .get(usize::from(sm.get()))
                .is_some_and(|s| s.state == SmState::Enabled && pc.is_none_or(|pc| pc == s.pc)),
            (Self::Stopped, OpResult::PioStatus(status)) => {
                status.sms.iter().all(|s| s.state == SmState::Disabled)
            }
            (Self::Idle(channels), OpResult::DmaStatus(status)) => {
                status.iter().map(|c| c.channel).collect::<Channels>() == *channels
                    && status.iter().all(|c| c.state == ChannelState::Idle)
            }
            _ => false,
        }
    }

    /// What the op must get and what it got, as shown in a divergence: data from its first differing byte, every
    /// other result whole.
    pub(super) fn divergence(&self, result: &OpResult<'_>) -> (String, String) {
        match (self, result) {
            (Self::Data(expected), OpResult::Data(found)) => {
                let at = expected
                    .iter()
                    .zip(found.iter())
                    .take_while(|(e, f)| e == f)
                    .count();
                (window(expected, at), window(found, at))
            }
            _ => (format!("{self:?}"), format!("{result:?}")),
        }
    }
}

/// `bytes` from the byte `at` on, with their length.
fn window(bytes: &[u8], at: usize) -> String {
    let shown: Vec<u8> = bytes.iter().skip(at).take(SHOWN).copied().collect();
    format!("{} bytes, from byte {at}: {shown:02x?}", bytes.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use fw_protocol::{ChannelCount, ChannelStatus, ErrorFlag, Exec, PioStatus, SmStatus};

    fn status(enabled: &[(u8, u8)]) -> OpResult<'static> {
        let mut sms = [SmStatus {
            pc: 0,
            state: SmState::Disabled,
            exec: Exec::Clear,
        }; 4];
        for &(sm, pc) in enabled {
            sms[usize::from(sm)] = SmStatus {
                pc,
                state: SmState::Enabled,
                exec: Exec::Clear,
            };
        }
        OpResult::PioStatus(PioStatus {
            flevel: 0,
            fdebug: 0,
            irq: 0,
            sms,
        })
    }

    #[test]
    fn an_exact_result_and_data_hold_only_for_themselves() {
        assert!(Expect::DONE.holds(&OpResult::Done));
        assert!(!Expect::DONE.holds(&OpResult::Busy));
        assert!(Expect::Data(vec![1, 2]).holds(&OpResult::Data(&[1, 2])));
        assert!(!Expect::Data(vec![1, 2]).holds(&OpResult::Data(&[1])));
        assert!(!Expect::Data(vec![1]).holds(&OpResult::Done));
    }

    /// The channels of `numbers`.
    fn channels(numbers: &[u8]) -> Channels {
        numbers
            .iter()
            .map(|&n| n.try_into().expect("channel n exists"))
            .collect()
    }

    #[test]
    fn a_timeout_holds_for_exactly_its_channels_each_with_a_count_left() {
        let left = |counts: &[(u8, u32)]| OpResult::Timeout {
            remaining: counts
                .iter()
                .map(|&(channel, remaining)| ChannelCount {
                    channel: channel.try_into().expect("channel n exists"),
                    remaining,
                })
                .collect(),
        };
        let expect = Expect::Timeout(channels(&[0, 2]));
        assert!(expect.holds(&left(&[(0, 3), (2, 1)])));
        assert!(!expect.holds(&left(&[(0, 3), (2, 0)])));
        assert!(!expect.holds(&left(&[(0, 3)])), "a channel missing");
        assert!(!expect.holds(&left(&[(0, 3), (1, 1), (2, 1)])), "one more");
        assert!(!expect.holds(&left(&[])), "an I2C timeout has no channels");
    }

    #[test]
    fn running_holds_for_an_enabled_state_machine_at_its_slot() {
        let running = |pc| Expect::Running { sm: Sm::MAX, pc };
        assert!(running(Some(31)).holds(&status(&[(3, 31)])));
        assert!(running(None).holds(&status(&[(3, 7)])));
        assert!(!running(Some(31)).holds(&status(&[(3, 7)])));
        assert!(!running(None).holds(&status(&[(0, 0)])));
    }

    #[test]
    fn stopped_and_idle_hold_when_nothing_runs() {
        assert!(Expect::Stopped.holds(&status(&[])));
        assert!(!Expect::Stopped.holds(&status(&[(1, 0)])));
        let channel = |(channel, state): (u8, ChannelState)| ChannelStatus {
            channel: channel.try_into().expect("channel n exists"),
            state,
            remaining: 0,
            read_error: ErrorFlag::Clear,
            write_error: ErrorFlag::Clear,
        };
        let dma = |states: &[(u8, ChannelState)]| {
            OpResult::DmaStatus(states.iter().map(|&s| channel(s)).collect())
        };
        let idle = Expect::Idle(channels(&[0, 1]));
        assert!(idle.holds(&dma(&[(0, ChannelState::Idle), (1, ChannelState::Idle)])));
        assert!(!idle.holds(&dma(&[(0, ChannelState::Idle), (1, ChannelState::Busy)])));
        assert!(!idle.holds(&dma(&[])), "no channels");
        assert!(
            !idle.holds(&dma(&[(0, ChannelState::Idle)])),
            "a channel missing"
        );
    }

    #[test]
    fn a_data_divergence_shows_both_from_the_first_differing_byte() {
        let expected: Vec<u8> = (0..20).collect();
        let mut found = expected.clone();
        found[10] = 0xFF;
        assert_eq!(
            Expect::Data(expected).divergence(&OpResult::Data(&found)),
            (
                "20 bytes, from byte 10: [0a, 0b, 0c, 0d, 0e, 0f, 10, 11]".to_owned(),
                "20 bytes, from byte 10: [ff, 0b, 0c, 0d, 0e, 0f, 10, 11]".to_owned()
            )
        );
        assert_eq!(
            Expect::Timeout(channels(&[0])).divergence(&OpResult::Done),
            ("Timeout(Channels(1))".to_owned(), "Done".to_owned())
        );
    }
}

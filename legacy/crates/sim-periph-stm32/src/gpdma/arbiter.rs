//! The arbiter: one grant per slot among the channels that offer an access
//! (GPDMA-080-arbitration-grant..GPDMA-083-low-priority-queues) [RM0456 r7 §17.4.11 pp.721-723].
//!
//! `PRIO` = 11 channels form the high-priority traffic class, granted first, round-robin among themselves. The
//! low-priority channels sit in weighted queues: a channel of priority p (00, 01, 10) is in queues 0..=p; a second
//! round-robin stage alternates between the queues that hold an offering channel, and the queue it picks grants
//! round-robin among its offering channels. A round-robin pointer moves only when its queue grants; every
//! pointer starts so that the lowest index wins first (`derived:` GPDMA-082-round-robin,
//! GPDMA-083-low-priority-queues).
//!
//! The channels are bit sets (bit x = channel x): a grant is a few mask operations, the offering channels
//! intersected with the priority classes ([`Priorities`], kept by the model where a `PRIO` changes) and a
//! round-robin pick by rotation and `trailing_zeros`.

use super::{Channel, port};
use serde::{Deserialize, Serialize};

/// The number of low-priority queues (`PRIO` 00, 01, 10).
const QUEUES: usize = 3;

/// The priority of the high-priority traffic class.
const HIGH: usize = 0b11;

/// The channels of each `PRIO` value, as bit sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Priorities {
    /// `by_prio[p]`: the channels with `PRIO` = p.
    by_prio: [u16; 4],
}

impl Priorities {
    /// Every channel at its reset value, `PRIO` = 00.
    pub(super) const fn new() -> Self {
        Self {
            by_prio: [u16::MAX, 0, 0, 0],
        }
    }

    /// Channel `x` has the priority `prio` (the 2-bit field value).
    pub(super) fn set(&mut self, x: Channel, prio: u32) {
        let bit = 1_u16 << x.number();
        for class in &mut self.by_prio {
            *class &= !bit;
        }
        self.by_prio[(prio & 0b11) as usize] |= bit;
    }

    /// The channels in low-priority queue `q`: the priorities `q` and above, except the high-priority class.
    fn queue(self, q: usize) -> u16 {
        self.by_prio[q..HIGH].iter().fold(0, |m, c| m | c)
    }
}

/// The round-robin state: the last channel (or queue) each stage granted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Arbiter {
    /// The last channel granted in the high-priority class.
    high: Option<u32>,
    /// The last channel granted by each low-priority queue.
    queues: [Option<u32>; QUEUES],
    /// The last queue the second stage picked.
    stage: Option<u32>,
}

impl Arbiter {
    /// Grants one of the channels in `offering` (bit x = channel x offers an access), `prios` being the channels'
    /// `PRIO`; `None` if no channel offers.
    pub(super) fn grant(&mut self, offering: u16, prios: Priorities) -> Option<Channel> {
        let high = offering & prios.by_prio[HIGH];
        if high != 0 {
            return Some(port(round_robin(high, &mut self.high)));
        }
        let queues: [u16; QUEUES] = std::array::from_fn(|q| offering & prios.queue(q));
        let holding = (0..QUEUES)
            .filter(|&q| queues[q] != 0)
            .fold(0_u16, |m, q| m | 1 << q);
        if holding == 0 {
            return None;
        }
        let q = round_robin(holding, &mut self.stage);
        Some(port(round_robin(queues[q], &mut self.queues[q])))
    }

    /// Makes the state after `k` grants while channel `x` alone offers (every one goes to `x`), from at most
    /// `2 · period − 1` grants (specs/architecture/dma-batch.md "State after k slots"): a high-priority channel
    /// moves only the class pointer (period 1); a channel of priority p < 11 is in the queues 0..=p, the second stage
    /// visits them in turn and each one's pointer becomes `x`, so after the first `p + 1` grants the state repeats with
    /// period `p + 1`.
    pub(super) fn grant_alone(&mut self, x: Channel, prios: Priorities, k: u64) {
        let period = prios.period(x);
        let grants = if k <= period {
            k
        } else {
            period + (k - period) % period
        };
        for _ in 0..grants {
            self.grant(1 << x.number(), prios);
        }
    }
}

impl Priorities {
    /// The period of the arbiter's state while channel `x` alone is granted: 1 in the high-priority class,
    /// otherwise the number of queues it is in, `PRIO + 1`.
    fn period(self, x: Channel) -> u64 {
        // A channel is in exactly one class (`set`), so the sum is the index of its class.
        let p: u64 = (1..=HIGH)
            .map(|p| p as u64 * u64::from(self.by_prio[p] >> x.number() & 1))
            .sum();
        if p == HIGH as u64 { 1 } else { p + 1 }
    }
}

/// The first index set in `mask` (not 0) after `last`, wrapping at 16, the lowest without a `last`; recorded as
/// the new `last`.
fn round_robin(mask: u16, last: &mut Option<u32>) -> usize {
    let start = last.map_or(0, |l| (l + 1) % 16);
    let index = (mask.rotate_right(start).trailing_zeros() + start) % 16;
    *last = Some(index);
    index as usize
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// Channel `x`.
    fn ch(x: usize) -> Channel {
        Channel::try_from(x).unwrap()
    }

    #[test]
    fn round_robin_wraps_after_the_last_grant() {
        let mut last = None;
        let grants: Vec<usize> = (0..4)
            .map(|_| round_robin(0b1001_0000_0000_0100, &mut last))
            .collect();
        assert_eq!(grants, [2, 12, 15, 2]);
    }

    #[test]
    fn nothing_offered_grants_nothing() {
        let mut arbiter = Arbiter::default();
        assert_eq!(arbiter.grant(0, Priorities::new()), None);
        assert_eq!(arbiter, Arbiter::default(), "no pointer moves");
    }

    #[test]
    fn a_priority_write_moves_the_channel_between_the_classes() {
        let mut prios = Priorities::new();
        assert_eq!(prios.by_prio, [u16::MAX, 0, 0, 0], "reset: all PRIO = 00");
        prios.set(ch(3), 0b11);
        prios.set(ch(5), 0b10);
        prios.set(ch(3), 0b01);
        assert_eq!(prios.by_prio, [!(1_u16 << 3 | 1 << 5), 1 << 3, 1 << 5, 0]);
        assert_eq!(
            [prios.queue(0), prios.queue(1), prios.queue(2)],
            [0xFFFF, 1 << 3 | 1 << 5, 1 << 5],
            "a channel of priority p is in the queues 0..=p"
        );
        prios.set(ch(4), 0b11);
        assert_eq!(
            prios.queue(0),
            !(1_u16 << 4),
            "the high class is in no queue"
        );
    }

    /// The old per-beat arbiter as plain loops over the 16 channels (`prio[x]` = channel x's `PRIO`), moving the
    /// pointers of `arbiter`.
    fn reference_grant(
        arbiter: &mut Arbiter,
        offering: [bool; 16],
        prio: [u32; 16],
    ) -> Option<usize> {
        let pick = |members: [bool; 16], last: &mut Option<u32>| {
            let start = last.map_or(0, |l| (l + 1) % 16);
            let x = (0..16)
                .map(|k| (start + k) % 16)
                .find(|&x| members[x as usize])?;
            *last = Some(x);
            Some(x as usize)
        };
        let class = |keep: &dyn Fn(u32) -> bool| -> [bool; 16] {
            std::array::from_fn(|x| offering[x] && keep(prio[x]))
        };
        let high = class(&|p| p == 3);
        if high.contains(&true) {
            return pick(high, &mut arbiter.high);
        }
        let queues: [[bool; 16]; 3] =
            std::array::from_fn(|q| class(&|p| p != 3 && p as usize >= q));
        let holding: [bool; 16] = std::array::from_fn(|q| q < 3 && queues[q].contains(&true));
        let q = pick(holding, &mut arbiter.stage)?;
        pick(queues[q], &mut arbiter.queues[q])
    }

    fn bits(offering: u16) -> [bool; 16] {
        std::array::from_fn(|x| offering >> x & 1 != 0)
    }

    /// A script by hand (channel 1 `PRIO` 3; 2 `PRIO` 2; 3 `PRIO` 1; 4 and 6 `PRIO` 0, so the queues hold
    /// {2, 3, 4, 6}, {2, 3} and {2}): the high channel first, round-robin within a class, the second stage
    /// visiting the queues 0, 1, 2, 0, nothing offered grants nothing, and a `PRIO` write moves a channel to the
    /// high class. The plain-loop arbiter grants the same and ends in the same state
    /// (GPDMA-080-arbitration-grant..GPDMA-083-low-priority-queues).
    #[test]
    fn both_arbiters_follow_the_scripted_grants() {
        let (mut fast, mut plain) = (Arbiter::default(), Arbiter::default());
        let (mut prios, mut prio) = (Priorities::new(), [0_u32; 16]);
        for (x, p) in [(1, 3), (2, 2), (3, 1)] {
            prios.set(ch(x), p);
            prio[x] = p;
        }
        let script = [
            (0b101_1110, Some(1)),
            (0b10, Some(1)),
            (0b101_1100, Some(2)),
            (0b101_1100, Some(2)),
            (0b101_1100, Some(2)),
            (0b101_1100, Some(3)),
            (0, None),
            (0b101_0000, Some(4)),
        ];
        for (offering, want) in script {
            assert_eq!(reference_grant(&mut plain, bits(offering), prio), want);
            assert_eq!(
                fast.grant(offering, prios).map(Channel::number),
                want,
                "offering {offering:#b}"
            );
            assert_eq!(fast, plain);
        }
        prios.set(ch(6), 3);
        prio[6] = 3;
        assert_eq!(reference_grant(&mut plain, bits(0b101_0000), prio), Some(6));
        assert_eq!(fast.grant(0b101_0000, prios).map(Channel::number), Some(6));
        assert_eq!(fast, plain);
    }

    /// dma-batch.md "State after k slots": the state after k grants to one channel alone, from at most `2 · period −
    /// 1` grants, equals the state after the k single grants, from every priority and from a state other channels left.
    #[test]
    fn grants_to_one_channel_alone_repeat_with_its_period() {
        let earlier: [&[u16]; 3] = [&[], &[1 << 2 | 1 << 9, 1 << 11, 1 << 4], &[0xFFFF; 5]];
        for (prio, before) in (0..4).flat_map(|p| earlier.map(|b| (p, b))) {
            let mut prios = Priorities::new();
            prios.set(ch(7), prio);
            prios.set(ch(2), 1);
            prios.set(ch(9), 2);
            prios.set(ch(11), 3);
            let mut start = Arbiter::default();
            for &offering in before {
                start.grant(offering, prios);
            }
            check_alone(start, prios, 7, 20);
        }
    }

    /// Channel `x` alone granted `k` times for every `k` up to `most`, one by one and by `grant_alone` from
    /// `start`: the same state.
    fn check_alone(start: Arbiter, prios: Priorities, x: usize, most: u64) {
        let mut single = start;
        for k in 0..=most {
            let mut alone = start;
            alone.grant_alone(ch(x), prios, k);
            assert_eq!(alone, single, "channel {x}, {k} grants");
            assert_eq!(single.grant(1 << x, prios).map(Channel::number), Some(x));
        }
    }

    proptest! {
        /// The bit-set arbiter grants the channel the plain-loop arbiter grants and leaves the same round-robin
        /// state, over random sequences of offers with priority writes in between
        /// (GPDMA-080-arbitration-grant..GPDMA-083-low-priority-queues).
        #[test]
        fn the_bit_set_arbiter_follows_the_plain_loop_arbiter(
            steps in prop::collection::vec(
                (any::<u16>(), any::<u16>(), 0_usize..16, 0_u32..4, any::<bool>()),
                1..120,
            ),
        ) {
            let (mut fast, mut plain) = (Arbiter::default(), Arbiter::default());
            let (mut prios, mut prio) = (Priorities::new(), [0_u32; 16]);
            for (a, b, x, p, write) in steps {
                if write {
                    prios.set(ch(x), p);
                    prio[x] = p;
                }
                // Both a dense and a sparse offer.
                let offering = if x % 2 == 0 { a } else { a & b };
                let want = reference_grant(&mut plain, bits(offering), prio);
                prop_assert_eq!(fast.grant(offering, prios).map(Channel::number), want);
                prop_assert_eq!(fast, plain);
            }
        }
    }
}

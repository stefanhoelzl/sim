//! Instants the way the machine runs them (instants.md).
//!
//! Two models wired to each other (a stream both ways, a level both ways) show that a model's reaction lands at the
//! other one instant later, that stream items are never merged, and that a level shows no zero-duration glitch: only
//! its net change per instant reaches the other model. Each input is root-sampled, so each hop takes 1 ps (`k = 1`).

use sim_machine::Harness;
use sim_periph::describe::{InputHandle, OutputHandle};
use sim_periph::model::Stream;
use sim_periph::{Instant, SimDuration};

use node::Node;

/// Keeps every value it receives on `rx` or from the test on `host`, and forwards it on `tx` decremented while
/// positive; an odd value raises `level`, an even one lowers it. Sends every value it receives on `received`, and the
/// level of every change of `level_in` on `seen`.
#[sim_regs_macro::model]
pub mod node {
    use sim_periph::model::Stream;
    use sim_periph::{Level, Sampled, State};

    /// The node's description.
    pub struct Node {}

    struct Model {
        pub rx: Sampled<Stream<u16>>,
        pub host: Sampled<Stream<u16>>,
        pub level_in: Sampled<Level>,
        pub tx: Stream<u16>,
        pub received: Stream<u16>,
        pub seen: Stream<bool>,
        high: State<bool>,
    }

    impl Model {
        #[on(rx)]
        fn rx(&mut self, items: &[u16]) {
            self.take(items);
        }

        #[on(host)]
        fn host(&mut self, items: &[u16]) {
            self.take(items);
        }

        #[on(level_in)]
        fn level_in(&mut self) {
            self.seen.push(self.level_in.is_high());
        }

        /// Odd: high.
        #[must_use]
        pub fn level(&self) -> Level {
            Level::from(*self.high)
        }
    }

    impl Model {
        fn take(&mut self, items: &[u16]) {
            for &v in items {
                self.received.push(v);
                *self.high = v % 2 == 1;
                if v > 0 {
                    self.tx.push(v - 1);
                }
            }
        }
    }
}

/// Two nodes, each one's `tx` wired to the other's `rx` and its `level` to the other's `level_in`: the test's input
/// of node 0, and what each node received and saw.
struct Pair {
    h: Harness,
    host: InputHandle<Node, Stream<u16>>,
    received: [OutputHandle<Node, Stream<u16>>; 2],
    seen: [OutputHandle<Node, Stream<bool>>; 2],
}

fn pair() -> Pair {
    let nodes = [Node::default(), Node::default()];
    nodes[0].tx().to(nodes[1].rx());
    nodes[1].tx().to(nodes[0].rx());
    nodes[0].level().to(nodes[1].level_in());
    nodes[1].level().to(nodes[0].level_in());
    let host = nodes[0].host();
    let received = [nodes[0].received(), nodes[1].received()];
    let seen = [nodes[0].seen(), nodes[1].seen()];
    let [n0, n1] = nodes;
    let h = Harness::default()
        .join(n0)
        .join(n1)
        .build()
        .expect("the harness builds");
    Pair {
        h,
        host,
        received,
        seen,
    }
}

fn ps(n: u64) -> Instant {
    Instant::from_ps(n)
}

/// The values of a history, without their instants.
fn values<T: Clone>(history: &[(Instant, T)]) -> Vec<T> {
    history.iter().map(|(_, v)| v.clone()).collect()
}

#[test]
fn every_hop_delivers_what_the_previous_one_produced_an_instant_later() {
    let Pair {
        mut h,
        host,
        received,
        ..
    } = pair();
    h.push(&host, 4);
    h.advance(SimDuration::from_ps(10));
    assert_eq!(
        (h.history(&received[0]), h.history(&received[1])),
        (
            vec![(ps(1), 4), (ps(3), 2), (ps(5), 0)],
            vec![(ps(2), 3), (ps(4), 1)]
        ),
        "3, 2, 1, 0: one hop each, 1 ps apart"
    );
}

#[test]
fn items_are_never_merged() {
    let Pair {
        mut h,
        host,
        received,
        ..
    } = pair();
    h.same_instant(|i| {
        for _ in 0..3 {
            i.push(&host, 1);
        }
    });
    h.advance(SimDuration::from_ps(10));
    assert_eq!(
        h.history(&received[1]),
        [(ps(2), 0), (ps(2), 0), (ps(2), 0)],
        "three items in one instant"
    );
}

#[test]
fn levels_show_no_zero_duration_glitch() {
    let Pair {
        mut h,
        host,
        received,
        seen,
    } = pair();
    h.same_instant(|i| {
        i.push(&host, 1);
        i.push(&host, 0);
    });
    h.advance(SimDuration::from_ps(10));
    assert_eq!(values(&h.history(&received[1])), [0]);
    assert_eq!(
        h.history(&seen[1]),
        [],
        "node 0 was high only inside the instant"
    );
    h.push(&host, 3);
    h.advance(SimDuration::from_ps(10));
    assert_eq!(values(&h.history(&received[1])), [0, 2, 0], "2, 1, 0");
    assert_eq!(
        values(&h.history(&seen[1])),
        [true],
        "node 0 high from 3 to 1: one change"
    );
    assert_eq!(h.history(&seen[0]), [], "node 1 never high");
}

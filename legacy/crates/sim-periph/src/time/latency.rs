//! Latency: when an access completes after it reaches a step, as a chain of (clock, edges).
//!
//! ```text
//!  step's instant t ──► link 1: n1-th edge of clock 1 after t ──► link 2: n2-th edge of clock 2 after that ──► ..
//! ```
//!
//! A latency is up to four links, `Copy`, without an allocation. A link counts the edges of an anchored clock, or
//! the steps of an anchored counter, which steps once per edge of its clock, so its count runs on where its value
//! wraps. A reply counts the chain from the instant of the step that answers ([`crate::model::Reply::after`]).

use sim_types::Instant;

use super::{Anchored, Clock, Counter};
use sealed::Link;

/// The most links a chain holds: a latency is data a reply carries, without an allocation.
const LINKS: usize = 4;

/// What a latency counts the edges of: an anchored [`Clock`], or an anchored [`Counter`], whose steps it counts.
pub trait Counting: sealed::Sealed {}

mod sealed {
    use super::super::clock::EdgeGrid;
    use super::{Anchored, Clock, Counter};

    /// One link of a chain: `n` edges of a clock's edges after its anchor, not the whole clock.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub struct Link {
        pub(super) edges: EdgeGrid,
        pub(super) n: u32,
    }

    /// The link of `n` edges of the counted clock.
    pub trait Sealed {
        fn link(&self, n: u32) -> Link;
    }

    impl Sealed for Anchored<Clock> {
        fn link(&self, n: u32) -> Link {
            Link {
                edges: self.0.edges_after_anchor(),
                n,
            }
        }
    }

    /// A counter steps once per edge of its clock: the `n`-th step is that clock's `n`-th edge.
    impl Sealed for Anchored<Counter> {
        fn link(&self, n: u32) -> Link {
            Link {
                edges: self.steps(),
                n,
            }
        }
    }
}

impl Counting for Anchored<Clock> {}
impl Counting for Anchored<Counter> {}

impl Link {
    /// The `n`-th edge of the clock after `t` (`t` itself for no edge); `None` if it never comes (a stopped clock).
    fn end(&self, t: Instant) -> Option<Instant> {
        self.edges.nth_after(t, u64::from(self.n))
    }
}

/// When an access completes after it reaches a step: a chain of (clock, edges), each link starting where the one
/// before ended.
///
/// A latency is the access's whole time from the step it starts at. The accesses of one instruction run one after
/// another, each starting when the previous one completed, and the instruction completes at the later of its own
/// cycles and its last access's completion, so a latency that a zero-wait access already fits in costs nothing.
///
/// ```
/// use sim_periph::BusError;
/// use sim_periph::model::Reply;
/// use sim_periph::time::{check, Clock, Latency};
///
/// let mhz = check::anchor(Clock::root().divide(1_000_000)); // an edge every microsecond
/// let twice = Latency::edges(&mhz, 1).then(Latency::edges(&mhz, 1));
/// let reply: Reply<u32, BusError> = Reply::ok(5).after(Latency::edges(&mhz, 2));
/// assert_eq!(reply, Reply::ok(5).after(twice), "two edges, one after the other");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Latency {
    /// The links in order, the set ones first.
    links: [Option<Link>; LINKS],
}

impl Latency {
    /// The `n`-th edge of `clock` after the access reaches the step. The clock is a `Clock` or a `Counter`.
    ///
    /// `n = 0` is no latency: the access completes as without `.after`.
    pub fn edges<C: Counting>(clock: &C, n: u32) -> Self {
        let mut links = [None; LINKS];
        links[0] = Some(clock.link(n));
        Self { links }
    }

    /// `a.then(b)`: `b` starts where `a` ends.
    ///
    /// # Panics
    /// If the chain would hold more than four links (`latency-links`).
    #[must_use]
    pub fn then(mut self, b: Self) -> Self {
        let mut free = self.links.iter_mut().filter(|link| link.is_none());
        for link in b.links.into_iter().flatten() {
            #[expect(
                clippy::expect_used,
                reason = "invariant-not-enforced: latency-links (a chain holds at most four links)"
            )]
            let slot = free.next().expect("a latency of at most four links");
            *slot = Some(link);
        }
        self
    }

    /// Whether the chain counts no edge: no latency.
    pub(crate) fn is_none(&self) -> bool {
        self.links.iter().flatten().all(|link| link.n == 0)
    }

    /// The instant the chain ends when it starts at `t`; `None` if a link's clock never reaches its edge.
    #[must_use]
    pub(crate) fn complete_from(&self, t: Instant) -> Option<Instant> {
        self.links
            .iter()
            .flatten()
            .try_fold(t, |t, link| link.end(t))
    }
}

#[cfg(test)]
#[path = "latency_tests.rs"]
mod tests;

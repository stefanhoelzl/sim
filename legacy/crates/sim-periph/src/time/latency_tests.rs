use super::*;
use crate::time::ClockEnable;
use crate::time::check::{anchor, continued};

const fn ps(v: u64) -> Instant {
    Instant::from_ps(v)
}

/// The edges a latency counts are those of the clock as anchored: root / 10 to root / 20 at 25 ps keeps the count
/// and puts the next edge at 40 ps, then every 20 ps (`check::continued`'s example); an edge at the start doesn't
/// count.
#[test]
fn edge_arithmetic_across_a_reanchor() {
    let fast = anchor(Clock::root().divide(10));
    let slow = continued(&fast, Clock::root().divide(20), ps(25));
    assert_eq!(
        Latency::edges(&slow, 3).complete_from(ps(30)),
        Some(ps(80)),
        "40, 60, 80"
    );
    assert_eq!(
        Latency::edges(&fast, 3).complete_from(ps(30)),
        Some(ps(60)),
        "the form before: 40, 50, 60"
    );
    assert_eq!(
        Latency::edges(&slow, 3).complete_from(ps(40)),
        Some(ps(100)),
        "the edge at the start is not after it"
    );
}

/// A counter link counts the counter's steps, one per edge of its clock, on through its wrap: from 2 at 25 ps,
/// three steps of a counter that wraps after 3 end at 50 ps (3, 0, 1), where no value 2 + 3 comes.
#[test]
fn a_counter_link_across_a_wrap() {
    let counter = anchor(Counter::on(Clock::root().divide(10)).wrap(3));
    assert_eq!(
        Latency::edges(&counter, 3).complete_from(ps(25)),
        Some(ps(50))
    );
}

/// Each link starts where the one before ended: two edges of root / 10 from 5 ps end at 20 ps, then three edges of
/// root / 7 after 20 ps end at 35 ps (21, 28, 35).
#[test]
fn then_chains() {
    let (tens, sevens) = (
        anchor(Clock::root().divide(10)),
        anchor(Clock::root().divide(7)),
    );
    let chain = Latency::edges(&tens, 2).then(Latency::edges(&sevens, 3));
    assert_eq!(chain.complete_from(ps(5)), Some(ps(35)));
    let both = Latency::edges(&sevens, 1).then(chain);
    assert_eq!(
        both.complete_from(ps(15)),
        Some(ps(56)),
        "a chain appended whole: 21; then 30, 40; then 42, 49, 56"
    );
}

/// `n = 0` is no latency, and so is a chain whose links are all zero; one edge anywhere in it is one.
#[test]
fn zero_edges_are_no_latency() {
    let tens = anchor(Clock::root().divide(10));
    let (zero, one) = (Latency::edges(&tens, 0), Latency::edges(&tens, 1));
    assert!(zero.is_none());
    assert!(zero.then(zero).is_none(), "all links zero");
    assert!(!one.is_none());
    let mixed = zero.then(one);
    assert!(!mixed.is_none());
    assert_eq!(
        mixed.complete_from(ps(5)),
        Some(ps(10)),
        "the zero link ends where it starts"
    );
}

/// A link on a clock that never reaches its edge never ends, nor does the chain.
#[test]
fn a_latency_on_a_stopped_clock_never_completes() {
    let stopped = anchor(Clock::root().gate(ClockEnable::Disabled).divide(10));
    assert_eq!(Latency::edges(&stopped, 1).complete_from(ps(5)), None);
}

/// An edge past the end of time never comes: the root clock's edges after its last instant.
#[test]
fn an_edge_past_the_end_of_time_never_comes() {
    let root = anchor(Clock::root());
    assert_eq!(Latency::edges(&root, 2).complete_from(ps(u64::MAX)), None);
}

/// A chain holds four links; a fifth is the named exception `latency-links`.
#[test]
#[should_panic(expected = "a latency of at most four links")]
fn a_fifth_link_panics() {
    let tens = anchor(Clock::root().divide(10));
    let one = Latency::edges(&tens, 1);
    let four = one.then(one).then(one).then(one);
    assert_eq!(four.complete_from(ps(0)), Some(ps(40)), "four links");
    let _ = four.then(one);
}

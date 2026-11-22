//! The CPU clock's edges (timelines.md "One source per clock"): for random anchored clocks (re-anchored,
//! restarted, and gated off) and an edge `k` below, at, and above the anchor's count, the edge grid the processor
//! clock's cycle times are made from (`edge_grid`) and the anchored clock's own `edge_instant` agree.

use proptest::prelude::*;
use sim_periph::time::check::{anchor, continued, restart};
use sim_periph::time::{Anchored, Clock, ClockEnable, Timeline};
use sim_types::{Instant, Ticks};

fn ps(v: u64) -> Instant {
    Instant::from_ps(v)
}

/// A clock form: a ratio of the root behind a divide, so no period falls below 1 ps; gated off unless `on`.
fn form(n: u32, m: u32, d: u32, on: bool) -> Clock {
    Clock::root()
        .divide(d)
        .ratio(n.into(), m.into())
        .gate(ClockEnable::from(on))
}

/// An anchored clock of `forms`, each a continuation or a restart at its instant.
fn clocks() -> impl Strategy<Value = Anchored<Clock>> {
    let forms = prop::collection::vec(
        (
            (1u32..5, 1u32..5, 2u32..40, prop::bool::weighted(0.8)),
            1u64..900,
            any::<bool>(),
        ),
        0..5,
    );
    ((1u32..5, 1u32..5, 2u32..40), forms).prop_map(|((n, m, d), steps)| {
        let mut c = anchor(form(n, m, d, true));
        let mut t = 0;
        for ((n, m, d, on), dt, again) in steps {
            t += dt;
            c = if again {
                restart(&c, ps(t))
            } else {
                continued(&c, form(n, m, d, on), ps(t))
            };
        }
        c
    })
}

proptest! {
    #![proptest_config(ProptestConfig {
        rng_seed: proptest::test_runner::RngSeed::Fixed(5),
        ..ProptestConfig::default()
    })]

    #[test]
    fn edge_grids_and_edge_instants_agree(clock in clocks(), below in 0u64..3, above in 0u64..200, n in 0u64..64) {
        let count = clock.value_at(Instant::ZERO);
        for k in [count.saturating_sub(below), count, count + above] {
            if let Some((exact, (period, den))) = clock.edge_grid(Ticks::new(k)) {
                for j in 0..n {
                    let num = exact + u128::from(j) * u128::from(period.get());
                    let ps = u64::try_from(num.div_ceil(u128::from(den.get()))).unwrap_or(u64::MAX);
                    let at = clock.edge_instant(k + j).ok();
                    prop_assert_eq!(Some(Instant::from_ps(ps)), at, "the grid's edge {}", k + j);
                }
            }
        }
    }
}

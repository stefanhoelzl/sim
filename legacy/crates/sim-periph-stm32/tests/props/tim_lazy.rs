//! TIM's timelines against settling every cycle (timelines.md "Concepts", "Anchors and continuation",
//! TIM-022-cen-start-instant..TIM-050-overflow-uev): over random prescaler, auto-reload (with and without preload),
//! `CNT`, `UDIS` and a mid-run write of `PSC` and `ARR`, a timer read only at a few instants shows at those instants
//! what a timer read after every kernel cycle shows (`CNT`, `SR`), and both raise the interrupt line at the same
//! instants. The runs use TIM's L3 fixture (`tests/tim/fixture.rs`).

use crate::regs::{ARR, CNT, CR1, DIER, PSC, SR};
use crate::tim_fixture::{Fx, t};
use proptest::prelude::*;

#[derive(Clone, Debug)]
struct Config {
    psc: u32,
    arr: u32,
    cnt: u32,
    arpe: bool,
    udis: bool,
    uie: bool,
    /// A write of (`PSC`, `ARR`) at this cycle after the start.
    later: Option<(u64, u32, u32)>,
    cycles: u64,
    checks: Vec<u64>,
}

fn config() -> impl Strategy<Value = Config> {
    (
        (
            0_u32..4,
            0_u32..12,
            prop_oneof![0_u32..14, Just(u32::MAX - 2)],
        ),
        (any::<bool>(), prop::bool::weighted(0.25), any::<bool>()),
        prop::option::of((1_u64..40, 0_u32..4, 0_u32..12)),
        (30_u64..120, prop::collection::vec(1_u64..120, 1..5)),
    )
        .prop_map(
            |((psc, arr, cnt), (arpe, udis, uie), later, (cycles, checks))| Config {
                psc,
                arr,
                cnt,
                arpe,
                udis,
                uie,
                later,
                cycles,
                checks,
            },
        )
}

/// Runs the configuration, reading `CNT` and `SR` after every cycle or only after the cycles of `checks`: what
/// was read as (cycle, `CNT`, `SR`), then the changes of the interrupt line.
fn run(cfg: &Config, every_cycle: bool) -> (Vec<(u64, u32, u32)>, Vec<String>) {
    let mut fx = Fx::new("TIM timelines against reads every cycle");
    fx.w(PSC, cfg.psc);
    fx.w(ARR, cfg.arr);
    fx.w(CNT, cfg.cnt);
    fx.at(1);
    fx.w(DIER, u32::from(cfg.uie));
    let cr1 = 1 | u32::from(cfg.arpe) << 7 | u32::from(cfg.udis) << 1;
    fx.w(CR1, cr1);
    let mut seen = Vec::new();
    for cycle in 1..=cfg.cycles {
        fx.at_time(t(cycle + 1));
        if let Some((at, psc, arr)) = cfg.later
            && at == cycle
        {
            fx.w(PSC, psc);
            fx.w(ARR, arr);
        }
        if every_cycle || cfg.checks.contains(&cycle) {
            let cnt = fx.r(CNT);
            seen.push((cycle, cnt, fx.r(SR)));
        }
    }
    let irq = fx
        .irq()
        .iter()
        .map(|(at, level)| format!("{at:?} {level:?}"))
        .collect();
    (seen, irq)
}

proptest! {
    #[test]
    fn reading_at_a_few_instants_shows_what_reading_every_cycle_shows(cfg in config()) {
        let (lazy, lazy_irq) = run(&cfg, false);
        let (eager, eager_irq) = run(&cfg, true);
        for seen in &lazy {
            prop_assert!(eager.contains(seen), "read {:?}", seen);
        }
        prop_assert_eq!(lazy_irq, eager_irq);
    }
}

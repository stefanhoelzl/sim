//! The supply on a harness: its start and its `enable` input, root-sampled with `k = 1`.
use super::Supply;
use sim_machine::Harness;
use sim_periph::{Instant, Level, Power, SimDuration};

const PS: SimDuration = SimDuration::from_ps(1);

#[test]
fn a_supply_starts_as_built_and_follows_its_enable_input_one_root_edge_later() {
    let supply = Supply::builder().initial(Power::On).build();
    let (enable, power) = (supply.enable(), supply.power());
    let mut h = Harness::default()
        .join(supply)
        .build()
        .expect("the harness builds");
    assert_eq!(h.output(&power), Power::On, "as built");
    h.advance(SimDuration::from_ps(10));
    h.drive(&enable, Level::High);
    h.advance(PS);
    assert_eq!(h.output(&power), Power::On);
    h.drive(&enable, Level::Low);
    assert_eq!(h.output(&power), Power::On, "sampled at the next root edge");
    h.advance(PS);
    assert_eq!(h.output(&power), Power::Off);
    h.drive(&enable, Level::High);
    h.advance(PS);
    assert_eq!(
        h.history(&power),
        [
            (Instant::from_ps(12), Power::Off),
            (Instant::from_ps(13), Power::On)
        ],
        "the changes after the build"
    );
}

#[test]
fn an_unconnected_supply_built_off_stays_off() {
    let supply = Supply::builder().initial(Power::Off).build();
    let power = supply.power();
    let mut h = Harness::default()
        .join(supply)
        .build()
        .expect("the harness builds");
    h.advance(SimDuration::from_ps(100));
    assert_eq!(h.output(&power), Power::Off);
    assert_eq!(h.history(&power), [], "no change");
}

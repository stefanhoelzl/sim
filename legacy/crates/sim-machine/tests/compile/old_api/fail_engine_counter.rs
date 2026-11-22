// The engine's counters are `Component::Counter` keys of the one aggregate.
fn main() {
    let mut profile = sim_profile::Profile::default();
    profile.add_engine_counter("translations", 1);
}

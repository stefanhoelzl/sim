//! The bench machine's `TargetId::holding` (specs/planned/connections/page-table.md, "Tests that decide done"): at every
//! access of `sim_test_support::routes::accesses` over its windows, the target whose window holds the access's first
//! byte, as a linear scan of the windows finds it.

use sim::memory::{Chip, TargetId};
use sim_model_bench::BenchMachine;
use sim_test_support::routes::{accesses, expected};

#[test]
fn each_access_s_first_byte_is_held_by_the_window_a_scan_finds() {
    let windows: Vec<(u32, u32)> = BenchMachine::TARGETS
        .iter()
        .map(|t| (t.base, t.shape.size()))
        .collect();
    for (addr, _) in accesses(&windows) {
        let holding = expected(&windows, addr, 1).map(|(index, _)| index);
        assert_eq!(
            TargetId::holding::<BenchMachine>(addr).map(usize::from),
            holding,
            "{addr:#x}"
        );
    }
}

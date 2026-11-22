//! The FPB registers on the core bench: identification, the breakpoints, the configured comparator
//! count, resets.

use sim_periph::{Cpu, Power, Reset};

use crate::core::cortex_m::tests::{Bench, System, bench};
use crate::{CortexMConfig, CortexMSpec};

/// No breakpoint address.
const NONE: [u32; 0] = [];

/// The core's breakpoint addresses now.
fn breakpoints(sys: &System) -> Vec<u32> {
    sys.core().breakpoints().collect()
}

#[test]
fn identification_and_reset_values() {
    let mut sys = bench(CortexMSpec::CORTEX_M33);
    assert_eq!(
        sys.load(0xE000_2000),
        0x1000_0080,
        "8 comparators, disabled"
    );
    assert_eq!(sys.load(0xE000_2FBC), 0x4770_1A03);
    assert_eq!((sys.load(0xE000_2004), sys.load(0xE000_2FCC)), (0, 0));
    sys.store(0xE000_2004, u32::MAX);
    assert_eq!(sys.load(0xE000_2004), 0, "FP_REMAP RAZ/WI");
    sys.store(0xE000_2000, 0xFFFF_FFFC);
    assert_eq!(
        sys.load(0xE000_2000),
        0x1000_0080,
        "ID fields are read-only"
    );
}

#[test]
fn enabled_comparators_are_breakpoints() {
    let mut sys = bench(CortexMSpec::CORTEX_M33);
    sys.store(0xE000_2008, 0x0800_0101);
    sys.store(0xE000_200C, 0x0800_0200);
    sys.store(0xE000_2024, 0x0800_0301);
    assert_eq!(breakpoints(&sys), NONE, "ENABLE clear");
    sys.store(0xE000_2000, 1);
    assert_eq!(sys.load(0xE000_2000) & 1, 0, "no KEY: ignored");
    assert_eq!(breakpoints(&sys), NONE, "nothing changed");
    sys.store(0xE000_2000, 0b11);
    assert_eq!(sys.load(0xE000_2000), 0x1000_0081, "KEY reads 0");
    assert_eq!(breakpoints(&sys), [0x0800_0100, 0x0800_0300]);
    sys.store(0xE000_200C, 0x0800_0200);
    assert_eq!(
        breakpoints(&sys),
        [0x0800_0100, 0x0800_0300],
        "no change, the same addresses"
    );
    sys.store(0xE000_2024, 0);
    assert_eq!(breakpoints(&sys), [0x0800_0100]);
}

#[test]
fn comparators_beyond_the_configured_count_are_raz_wi() {
    let config = CortexMConfig {
        fpb_comparators: 4,
        ..CortexMSpec::CORTEX_M33.config()
    };
    let mut sys = bench(CortexMSpec::new(config).unwrap());
    assert_eq!(sys.load(0xE000_2000), 0x1000_0040, "NUM_CODE 4");
    sys.store(0xE000_2000, 0b11);
    sys.store(0xE000_2014, 0x0800_0401);
    sys.store(0xE000_2018, 0x0800_0501);
    assert_eq!(
        (sys.load(0xE000_2014), sys.load(0xE000_2018)),
        (0x0800_0401, 0)
    );
    assert_eq!(breakpoints(&sys), [0x0800_0400]);
}

#[test]
fn breakpoints_survive_until_power_off() {
    let mut sys = bench(CortexMSpec::CORTEX_M33);
    sys.store(0xE000_2008, 0x0800_0101);
    sys.store(0xE000_2000, 0b11);
    sys.set_reset(Reset::Asserted);
    sys.set_reset(Reset::Released);
    assert_eq!(breakpoints(&sys), [0x0800_0100], "kept");
    assert_eq!(sys.load(0xE000_2008), 0x0800_0101);
    sys.set_power(Power::Off);
    sys.set_power(Power::On);
    assert_eq!(breakpoints(&sys), NONE, "cleared");
    assert_eq!(sys.load(0xE000_2000), 0x1000_0080);
}

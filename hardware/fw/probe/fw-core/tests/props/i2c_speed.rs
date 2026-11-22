//! The bridge's I2C speed check against the whole check of embassy-rp 0.10.0's I2C driver (`i2c.rs` lines 411 to
//! 462, the SDA hold count included) at the module's `clk_peri` of 144 MHz: `I2cConfig` refuses exactly the speeds
//! the driver refuses.

use fw_core::bridge::I2cSpeed;
use fw_core::clocks::PERI_CLOCK;
use fw_protocol::Hz;
use proptest::prelude::*;

/// Whether `set_config_inner` accepts `speed` at `clk`, transcribed with every check.
fn driver_accepts(clk: u32, speed: u32) -> bool {
    if speed > 1_000_000 {
        return false;
    }
    let period = (clk + speed / 2) / speed;
    let lcnt = period * 3 / 5;
    let hcnt = period - lcnt;
    if hcnt > 0xffff || lcnt > 0xffff || hcnt < 8 || lcnt < 8 {
        return false;
    }
    let hold = if speed < 1_000_000 {
        clk * 3 / 10_000_000 + 1
    } else if clk <= 32_000_000 {
        return false;
    } else {
        clk * 3 / 25_000_000 + 1
    };
    hold <= lcnt - 2
}

proptest! {
    #![proptest_config(ProptestConfig { rng_seed: proptest::test_runner::RngSeed::Fixed(1), cases: 4096, ..ProptestConfig::default() })]

    #[test]
    fn the_speed_check_accepts_exactly_what_the_driver_accepts(speed in 1..2_000_000_u32) {
        let ours = I2cSpeed::try_from(Hz::new(speed)).is_ok();
        prop_assert_eq!(ours, driver_accepts(PERI_CLOCK.get(), speed));
    }
}

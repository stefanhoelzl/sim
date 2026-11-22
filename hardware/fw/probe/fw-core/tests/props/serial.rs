//! The serial number over every chip ID (README "USB device"): the chip ID as 16 uppercase hex digits, most
//! significant first, without a prefix, which is what Rust's `{:016X}` writes.

use fw_core::usb_identity::SerialNumber;
use proptest::prelude::*;

proptest! {
    #![proptest_config(ProptestConfig { rng_seed: proptest::test_runner::RngSeed::Fixed(1), ..ProptestConfig::default() })]

    #[test]
    fn the_serial_number_is_the_chip_id_in_16_uppercase_hex_digits(chip_id in any::<u64>()) {
        let serial = SerialNumber::from_chip_id_read::<()>(Ok(chip_id)).unwrap();
        prop_assert_eq!(serial.as_str(), format!("{chip_id:016X}"));
    }
}

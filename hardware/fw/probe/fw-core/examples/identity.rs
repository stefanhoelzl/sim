//! Prints the firmware's USB identity and build ID as JSON, for the hardware test's descriptor check (README "The
//! hardware test"): `cargo run --example identity -p fw-core`, on the host.

#![forbid(unsafe_code)]

fn main() {
    println!("{}", fw_core::usb_identity::Json);
}

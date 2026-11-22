// GPIO 47, the last of the RP2350B, is a named pin.
use fw_protocol::Pin;

const LAST: Pin = Pin::new::<47>();

fn main() {
    assert_eq!(LAST.get(), 47);
}

// The RP2350B has no GPIO 48.
use fw_protocol::Pin;

fn main() {
    let _ = Pin::new::<48>();
}

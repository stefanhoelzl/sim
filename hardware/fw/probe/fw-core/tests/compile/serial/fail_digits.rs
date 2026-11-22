// No code outside fw-core writes the digits of a SerialNumber.
use fw_core::usb_identity::SerialNumber;

fn main() {
    let _ = SerialNumber([0xFF; 16]);
}

// A SerialNumber comes from a chip ID read.
use fw_core::usb_identity::SerialNumber;

fn main() {
    let _ = SerialNumber::from_chip_id_read::<()>(Ok(0x5552_DF8E_1B66_22B6)).map(|serial| serial.as_str().len());
}

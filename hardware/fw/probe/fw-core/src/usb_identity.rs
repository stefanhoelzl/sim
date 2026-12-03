//! The USB identity of the firmware (README "USB device"): the device's IDs, strings, and serial number.
//!
//! It also holds the device's power request, its two interfaces, the reset interface with its requests and the
//! bridge interface, and the build ID. `fw` builds the descriptors from these values, with [`Interfaces::create`] and
//! [`BridgeEndpoints::create`] for the order of the interfaces and endpoints; [`Json`] renders them with the same two
//! calls for the hardware test's descriptor check.

mod json;

use fw_protocol::BuildId;
use fw_protocol::usb::{self, InterfaceId};

pub use fw_protocol::usb::{PID, VID};
pub use json::Json;

/// The manufacturer string.
pub const MANUFACTURER: &str = "sim";

/// The product string.
pub const PRODUCT: &str = "fw bridge";

/// The digits of a serial number: two per byte of the chip ID.
const SERIAL_DIGITS: usize = 16;

/// The serial number string: the 64-bit chip ID as 16 uppercase hex digits, most significant first, without a prefix.
///
/// The boot ROM's serial number is the uppercase hex string of the chip ID (RP2350 Datasheet release 8 §5.7.2,
/// p. 376). picotool stores the serial number of the device it restarts into the boot ROM and then accepts only a boot
/// ROM with exactly that string (picotool 2.3.1, `main.cpp` lines 10369 to 10379, `picoboot_connection.c` lines 211
/// to 217), so the firmware's equals the boot ROM's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SerialNumber([u8; SERIAL_DIGITS]);

impl SerialNumber {
    /// The serial number of the chip ID that `read` returns from OTP, or `None` if the read fails.
    ///
    /// A device without a serial number still works; only picotool can't follow it into the boot ROM (README "USB
    /// device").
    #[must_use]
    pub fn from_chip_id_read<E>(read: Result<u64, E>) -> Option<Self> {
        read.ok().map(Self::from_chip_id)
    }

    /// The serial number of the chip ID `chip_id`.
    #[must_use]
    fn from_chip_id(chip_id: u64) -> Self {
        let mut digits = [0; SERIAL_DIGITS];
        let (pairs, _) = digits.as_chunks_mut::<2>();
        for (pair, byte) in pairs.iter_mut().zip(chip_id.to_be_bytes()) {
            *pair = hex_digits(byte);
        }
        Self(digits)
    }

    /// The string.
    ///
    /// # Panics
    ///
    /// Never: only `from_chip_id` writes the digits, and they're all ASCII (README, `fw-serial-ascii`).
    #[must_use]
    pub fn as_str(&self) -> &str {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: fw-serial-ascii (only from_chip_id writes the digits, all ASCII)"
        )]
        let digits = core::str::from_utf8(&self.0).expect("the digits are ASCII");
        digits
    }
}

/// The two uppercase hex digits of `byte`, the high nibble's first.
fn hex_digits(byte: u8) -> [u8; 2] {
    let digit = |nibble: u8| {
        if nibble < 10 {
            b'0' + nibble
        } else {
            b'A' + (nibble - 10)
        }
    };
    [digit(byte >> 4), digit(byte & 0xF)]
}

/// The current the device asks for (`bMaxPower`), the capture board's budget.
pub const MAX_POWER_MA: u16 = 500;

/// One interface of the device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interface {
    /// Its number and class codes, which `fw-protocol` holds for both sides.
    pub id: InterfaceId,
    /// Its interface string.
    pub string: &'static str,
}

/// The interfaces of the device in the order of their numbers, as [`Self::create`] adds them.
///
/// The order and the bridge interface's endpoints are stated here once: `fw` builds the descriptors with
/// [`Self::create`] and [`BridgeEndpoints::create`], and [`Json`] renders them with the same two calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Interfaces<R, B> {
    /// What adding interface 0, the reset interface, which has no endpoints, returned.
    pub reset: R,
    /// What adding interface 1, the bridge interface, returned.
    pub bridge: B,
}

impl<R, B> Interfaces<R, B> {
    /// Adds the interfaces to `device` in the order of their numbers: `reset` adds the reset interface, without
    /// endpoints, then `bridge` the bridge interface, whose endpoints [`BridgeEndpoints::create`] adds.
    ///
    /// ```
    /// use fw_core::usb_identity::Interfaces;
    ///
    /// let mut strings = Vec::new();
    /// let added = Interfaces::create(
    ///     &mut strings,
    ///     |strings, interface| strings.push(interface.string),
    ///     |strings, interface| strings.push(interface.string),
    /// );
    /// assert_eq!(strings, ["Reset", "fw bridge"]);
    /// assert_eq!(added, Interfaces { reset: (), bridge: () });
    /// ```
    pub fn create<D: ?Sized>(
        device: &mut D,
        reset: impl FnOnce(&mut D, &'static Interface) -> R,
        bridge: impl FnOnce(&mut D, &'static Interface) -> B,
    ) -> Self {
        let reset = reset(device, &RESET_INTERFACE);
        let bridge = bridge(device, &BRIDGE_INTERFACE);
        Self { reset, bridge }
    }
}

/// The bulk endpoints of the bridge interface in the order of their descriptors, as [`Self::create`] adds them; each
/// carries [`usb::PACKET`] bytes per packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BridgeEndpoints<O, I> {
    /// The bulk OUT endpoint, which takes the requests.
    pub out: O,
    /// The bulk IN endpoint, which returns the responses.
    pub input: I,
}

impl<O, I> BridgeEndpoints<O, I> {
    /// Adds the endpoints to `interface` in the order of their descriptors: `bulk_out` adds the bulk OUT endpoint,
    /// then `bulk_in` the bulk IN endpoint.
    ///
    /// ```
    /// use fw_core::usb_identity::BridgeEndpoints;
    ///
    /// let mut added = Vec::new();
    /// let endpoints = BridgeEndpoints::create(&mut added, |added| added.push("out"), |added| added.push("in"));
    /// assert_eq!(added, ["out", "in"]);
    /// assert_eq!(endpoints, BridgeEndpoints { out: (), input: () });
    /// ```
    pub fn create<A: ?Sized>(
        interface: &mut A,
        bulk_out: impl FnOnce(&mut A) -> O,
        bulk_in: impl FnOnce(&mut A) -> I,
    ) -> Self {
        let out = bulk_out(interface);
        let input = bulk_in(interface);
        Self { out, input }
    }
}

/// The build ID: the build's `FW_BUILD_ID`, else `unset`; `SessionStart` reports it.
///
/// The hardware test passes the git tree hash of `hardware/fw/` (hardware-test.md "The hardware test"); a build without it, such
/// as the gate's, reports `unset`. A build ID longer than [`fw_protocol::MAX_BUILD_ID`] fails the build.
pub const BUILD_ID: BuildId<'static> = match BuildId::new(build_id(option_env!("FW_BUILD_ID"))) {
    Ok(id) => id,
    // compile-time: the build ID comes from the build's environment, which no type reaches; the constant checks its
    // length when it's evaluated (human 2026-11-14)
    Err(_) => panic!("FW_BUILD_ID is longer than MAX_BUILD_ID"),
};

/// The build ID of the build's `FW_BUILD_ID`, `env`.
const fn build_id(env: Option<&'static str>) -> &'static str {
    match env {
        Some(id) => id,
        None => "unset",
    }
}

/// The reset interface of the Raspberry Pi SDK, which picotool knows: a vendor interface without endpoints,
/// [`usb::RESET`].
const RESET_INTERFACE: Interface = Interface {
    id: usb::RESET,
    string: "Reset",
};

/// The bridge interface, [`usb::BRIDGE`]: a vendor interface whose bulk OUT and bulk IN endpoints
/// ([`BridgeEndpoints`]) carry the bridge's requests and responses.
const BRIDGE_INTERFACE: Interface = Interface {
    id: usb::BRIDGE,
    string: "fw bridge",
};

/// `RESET_REQUEST_BOOTSEL` (pico-sdk 2.2.0, `pico/usb_reset_interface.h`).
const RESET_REQUEST_BOOTSEL: u8 = 0x01;

/// `BOOTSEL_FLAG_DISABLE_MSD_INTERFACE` (pico-sdk 2.2.0, `boot/picoboot_constants.h` line 27).
const DISABLE_MSD_INTERFACE: u16 = 0x01;

/// `BOOTSEL_FLAG_DISABLE_PICOBOOT_INTERFACE` (pico-sdk 2.2.0, `boot/picoboot_constants.h` line 28).
const DISABLE_PICOBOOT_INTERFACE: u16 = 0x02;

/// The bits of a BOOTSEL request's `wValue` that reach the boot ROM: only its two interface-disable flags.
///
/// The SDK passes bits 0 to 6 (pico-sdk 2.2.0, `pico_stdio_usb/reset_interface.c` line 134), but on the RP2350 bits
/// 0x10 and 0x20 of the same flags are `BOOTSEL_FLAG_GPIO_PIN_ACTIVE_LOW` and `BOOTSEL_FLAG_GPIO_PIN_SPECIFIED`
/// (`boot/picoboot_constants.h` lines 29 and 30), which make the boot ROM drive a GPIO as its activity LED. The pin
/// policy (README "USB device") lets no request drive a pin, so the firmware drops them.
const DISABLE_INTERFACE_MASK: u16 = DISABLE_MSD_INTERFACE | DISABLE_PICOBOOT_INTERFACE;

/// The recipient of a control request, as far as the reset interface tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recipient {
    /// An interface, whose number is the request's `wIndex`.
    Interface,
    /// The device, an endpoint, or another recipient.
    Other,
}

/// The type of a control request, as far as the reset interface tells them apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RequestType {
    /// A standard request of the USB specification.
    Standard,
    /// A class, vendor, or reserved request.
    Other,
}

/// The fields of a control request's setup packet that the reset interface reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ControlRequest {
    /// Its recipient (`bmRequestType` bits 4 to 0).
    pub recipient: Recipient,
    /// Its type (`bmRequestType` bits 6 and 5).
    pub request_type: RequestType,
    /// `bRequest`.
    pub request: u8,
    /// `wValue`.
    pub value: u16,
    /// `wIndex`.
    pub index: u16,
}

/// A request to the reset interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ResetRequest {
    /// Restart into the boot ROM.
    Bootsel(BootselRequest),
    /// Any other request to the reset interface, which the firmware rejects.
    Unsupported,
}

impl ResetRequest {
    /// The request `request` to the reset interface, whose interface number is `reset_interface`, or `None` for a
    /// request to anything else.
    ///
    /// A request is the reset interface's when it's a non-standard request to an interface whose `wIndex` is the reset
    /// interface's number; the SDK's reset interface compares the same `wIndex` (pico-sdk 2.2.0,
    /// `pico_stdio_usb/reset_interface.c` line 117).
    #[must_use]
    pub fn decode(request: &ControlRequest, reset_interface: u8) -> Option<Self> {
        let to_reset_interface = request.recipient == Recipient::Interface
            && request.request_type != RequestType::Standard
            && request.index == u16::from(reset_interface);
        to_reset_interface.then(|| {
            BootselRequest::decode(request.request, request.value)
                .map_or(Self::Unsupported, Self::Bootsel)
        })
    }
}

/// The one request of the reset interface the firmware serves: restart into the boot ROM.
///
/// picotool sends it before it loads a firmware. The SDK's `RESET_REQUEST_FLASH` (0x02) is not served: loading a
/// firmware needs only this one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BootselRequest {
    /// The `disable_interface_mask` of the boot ROM's `reset_usb_boot`: only the mass-storage and PICOBOOT disable
    /// flags. The request's activity-LED bits (0x10, 0x20, and 8 and up), which the SDK passes to the same call
    /// (pico-sdk 2.2.0, `pico_bootrom/bootrom.c` lines 59 to 66), are dropped, so the boot ROM drives no GPIO.
    pub disable_interface_mask: u32,
}

impl BootselRequest {
    /// The request of `bRequest` and `wValue`, or `None` for another request.
    fn decode(request: u8, value: u16) -> Option<Self> {
        (request == RESET_REQUEST_BOOTSEL).then(|| Self {
            disable_interface_mask: u32::from(value & DISABLE_INTERFACE_MASK),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_is_pid_codes_test_pid_with_the_readme_strings_and_500_ma() {
        assert_eq!((VID, PID), (0x1209, 0x0001));
        assert_eq!((MANUFACTURER, PRODUCT), ("sim", "fw bridge"));
        assert_eq!(MAX_POWER_MA, 500);
    }

    #[test]
    fn the_serial_number_is_the_chip_id_in_16_uppercase_hex_digits_most_significant_first() {
        assert_eq!(
            SerialNumber::from_chip_id(0x5552_DF8E_1B66_22B6).as_str(),
            "5552DF8E1B6622B6"
        );
        assert_eq!(SerialNumber::from_chip_id(0).as_str(), "0000000000000000");
        assert_eq!(
            SerialNumber::from_chip_id(u64::MAX).as_str(),
            "FFFFFFFFFFFFFFFF"
        );
        assert_eq!(
            SerialNumber::from_chip_id(0x0123_4567_89AB_CDEF).as_str(),
            "0123456789ABCDEF"
        );
    }

    #[test]
    fn the_serial_number_is_the_chip_id_as_rust_formats_it_for_every_byte_at_every_position() {
        // The digits come byte by byte, so every byte value at each of the 8 positions holds every digit, letter or
        // not, at every place.
        let one_byte = (0..8).flat_map(|at| (0..=255_u64).map(move |byte| byte << (8 * at)));
        for chip_id in one_byte.chain([0, u64::MAX]) {
            assert_eq!(
                SerialNumber::from_chip_id(chip_id).as_str(),
                std::format!("{chip_id:016X}")
            );
        }
    }

    #[test]
    fn a_byte_is_two_uppercase_hex_digits_high_nibble_first() {
        assert_eq!(hex_digits(0x09), *b"09");
        assert_eq!(hex_digits(0xA0), *b"A0");
        assert_eq!(hex_digits(0xF9), *b"F9");
    }

    #[test]
    fn the_reset_interface_is_the_protocols_reset_interface_named_reset() {
        assert_eq!(RESET_INTERFACE.id, usb::RESET);
        assert_eq!(RESET_INTERFACE.string, "Reset");
    }

    #[test]
    fn the_bridge_interface_is_the_protocols_named_fw_bridge() {
        assert_eq!(BRIDGE_INTERFACE.id, usb::BRIDGE);
        assert_eq!(BRIDGE_INTERFACE.string, "fw bridge");
    }

    #[test]
    fn the_interfaces_are_added_in_the_order_of_their_numbers() {
        let mut numbers = std::vec::Vec::new();
        let added = Interfaces::create(
            &mut numbers,
            |numbers, interface| numbers.push(interface.id.number),
            |numbers, interface| numbers.push(interface.id.number),
        );
        assert_eq!(numbers, [0, 1]);
        assert_eq!(
            added,
            Interfaces {
                reset: (),
                bridge: ()
            }
        );
    }

    #[test]
    fn the_bridge_endpoints_are_added_out_then_in() {
        let mut added = std::vec::Vec::new();
        let endpoints = BridgeEndpoints::create(
            &mut added,
            |added| added.push("out"),
            |added| added.push("in"),
        );
        assert_eq!(added, ["out", "in"]);
        assert_eq!(endpoints, BridgeEndpoints { out: (), input: () });
    }

    #[test]
    fn the_build_id_is_fw_build_id_or_unset_without_it() {
        assert_eq!(build_id(None), "unset");
        assert_eq!(build_id(Some("4b825dc6")), "4b825dc6");
        assert_eq!(BUILD_ID.get(), build_id(option_env!("FW_BUILD_ID")));
    }

    /// The interface number of the reset interface in these tests.
    const RESET: u8 = 1;

    /// A vendor request to interface `RESET`.
    fn vendor_request(request: u8, value: u16) -> ControlRequest {
        ControlRequest {
            recipient: Recipient::Interface,
            request_type: RequestType::Other,
            request,
            value,
            index: u16::from(RESET),
        }
    }

    fn bootsel(disable_interface_mask: u32) -> ResetRequest {
        ResetRequest::Bootsel(BootselRequest {
            disable_interface_mask,
        })
    }

    #[test]
    fn a_bootsel_request_keeps_only_the_msd_and_picoboot_disable_flags() {
        let decode = |value| ResetRequest::decode(&vendor_request(0x01, value), RESET);
        assert_eq!(decode(0), Some(bootsel(0)));
        assert_eq!(decode(0x0001), Some(bootsel(0x01)));
        assert_eq!(decode(0x0002), Some(bootsel(0x02)));
        // BOOTSEL_FLAG_DISABLE_MSD_INTERFACE | BOOTSEL_FLAG_DISABLE_PICOBOOT_INTERFACE of 0xFFFF.
        assert_eq!(decode(0xFFFF), Some(bootsel(0x03)));
        // The SDK's activity LED on GPIO 1 (0x100 | 1 << 9) over BOOTSEL_FLAG_DISABLE_PICOBOOT_INTERFACE.
        assert_eq!(decode(0x0302), Some(bootsel(0x02)));
    }

    #[test]
    fn a_bootsel_request_never_passes_the_boot_roms_gpio_pin_flags() {
        // BOOTSEL_FLAG_GPIO_PIN_ACTIVE_LOW | BOOTSEL_FLAG_GPIO_PIN_SPECIFIED.
        assert_eq!(
            ResetRequest::decode(&vendor_request(0x01, 0x0030), RESET),
            Some(bootsel(0))
        );
    }

    #[test]
    fn other_requests_to_the_reset_interface_are_unsupported() {
        for request in [0x00, 0x02] {
            assert_eq!(
                ResetRequest::decode(&vendor_request(request, 0), RESET),
                Some(ResetRequest::Unsupported)
            );
        }
    }

    #[test]
    fn a_request_to_another_interface_is_not_the_reset_interfaces() {
        let request = ControlRequest {
            index: u16::from(RESET) + 1,
            ..vendor_request(0x01, 0)
        };
        assert_eq!(ResetRequest::decode(&request, RESET), None);
    }

    #[test]
    fn a_standard_request_to_the_reset_interface_is_not_its_request() {
        let request = ControlRequest {
            request_type: RequestType::Standard,
            ..vendor_request(0x01, 0)
        };
        assert_eq!(ResetRequest::decode(&request, RESET), None);
    }

    #[test]
    fn a_request_to_the_device_is_not_the_reset_interfaces() {
        let request = ControlRequest {
            recipient: Recipient::Other,
            ..vendor_request(0x01, 0)
        };
        assert_eq!(ResetRequest::decode(&request, RESET), None);
    }

    #[test]
    fn the_serial_number_is_the_chip_id_read_or_none_when_the_read_fails() {
        assert_eq!(
            SerialNumber::from_chip_id_read::<()>(Ok(0x5552_DF8E_1B66_22B6)),
            Some(SerialNumber::from_chip_id(0x5552_DF8E_1B66_22B6))
        );
        assert_eq!(SerialNumber::from_chip_id_read(Err(())), None);
    }
}

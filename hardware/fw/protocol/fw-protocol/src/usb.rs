//! The USB identity that the firmware and the host both need (README "USB device" of the driver-module firmware).
//!
//! It holds the device's IDs, the interfaces' numbers and class codes, the packet size of their bulk endpoints, and
//! when a transfer ends with a zero-length packet.

/// pid.codes' vendor ID.
pub const VID: u16 = 0x1209;

/// pid.codes' test PID, for in-house devices that are never given away.
pub const PID: u16 = 0x0001;

/// The size of one USB packet on a bulk endpoint of the module: 64 bytes, the largest a full-speed bulk endpoint
/// carries (USB 2.0 §5.8.3).
pub const PACKET: usize = 64;

/// Whether a bulk transfer of `len` bytes ends with a zero-length packet.
///
/// A transfer ends at its first packet shorter than [`PACKET`], so one of a multiple of `PACKET` bytes, none included,
/// ends with an empty one.
///
/// ```
/// use fw_protocol::usb::needs_zero_length;
///
/// assert!(needs_zero_length(128));
/// assert!(!needs_zero_length(65));
/// ```
#[must_use]
pub const fn needs_zero_length(len: usize) -> bool {
    len.is_multiple_of(PACKET)
}

/// The class, subclass, and protocol codes of an interface.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InterfaceClass {
    /// `bInterfaceClass`.
    pub class: u8,
    /// `bInterfaceSubClass`.
    pub subclass: u8,
    /// `bInterfaceProtocol`.
    pub protocol: u8,
}

/// An interface of the device: its number and its class codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct InterfaceId {
    /// `bInterfaceNumber`.
    pub number: u8,
    /// Its class codes.
    pub class: InterfaceClass,
}

/// The vendor class code.
const VENDOR_CLASS: u8 = 0xFF;

/// The reset interface of the Raspberry Pi SDK, which picotool knows: number 0, vendor class 0xFF/0/1.
///
/// Its codes: pico-sdk 2.2.0, `pico/usb_reset_interface.h`, `RESET_INTERFACE_SUBCLASS` 0x00 and
/// `RESET_INTERFACE_PROTOCOL` 0x01.
pub const RESET: InterfaceId = InterfaceId {
    number: 0,
    class: InterfaceClass {
        class: VENDOR_CLASS,
        subclass: 0x00,
        protocol: 0x01,
    },
};

/// The bridge interface, with one bulk OUT and one bulk IN endpoint: number 1, vendor class 0xFF/0/0.
pub const BRIDGE: InterfaceId = InterfaceId {
    number: 1,
    class: InterfaceClass {
        class: VENDOR_CLASS,
        subclass: 0x00,
        protocol: 0x00,
    },
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_device_is_pid_codes_test_pid_with_64_byte_bulk_packets() {
        assert_eq!((VID, PID, PACKET), (0x1209, 0x0001, 64));
    }

    #[test]
    fn a_transfer_of_whole_packets_ends_with_a_zero_length_packet() {
        assert!(needs_zero_length(0) && needs_zero_length(64) && needs_zero_length(4096));
        assert!(!needs_zero_length(1) && !needs_zero_length(63) && !needs_zero_length(65));
    }

    #[test]
    fn the_reset_interface_is_number_0_of_vendor_class_0_1_and_the_bridge_number_1_of_0_0() {
        let codes = |id: InterfaceId| {
            (
                id.number,
                id.class.class,
                id.class.subclass,
                id.class.protocol,
            )
        };
        assert_eq!(codes(RESET), (0, 0xFF, 0, 1));
        assert_eq!(codes(BRIDGE), (1, 0xFF, 0, 0));
    }
}

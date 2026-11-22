//! The USB identity as JSON, the one source of the hardware test's descriptor check: `hw.py` runs the example
//! `identity`, which prints [`Json`], and compares the module's descriptors with it.

use super::{
    BUILD_ID, BridgeEndpoints, Interface, Interfaces, MANUFACTURER, MAX_POWER_MA, PID, PRODUCT,
    SERIAL_DIGITS, VID,
};
use core::fmt::{self, Display, Formatter, Write};
use fw_protocol::PROTOCOL;
use fw_protocol::usb::{InterfaceId, PACKET};

/// The USB identity, the protocol version, and the build ID as one JSON object.
///
/// Its keys: `vid`, `pid`, `manufacturer`, `product`, `serial_number_digits` (the serial number is the chip ID, so only
/// its length is fixed), `max_power_ma`, `interfaces` (in the order of their numbers, each with its `number`, `class`,
/// `subclass`, `protocol`, `string`, and `endpoints`), `protocol` (`fw_protocol::PROTOCOL`), and `build_id`. Numbers
/// are decimal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Json;

impl Display for Json {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write_identity(f, BUILD_ID.get())
    }
}

/// Writes the identity with the build ID `build_id` to `out`.
fn write_identity(out: &mut impl Write, build_id: &str) -> fmt::Result {
    writeln!(out, "{{")?;
    writeln!(out, "  \"vid\": {VID},")?;
    writeln!(out, "  \"pid\": {PID},")?;
    writeln!(out, "  \"manufacturer\": {},", Str(MANUFACTURER))?;
    writeln!(out, "  \"product\": {},", Str(PRODUCT))?;
    writeln!(out, "  \"serial_number_digits\": {SERIAL_DIGITS},")?;
    writeln!(out, "  \"max_power_ma\": {MAX_POWER_MA},")?;
    writeln!(out, "  \"interfaces\": [")?;
    write_interfaces(out)?;
    writeln!(out, "\n  ],")?;
    writeln!(out, "  \"protocol\": {PROTOCOL},")?;
    writeln!(out, "  \"build_id\": {}", Str(build_id))?;
    write!(out, "}}")
}

/// Writes the interfaces in the order [`Interfaces::create`] adds them, one per line.
fn write_interfaces<W: Write>(out: &mut W) -> fmt::Result {
    let Interfaces { reset, bridge } = Interfaces::create(
        &mut List::new(out, ",\n"),
        |list, interface| list.item(|out| write_interface(out, interface, |_| Ok(()))),
        |list, interface| list.item(|out| write_interface(out, interface, write_bridge_endpoints)),
    );
    reset.and(bridge)
}

/// Writes the endpoints of the bridge interface in the order [`BridgeEndpoints::create`] adds them.
fn write_bridge_endpoints<W: Write>(out: &mut W) -> fmt::Result {
    let BridgeEndpoints { out, input } = BridgeEndpoints::create(
        &mut List::new(out, ", "),
        |list| list.item(|out| write_bulk_endpoint(out, "out")),
        |list| list.item(|out| write_bulk_endpoint(out, "in")),
    );
    out.and(input)
}

/// Writes `interface` as a JSON object on one line, its endpoints by `endpoints`.
fn write_interface<W: Write>(
    out: &mut W,
    interface: &Interface,
    endpoints: impl FnOnce(&mut W) -> fmt::Result,
) -> fmt::Result {
    let InterfaceId { number, class } = interface.id;
    write!(
        out,
        "    {{\"number\": {number}, \"class\": {}, \"subclass\": {}, \"protocol\": {}, \"string\": {}, \"endpoints\": [",
        class.class,
        class.subclass,
        class.protocol,
        Str(interface.string)
    )?;
    endpoints(out)?;
    write!(out, "]}}")
}

/// Writes a bulk endpoint of `direction`, `out` or `in`, of [`PACKET`] bytes per packet.
fn write_bulk_endpoint(out: &mut impl Write, direction: &str) -> fmt::Result {
    write!(
        out,
        "{{\"transfer\": \"bulk\", \"direction\": \"{direction}\", \"max_packet_size\": {PACKET}}}"
    )
}

/// The items of a JSON list, written one at a time, with `separator` between two of them.
struct List<'w, W> {
    /// Where the items go.
    out: &'w mut W,
    /// What goes between two items.
    separator: &'static str,
    /// Whether an item was written.
    started: bool,
}

impl<'w, W: Write> List<'w, W> {
    /// An empty list on `out`.
    fn new(out: &'w mut W, separator: &'static str) -> Self {
        Self {
            out,
            separator,
            started: false,
        }
    }

    /// Writes the separator unless the item is the first, then the item by `write`.
    fn item(&mut self, write: impl FnOnce(&mut W) -> fmt::Result) -> fmt::Result {
        self.separate()?;
        write(self.out)
    }

    /// Writes the separator before every item but the first. Apart from [`Self::item`], so that each writer type
    /// runs both of its paths, not each item's closure.
    fn separate(&mut self) -> fmt::Result {
        let first = !self.started;
        self.started = true;
        if first {
            Ok(())
        } else {
            self.out.write_str(self.separator)
        }
    }
}

/// A string as a JSON string, with its quotes, backslashes, and control characters escaped (RFC 8259 §7).
struct Str<'a>(&'a str);

impl Display for Str<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        f.write_char('"')?;
        for c in self.0.chars() {
            match c {
                '"' | '\\' => write!(f, "\\{c}")?,
                c if c < ' ' => write!(f, "\\u{:04x}", u32::from(c))?,
                c => f.write_char(c)?,
            }
        }
        f.write_char('"')
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::string::{String, ToString};

    /// The identity with the build ID `build_id`.
    fn identity(build_id: &str) -> String {
        let mut out = String::new();
        assert_eq!(write_identity(&mut out, build_id), Ok(()));
        out
    }

    #[test]
    fn the_json_lists_the_device_its_interfaces_the_protocol_version_and_the_build_id() {
        let expected = r#"{
  "vid": 4617,
  "pid": 1,
  "manufacturer": "sim",
  "product": "fw bridge",
  "serial_number_digits": 16,
  "max_power_ma": 500,
  "interfaces": [
    {"number": 0, "class": 255, "subclass": 0, "protocol": 1, "string": "Reset", "endpoints": []},
    {"number": 1, "class": 255, "subclass": 0, "protocol": 0, "string": "fw bridge", "endpoints": [{"transfer": "bulk", "direction": "out", "max_packet_size": 64}, {"transfer": "bulk", "direction": "in", "max_packet_size": 64}]}
  ],
  "protocol": 1,
  "build_id": "4b825dc642cb6eb9a060e54bf8d69288fbee4904"
}"#;
        assert_eq!(
            identity("4b825dc642cb6eb9a060e54bf8d69288fbee4904"),
            expected
        );
    }

    #[test]
    fn the_json_carries_the_builds_build_id() {
        assert_eq!(Json.to_string(), identity(BUILD_ID.get()));
    }

    #[test]
    fn a_build_id_with_quotes_backslashes_or_control_characters_stays_one_json_string() {
        assert!(identity("a\"b\\c\nd\u{1f}é").contains(r#""build_id": "a\"b\\c\u000ad\u001fé""#));
    }

    /// A writer that takes `room` bytes, then fails.
    struct Full {
        room: usize,
    }

    impl Write for Full {
        fn write_str(&mut self, s: &str) -> fmt::Result {
            self.room = self.room.checked_sub(s.len()).ok_or(fmt::Error)?;
            Ok(())
        }
    }

    #[test]
    fn a_failing_writer_ends_the_json_with_its_error() {
        let build_id = "\"\\\n";
        let length = identity(build_id).len();
        for room in 0..length {
            assert_eq!(
                write_identity(&mut Full { room }, build_id),
                Err(fmt::Error),
                "{room}"
            );
        }
        assert_eq!(write_identity(&mut Full { room: length }, build_id), Ok(()));
    }
}

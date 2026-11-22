//! The selection of a module among the USB devices (README "USB device"): by its serial number, or, without one, the
//! only bridge on USB.

use fw_protocol::usb::{BRIDGE, InterfaceId, PID, VID};

/// A USB device as the transport adapter lists it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Candidate {
    /// The vendor ID.
    pub vid: u16,
    /// The product ID.
    pub pid: u16,
    /// The serial number, if the device has one.
    pub serial: Option<String>,
    /// The interfaces of its active configuration.
    pub interfaces: Vec<InterfaceId>,
}

impl Candidate {
    /// Whether the device is a module with this firmware: its IDs and its bridge interface.
    fn is_bridge(&self) -> bool {
        (self.vid, self.pid) == (VID, PID) && self.interfaces.contains(&BRIDGE)
    }
}

/// Why no module was selected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SelectError {
    /// No device is a module with this firmware.
    #[error("no module with the bridge interface is on USB")]
    NoBridge,
    /// No module has the serial number asked for.
    #[error("no module with the bridge interface has the serial number {0}")]
    UnknownSerial(String),
    /// Several modules are on USB, and no serial number was given.
    #[error("{0} modules with the bridge interface are on USB; select one by its serial number")]
    Ambiguous(usize),
}

/// The index of the module among `candidates`: the one with the serial number `serial`, or, without one, the only
/// module.
///
/// # Errors
///
/// [`SelectError`] if no module matches, or if `serial` is `None` and more than one module is on USB.
///
/// ```
/// use fw_host::{Candidate, SelectError, select};
/// use fw_protocol::usb::{BRIDGE, PID, VID};
///
/// let module = |serial: &str| Candidate {
///     vid: VID,
///     pid: PID,
///     serial: Some(serial.to_owned()),
///     interfaces: vec![BRIDGE],
/// };
/// let found = [module("A"), module("B")];
/// assert_eq!(select(&found, Some("B")), Ok(1));
/// assert_eq!(select(&found, None), Err(SelectError::Ambiguous(2)));
/// ```
pub fn select(candidates: &[Candidate], serial: Option<&str>) -> Result<usize, SelectError> {
    let mut bridges = candidates.iter().enumerate().filter(|(_, c)| c.is_bridge());
    match serial {
        Some(serial) => bridges
            .find(|(_, c)| c.serial.as_deref() == Some(serial))
            .map(|(index, _)| index)
            .ok_or_else(|| SelectError::UnknownSerial(serial.to_owned())),
        None => match (bridges.next(), bridges.count()) {
            (Some((index, _)), 0) => Ok(index),
            (Some(_), more) => Err(SelectError::Ambiguous(more + 1)),
            (None, _) => Err(SelectError::NoBridge),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fw_protocol::usb::RESET;

    fn module(serial: Option<&str>) -> Candidate {
        Candidate {
            vid: VID,
            pid: PID,
            serial: serial.map(str::to_owned),
            interfaces: vec![RESET, BRIDGE],
        }
    }

    #[test]
    fn a_matching_serial_selects_its_module_among_others() {
        let found = [module(Some("A")), module(Some("B")), module(None)];
        assert_eq!(select(&found, Some("B")), Ok(1));
    }

    #[test]
    fn without_a_serial_the_only_bridge_is_selected() {
        let other = Candidate {
            vid: 0x2E8A,
            ..module(None)
        };
        assert_eq!(select(&[other, module(None)], None), Ok(1));
    }

    #[test]
    fn without_a_serial_two_bridges_are_refused() {
        let found = [module(Some("A")), module(None)];
        assert_eq!(select(&found, None), Err(SelectError::Ambiguous(2)));
    }

    #[test]
    fn an_unknown_serial_is_refused() {
        let found = [module(Some("A"))];
        assert_eq!(
            select(&found, Some("C")),
            Err(SelectError::UnknownSerial("C".to_owned()))
        );
    }

    #[test]
    fn a_device_without_the_bridge_interface_or_with_other_ids_is_no_bridge() {
        let no_bridge = Candidate {
            interfaces: vec![RESET],
            ..module(Some("A"))
        };
        let other_pid = Candidate {
            pid: 0x000F,
            ..module(Some("A"))
        };
        assert_eq!(
            select(&[no_bridge, other_pid], None),
            Err(SelectError::NoBridge)
        );
    }
}

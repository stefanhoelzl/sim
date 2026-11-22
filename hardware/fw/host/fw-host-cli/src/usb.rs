//! The `nusb` adapter of `fw-host`'s `Transport`: the bridge interface's bulk endpoints of one module, each transfer
//! with a timeout, and the USB port reset after which it finds the module again by its serial number.

use fw_host::{Candidate, Transport, TransportError, select};
use fw_protocol::usb::{BRIDGE, InterfaceClass, InterfaceId};
use nusb::descriptors::TransferType;
use nusb::transfer::{Buffer, Bulk, Direction, In, Out, TransferError};
use nusb::{Device, DeviceInfo, Endpoint, MaybeFuture};
use std::thread::sleep;
use std::time::Duration;

/// How long a bulk OUT transfer may take.
const SEND_TIMEOUT: Duration = Duration::from_secs(1);
/// How long a response may take: the longest request of the hardware test waits 500 ms, and I2C ops at 10 kHz take
/// milliseconds.
const RECEIVE_TIMEOUT: Duration = Duration::from_secs(10);
/// How many times the adapter looks for the module after a reset, `POLL` apart.
const REOPEN_POLLS: u32 = 100;
/// The time between two looks for the module after a reset.
const POLL: Duration = Duration::from_millis(100);
/// How long the adapter looks for the module after a reset: 10 s.
const REOPEN_WAIT: Duration = POLL.saturating_mul(REOPEN_POLLS);

/// The bridge interface of one module.
#[derive(Debug)]
pub(crate) struct Nusb {
    /// The module's serial number, if it has one.
    serial: Option<String>,
    /// The open bridge interface; none between a reset and the module's return.
    link: Option<Link>,
}

/// An open bridge interface.
#[derive(Debug)]
struct Link {
    /// The device, for its reset.
    device: Device,
    /// The bulk OUT endpoint.
    out: Endpoint<Bulk, Out>,
    /// The bulk IN endpoint.
    input: Endpoint<Bulk, In>,
}

/// A failure of `nusb`, as a transport error.
fn failed(error: impl std::fmt::Display) -> TransportError {
    TransportError::Failed(error.to_string())
}

/// The USB devices on the bus, each with what selection needs.
fn devices() -> Result<Vec<(DeviceInfo, Candidate)>, TransportError> {
    let devices = nusb::list_devices().wait().map_err(failed)?;
    Ok(devices
        .map(|info| {
            let candidate = Candidate {
                vid: info.vendor_id(),
                pid: info.product_id(),
                serial: info.serial_number().map(str::to_owned),
                interfaces: info
                    .interfaces()
                    .map(|i| InterfaceId {
                        number: i.interface_number(),
                        class: InterfaceClass {
                            class: i.class(),
                            subclass: i.subclass(),
                            protocol: i.protocol(),
                        },
                    })
                    .collect(),
            };
            (info, candidate)
        })
        .collect())
}

/// The device among `devices` that selection picks for `serial`.
fn pick(
    mut devices: Vec<(DeviceInfo, Candidate)>,
    serial: Option<&str>,
) -> Result<DeviceInfo, Box<dyn std::error::Error + Send + Sync>> {
    let candidates: Vec<Candidate> = devices.iter().map(|(_, c)| c.clone()).collect();
    let index = select(&candidates, serial)?;
    Ok(devices.swap_remove(index).0)
}

/// The address of the bulk endpoint in `direction` of the bridge interface `interface`.
fn endpoint(interface: &nusb::Interface, direction: Direction) -> Result<u8, TransportError> {
    interface
        .descriptor()
        .and_then(|d| {
            d.endpoints()
                .find(|e| e.transfer_type() == TransferType::Bulk && e.direction() == direction)
                .map(|e| e.address())
        })
        .ok_or_else(|| {
            failed(format!(
                "the bridge interface has no bulk {direction:?} endpoint"
            ))
        })
}

impl Nusb {
    /// The bridge interface of the module with the serial number `serial`, or of the only module.
    pub(crate) fn open(
        serial: Option<&str>,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let info = pick(devices()?, serial)?;
        let serial = info.serial_number().map(str::to_owned);
        Ok(Self {
            serial,
            link: Some(Link::open(&info)?),
        })
    }

    /// The open bridge interface.
    fn link(&mut self) -> Result<&mut Link, TransportError> {
        self.link.as_mut().ok_or(TransportError::Disconnected)
    }
}

impl Link {
    /// Opens `info` and claims its bridge interface.
    fn open(info: &DeviceInfo) -> Result<Self, TransportError> {
        let device = info.open().wait().map_err(failed)?;
        let interface = device
            .detach_and_claim_interface(BRIDGE.number)
            .wait()
            .map_err(failed)?;
        let out = interface
            .endpoint::<Bulk, Out>(endpoint(&interface, Direction::Out)?)
            .map_err(failed)?;
        let input = interface
            .endpoint::<Bulk, In>(endpoint(&interface, Direction::In)?)
            .map_err(failed)?;
        Ok(Self { device, out, input })
    }
}

/// The transport error of a completed transfer's status: `nusb` cancels a transfer at its timeout.
fn status(status: Result<(), TransferError>) -> Result<(), TransportError> {
    match status {
        Ok(()) => Ok(()),
        Err(TransferError::Cancelled) => Err(TransportError::Timeout),
        Err(TransferError::Disconnected) => Err(TransportError::Disconnected),
        Err(error) => Err(failed(error)),
    }
}

impl Transport for Nusb {
    fn send(&mut self, bytes: &[u8]) -> Result<(), TransportError> {
        let mut buf = Buffer::new(bytes.len());
        buf.extend_from_slice(bytes);
        status(self.link()?.out.transfer_blocking(buf, SEND_TIMEOUT).status)
    }

    fn receive<'b>(&mut self, buf: &'b mut [u8]) -> Result<&'b [u8], TransportError> {
        let completion = self
            .link()?
            .input
            .transfer_blocking(Buffer::new(buf.len()), RECEIVE_TIMEOUT);
        status(completion.status)?;
        let len = completion
            .actual_len
            .min(completion.buffer.len())
            .min(buf.len());
        let filled = &mut buf[..len];
        filled.copy_from_slice(&completion.buffer[..len]);
        Ok(filled)
    }

    /// Resets the port, drops the old handles, which the reset invalidates, and opens the module again once it is
    /// back on USB; a timeout names why the last attempt to open it failed.
    fn reset(&mut self) -> Result<(), TransportError> {
        let link = self.link.take().ok_or(TransportError::Disconnected)?;
        link.device.reset().wait().map_err(failed)?;
        drop(link);
        let mut last = None;
        for _ in 0..REOPEN_POLLS {
            sleep(POLL);
            let attempt = pick(devices()?, self.serial.as_deref())
                .map_err(|error| error.to_string())
                .and_then(|info| Link::open(&info).map_err(|error| error.to_string()));
            match attempt {
                Ok(link) => {
                    self.link = Some(link);
                    return Ok(());
                }
                Err(error) => last = Some(error),
            }
        }
        let cause = last.map(|error| format!(", the last attempt: {error}"));
        Err(failed(format!(
            "the module did not return within {} s after the USB reset{}",
            REOPEN_WAIT.as_secs(),
            cause.unwrap_or_default()
        )))
    }
}

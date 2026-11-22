//! The USB device of `usb_identity` (README "USB device"): the reset interface and the bridge interface, whose bulk
//! endpoints go to the bridge task. The device's handler writes the USB link for the LED and signals each USB loss
//! (a reset, a suspend, or the host's deconfiguration) to the bridge task.
#![forbid(unsafe_code)]

use crate::Irqs;
use crate::status::{Latest, now};
use embassy_rp::peripherals::USB;
use embassy_rp::usb::{Driver, Endpoint, In, Out};
use embassy_rp::{Peri, otp, rom_data};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::signal::Signal;
use embassy_usb::control::{OutResponse, Recipient, Request, RequestType};
use embassy_usb::types::{InterfaceNumber, StringIndex};
use embassy_usb::{Builder, Handler, InterfaceAltBuilder, UsbDevice};
use fw_core::led::UsbState;
use fw_core::usb_identity::{
    self, ControlRequest, Interface, Interfaces, ResetRequest, SerialNumber,
};
use fw_protocol::usb::PACKET;
use static_cell::StaticCell;

pub(crate) type UsbDriver = Driver<'static, USB>;

/// The largest packet of a bulk endpoint, [`PACKET`] as `wMaxPacketSize`.
#[expect(
    clippy::cast_possible_truncation,
    reason = "PACKET is 64, so it fits wMaxPacketSize's 16 bits"
)]
const MAX_PACKET_SIZE: u16 = PACKET as u16;

/// The USB losses since the bridge task last took one: the device's handler signals each, and the bridge task waits
/// for them.
pub(crate) static USB_LOSS: Signal<CriticalSectionRawMutex, ()> = Signal::new();

/// The bulk endpoints of the bridge interface: bulk OUT takes the requests, bulk IN returns the responses.
pub(crate) type BridgeEndpoints =
    usb_identity::BridgeEndpoints<Endpoint<'static, USB, Out>, Endpoint<'static, USB, In>>;

/// An interface string: its index and its text.
type InterfaceString = (StringIndex, &'static str);

/// The device's events and the reset interface's requests.
struct Device {
    /// The strings of the reset and the bridge interface.
    strings: [InterfaceString; 2],
    reset_interface: InterfaceNumber,
    /// The USB link as the LED shows it.
    link: &'static Latest<UsbState>,
}

impl Handler for Device {
    fn reset(&mut self) {
        self.link.update(|_| UsbState::unconfigured(now()));
        USB_LOSS.signal(());
    }

    fn suspended(&mut self, suspended: bool) {
        if suspended {
            self.link.update(|link| link.after_suspend(now()));
            USB_LOSS.signal(());
        } else {
            self.link.update(|link| link.after_resume(now()));
        }
    }

    fn configured(&mut self, configured: bool) {
        if configured {
            self.link.update(|_| UsbState::configured(now()));
        } else {
            self.link.update(|_| UsbState::unconfigured(now()));
            USB_LOSS.signal(());
        }
    }

    fn control_out(&mut self, req: Request, _data: &[u8]) -> Option<OutResponse> {
        match ResetRequest::decode(&control_request(&req), self.reset_interface.0)? {
            ResetRequest::Unsupported => Some(OutResponse::Rejected),
            ResetRequest::Bootsel(request) => {
                rom_data::reset_to_usb_boot(0, request.disable_interface_mask);
                // The call passes REBOOT2_FLAG_NO_RETURN_ON_SUCCESS: it returns only when the boot ROM refused the
                // restart, so the request failed.
                Some(OutResponse::Rejected)
            }
        }
    }

    fn get_string(&mut self, index: StringIndex, _lang_id: u16) -> Option<&str> {
        self.strings
            .iter()
            .find(|(string, _)| *string == index)
            .map(|(_, text)| *text)
    }
}

/// The fields of `req` that the reset interface reads.
fn control_request(req: &Request) -> ControlRequest {
    ControlRequest {
        recipient: match req.recipient {
            Recipient::Interface => usb_identity::Recipient::Interface,
            _ => usb_identity::Recipient::Other,
        },
        request_type: match req.request_type {
            RequestType::Standard => usb_identity::RequestType::Standard,
            _ => usb_identity::RequestType::Other,
        },
        request: req.request,
        value: req.value,
        index: req.index,
    }
}

/// The device's descriptor and control buffers.
struct Buffers {
    config_descriptor: [u8; 256],
    bos_descriptor: [u8; 256],
    msos_descriptor: [u8; 0],
    control: [u8; 64],
}

static BUFFERS: StaticCell<Buffers> = StaticCell::new();
static DEVICE: StaticCell<Device> = StaticCell::new();
static SERIAL_NUMBER: StaticCell<SerialNumber> = StaticCell::new();

/// The serial number of the chip ID in OTP, or none if the OTP read fails (`SerialNumber::from_chip_id_read`).
pub(crate) fn serial_number() -> Option<&'static str> {
    let serial_number = SerialNumber::from_chip_id_read(otp::get_chipid())?;
    // invariant-not-enforced: fw-init-once (called once, at boot)
    Some(SERIAL_NUMBER.init(serial_number).as_str())
}

/// An interface's added form: its number, its string, and its endpoints.
struct Added<E> {
    number: InterfaceNumber,
    string: InterfaceString,
    endpoints: E,
}

/// Adds `interface` with its string as the one interface of its function, and its endpoints by `endpoints`.
fn add_interface<E>(
    builder: &mut Builder<'static, UsbDriver>,
    interface: &Interface,
    endpoints: impl FnOnce(&mut InterfaceAltBuilder<'_, 'static, UsbDriver>) -> E,
) -> Added<E> {
    let string = builder.string();
    let class = interface.id.class;
    let mut function = builder.function(class.class, class.subclass, class.protocol);
    let mut builder = function.interface();
    let number = builder.interface_number();
    let mut alt = builder.alt_setting(class.class, class.subclass, class.protocol, Some(string));
    Added {
        number,
        string: (string, interface.string),
        endpoints: endpoints(&mut alt),
    }
}

/// The bridge interface's endpoints, in the order [`usb_identity::BridgeEndpoints::create`] adds them.
fn bridge_endpoints(alt: &mut InterfaceAltBuilder<'_, 'static, UsbDriver>) -> BridgeEndpoints {
    BridgeEndpoints::create(
        alt,
        |alt| alt.endpoint_bulk_out(None, MAX_PACKET_SIZE),
        |alt| alt.endpoint_bulk_in(None, MAX_PACKET_SIZE),
    )
}

/// The USB device of `usb_identity` with the serial number `serial`, and the bridge interface's endpoints; its handler
/// writes the USB link into `link`.
pub(crate) fn usb_device(
    usb: Peri<'static, USB>,
    serial: Option<&'static str>,
    link: &'static Latest<UsbState>,
) -> (UsbDevice<'static, UsbDriver>, BridgeEndpoints) {
    let mut config = embassy_usb::Config::new(usb_identity::VID, usb_identity::PID);
    config.manufacturer = Some(usb_identity::MANUFACTURER);
    config.product = Some(usb_identity::PRODUCT);
    config.max_power = usb_identity::MAX_POWER_MA;
    config.serial_number = serial;
    // invariant-not-enforced: fw-init-once (called once, at boot)
    let buffers = BUFFERS.init(Buffers {
        config_descriptor: [0; 256],
        bos_descriptor: [0; 256],
        msos_descriptor: [],
        control: [0; 64],
    });
    let mut builder = Builder::new(
        Driver::new(usb, Irqs),
        config,
        &mut buffers.config_descriptor,
        &mut buffers.bos_descriptor,
        &mut buffers.msos_descriptor,
        &mut buffers.control,
    );
    let Interfaces { reset, bridge } = Interfaces::create(
        &mut builder,
        |builder, interface| add_interface(builder, interface, |_| ()),
        |builder, interface| add_interface(builder, interface, bridge_endpoints),
    );
    // invariant-not-enforced: fw-init-once (called once, at boot)
    builder.handler(DEVICE.init(Device {
        strings: [reset.string, bridge.string],
        reset_interface: reset.number,
        link,
    }));
    (builder.build(), bridge.endpoints)
}

/// Runs the USB device.
#[embassy_executor::task]
pub(crate) async fn run(mut device: UsbDevice<'static, UsbDriver>) -> ! {
    device.run().await
}

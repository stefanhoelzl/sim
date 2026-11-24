//! The bridge task: it moves the bridge interface's packets, one request in flight, and runs each request through
//! `Bridge::serve`; a USB loss cancels the request in progress and runs `StopAll` through `Bridge::usb_loss`.
#![forbid(unsafe_code)]

use super::hardware::ModuleHardware;
use crate::status::SESSION;
use crate::usb::{BridgeEndpoints, USB_LOSS};
use embassy_futures::select::select;
use embassy_time::Delay;
use embassy_usb::driver::{Endpoint, EndpointError, EndpointIn, EndpointOut};
use fw_core::bridge::{Assembler, Bridge, Transmit, packets};
use fw_protocol::MAX_RESPONSE;
use fw_protocol::usb::PACKET;

/// The bridge interface with the buffers of one request: the assembler of its packets, the last packet read, and the
/// transmit buffer of its response.
struct Link {
    endpoints: BridgeEndpoints,
    assembler: Assembler,
    packet: [u8; PACKET],
    tx: Transmit,
}

impl Link {
    /// Reads the next bulk OUT packet into `packet`; its length. While the endpoint is disabled, it waits until the host
    /// enables it again.
    async fn read(&mut self) -> usize {
        loop {
            match self.endpoints.out.read(&mut self.packet).await {
                Ok(len) => return len,
                Err(EndpointError::Disabled) => self.endpoints.out.wait_enabled().await,
                #[expect(
                    clippy::unreachable,
                    reason = "invariant-not-enforced: fw-packet-fits (`packet` has the bridge endpoint's packet size)"
                )]
                Err(EndpointError::BufferOverflow) => {
                    unreachable!("a bulk OUT packet fits `packet`")
                }
            }
        }
    }

    /// Sends the first `len` bytes of `tx` as the response; a disabled endpoint, a USB loss, ends the send.
    async fn send(&mut self, len: usize) {
        for packet in packets(&self.tx[..len]) {
            if self.endpoints.input.write(packet).await.is_err() {
                return;
            }
        }
    }
}

/// The bridge's ports and state: the bridge, the module's hardware, and the time port.
struct Ports {
    bridge: Bridge,
    hw: ModuleHardware,
    delay: Delay,
}

/// Serves requests until the caller cancels it: assembles each request from its packets, runs it, and sends its
/// response.
async fn serve(ports: &mut Ports, link: &mut Link) -> ! {
    loop {
        let len = link.read().await;
        if let Some(request) = link.assembler.push(&link.packet[..len]) {
            let Ports { bridge, hw, delay } = ports;
            let response = bridge.serve(hw, delay, request, &mut link.tx).await;
            SESSION.update(|_| bridge.session());
            link.send(response).await;
        }
    }
}

/// Runs the bridge booted at `bridge` on `hw` and the bridge interface's `endpoints`. At each USB loss it drops the
/// request in progress and its packets, runs `StopAll`, and closes the session.
#[embassy_executor::task]
pub(crate) async fn run(bridge: Bridge, hw: ModuleHardware, endpoints: BridgeEndpoints) -> ! {
    let mut ports = Ports {
        bridge,
        hw,
        delay: Delay,
    };
    let mut link = Link {
        endpoints,
        assembler: Assembler::new(),
        packet: [0; PACKET],
        tx: [0; MAX_RESPONSE as usize],
    };
    loop {
        select(serve(&mut ports, &mut link), USB_LOSS.wait()).await;
        ports.bridge.usb_loss(&mut ports.hw);
        SESSION.update(|_| ports.bridge.session());
        link.assembler = Assembler::new();
    }
}

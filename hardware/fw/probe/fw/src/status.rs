//! The LED status (README "LED and watchdog"): the latest USB link, which the USB handler writes, the latest bridge
//! session, which the bridge task writes, and the LED task, which shows them with the state machines that run through
//! `fw-core`'s `LedStatus`.
#![forbid(unsafe_code)]

use core::cell::Cell;
use embassy_rp::Peri;
use embassy_rp::gpio::{Level, Output};
use embassy_rp::pac;
use embassy_rp::peripherals::PIN_25;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_time::{Duration, Instant, Ticker};
use fw_core::bridge::{Machines, Session};
use fw_core::clocks::Millis;
use fw_core::led::{Activity, LedState, LedStatus, UsbState};

/// The period at which the LED task updates the LED.
const LED_PERIOD: Duration = Duration::from_millis(100);

/// The time since boot.
pub(crate) fn now() -> Millis {
    Millis::new(Instant::now().as_millis())
}

/// A latest value: its writer replaces it, its reader copies it, so no change waits and none queues.
pub(crate) struct Latest<T>(Mutex<CriticalSectionRawMutex, Cell<T>>);

impl<T: Copy> Latest<T> {
    const fn new(value: T) -> Self {
        Self(Mutex::new(Cell::new(value)))
    }

    /// The value.
    fn get(&self) -> T {
        self.0.lock(Cell::get)
    }

    /// Replaces the value with `change` of it.
    pub(crate) fn update(&self, change: impl FnOnce(T) -> T) {
        self.0.lock(|cell| cell.set(change(cell.get())));
    }
}

/// The USB link the LED shows, written by the USB handler; from boot on, unconfigured since the time 0.
pub(crate) static USB_LINK: Latest<UsbState> = Latest::new(UsbState::unconfigured(Millis::new(0)));

/// The bridge session the LED shows, written by the bridge task; closed from boot on.
pub(crate) static SESSION: Latest<Session> = Latest::new(Session::Closed);

/// Whether any state machine runs, from each PIO block's `CTRL`, which the LED task reads on the CPU (README "The PIO
/// bridge").
fn machines() -> Machines {
    Machines::from_ctrl([pac::PIO0, pac::PIO1, pac::PIO2].map(|pio| pio.ctrl().read().0))
}

/// The LED's pad, GPIO 25, driven as an output, dark from its creation until the LED task sets it.
pub(crate) struct LedPad(Output<'static>);

impl LedPad {
    pub(crate) fn new(pin: Peri<'static, PIN_25>) -> Self {
        Self(Output::new(pin, Level::Low))
    }

    /// Lights the LED or turns it dark.
    fn set(&mut self, state: LedState) {
        self.0.set_level(match state {
            LedState::Off => Level::Low,
            LedState::On => Level::High,
        });
    }
}

/// Shows the LED status on `led` every 100 ms, from the latest [`USB_LINK`], the latest [`SESSION`], and the state
/// machines that run. The task never ends, so `led`, whose drop would reset its pad, stays owned.
#[embassy_executor::task]
pub(crate) async fn show(mut led: LedPad) -> ! {
    let mut status = LedStatus::default();
    let mut ticker = Ticker::every(LED_PERIOD);
    loop {
        let activity = Activity {
            session: SESSION.get(),
            machines: machines(),
        };
        led.set(status.level(now(), USB_LINK.get(), activity));
        ticker.next().await;
    }
}

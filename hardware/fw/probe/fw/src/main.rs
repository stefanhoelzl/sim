//! The driver-module firmware (README "Crates"): the embassy-rp glue that applies `fw-core`'s decisions to the
//! RP2350B. It starts the watchdog, sets the clocks, boots the bridge, which puts every pad but the fixed pins into
//! the boot pad state, and serves the USB device with its bridge and reset interfaces.
//!
//! Four tasks run on one executor: the USB device, the bridge task, the LED task, and the watchdog task.
//!
//! The crate root denies `unsafe_code`, and only [`bridge`]'s private module `dma` expects it; every other module
//! forbids it (README "Decisions").
#![no_std]
#![no_main]
#![deny(unsafe_code)]

mod bridge;
mod status;
mod usb;
mod watchdog;

use embassy_executor::{SpawnToken, Spawner};
use embassy_rp::bind_interrupts;
use embassy_rp::clocks::{ClockConfig, PllConfig, XoscConfig};
use embassy_rp::peripherals::{I2C1, USB};
use fw_core::clocks::{CRYSTAL, Pll, SYS_PLL, USB_PLL};

bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => embassy_rp::usb::InterruptHandler<USB>;
    I2C1_IRQ => embassy_rp::i2c::InterruptHandler<I2C1>;
});

/// embassy-rp's configuration of the PLL `pll` of `fw-core`.
fn pll_config(pll: Pll) -> PllConfig {
    PllConfig {
        refdiv: pll.refdiv,
        fbdiv: pll.fbdiv,
        post_div1: pll.post_div1,
        post_div2: pll.post_div2,
    }
}

/// The clocks of `fw-core` from the crystal: the system and peripheral clocks at `SYS_CLOCK`, USB at 48 MHz.
fn clocks() -> ClockConfig {
    let mut clocks = ClockConfig::crystal(CRYSTAL.get());
    clocks.xosc = Some(XoscConfig {
        hz: CRYSTAL.get(),
        sys_pll: Some(pll_config(SYS_PLL)),
        usb_pll: Some(pll_config(USB_PLL)),
        delay_multiplier: 128,
    });
    clocks
}

/// Spawns `task` on `spawner`'s executor.
fn spawn<S>(spawner: Spawner, task: SpawnToken<S>) {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: fw-spawn-once (one spawn at boot cannot find the task's pool full)"
    )]
    let () = spawner.spawn(task).expect("each task spawns once");
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(embassy_rp::config::Config::new(clocks()));
    // First, so that a hang or a panic from here on restarts the module (README "LED and watchdog").
    watchdog::start(p.WATCHDOG);
    let mut hardware = bridge::ModuleHardware::new(bridge::I2cPeripherals {
        i2c1: p.I2C1,
        scl: p.PIN_3,
        sda: p.PIN_2,
    });
    let bridge = fw_core::bridge::Bridge::boot(bridge::ARENA_BYTES, &mut hardware);
    let (device, endpoints) = usb::usb_device(p.USB, usb::serial_number(), &status::USB_LINK);
    spawn(spawner, usb::run(device));
    spawn(spawner, bridge::run(bridge, hardware, endpoints));
    spawn(spawner, status::show(status::LedPad::new(p.PIN_25)));
    spawn(spawner, watchdog::feed());
}

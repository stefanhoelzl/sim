//! The RP2350's watchdog (README "LED and watchdog"): started at boot and fed by the watchdog task, so it restarts a
//! hung firmware; the panic handler restarts the module through it.
//!
//! The `Watchdog` lives in one static cell, a `Cell` behind a blocking mutex, from boot on. The watchdog task takes
//! it out, feeds it, and puts it back inside one critical section; the panic handler takes it out to restart the
//! module. A take never fails the way a borrow can; it finds the cell empty only before the store, or after a panic
//! inside the task's critical section (README "Invariants not enforced by types", `fw-watchdog-cell`).
#![forbid(unsafe_code)]

use core::cell::Cell;
use core::panic::PanicInfo;
use embassy_rp::Peri;
use embassy_rp::peripherals::WATCHDOG;
use embassy_rp::watchdog::Watchdog;
use embassy_sync::blocking_mutex::Mutex;
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_time::{Duration, Ticker};

/// The time without a feed after which the watchdog restarts the module.
const TIMEOUT: Duration = Duration::from_secs(1);

/// The period at which the watchdog task feeds the watchdog.
const FEED_PERIOD: Duration = Duration::from_millis(250);

/// The watchdog, stored once at boot by [`start`].
static STORED: Mutex<CriticalSectionRawMutex, Cell<Option<Watchdog>>> = Mutex::new(Cell::new(None));

/// Starts the watchdog at boot with its 1 s timeout and stores it.
pub(crate) fn start(peripheral: Peri<'static, WATCHDOG>) {
    let mut watchdog = Watchdog::new(peripheral);
    watchdog.start(TIMEOUT);
    STORED.lock(|cell| cell.set(Some(watchdog)));
}

/// Feeds the watchdog every 250 ms; when any task stalls the executor, the feeding stops and the watchdog restarts
/// the module after 1 s.
#[embassy_executor::task]
pub(crate) async fn feed() -> ! {
    let mut ticker = Ticker::every(FEED_PERIOD);
    loop {
        STORED.lock(|cell| {
            #[expect(
                clippy::expect_used,
                reason = "invariant-not-enforced: fw-watchdog-cell (stored at boot before any task runs)"
            )]
            let mut watchdog = cell.take().expect("the watchdog is stored at boot");
            watchdog.feed(TIMEOUT);
            cell.set(Some(watchdog));
        });
        ticker.next().await;
    }
}

/// Restarts the module through the watchdog. When the cell is empty, before the store or after a panic inside the
/// watchdog task's critical section, the handler waits: the watchdog then times out, if it runs.
#[panic_handler]
fn panic(_info: &PanicInfo) -> ! {
    if let Some(mut watchdog) = STORED.lock(Cell::take) {
        watchdog.trigger_reset();
    }
    loop {
        core::hint::spin_loop();
    }
}

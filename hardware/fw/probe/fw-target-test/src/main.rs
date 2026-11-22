//! The target test image (README "Target test image"): firmware for the STM32U575 that the hardware test flashes,
//! runs, halts, and reads. Its main loop increments [`COUNTER`], whose address `hw.py` takes from the ELF's symbol
//! table; between two halts the counter grows.
#![no_std]
#![no_main]
#![forbid(unsafe_code)]

use core::sync::atomic::{AtomicU32, Ordering};
use cortex_m_rt::entry;
use panic_reset as _;
use stm32u5 as _;

/// The loop counter the hardware test reads; its mangled symbol name contains `COUNTER`.
static COUNTER: AtomicU32 = AtomicU32::new(0);

#[entry]
fn main() -> ! {
    loop {
        COUNTER.fetch_add(1, Ordering::Relaxed);
    }
}

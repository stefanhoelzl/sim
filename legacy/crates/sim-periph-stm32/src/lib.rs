#![doc = include_str!("../README.md")]
#![forbid(unsafe_code)]

pub mod bus;
mod due;
// A `#[model]` module is inline in its file (an attribute on a module file is unstable); the file loads through
// `#[path]`, so the module's child files sit in the directory named after it (`flash/tests.rs`).
#[path = "flash.rs"]
mod flash_file;
pub use flash_file::flash;
#[path = "gpdma.rs"]
mod gpdma_file;
pub use gpdma_file::gpdma;
#[path = "gpio.rs"]
mod gpio_file;
pub use gpio_file::gpio;
#[path = "icache.rs"]
mod icache_file;
pub use icache_file::icache;
#[path = "pwr.rs"]
mod pwr_file;
pub use pwr_file::pwr;
#[path = "rcc.rs"]
mod rcc_file;
pub use rcc_file::rcc;
pub mod regs;
#[path = "tim.rs"]
mod tim_file;
pub use tim_file::tim;
pub mod u585;
pub mod u585_stubs;
#[path = "usart.rs"]
mod usart_file;
pub use usart_file::usart;

/// Spot checks of the generated windows (the generated module itself is not edited).
#[cfg(test)]
mod u585_tests;

/// Spot checks of the generated Default Stub models and their placements.
#[cfg(test)]
mod u585_stubs_tests;

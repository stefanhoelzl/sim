//! L3 requirement tests of the GPIO (crates/sim-periph-stm32/spec/gpio/tests.md, requirements crates/sim-periph-stm32/spec/gpio/spec.md): register stimulus on
//! a `sim_machine::Harness`, no firmware, exact timing. Test names are the plan names (`gpio_NNN_*`, NNN = the
//! requirement ID). `[stub]` tests of the plan are not written as code until their requirement is promoted (policy P5).
//!
//! The pin tests not written yet (drive, AF routing) are listed in `tests/DEFERRED.md`, together with the parts of the
//! tests below that they would extend. `IDR` from the net is in `tests/gpio_pins.rs`; `IDR` with nothing connected
//! is in `pins.rs`.

mod config;
mod data;
mod fixture;
mod layout;
mod pins;
mod regs;
mod reset;

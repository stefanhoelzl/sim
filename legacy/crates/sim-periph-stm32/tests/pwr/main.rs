//! L3 requirement tests of the PWR, acceptance-boot scope (crates/sim-periph-stm32/spec/pwr/spec.md,
//! crates/sim-periph-stm32/spec/pwr/tests.md): register stimulus on a `Harness` (no firmware). Test names carry the
//! requirement ID (`pwr_NNN_*`).

mod backup;
mod fixture;
mod flows;
mod gate;
mod regs;
mod reset;
mod timing;
mod warnings;

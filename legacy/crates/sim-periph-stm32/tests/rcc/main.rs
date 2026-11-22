//! L3 requirement tests of the RCC (crates/sim-periph-stm32/spec/rcc/tests.md, requirements crates/sim-periph-stm32/spec/rcc/spec.md): register stimulus on a
//! `Harness`, no firmware, exact timing. Test names are the plan names (`rcc_NNN_*`, NNN = the
//! requirement ID). `[stub]` tests of the plan are not written as code until their requirement is promoted (policy P5).
//!
//! Not written here (they need a machine or ports that do not exist yet): `tests/DEFERRED.md`.

mod clocks;
mod enable;
mod fixture;
mod gate;
mod layout;
mod regs;
mod reset;

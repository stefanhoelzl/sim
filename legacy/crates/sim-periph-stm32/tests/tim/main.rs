//! L3 requirement tests of the TIM2/TIM3/TIM4 (crates/sim-periph-stm32/spec/tim/tests.md, requirements crates/sim-periph-stm32/spec/tim/spec.md): register
//! stimulus, the kernel clock and the acknowledge on a `Harness`, no firmware, exact timing. Test
//! names are the plan names (`tim_NNN_*`, NNN = the requirement ID). `[stub]` tests of the plan (`tim_080` ..
//! `tim_092`) are not written as code until their requirement is promoted (policy P5).
//!
//! Not written here (they need the machine with the TIM and GPDMA1 wired): `tests/tim/DEFERRED.md`.

mod buffer;
mod count;
mod dma;
mod fixture;
mod flag;
mod layout;
mod regs;
mod reset;
mod storage;
mod update;

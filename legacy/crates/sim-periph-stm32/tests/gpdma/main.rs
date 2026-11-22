//! L3 requirement tests of GPDMA1 (crates/sim-periph-stm32/spec/gpdma/tests.md, requirements crates/sim-periph-stm32/spec/gpdma/spec.md): register stimulus,
//! request lines and test memory the GPDMA masters on a `Harness`, no firmware, exact timing. Test
//! names are the plan names (`gpdma_NNN_*`, NNN = the requirement ID). `[stub]` tests of the plan are not written as
//! code until their requirement is promoted (policy P5).
//!
//! Not written here (they need the machine: wiring, NVIC, bus-clock gating, several masters): `tests/gpdma/DEFERRED.md`.

mod arb;
mod chanregs;
mod enable;
mod equivalence;
mod errors;
mod fixture;
mod flags;
mod global;
mod layout;
mod privilege;
mod requests;
mod stubwarn;
mod suspend;
mod transfer;

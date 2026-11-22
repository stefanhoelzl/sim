//! L3 requirement tests of the ICACHE, control and status registers only
//! (crates/sim-periph-stm32/spec/icache/spec.md, crates/sim-periph-stm32/spec/icache/tests.md): register stimulus on a
//! `Harness` (no firmware), exact timing, caching transparent. Test names carry the requirement ID (`icache_NNN_*`).

mod fixture;
mod regs;
mod status;

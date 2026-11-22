//! Property tests of sim-periph-stm32 (specs/architecture/testing.md "Concepts"): one binary, built only in the props
//! profile and not counted for coverage.
//!
//! `usart_timeline` runs `check_timeline` on the one `Timeline` a model of this crate implements itself (USART's
//! count behind) and on the USART's interrupt line. The other timelines of the models (GPIO's `pin`, PWR's
//! `settled`, the pending changes of RCC, TIM and GPDMA through the crate's `due`) only compose the framework's
//! `Step`, `then_at`, `then_at_count`, `map`, and `Either`, whose contract the property tests of `sim-periph` check;
//! a composition of them keeps it, so they need no check of their own (specs/architecture/timelines.md "Invariants
//! not enforced by types").

mod gpdma_batch;
mod image_words;
/// TIM's register offsets and bits, the ones TIM's L3 fixture names as `crate::regs`.
#[path = "../tim/regs.rs"]
#[expect(
    dead_code,
    reason = "shared register constants of the tim test binary; tim_lazy uses a part of them"
)]
mod regs;
/// TIM's L3 fixture, for `tim_lazy`.
#[path = "../tim/fixture.rs"]
#[expect(
    dead_code,
    reason = "shared fixture of the tim test binary; tim_lazy uses a part of it"
)]
mod tim_fixture;
mod tim_lazy;
mod usart_timeline;

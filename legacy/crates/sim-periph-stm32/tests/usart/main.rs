//! L3 requirement tests of the USART (crates/sim-periph-stm32/spec/usart/tests.md, requirements crates/sim-periph-stm32/spec/usart/spec.md): register stimulus
//! and the uart.md line interface on a `Harness`, no firmware, exact timing. Test names are the plan
//! names (`usart_NNN_*`, NNN = the requirement ID). `[stub]` tests of the plan are not written as code until their
//! requirement is promoted (policy P5).
//!
//! Not written here (they need the machine, the v2 pin view, or the harness access policy, which do not exist yet;
//! the errata parameters `erratum_2_21_2` and `erratum_2_21_7` exist): `tests/usart/DEFERRED.md`.

mod access;
mod baud;
mod dma;
mod fixture;
mod format;
mod irq;
mod layout;
mod line;
mod regs;
mod reset;
mod rx;
mod rxfifo;
mod tx;
mod txfifo;

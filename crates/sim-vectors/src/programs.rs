//! The board's programs (tests/vectors/README.md, "The programs"): short assembly programs that the STM32U575 runs, with
//! what each needs, claims, and shows.
//!
//! ```text
//!  plan ──► inputs/<group>/<name>.s ──► record on the board ──► results/<group>.txt
//!    │         ▲ rules, registers                                      │
//!    └─ claims, needs ──────────────────► expect ◄─────────────────────┘
//!                                            └──► expected/<group>.txt
//! ```

pub(crate) mod cli;

mod active;
mod case;
mod claim;
mod family;
mod fp;
mod interrupts;
mod levels;
mod model;
mod plan;
mod registers;
mod rules;
mod sweep;
mod ticks;

#[cfg(test)]
mod coverage_tests;
#[cfg(test)]
mod edge_tests;
#[cfg(test)]
mod tests;

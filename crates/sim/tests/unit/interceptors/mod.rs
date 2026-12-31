//! Interceptors in the bus (specs/architecture/memory.md, "Interceptors"; specs/architecture/agenda.md, "The turn"), on
//! toy chips with no core, driven through the bus at instants: a lazy master's units come due with no wake-up, and
//! whatever acts sees the bytes, the registers, and the lines that the same master's eager units would have left.
//!
//! - `cells`: every act at every instant around a unit's own, by enumeration, lazy against eager, and each rule by hand;
//! - `seeds`: random chips, lazy against eager;
//! - `ranges`: a range's edges, its set and its release, a clone, and what a catch-up's bytes answer;
//! - `order`: two interceptors of one range;
//! - `free`: the bytes below the ranges and the count of their changes, which the engine's limits follow, and the end of
//!   the core's run at a set.

mod cells;
mod free;
mod order;
mod ranges;
mod seeds;
mod toy;

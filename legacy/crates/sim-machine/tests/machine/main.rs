//! Machine tests: the builder and its checks, the run loop with the Cortex-M33 core on test
//! firmware, instants, triggers and clock nets, MMIO dispatch, the chip's bus policies, probes, and the
//! invariance of the results under run splitting and block layout.
#![expect(
    clippy::unwrap_used,
    reason = "test helpers outside #[test] fns; a failed unwrap is a test failure"
)]

mod access_cache;
mod alloc;
mod breakpoints;
mod build;
mod bulk_copy;
pub mod clock_net;
mod core;
mod core_ports;
mod core_window;
mod core_workloads;
pub mod cost_workloads;
pub mod counts;
mod deferred;
pub mod delivery;
mod desc;
mod description;
mod firmware;
mod flag_words;
mod fp;
mod hclk_switch;
mod image_formulas;
mod image_kinds;
pub mod image_stores;
mod image_views;
mod interconnects;
mod invariance;
mod layouts;
pub mod lazy;
pub mod lazy_pins;
pub mod lazy_views;
pub mod lone_taps;
pub mod master_ports;
mod masters;
pub mod model_pin_nets;
pub mod models;
pub mod order;
pub mod pins;
mod policies;
mod probe_reads;
mod probes;
mod profile_models;
mod regions;
mod retire;
mod routed;
pub mod sampled;
pub mod single_pass;
mod sleep;
mod snapshot;
mod stack_limit;
mod stub;
mod support;
mod taps;

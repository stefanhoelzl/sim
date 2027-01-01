//! Unit tests of sim (specs/architecture/testing.md "Concepts"): one binary, counted for coverage.

#![expect(
    clippy::expect_used,
    reason = "test helpers: a fixture that fails to build fails its test"
)]

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
use sim_test_support as _;

mod access_instants;
mod agenda;
mod alignment;
mod allocations;
mod analog;
mod answers;
mod apart;
mod asleep;
mod block;
mod board;
mod bus;
mod clock;
mod code;
mod contended;
mod desc;
mod digital;
mod edges;
mod elf;
mod enc;
mod filters;
mod interceptors;
mod last_instant;
mod leaves;
mod lifted;
mod limits;
mod masters;
mod models;
mod offsets;
mod pads;
mod pages;
mod quick;
mod quick_edges;
mod region;
mod route;
mod signals;
mod time;
mod transfers;
mod tree;
mod unwatched;
mod views;
mod wakes;
mod waves;
mod wide;

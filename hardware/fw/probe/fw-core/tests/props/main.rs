//! Property tests of fw-core (specs/architecture/testing.md "Concepts"): one binary, built only in the props profile
//! and not counted for coverage.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: each raw value is first reduced into its type's range, and each request and response fits its \
              buffer"
)]

mod bridge;
mod i2c_speed;
mod pins;
mod serial;
mod streams;

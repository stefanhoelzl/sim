//! Property tests of fw-protocol (specs/architecture/testing.md "Concepts"): one binary, built only in the props
//! profile and not counted for coverage.

#![expect(
    clippy::unwrap_used,
    reason = "test helpers: each raw value is first reduced into its type's range, so its conversion can't fail"
)]

mod arb;
mod request;
mod response;

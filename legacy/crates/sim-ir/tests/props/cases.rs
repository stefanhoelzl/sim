//! The case count of a property test, shared by the props binaries of sim-ir, sim-engine (`tests/jit`) and
//! sim-isa-thumb through `#[path]`.

/// `PROPTEST_CASES` when set (a local run may lower it), else `full`.
pub(crate) fn cases(full: u32) -> u32 {
    match std::env::var("PROPTEST_CASES") {
        Ok(text) => text.parse().expect("PROPTEST_CASES is a number"),
        Err(_) => full,
    }
}

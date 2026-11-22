//! A model crate with interior mutability (LINT4-17): the model crates' clippy.toml refuses both.
use std::cell::RefCell;

/// A model that changes behind `&self`.
#[derive(Debug, Default)]
pub struct Model {
    /// Changed through `&self`.
    pub count: RefCell<u32>,
}

thread_local! {
    static CALLS: u32 = const { 0 };
}

/// Reads the thread-local count.
pub fn calls() -> u32 {
    CALLS.with(|c| *c)
}

//! Fixture of the renamed macros: a `use` that renames a banned macro and each call through the alias fail.
use core::assert as check;
pub use std::panic as p;
use std::{fmt, unreachable as never};
use ::core::prelude::v1::{debug_assert as _, assert_eq as same};
use std::panic::catch_unwind as guarded;
pub mod other;

pub fn calls(a: u32, b: u32) -> u32 {
    check!(a > 0);
    if a != b {
        p!("differ");
    }
    same!(a, 1);
    let _ = guarded(|| ());
    match a {
        0 => never!(),
        _ => a,
    }
}

pub fn reasoned(a: u32) {
    // invariant-not-enforced: fixture-id the caller passes a nonzero value
    check!(a > 0);
    core::prelude::v1::assert!(a > 1);
}

macro_rules! ensure {
    ($cond:expr) => {
        assert!($cond)
    };
}

pub fn through_macro_rules(a: u32) {
    ensure!(a > 0);
    let p = a;
    let _ = p != 0;
}

use core as c;
extern crate std as s;
use std::{fmt as f, self as t};
use core::prelude::v1::assert_ne as differ;
use std::assert_ne as debug_assert;

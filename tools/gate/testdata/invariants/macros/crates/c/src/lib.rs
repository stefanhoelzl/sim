//! Fixture of the macro ban: each macro unreasoned fails, a reasoned one passes, test code is free.
#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
#[cfg(feature = "eval")]
pub mod eval;

pub fn bad(a: u32) -> u32 {
    assert!(a > 0);
    std::assert_eq!(a, 1);
    core::assert_ne!(a, 2);
    ::core::debug_assert!(a > 0);
    debug_assert_eq!(a, 1);
    std::debug_assert_ne!(a, 2);
    if a == 3 {
        panic!("three");
    }
    match a {
        4 => core::unreachable!(),
        _ => a,
    }
}

pub fn good(a: Option<u32>) -> u32 {
    // invariant-not-enforced: fixture-id the caller passes Some
    assert!(a.is_some());
    match a {
        Some(v) => v,
        // invariant-not-enforced: fixture-id
        None => unreachable!("checked above"),
    }
}

pub fn named_expect(a: Option<u32>) -> u32 {
    #[expect(clippy::expect_used, reason = "invariant-not-enforced: fixture-id the caller passes Some")]
    let v = a.expect("some");
    v
}

pub fn no_macros() {
    // assert!(a comment)
    let text = "assert!(a string) panic!()";
    let caught = std::panic::catch_unwind(|| ());
    my_assert!(text);
    other::assert!(caught);
}

#[cfg(feature = "fast")]
pub fn product_feature(a: u32) {
    assert!(a < 8);
}

#[cfg(any(test, feature = "eval"))]
pub fn test_only_feature(a: u32) {
    assert!(a < 8);
}

#[cfg(test)]
mod inline_tests {
    #[test]
    fn t() {
        assert_eq!(1, 1);
        panic!("in a test");
    }
}

pub fn f(a: Option<u32>) -> u32 {
    #[expect(clippy::expect_used, reason = "invariant-not-enforced: no-entry the caller passes Some")]
    let v = a.expect("v");
    v
}

pub fn g(a: u32) {
    // invariant-not-enforced: no-entry-comment the comment form has the same checks
    assert!(a > 0);
}

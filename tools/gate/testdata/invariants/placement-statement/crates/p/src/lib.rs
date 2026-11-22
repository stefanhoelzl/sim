pub fn other_statement(a: Option<u32>) -> u32 {
    #[expect(clippy::expect_used, reason = "invariant-not-enforced: some-given the next statement")]
    let n = 1;
    a.expect("given") + n
}

pub fn macro_expectation(a: u32) {
    #[expect(clippy::disallowed_macros, reason = "invariant-not-enforced: some-given positive")]
    assert!(a > 0);
}

pub fn trailing(a: u32) {
    let b = a; // invariant-not-enforced: some-given a trailing comment belongs to its own line
    assert!(b > 0);
}

pub fn other_lint(a: u32) {
    #[expect(clippy::cast_possible_truncation, reason = "another lint's reason is no site reason")]
    assert!(a > 0);
}

pub fn first_reason(a: u32) {
    #[expect(clippy::cast_possible_truncation, reason = "compile-time:x the first reason counts")]
    // invariant-not-enforced: some-given the second one does not
    assert!(a > 0);
}

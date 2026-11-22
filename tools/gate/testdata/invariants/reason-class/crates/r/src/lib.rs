pub fn classes(a: Option<u32>) -> u32 {
    #[expect(clippy::expect_used, reason = "precondition: x")]
    let b = a.expect("b");
    #[expect(clippy::expect_used, reason = "invariant: x")]
    let c = a.expect("c");
    #[expect(clippy::unwrap_used, reason = "invariant-not-enforced: foo x")]
    let d = a.unwrap();
    b + c + d
}

// compile-time:x
const _: () = assert!(N > 0);

// compile-time: x
const _: () = assert!(N < 9);

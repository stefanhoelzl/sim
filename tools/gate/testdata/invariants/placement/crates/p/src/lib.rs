#![expect(clippy::expect_used, reason = "invariant-not-enforced: some-given inner")]

#[expect(clippy::expect_used, reason = "invariant-not-enforced: some-given on the fn")]
pub fn on_fn(a: Option<u32>) -> u32 {
    a.expect("given")
}

pub struct S(Option<u32>);

#[expect(clippy::unwrap_used, reason = "invariant-not-enforced: some-given on the impl")]
impl S {
    pub fn get(&self) -> u32 {
        self.0.unwrap()
    }
}

pub fn no_reason(a: Option<u32>) -> u32 {
    #[expect(clippy::expect_used)]
    let v = a.expect("given");
    v
}

pub fn own_statement(a: Option<u32>) -> u32 {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: some-given the caller passes Some"
    )]
    #[inline]
    let v = a.expect("given");
    v
}

pub fn match_arm(a: Option<u32>, b: Option<u32>) -> u32 {
    match a {
        Some(v) => v,
        #[expect(clippy::expect_used, reason = "invariant-not-enforced: some-given b is there without a")]
        None => b.expect("b"),
    }
}

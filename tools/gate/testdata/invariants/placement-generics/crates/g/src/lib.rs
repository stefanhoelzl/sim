pub fn turbofish(part: Box<dyn Any + Send>) {
    #[expect(clippy::expect_used, reason = "invariant-not-enforced: some-given a turbofish with a comma")]
    let part = part
        .downcast::<CorePart<CoreSnapshot<C, S>>>()
        .expect("a part of this executor");
}

pub fn method_generics(port: &P) -> Vec<(Instant, u8)> {
    #[expect(clippy::expect_used, reason = "invariant-not-enforced: some-given generics of a method call")]
    let recorded = self
        .recorded::<D, V>(port.borrow())
        .expect("a recorder of the output");
    recorded.to_vec()
}

pub fn typed(a: Option<u32>) {
    #[expect(clippy::expect_used, reason = "invariant-not-enforced: some-given nested generics of a type")]
    let m: Map<K, Vec<Box<dyn Fn(u8, u8) -> u8>>> = make(a, [1, 2], { 3 }).expect("given");
}

pub fn comparisons(a: u32, b: u32) -> bool {
    #[expect(clippy::expect_used, reason = "invariant-not-enforced: some-given a comparison does not open generics")]
    let c = f(a < b, b > a).expect("given");
    c
}

pub fn shift(a: u32) -> u32 {
    #[expect(clippy::expect_used, reason = "invariant-not-enforced: some-given a shift does not open generics")]
    let c = g(a << 2, a >> 1).expect("given");
    c
}

pub fn misplaced(a: Option<u32>) -> u32 {
    #[expect(clippy::expect_used, reason = "invariant-not-enforced: some-given the next statement")]
    let n = h::<u8, u16>(1);
    a.expect("given") + n
}

pub fn misplaced_arm(a: u32, b: u32, c: Option<u32>) -> bool {
    match a {
        #[expect(clippy::expect_used, reason = "invariant-not-enforced: some-given the next arm")]
        0 => a < b,
        _ => c.expect("given") > b,
    }
}

pub fn macro_after_generics(a: u32) {
    // invariant-not-enforced: some-given a macro after a generic comma in its statement
    let (): Pair<A, Vec<B, C>> = assert!(a > 0);
}

pub fn macro_misplaced(a: u32) {
    // invariant-not-enforced: some-given the statement before
    let n: Pair<A, B> = make::<u8, u16>(a);
    let (): Pair<A, B> = assert!(n > 0);
}

pub const RANGES: [u32; 2] = match make() {
    Some(r) => r,
    // compile-time: the table is built at compile time
    None => panic!("bad table"),
};

pub static TABLE: [u8; 2] = const {
    // compile-time: a static initializer is evaluated at compile time
    assert!(N > 0);
    [0; 2]
};

pub fn run(a: u32) {
    // compile-time: not a const context
    assert!(a > 0);
}

pub const fn layout(a: u32) -> u32 {
    match a {
        0 => a,
        // compile-time: a const fn also runs at run time
        _ => panic!("invalid"),
    }
}

impl<const N: usize> Fixed<N> {
    pub fn len(&self) -> usize {
        // compile-time: a const generic parameter is no const item
        assert!(N > 0);
        N
    }
}

pub const WIDTH: u32 = {
    #[expect(clippy::cast_possible_truncation, reason = "compile-time: an expectation's reason is no comment")]
    assert!(N as u8 > 0);
    8
};

const _: () = {
    impl Fixed<1> {
        fn check(&self) {
            // compile-time: a fn body in a const item runs at run time
            assert!(self.len() > 0);
        }
    }
    // compile-time: the const item's own statement
    assert!(1 > 0);
};

pub const CHECK: fn(u32) = |a| {
    // compile-time: a closure body runs at run time
    assert!(a > 0);
};

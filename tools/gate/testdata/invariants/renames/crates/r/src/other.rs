pub fn reexported(a: u32) {
    if a == 0 {
        crate::p!("zero");
    }
}

pub fn shadowing(a: u32) {
    debug_assert!(a > 0);
    core::debug_assert!(a > 1);
}

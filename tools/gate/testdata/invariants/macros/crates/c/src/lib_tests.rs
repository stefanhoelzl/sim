//! A `#[path]` test module and the module it declares are test code.
#[path = "more_tests.rs"]
mod more;

#[test]
fn path_module() {
    assert!(true);
}

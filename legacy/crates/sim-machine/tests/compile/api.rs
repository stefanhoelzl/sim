//! Compile-time rule (Rust API Guidelines C-SEND-SYNC, C-GOOD-ERR, C-COMMON-TRAITS): the control API's types are
//! `Send`, the handles and the errors are `Send + Sync`, the errors are `std::error::Error`, and the types a host
//! holds or compares are `Debug`.

#[test]
fn api() {
    let t = trybuild::TestCases::new();
    t.pass("tests/compile/api/pass_*.rs");
}

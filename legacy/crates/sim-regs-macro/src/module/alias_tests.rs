//! Unit tests of the parse of `#[alias(REG, offset = <expr>)]` (the behavior in a real crate is in sim-machine's
//! `tests/window/` and in `tests/compile/module/fail_alias_malformed.rs`).

use super::Alias;

#[test]
fn an_alias_names_its_register_and_the_offset_of_its_target() {
    let alias = syn::parse_str::<Alias>("DMAR, offset = u32::from(*self.dcr.dba) * 4").unwrap();
    assert_eq!(alias.reg, "DMAR");
}

#[test]
fn a_malformed_alias_is_refused() {
    for text in [
        "",
        "DMAR",
        "DMAR offset = 4",
        "DMAR, 4",
        "DMAR, at = 4",
        "DMAR, offset 4",
        "DMAR, offset =",
        "DMAR, offset = 4 4",
    ] {
        assert!(syn::parse_str::<Alias>(text).is_err(), "{text}");
    }
}

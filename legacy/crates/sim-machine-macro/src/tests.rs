//! Unit tests of `#[derive(Composite)]` (its behavior in a real description is tested in sim-machine).

use super::composite;

/// Token text without spaces.
fn squash(s: &str) -> String {
    s.split_whitespace().collect()
}

fn expand(item: &str) -> String {
    squash(&composite(item.parse().unwrap()).to_string())
}

#[test]
fn visits_the_fields_in_order_under_their_names() {
    let out = expand("pub struct Soc { cpu: CortexM, matrix: BusMatrix, usart1: usart::Usart }");
    let expected = squash(
        "impl ::sim_machine::__private::Register for Soc { \
         fn register(&self, at: &mut ::sim_machine::__private::Flatten) { \
         at.field(\"cpu\", &self.cpu); at.field(\"matrix\", &self.matrix); \
         at.field(\"usart1\", &self.usart1); } } \
         impl ::sim_machine::Component for Soc {}",
    );
    assert_eq!(out, expected);
}

#[test]
fn keeps_the_generics() {
    let out = expand("struct Board<T: Component> where T: Sized { soc: T }");
    assert!(
        out.starts_with(&squash(
            "impl<T: Component + ::sim_machine::__private::Register> \
             ::sim_machine::__private::Register for Board<T> where T: Sized {"
        )),
        "{out}"
    );
    assert!(
        out.ends_with(&squash(
            "impl<T: Component + ::sim_machine::__private::Register> \
             ::sim_machine::Component for Board<T> where T: Sized {}"
        )),
        "{out}"
    );
}

#[test]
fn rejects_what_is_not_a_struct_with_named_fields() {
    for item in ["struct Pair(a::A, b::B);", "struct Unit;", "enum E { A }"] {
        let out = expand(item);
        assert!(out.contains("compile_error"), "{out}");
        assert!(out.contains("acompositeisastructwithnamedfields"), "{out}");
    }
}

#[test]
fn reports_unparsable_input() {
    assert!(expand("fn f() {}").contains("compile_error"));
}

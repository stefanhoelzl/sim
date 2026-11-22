//! Unit tests of the word view's expansion; its behavior on a harness is in
//! `crates/sim-machine/tests/words`.

const LIST: &str = "CR @ 0x0 reset 0 { EN @ 0 rw; MODE @ 1:2 rw; }
    CH[3] @ 0x10 reset 0 { ON @ 0 rw; }
    LN[2] @ 0x20 index Line reset 0 { X @ 0 rw requires(fast = On); }";

/// The expansion of the lamp model over `list`, without spaces.
fn run(list: &str) -> String {
    let module = "pub mod lamp { pub struct Lamp { fast: Feature } struct Model {} }";
    let out = super::super::callback(format!("{{}} {{ {module} }} {{ {list} }}").parse().unwrap());
    out.to_string().split_whitespace().collect()
}

#[track_caller]
fn has(out: &str, parts: &[&str]) {
    for part in parts {
        let part: String = part.split_whitespace().collect();
        assert!(out.contains(&part), "`{part}` missing in {out}");
    }
}

#[test]
fn a_register_gets_a_word_read_and_write_over_its_storage_index() {
    has(
        &run(LIST),
        &[
            "fn __word_cr(&self,) -> u32 { ::sim_periph::__private::word(&self.__regs, 0) }",
            "fn __set_word_cr(&mut self, bits: u32) { let absent = 0;
                ::sim_periph::__private::set_word(&mut self.__regs, 0, bits, absent); }",
        ],
    );
}

#[test]
fn an_array_takes_its_index_type_and_maps_it_to_the_element() {
    has(
        &run(LIST),
        &[
            "fn __word_ch(&self, n: usize,) -> u32 {
                ::sim_periph::__private::word(&self.__regs,
                    (&[1, 2, 3])[::sim_periph::__private::element::<usize>(n)]) }",
            "fn __set_word_ln(&mut self, n: Line, bits: u32)",
            "(&[4, 5])[::sim_periph::__private::element::<Line>(n)]",
        ],
    );
}

#[test]
fn a_word_write_keeps_the_fields_the_parameters_rule_out() {
    has(
        &run(LIST),
        &["let absent = (if ::core::matches!(*self.fast, Feature::On) { 0 } else { 0x1 });"],
    );
}

#[test]
fn a_model_without_registers_has_no_word_view() {
    let out = run("");
    assert!(!out.contains("__word_"), "{out}");
}

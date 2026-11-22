//! Unit tests of `#[derive(Element)]` (the behavior in a real crate is in sim-periph's
//! `tests/compile/element`).

use super::*;

/// Token text without spaces, for robust `contains` checks.
fn squash(s: &str) -> String {
    s.split_whitespace().collect()
}

fn run(item: &str) -> String {
    squash(&derive(item.parse().unwrap()).to_string())
}

#[track_caller]
fn has(out: &str, parts: &[&str]) {
    for part in parts {
        assert!(out.contains(&squash(part)), "`{part}` missing in {out}");
    }
}

#[track_caller]
fn fails(item: &str, message: &str) {
    let out = run(item);
    assert!(out.contains("compile_error"), "{out}");
    assert!(out.contains(&squash(message)), "`{out}` lacks `{message}`");
}

#[test]
fn a_concrete_element_gets_every_capability_from_the_probe() {
    let out = run("struct Filter { refused: u32 }");
    has(
        &out,
        &[
            "use ::sim_periph::__private::Fallback as _;",
            "impl ::sim_periph::__private::Element for Filter",
            "guard: <::sim_periph::__private::Probe<Self>>::GUARD",
            "observe: <::sim_periph::__private::Probe<Self>>::OBSERVE",
            "<::sim_periph::__private::Probe<Self>>::guard_refused(self, req, verdict)",
            "<::sim_periph::__private::Probe<Self>>::reconcile(self, req, bus)",
            "<::sim_periph::__private::Probe<Self>>::observe(self, seen, rec)",
            "<Filter as ::sim_periph::__private::Element>::CAPS.any()",
            "`Filter` is an element without a capability",
        ],
    );
    assert!(!out.contains("asFallback"), "{out}");
}

#[test]
fn a_generic_element_gets_its_listed_capabilities_by_bounds_and_the_rest_off() {
    let out = run("#[element(timing, guard)] struct Window<T: Copy> where T: Default { state: T }");
    has(
        &out,
        &[
            "impl<T: Copy> ::sim_periph::__private::Element for Window<T>",
            "where T: Default, Window<T>: ::sim_periph::element::Guard, Window<T>: ::sim_periph::element::Timing",
            "guard: <::sim_periph::__private::Probe<Self>>::GUARD",
            "timing: <::sim_periph::__private::Probe<Self>>::TIMING",
            "shape: <::sim_periph::__private::Probe<Self> as ::sim_periph::__private::Fallback<Self>>::SHAPE",
            "<::sim_periph::__private::Probe<Self> as ::sim_periph::__private::Fallback<Self>>::target(self, req)",
        ],
    );
    assert!(
        !out.contains("CAPS.any()") && !out.contains("Fallbackas_"),
        "{out}"
    );
    let bare = run("#[element(target)] struct Ram<const N: usize>;");
    has(
        &bare,
        &[
            "where Ram<N>: ::sim_periph::element::Target",
            "target: <::sim_periph::__private::Probe<Self>>::TARGET",
        ],
    );
}

#[test]
fn a_generic_element_without_a_list_is_refused() {
    fails(
        "struct Window<T> { state: T }",
        "a generic element lists its capabilities",
    );
    fails(
        "struct Ref<'a> { state: &'a u32 }",
        "a generic element lists its capabilities",
    );
}

#[test]
fn a_list_on_a_concrete_element_is_refused() {
    fails(
        "#[element(guard)] struct Filter;",
        "is for generic elements only",
    );
}

#[test]
fn malformed_capability_lists_are_refused() {
    fails(
        "#[element(guard)] #[element(timing)] struct W<T>(T);",
        "an element lists its capabilities in one #[element(..)]",
    );
    fails("#[element(gaurd)] struct W<T>(T);", "unknown capability");
    fails(
        "#[element(guard, guard)] struct W<T>(T);",
        "capability listed twice",
    );
    fails(
        "#[element()] struct W<T>(T);",
        "an element has at least one capability",
    );
    fails("#[element] struct W<T>(T);", "compile_error");
    fails("#[element(guard = 1)] struct W<T>(T);", "compile_error");
}

#[test]
fn other_attributes_are_left_alone_and_a_non_item_is_refused() {
    has(
        &run("#[doc = \"x\"] struct Bridge;"),
        &["Element for Bridge"],
    );
    fails("fn f() {}", "compile_error");
}

#[test]
fn the_model_of_a_model_module_makes_its_description_the_path_element() {
    let out = run("struct Model { closed: State<bool> }");
    has(
        &out,
        &[
            "impl ::sim_periph::__private::Element for Model",
            "impl ::sim_periph::__private::FrontElementSeal for <Model as \
             ::sim_periph::model::ModelDef>::Description {}",
            "impl ::sim_periph::FrontElement for <Model as ::sim_periph::model::ModelDef>::Description",
            "type Model = Model;",
            "::sim_periph::model::Description::create(&self)",
        ],
    );
    let old = run("struct Filter { refused: u32 }");
    assert!(
        !old.contains("FrontElement"),
        "only a `#[model]`'s `Model` makes its description a path element: {old}"
    );
}

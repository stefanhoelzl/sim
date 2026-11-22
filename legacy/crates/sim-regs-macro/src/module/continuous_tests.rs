//! Unit tests of the `#[continuous]` methods: their slots, accessors, handles, commit, and clock outputs (the
//! behavior in a real crate is in `sim-periph`'s `tests/continuous.rs`).

use super::super::callback;

/// Token text without spaces.
fn squash(s: &str) -> String {
    s.split_whitespace().collect()
}

/// The expansion of a model module with the fields `fields` and the methods `methods`.
fn run(fields: &str, methods: &str) -> String {
    let module = format!(
        "mod osc {{ pub struct Osc; struct Model {{ {fields} }} impl Model {{ {methods} }} }}"
    );
    callback(format!("{{}} {{ {module} }} {{ }}").parse().unwrap()).to_string()
}

#[track_caller]
fn has(out: &str, parts: &[&str]) {
    let out = squash(out);
    for part in parts {
        assert!(out.contains(&squash(part)), "`{part}` missing in {out}");
    }
}

#[track_caller]
fn refused(methods: &str, message: &str) {
    let out = run("", methods);
    assert!(out.contains("compile_error"), "{out}");
    assert!(out.contains(message), "`{out}` lacks `{message}`");
}

const P: &str = "::sim_periph::__private";

#[test]
fn a_continuous_method_gets_its_slot_accessor_handle_and_commit() {
    let out = run(
        "div: State<u32>, pub tx: Stream<u8>,",
        "/// The clock.
         #[continuous] pub fn clk(&self) -> Clock { Clock::root().divide(*self.div) }
         #[continuous] fn ticks(&self) -> Counter { self.clk().counter() }
         #[continuous] fn flag(&self) -> Latch<impl LatchSource> { todo() }
         pub fn level(&self, n: Line) -> u8 { 0 }",
    );
    has(
        &out,
        &[
            &format!(
                "pub struct __OscAnchors {{
                clk: {P}::AnchorSlot<<Clock as ::sim_periph::time::Continuous>::Carried,
                    <Clock as {P}::Anchorable>::Pending,>,"
            ),
            &format!("flag: {P}::AnchorSlot<<Latch<{P}::Unnamed> as ::sim_periph::time::Continuous>::Carried,"),
            "::sim_periph::Cells::visit_cells(&mut self.clk, v);",
            "fn __continuous_clk(&self) -> Clock { Clock::root().divide(",
            &format!(
                "#[doc = \" The clock.\"] #[must_use] pub fn clk(&self) -> ::sim_periph::time::Anchored<Clock> {{
                {P}::anchored(&self.__anchors.clk, 0usize, || self.__continuous_clk()) }}"
            ),
            &format!("pub fn clk_mut(&mut self) -> ::sim_periph::time::AnchorMut<'_, <Clock as {P}::Anchorable>::Pending>"),
            "fn ticks(&self) -> ::sim_periph::time::Anchored<Counter>",
            "__anchors: __OscAnchors,",
            "__anchors: ::core::default::Default::default() }",
            "v.anchors(&mut self.__anchors);",
            "v.anchors(&self.__anchors);",
            "type Anchors = __OscAnchors; const CONTINUOUS: usize = 3usize;",
            "let carried_1 = commit.evaluate(1usize, || self.ticks());",
            "commit.store(2usize, &mut self.__anchors.flag, carried_2);",
            "const CLOCK_OUTPUTS: &'static [::core::option::Option<usize>] = &[
                ::core::option::Option::Some((1usize + <Line as ::sim_periph::model::PortIndex>::COUNT) + 0usize),
                ::core::option::Option::None, ::core::option::Option::None];",
            "match index { 0usize => ::core::option::Option::Some(self.clk()), _ => ::core::option::Option::None }",
            "impl Osc { #[doc = \" The clock output `clk`: `.to` wires it to clock inputs.\"]
                pub fn clk(&self) -> ::sim_periph::OutputHandle<Osc, ::sim_periph::Clock> {
                let port = (1usize + <Line as ::sim_periph::model::PortIndex>::COUNT) + 0usize;
                ::sim_periph::OutputHandle::clock(&self.part, ::sim_periph::describe::ModelClockOutput::new(port),) } }",
        ],
    );
    assert!(
        !squash(&out).contains(&squash("fn ticks(&self) -> ::sim_periph::OutputHandle")),
        "a method that is no clock output has no handle"
    );
}

#[test]
fn a_model_without_continuous_methods_has_no_anchors_and_visits_its_clock_inputs() {
    let out = run("pub hclk: Polled<Clock>, pub vin: Polled<u8>,", "");
    has(
        &out,
        &[
            "type Anchors = (); const CONTINUOUS: usize = 0usize;",
            &format!("fn commit_anchors(&mut self, _commit: &mut {P}::AnchorCommit<'_>) {{}}"),
            "const CLOCK_OUTPUTS: &'static [::core::option::Option<usize>] = &[];",
            "fn continuous_clock(&self, _index: usize,)",
            "fn visit_clocks(&self, mut visit: impl ::core::ops::FnMut(usize,
                &::sim_periph::Anchored<::sim_periph::Clock>),) { visit(0usize, &self.hclk); }",
        ],
    );
    assert!(!out.contains("__anchors"), "{out}");
    has(&run("", ""), &["fn visit_clocks(&self, _visit:"]);
}

/// The body of a `#[continuous]` method keeps its `&self` even when it reads no cell, so clippy's `unused_self` may
/// not ask the private body to drop it.
#[test]
fn a_continuous_methods_body_allows_an_unused_self() {
    let out = run(
        "",
        "#[continuous] pub fn hsi(&self) -> Clock { Clock::fixed(HZ) }",
    );
    has(
        &out,
        &["#[allow(clippy::unused_self, reason = \"a #[continuous] method's signature is the framework's\")]
            fn __continuous_hsi(&self) -> Clock { Clock::fixed(HZ) }"],
    );
}

#[test]
fn a_continuous_method_is_fn_of_self_to_its_form() {
    let message = "a `#[continuous]` method is `fn(&self) -> R`";
    refused("#[continuous] fn clk(&self) {}", message);
    refused(
        "#[continuous] fn clk(&mut self) -> Clock { todo() }",
        message,
    );
    refused("#[continuous] fn clk(self) -> Clock { todo() }", message);
    refused(
        "#[continuous] fn clk(&self, n: Line) -> Clock { todo() }",
        message,
    );
    refused("#[continuous] fn clk() -> Clock { todo() }", message);
    refused(
        "#[continuous(x)] fn clk(&self) -> Clock { todo() }",
        "unexpected",
    );
}

#[test]
fn a_form_of_another_type_names_its_slot_as_written() {
    has(
        &run(
            "",
            "#[continuous] fn pair(&self) -> (Clock, Counter) { todo() }",
        ),
        &[
            "pair: ::sim_periph::__private::AnchorSlot<<(Clock, Counter) as ::sim_periph::time::Continuous>::Carried,",
        ],
    );
}

#[test]
fn restart_anchors_restarts_every_method_but_one_that_survives_the_kind() {
    let module = "mod osc { #[derive(ResetKind)] pub enum Kind { Cold, Warm } pub struct Osc; struct Model {}
        impl Model {
            #[continuous] #[survives(Warm)] fn kept(&self) -> Counter { todo() }
            #[continuous] fn fresh(&self) -> Counter { todo() }
        } }";
    let out = callback(format!("{{}} {{ {module} }} {{ }}").parse().unwrap()).to_string();
    has(
        &out,
        &[&format!(
            "fn restart_anchors(&mut self, kind: Kind) {{
                if !::core::matches!(kind, Kind::Warm) {{ {P}::restart_anchor(&mut self.__anchors.kept); }}
                {P}::restart_anchor(&mut self.__anchors.fresh); }}"
        )],
    );
    assert!(
        !squash(&out).contains("#[survives"),
        "the attribute is taken off: {out}"
    );
}

#[test]
fn restart_anchors_of_a_model_with_one_kind_restarts_every_method() {
    let out = run("", "#[continuous] fn ticks(&self) -> Counter { todo() }");
    has(
        &out,
        &[&format!(
            "fn restart_anchors(&mut self, _kind: ()) {{ {P}::restart_anchor(&mut self.__anchors.ticks); }}"
        )],
    );
}

#[test]
fn survives_on_a_method_of_a_model_with_one_kind_is_refused() {
    refused(
        "#[continuous] #[survives(Warm)] fn ticks(&self) -> Counter { todo() }",
        "the model has one kind only",
    );
}

#[test]
fn a_survives_list_that_names_no_kind_is_refused() {
    let module = "mod osc { #[derive(ResetKind)] pub enum Kind { Cold, Warm } pub struct Osc; struct Model {}
        impl Model { #[continuous] #[survives(1)] fn ticks(&self) -> Counter { todo() } } }";
    let out = callback(format!("{{}} {{ {module} }} {{ }}").parse().unwrap()).to_string();
    assert!(out.contains("compile_error"), "{out}");
}

#[test]
fn every_impl_trait_in_a_form_is_named_by_the_unnamed_source() {
    let named = |ty: syn::Type| quote::ToTokens::to_token_stream(&super::unnamed(&ty)).to_string();
    let unnamed = ":: sim_periph :: __private :: Unnamed";
    assert_eq!(
        named(syn::parse_quote!(Latch<impl LatchSource>)),
        format!("Latch < {unnamed} >")
    );
    assert_eq!(
        named(syn::parse_quote!((impl LatchSource))),
        format!("({unnamed})")
    );
    let group = syn::Type::Group(syn::TypeGroup {
        attrs: Vec::new(),
        group_token: syn::token::Group::default(),
        elem: Box::new(syn::parse_quote!(impl LatchSource)),
    });
    assert_eq!(named(group), unnamed);
    assert_eq!(
        named(syn::parse_quote!(Ref<'static, Clock>)),
        "Ref < 'static , Clock >"
    );
    assert_eq!(
        named(syn::parse_quote!(&Clock)),
        "& Clock",
        "nothing to name"
    );
}

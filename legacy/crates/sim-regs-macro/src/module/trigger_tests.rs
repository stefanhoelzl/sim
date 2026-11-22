//! Unit tests of the triggers: their table entries, their watch, their change, and their filter (the behavior in a
//! real crate is in `sim-periph`'s `tests/triggers.rs`).

use super::super::callback;

/// Token text without spaces.
fn squash(s: &str) -> String {
    s.split_whitespace().collect()
}

/// The expansion of a model module with the fields `fields` and the methods `methods`.
fn run(fields: &str, methods: &str) -> String {
    let module = format!(
        "mod lamp {{ pub struct Lamp; struct Model {{ {fields} }} impl Model {{ {methods} }} }}"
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

#[test]
fn a_trigger_is_a_timeline_reaction_at_its_place_in_source_order() {
    let out = run(
        "pub a: Sampled<bool>",
        "#[on(a)] fn first(&mut self) {}
         #[on(self.t().wraps())] fn wrapped(&mut self, fx: &mut Effects) {}",
    );
    has(
        &out,
        &[
            "reactions: &[
                ::sim_periph::model::ReactionDef { source: ::sim_periph::model::ReactionSource::Input(0),
                    which: LampReaction::First, guard: ::sim_periph::model::GuardKind::None, },
                ::sim_periph::model::ReactionDef { source: ::sim_periph::model::ReactionSource::Timeline,
                    which: LampReaction::Wrapped, guard: ::sim_periph::model::GuardKind::None, }]",
            "LampReaction::Wrapped => self.wrapped(fx)",
            "fn trigger(&self, which: Self::Reaction, at: ::sim_periph::Instant,)
                -> ::core::option::Option<::sim_periph::model::Watch> {
                match which {
                    LampReaction::First => ::core::option::Option::None,
                    LampReaction::Wrapped => self.__watch_wrapped(at),
                } }",
            "fn __watch_wrapped(&self, at: ::sim_periph::Instant)
                -> ::core::option::Option<::sim_periph::model::Watch> {
                ::core::option::Option::Some(::sim_periph::model::Watch::of(&self.t().wraps(), at)) }",
        ],
    );
}

#[test]
fn a_model_with_only_triggers_has_a_port_table_and_one_without_has_no_trigger_method() {
    has(
        &run("", "#[on(self.t())] fn x(&mut self) {}"),
        &[
            "const PORTS: ::sim_periph::model::PortTable<Self> = ::sim_periph::model::PortTable {
                inputs: &[], outputs: &[], streams: &[],",
            "LampReaction::X => self.__watch_x(at),",
        ],
    );
    let none = run("pub a: Sampled<bool>", "#[on(a)] fn x(&mut self) {}");
    assert!(!none.contains("fn trigger"), "{none}");
}

#[test]
fn a_guard_watches_the_timeline_while_it_holds() {
    let out = run(
        "",
        "#[on(self.t().wraps(), when = self.pending())] fn r#apply(&mut self) {}",
    );
    has(
        &out,
        &[
            "which: LampReaction::Apply, guard: ::sim_periph::model::GuardKind::Guard",
            "fn __watch_apply(&self, at: ::sim_periph::Instant) -> ::core::option::Option<::sim_periph::model::Watch> {
                (self.pending()).then(|| ::sim_periph::model::Watch::of(&self.t().wraps(), at)) }",
            "LampReaction::Apply => self.r#apply()",
        ],
    );
}

#[test]
fn a_trigger_guard_with_a_field_named_change_is_no_filter() {
    let out = run(
        "",
        "#[on(self.t(), when = self.change)] fn rose(&mut self) {}",
    );
    has(
        &out,
        &["which: LampReaction::Rose, guard: ::sim_periph::model::GuardKind::Guard"],
    );
}

#[test]
fn a_trigger_takes_its_timelines_change_and_a_guard_that_names_it_filters() {
    let out = run(
        "",
        "#[on(self.t(), when = change.is_rising())] fn rose(&mut self, change: &Change<Level>) {}",
    );
    has(
        &out,
        &[
            "which: LampReaction::Rose, guard: ::sim_periph::model::GuardKind::Filter",
            "fn __watch_rose(&self, at: ::sim_periph::Instant) -> ::core::option::Option<::sim_periph::model::Watch> {
                use ::sim_periph::__private::{ChangeFilter as _, SeekFilter as _};
                let filtered = ::sim_periph::__private::Filtered(&self.t());
                ::core::option::Option::Some((&filtered).watch(at, |passing| {
                    let change = &passing;
                    change.is_rising() })) }",
            "fn __change_rose(&self, at: ::sim_periph::Instant) -> Change<Level> {
                ::sim_periph::__private::change_at(&self.t(), at) }",
            "LampReaction::Rose => if ::sim_periph::__private::passes(self.__watch_rose(call.call.due())) {
                self.rose(&self.__change_rose(call.call.due())) }",
        ],
    );
    assert!(
        !out.contains("__when_rose"),
        "the action checks the watch's own filter, no method of its own: {out}"
    );
}

/// A guard that names the change inside a macro call filters as well: the watch passes it the change.
#[test]
fn a_trigger_guard_that_names_the_change_in_a_macro_call_filters() {
    let out = run(
        "",
        "#[on(self.t(), when = matches!(change.to(), Level::High))] fn rose(&mut self) {}",
    );
    has(
        &out,
        &[
            "which: LampReaction::Rose, guard: ::sim_periph::model::GuardKind::Filter",
            "::core::option::Option::Some((&filtered).watch(at, |passing| {
                let change = &passing;
                matches!(change.to(), Level::High) })) }",
        ],
    );
}

#[test]
fn the_receiver_of_a_triggers_methods_is_the_one_its_guard_names_without_one_in_the_timeline() {
    has(
        &run("", "#[on(timeline(), when = self.on())] fn x(&mut self) {}"),
        &["fn __watch_x(&self, at: ::sim_periph::Instant)"],
    );
    has(
        &run("", "#[on(timeline())] fn x(&mut self) {}"),
        &["fn __watch_x(&self, at: ::sim_periph::Instant)"],
    );
}

#[test]
fn a_trigger_takes_no_port_index_and_no_items() {
    let message = "a reaction to a timeline takes no port index and no items";
    refused("#[on(self.t())] fn x(&mut self, items: &[u8]) {}", message);
    refused("#[on(self.t())] fn x(&mut self, n: u8) {}", "by name");
    refused("#[on()] fn x(&mut self) {}", "names an input or a timeline");
}

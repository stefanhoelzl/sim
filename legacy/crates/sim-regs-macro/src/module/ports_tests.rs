//! Unit tests of the port table: inputs, samplings, reactions, and guards (the behavior in a real crate is in
//! `tests/compile/module/` and `sim-periph`'s `tests/ports.rs`).

use super::super::callback;

/// Token text without spaces.
fn squash(s: &str) -> String {
    s.split_whitespace().collect()
}

/// The expansion of a model module with the fields `fields` and the methods `methods`, the register list `list`.
fn run(fields: &str, methods: &str, list: &str) -> String {
    let module = format!(
        "mod lamp {{ pub struct Lamp; struct Model {{ {fields} }} impl Model {{ {methods} }} }}"
    );
    callback(format!("{{}} {{ {module} }} {{ {list} }}").parse().unwrap()).to_string()
}

#[track_caller]
fn has(out: &str, parts: &[&str]) {
    let out = squash(out);
    for part in parts {
        assert!(out.contains(&squash(part)), "`{part}` missing in {out}");
    }
}

#[track_caller]
fn refused(fields: &str, methods: &str, message: &str) {
    let out = run(fields, methods, "");
    assert!(out.contains("compile_error"), "{out}");
    assert!(out.contains(message), "`{out}` lacks `{message}`");
}

const INPUTS: &str = "#[sampled(clock = *self.hclk, edges = 2)] pub trg: Sampled<Level>, count: State<u8>,
    pub vin: Polled<u16>, pub hclk: Polled<Clock>, #[sampled(edges = 3)] pub irq: Each<Line, Sampled<bool>>,
    pub s: Stream<u8>,
    #[sampled()] pub go: Sampled<u8>,";

#[test]
fn the_table_lists_the_inputs_in_declaration_order_with_their_samplings() {
    let out = run(INPUTS, "", "");
    let sampled = |clock: &str, more: u32| {
        format!(
            "::sim_periph::model::InputKind::Sampled {{ clock: {clock},
                edges: ::core::num::NonZeroU32::MIN.saturating_add({more}), }}"
        )
    };
    has(
        &out,
        &[
            &format!(
                "const PORTS: ::sim_periph::model::PortTable<Self> = ::sim_periph::model::PortTable {{ inputs: &[
                ::sim_periph::model::InputDef {{ name: \"trg\", count: 1, kind: {}, survives: &[] }},
                ::sim_periph::model::InputDef {{ name: \"vin\", count: 1,
                    kind: ::sim_periph::model::InputKind::Polled, survives: &[] }},
                ::sim_periph::model::InputDef {{ name: \"hclk\", count: 1,
                    kind: ::sim_periph::model::InputKind::Polled, survives: &[] }},
                ::sim_periph::model::InputDef {{ name: \"irq\", count: <Line as ::sim_periph::model::PortIndex>::COUNT,
                    kind: {}, survives: &[] }},
                ::sim_periph::model::InputDef {{ name: \"go\", count: 1, kind: {}, survives: &[] }}],
                outputs: &[], streams: &[::sim_periph::model::StreamDef {{ name: \"s\", ports: 1,
                place: |m, _| m.s.place(), count: |m, _| m.s.count(), release: |m, _, seen| m.s.release(seen), }}],
                reactions: &[], }};",
                sampled(
                    "::core::option::Option::Some(Model::__sampling_trg)",
                    1
                ),
                sampled("::core::option::Option::None", 2),
                sampled("::core::option::Option::None", 0),
            ),
            "fn __sampling_trg(&self) -> ::sim_periph::Anchored<::sim_periph::Clock> { *self.hclk }",
            "trg: Sampled<Level>,",
        ],
    );
    assert!(!out.contains("fn passes"), "no guard, no passes");
    assert!(
        !squash(&out).contains("#[sampled"),
        "the attribute is taken off"
    );
}

#[test]
fn the_cells_of_the_inputs_are_visited_with_the_cells_in_declaration_order() {
    let out = run(INPUTS, "", "");
    let group = "for __i in (0..<Line as ::sim_periph::model::PortIndex>::COUNT)
        .filter_map(<Line as ::sim_periph::model::PortIndex>::from_index)";
    has(
        &out,
        &[
            &format!(
                "v.sampled(&mut self.trg); v.cell(&mut self.count); v.cell(self.vin.cell()); v.cell(self.hclk.cell());
                {group} {{ v.sampled(&mut self.irq[__i]); }} v.stream(&mut self.s); v.sampled(&mut self.go);"
            ),
            &format!(
                "v.cell(self.trg.cell_ref()); v.cell(&self.count); v.cell(self.vin.cell_ref());
                v.cell(self.hclk.cell_ref()); {group} {{ v.cell(self.irq[__i].cell_ref()); }}
                v.stream(&self.s); v.cell(self.go.cell_ref());"
            ),
        ],
    );
}

#[test]
fn a_model_without_ports_keeps_the_empty_table() {
    let out = run("count: State<u8>,", "", "");
    assert!(!out.contains("const PORTS"), "{out}");
}

#[test]
fn each_reaction_to_an_input_takes_its_place_with_its_guard() {
    let out = run(
        INPUTS,
        "#[on(trg)] fn plain(&mut self) {}
        #[on(self.t())] fn tick(&mut self) {}
        #[on(trg, when = *self.cr.en)] fn gated(&mut self) {}
        #[on(irq[n], when = self.selected(n) && change.to())] fn line(&mut self, n: Line, change: &Change<bool>) {}
        #[on(irq[n], when = self.on())] fn any_line(&mut self) {}
        #[on(go, when = n == 1)] fn named(&mut self) {}",
        "CR @ 0 reset 0 { EN @ 0 rw; }",
    );
    let def = |input: u16, which: &str, guard: &str| {
        format!(
            "::sim_periph::model::ReactionDef {{ source: ::sim_periph::model::ReactionSource::Input({input}),
                which: LampReaction::{which},
                guard: ::sim_periph::model::GuardKind::{guard}, }}"
        )
    };
    has(
        &out,
        &[
            &format!(
                "reactions: &[{}, {}, {}, {}, {}, {}],",
                def(0, "Plain", "None"),
                "::sim_periph::model::ReactionDef { source: ::sim_periph::model::ReactionSource::Timeline,
                    which: LampReaction::Tick, guard: ::sim_periph::model::GuardKind::None, }",
                def(0, "Gated", "Guard"),
                def(3, "Line", "Filter"),
                def(3, "AnyLine", "Guard"),
                def(4, "Named", "Guard"),
            ),
            "fn passes<C: ::sim_periph::model::ReactionInputs<Self>>(&self,
                call: &::sim_periph::model::Dispatch<'_, Self::Reaction, C>,) -> bool {
                match call.which {
                    LampReaction::Plain => true,
                    LampReaction::Tick => true,
                    LampReaction::Gated => self.__when_gated(),
                    LampReaction::Line => self.__when_line(call.call.inputs().irq.index(call.call.port()),
                        call.call.inputs().irq.change(call.call.port()),),
                    LampReaction::AnyLine => self.__when_any_line(),
                    LampReaction::Named => self.__when_named(),
                }
            }",
            "fn __when_line(&self, n: Line,
                change: &::sim_periph::time::Change<<bool as ::sim_periph::model::Sampleable>::Held>,) -> bool {
                self.selected(n) && change.to() }",
            "fn __when_any_line(&self,) -> bool { self.on() }",
            "fn __when_named(&self,) -> bool { n == 1 }",
        ],
    );
    assert!(
        !squash(&out).contains("fn__when_gated(&self,)->bool{*self.cr.en}"),
        "the guard's field path is a field cell"
    );
}

/// A guard names the change and the index as bare paths only: a field or a method of that name is neither.
#[test]
fn a_guard_names_the_change_and_the_index_as_bare_paths_only() {
    let out = run(
        "pub irq: Each<Line, Sampled<bool>>, pub b: Sampled<Level>,",
        "#[on(irq[n], when = self.n.change() && self.change)] fn fields(&mut self) {}
        #[on(b, when = change.is_rising() || change.is_falling())] fn both(&mut self) {}",
        "",
    );
    has(
        &out,
        &[
            "which: LampReaction::Fields, guard: ::sim_periph::model::GuardKind::Guard",
            "which: LampReaction::Both, guard: ::sim_periph::model::GuardKind::Filter",
            "LampReaction::Fields => self.__when_fields(),",
            "fn __when_fields(&self,) -> bool { self.n.change() && self.change }",
        ],
    );
}

/// A guard names the change and the index inside a macro call's tokens too, so `matches!` on the change filters.
#[test]
fn a_guard_names_the_change_and_the_index_inside_a_macro_call() {
    let out = run(
        "pub irq: Each<Line, Sampled<bool>>, pub b: Sampled<Level>,",
        "#[on(irq[n], when = matches!((n, change.to()), (Line::A, true)))] fn line(&mut self) {}
        #[on(b, when = matches!(self.change, x::change) && matches!(x, change::A))] fn other(&mut self) {}",
        "",
    );
    has(
        &out,
        &[
            "which: LampReaction::Line, guard: ::sim_periph::model::GuardKind::Filter",
            "which: LampReaction::Other, guard: ::sim_periph::model::GuardKind::Guard",
            "LampReaction::Line => self.__when_line(call.call.inputs().irq.index(call.call.port()),
                call.call.inputs().irq.change(call.call.port()),),",
            "fn __when_line(&self, n: Line,
                change: &::sim_periph::time::Change<<bool as ::sim_periph::model::Sampleable>::Held>,) -> bool",
            "LampReaction::Other => self.__when_other(),",
        ],
    );
}

/// In a macro call's tokens, a bare identifier is neither a field or method nor a segment of a longer path.
#[test]
fn a_bare_identifier_in_macro_tokens_is_no_field_method_or_path_segment() {
    let found =
        |tokens: &str| super::bare(tokens.parse().unwrap(), "change").map(|i| i.to_string());
    assert_eq!(found("change"), Some("change".into()), "the first token");
    assert_eq!(
        found("x, 1 if change.new"),
        Some("change".into()),
        "after an identifier"
    );
    assert_eq!(
        found("(x, [change])"),
        Some("change".into()),
        "inside groups, after a mark"
    );
    assert_eq!(
        found("self.change, x.change()"),
        None,
        "a field and a method"
    );
    assert_eq!(found("a::change, change::A"), None, "path segments");
    assert_eq!(
        found("S { a: change }"),
        Some("change".into()),
        "a field's value"
    );
    assert_eq!(
        found("0..change.to()"),
        Some("change".into()),
        "a range's end"
    );
}

#[test]
fn a_reaction_takes_its_parameters_by_name_in_their_order() {
    let fields = "pub a: Each<Line, Sampled<bool>>, pub b: Sampled<Level>, pub v: Polled<u8>,";
    let out = run(
        fields,
        "#[on(a[n])] fn all(&mut self, fx: &mut Effects, n: Line, change: &Change<bool>, items: &[u8]) {}
        #[on(b)] fn some(&mut self, change: &Change<Level>) {}",
        "",
    );
    has(
        &out,
        &[
            "LampReaction::All => self.all(fx, call.call.inputs().a.index(call.call.port()),
                call.call.inputs().a.change(call.call.port()), call.call.inputs().a.items())",
            "LampReaction::Some => self.some(call.call.inputs().b.change(call.call.port()))",
        ],
    );
    let order = "come in the order `fx`, the index, `change`, `items`";
    refused(
        fields,
        "#[on(a[n])] fn x(&mut self, n: Line, fx: &mut Effects) {}",
        order,
    );
    refused(
        fields,
        "#[on(b)] fn x(&mut self, change: &Change<Level>, change: &Change<Level>) {}",
        order,
    );
    let by_reference = "a reaction takes its change by reference: `change: &Change<T>`";
    refused(
        fields,
        "#[on(b)] fn x(&mut self, change: Change<Level>) {}",
        by_reference,
    );
    refused(
        fields,
        "#[on(self.t())] fn x(&mut self, change: &mut Change<bool>) {}",
        by_reference,
    );
    let by_name = "by name";
    refused(
        fields,
        "#[on(b)] fn x(&mut self, c: Change<Level>) {}",
        by_name,
    );
    refused(fields, "#[on(b)] fn x(&mut self, n: Line) {}", by_name);
    refused(
        fields,
        "#[on(b)] fn x(&mut self, (a, b): (u8, u8)) {}",
        by_name,
    );
}

#[test]
fn an_on_attribute_names_a_sampled_input_and_a_guard() {
    let fields = "pub a: Each<Line, Sampled<bool>>, pub b: Sampled<Level>, pub v: Polled<u8>,";
    refused(
        fields,
        "#[on(c)] fn x(&mut self) {}",
        "names an input of `Model`",
    );
    refused(
        fields,
        "#[on(v)] fn x(&mut self) {}",
        "a polled input causes no reaction",
    );
    refused(
        fields,
        "#[on(b[n])] fn x(&mut self) {}",
        "this input is one port",
    );
    refused(
        fields,
        "#[on(a[1])] fn x(&mut self) {}",
        "is a parameter name",
    );
    let args = "takes its input and one `when = <expr>`";
    refused(fields, "#[on(b, true)] fn x(&mut self) {}", args);
    refused(fields, "#[on(b, unless = true)] fn x(&mut self) {}", args);
    refused(
        fields,
        "#[on(b, when = true, when = false)] fn x(&mut self) {}",
        args,
    );
    refused(fields, "#[on(b, a.b = true)] fn x(&mut self) {}", args);
}

#[test]
fn a_sampled_attribute_goes_once_on_a_sampled_input() {
    let place = "goes on a sampled input";
    refused("#[sampled(edges = 2)] pub v: Polled<u8>,", "", place);
    refused("#[sampled(edges = 2)] c: State<u8>,", "", place);
    refused("#[sampled(edges = 2)] pub s: Stream<u8>,", "", place);
    refused(
        "#[sampled(edges = 1)] #[sampled(edges = 1)] pub b: Sampled<u8>,",
        "",
        "a field has one `#[sampled]`",
    );
    let args = "takes `clock = <expr>` and `edges = k`";
    refused("#[sampled(2)] pub b: Sampled<u8>,", "", args);
    refused(
        "#[sampled(edges = 1, edges = 2)] pub b: Sampled<u8>,",
        "",
        args,
    );
    refused(
        "#[sampled(clock = a, clock = b)] pub b: Sampled<u8>,",
        "",
        args,
    );
    refused("#[sampled(phase = 1)] pub b: Sampled<u8>,", "", args);
    let edges = "`edges` is an integer of at least 1";
    refused("#[sampled(edges = 0)] pub b: Sampled<u8>,", "", edges);
    refused("#[sampled(edges = k)] pub b: Sampled<u8>,", "", edges);
    refused("#[sampled(edges = \"2\")] pub b: Sampled<u8>,", "", edges);
    refused(
        "#[sampled] pub b: Sampled<u8>,",
        "",
        "expected attribute arguments",
    );
}

#[test]
fn each_pub_fn_is_a_value_output_in_source_order() {
    let out = run(
        "pub a: Sampled<bool>,",
        "pub fn irq(&self) -> Level { Level::Low }
        fn helper(&self) -> bool { true }
        pub fn event(&self, e: Event) -> Level { Level::Low }
        #[on(a)] pub fn react(&mut self) {}
        #[read(CR.EN)] pub fn en(&self) -> bool { true }
        #[continuous] pub fn ticks(&self) -> Counter { todo() }",
        "CR @ 0 reset 0 { EN @ 0 rw; }",
    );
    has(
        &out,
        &[
            "pub enum LampOutput { #[doc = \" The value output `irq`.\"] Irq,
                #[doc = \" The value output `event`.\"] Event, }",
            "type Output = LampOutput;",
            "pub fn irq(&self) -> Level { Level::Low }",
        ],
    );
    let none = run("pub a: Sampled<bool>,", "fn helper(&self) {}", "");
    has(&none, &["type Output = ();"]);
    assert!(!none.contains("LampOutput"), "{none}");
}

/// Three value outputs: one port, a port array, and a timeline.
const OUTPUTS: &str = "pub fn irq(&self) -> Level { Level::Low }
    pub fn event(&self, e: Event) -> Level { Level::Low }
    pub fn wave(&self) -> impl Timeline<Value = bool> { Step::now(false) }";

#[test]
fn each_value_output_has_a_slot_in_the_output_store() {
    let out = run("", OUTPUTS, "");
    has(
        &out,
        &[
            "pub struct LampOutputs {
                #[doc = \" The values of `irq`.\"] irq: ::sim_periph::model::OutputSlot<Level>,
                #[doc = \" The values of `event`.\"] event: ::sim_periph::model::OutputSlot<Level>,
                #[doc = \" The values of `wave`.\"] wave: ::sim_periph::model::OutputSlot<bool>, }",
            "impl ::core::default::Default for LampOutputs { fn default() -> Self { Self {
                irq: ::sim_periph::model::OutputSlot::new(1),
                event: ::sim_periph::model::OutputSlot::new(<Event as ::sim_periph::model::PortIndex>::COUNT),
                wave: ::sim_periph::model::OutputSlot::new(1), } } }",
            "type Outputs = LampOutputs;",
            "outputs: &[
                ::sim_periph::model::OutputDef { name: \"irq\", which: LampOutput::Irq, count: 1 },
                ::sim_periph::model::OutputDef { name: \"event\", which: LampOutput::Event,
                    count: <Event as ::sim_periph::model::PortIndex>::COUNT },
                ::sim_periph::model::OutputDef { name: \"wave\", which: LampOutput::Wave, count: 1 }],
                streams: &[], reactions: &[],",
        ],
    );
}

#[test]
fn the_output_method_calls_the_pub_fn_and_hands_its_value_or_timeline_with_its_slot() {
    let out = run("", OUTPUTS, "");
    has(
        &out,
        &[
            "fn output<S: ::sim_periph::model::OutputSink>(&self, which: LampOutput, index: usize,
                outputs: &mut LampOutputs, sink: &mut S,) { let _ = index; match which {
                LampOutput::Irq => sink.put(&mut outputs.irq, self.irq()),
                LampOutput::Event => {
                    if let ::core::option::Option::Some(port) =
                        <Event as ::sim_periph::model::PortIndex>::from_index(index)
                    { sink.put(&mut outputs.event, self.event(port)); }
                },
                LampOutput::Wave => sink.put_timeline(&mut outputs.wave, self.wave()), } }",
        ],
    );
    let none = run("pub a: Sampled<bool>,", "", "");
    assert!(!none.contains("fn output"), "{none}");
}

#[test]
fn each_value_output_has_its_entry_for_a_wire() {
    let out = run("", OUTPUTS, "");
    has(
        &out,
        &[
            "pub const fn __output_irq() -> ::sim_periph::model::ModelOutput<Model, Level> {
                ::sim_periph::model::ModelOutput { output: 0, index: 0, slot: |o| &o.irq, } }",
            "pub const fn __output_event(index: usize) -> ::sim_periph::model::ModelOutput<Model, Level> {
                ::sim_periph::model::ModelOutput { output: 1, index: index, slot: |o| &o.event, } }",
            "pub const fn __output_wave() -> ::sim_periph::model::ModelOutput<Model, bool> {
                ::sim_periph::model::ModelOutput { output: 2, index: 0, slot: |o| &o.wave, } }",
        ],
    );
}

#[test]
fn each_stream_output_takes_its_count_release_and_entry() {
    let out = run(
        "pub tx: Stream<u8>, n: State<u8>, pub r#rx: Stream<u16>,",
        "",
        "",
    );
    has(
        &out,
        &[
            "outputs: &[], streams: &[
                ::sim_periph::model::StreamDef { name: \"tx\", ports: 1, place: |m, _| m.tx.place(),
                    count: |m, _| m.tx.count(), release: |m, _, seen| m.tx.release(seen), },
                ::sim_periph::model::StreamDef { name: \"rx\", ports: 1, place: |m, _| m.r#rx.place(),
                    count: |m, _| m.r#rx.count(), release: |m, _, seen| m.r#rx.release(seen), }],",
            "pub const fn __stream_tx() -> ::sim_periph::model::ModelStreamOutput<Model, u8> {
                ::sim_periph::model::ModelStreamOutput { stream: 0, index: 0, field: |m, _| &m.tx, } }",
            "pub const fn __stream_rx() -> ::sim_periph::model::ModelStreamOutput<Model, u16> {
                ::sim_periph::model::ModelStreamOutput { stream: 1, index: 0, field: |m, _| &m.r#rx, } }",
            "fn __visit_cells<V: ::sim_periph::model::ModelCellVisitor>(&mut self, v: &mut V) { let _ = &v;
                v.stream(&mut self.tx); v.cell(&mut self.n); v.stream(&mut self.r#rx); }",
            "fn __save_cells<V: ::sim_periph::model::CellReader>(&self, v: &mut V) { let _ = &v;
                v.stream(&self.tx); v.cell(&self.n); v.stream(&self.r#rx); }",
        ],
    );
    refused(
        "pub tx: Each<Line, Stream<u8>>,",
        "",
        "a port array of streams isn't built",
    );
}

/// The output list (`ModelDef::OUTPUT_PORTS`) names each output port in the order of the flat ports: the value
/// outputs, the streams (a group of acknowledges with its count of ports), then the clock outputs.
#[test]
fn the_output_list_names_the_value_stream_and_clock_outputs_in_port_order() {
    let out = run(
        "pub tx: Stream<u8>, #[sampled(clock = *self.hclk)] pub req: Each<Line, Handshake<Req>>,
         pub hclk: Polled<Clock>,",
        &format!(
            "{OUTPUTS} #[on_noted(req)] fn requested(&mut self, note: Note<Req>) {{}}
             #[continuous] fn ticks(&self) -> Counter {{ Counter::of() }}
             #[continuous] pub fn clk(&self) -> Clock {{ Clock::root() }}"
        ),
        "",
    );
    let p = "::sim_periph::PortInfo::wired";
    let list = format!(
        "const OUTPUT_PORTS: ::sim_periph::PortList = ::sim_periph::PortList::new(&[
            {p}(\"irq\", 1),
            {p}(\"event\", <Event as ::sim_periph::model::PortIndex>::COUNT),
            {p}(\"wave\", 1),
            {p}(\"tx\", 1),
            {p}(\"req\", <Line as ::sim_periph::model::PortIndex>::COUNT),
            {p}(\"clk\", 1)]);"
    );
    has(&out, &[&list]);
    let raw = run("pub r#rx: Stream<u16>,", "", "");
    has(&raw, &[&format!("{p}(\"rx\", 1)")]);
    let none = run("pub a: Sampled<bool>,", "", "");
    assert!(!none.contains("OUTPUT_PORTS"), "{none}");
}

#[test]
fn a_value_output_is_a_view_of_self_with_at_most_an_index() {
    let view = "is a view: it takes `&self`";
    refused("", "pub fn irq(&mut self) -> Level { Level::Low }", view);
    refused("", "pub fn irq(self) -> Level { Level::Low }", view);
    refused("", "pub fn irq() -> Level { Level::Low }", view);
    refused(
        "",
        "pub fn irq(&self, a: u8, b: u8) -> Level { Level::Low }",
        "and, for a port array, its index",
    );
    refused("", "pub fn irq(&self) {}", "returns the wire's value");
}

#[test]
fn a_group_of_no_input_is_no_input() {
    let out = run(
        "x: Each<Line, (u8, u8)>, pub s: Each<Line, Stream<u8>>,",
        "",
        "",
    );
    assert!(!out.contains("const PORTS"), "{out}");
}

/// A model module with the reset kinds `System` and `Backup` and the fields `fields`.
fn with_kinds(fields: &str) -> String {
    let module = format!(
        "mod lamp {{ #[derive(ResetKind)] pub enum Reset {{ System, Backup }} pub struct Lamp;
            struct Model {{ {fields} }} }}"
    );
    callback(format!("{{}} {{ {module} }} {{ }}").parse().unwrap()).to_string()
}

#[test]
fn an_input_lists_the_reset_kinds_it_survives_by_their_index() {
    let out = with_kinds(
        "#[survives(Backup)] pub trg: Sampled<Level>, #[survives(System, Backup)] pub lines: Each<Line, Polled<bool>>,
        pub go: Sampled<u8>, kept: State<u8>,",
    );
    has(
        &out,
        &[
            "name: \"trg\", count: 1,",
            "survives: &[1] }",
            "survives: &[0, 1] }",
            "name: \"go\", count: 1, kind:",
            "survives: &[] }",
            "fn __reset_cells(&mut self, _kind: Reset)",
        ],
    );
}

#[test]
fn survives_on_a_port_names_a_kind_of_an_input() {
    let refused = |fields: &str, message: &str| {
        let out = with_kinds(fields);
        assert!(out.contains("compile_error"), "{out}");
        assert!(out.contains(message), "`{out}` lacks `{message}`");
    };
    refused(
        "#[survives(Deep)] pub trg: Sampled<Level>,",
        "names a kind of the reset enum",
    );
    refused(
        "#[survives(System)] pub s: Stream<u8>,",
        "on a port goes on an input",
    );
}

#[test]
fn a_sampled_stream_input_keeps_its_items_in_a_stream_slot() {
    let out = run(
        "pub trg: Sampled<Level>, pub samples: Sampled<Stream<u16>>,",
        "",
        "",
    );
    has(
        &out,
        &[
            "trg: ::sim_periph::model::Kept<Sampled<Level>>,",
            "samples: ::sim_periph::model::KeptStream<u16>,",
            "v.slot(0, &mut self.trg, &mut m.trg);",
            "v.stream(1, &mut self.samples, &mut m.samples);",
            "v.slot(&self.trg); v.stream(&self.samples);",
        ],
    );
}

#[test]
fn a_port_is_a_pub_field() {
    let message = "a port is a `pub` field of `Model`";
    for field in [
        "trg: Sampled<Level>,",
        "v: Polled<u8>,",
        "s: Stream<u8>,",
        "lines: Each<Line, Sampled<bool>>,",
        "dma: Requester<u8>,",
        "req: Handshake<u8>,",
        "sda: Pin<Sampled<Level>>,",
        "pub(crate) trg: Sampled<Level>,",
    ] {
        refused(field, "", message);
    }
    let kept = run(
        "c: State<u8>, e: Each<Line, State<u8>>, d: Deferral,",
        "",
        "",
    );
    assert!(!kept.contains(message), "a cell or a kept field: {kept}");
}

const NOTED: &str = "#[noted] pub irq: Each<Line, Polled<Level>>,
    #[noted] #[sampled(clock = *self.hclk)] pub req: Polled<bool>, pub hclk: Polled<Clock>,";

/// A `pub` noted reaction and a `pub` `#[catch_up]` method are no value outputs: the model has no output enum.
#[test]
fn a_pub_noted_reaction_or_catch_up_is_no_value_output() {
    let noted = run(
        NOTED,
        "#[on_noted(irq)] pub fn lines(&mut self, note: Note<Level>) {}
         #[on_noted(req)] pub fn reqs(&mut self) {}",
        "",
    );
    let catch_up = run(
        "d: Deferral,",
        "#[catch_up] pub fn up(&mut self, req: CatchUpRequest, bus: &mut dyn Bus) {}",
        "",
    );
    for out in [noted, catch_up] {
        assert!(!out.contains("compile_error"), "{out}");
        assert!(!out.contains("LampOutput"), "{out}");
    }
}

#[test]
fn a_noted_input_is_its_store_and_its_reaction_takes_one_note_per_call() {
    let out = run(
        NOTED,
        "#[on_noted(irq)] fn lines(&mut self, fx: &mut Effects, note: Note<Level>) {}
         #[on_noted(req)] fn reqs(&mut self) {}",
        "",
    );
    let store = "::sim_periph::model::noted::NotedLines";
    let noted = |name: &str, wake: &str| {
        format!(
            "::sim_periph::model::InputDef {{ name: \"{name}\", count: {},
                kind: ::sim_periph::model::InputKind::Noted {{ wake: {wake}, noted: Model::__noted_{name},
                drain: Model::__drain_{name}, rejoin: Model::__rejoin_{name}, }}, survives: &[] }}",
            if name == "irq" { "<Line as ::sim_periph::model::PortIndex>::COUNT" } else { "1" },
        )
    };
    has(
        &out,
        &[
            &format!("pub(super) irq: {store}<Level>, pub(super) req: {store}<bool>, pub(super) hclk: Polled<Clock>,"),
            "const _: ::core::marker::PhantomData<Each<Line, Polled<Level>>> = ::core::marker::PhantomData;
             const _: ::core::marker::PhantomData<Polled<bool>> = ::core::marker::PhantomData;",
            &format!(
                "let irq = {store}::new(<Line as ::sim_periph::model::PortIndex>::COUNT, \
                 &::core::default::Default::default());"
            ),
            &format!("let req = {store}::new(1, &::core::default::Default::default());"),
            "v.noted(&mut self.irq); v.noted(&mut self.req); v.cell(self.hclk.cell());",
            "fn __rejoin_irq(&mut self, at: ::sim_periph::Instant) { self.irq.rejoin(at); }",
            "v.noted(&self.irq); v.noted(&self.req); v.cell(self.hclk.cell_ref());",
            &noted("irq", "::core::option::Option::None"),
            &noted("req", "::core::option::Option::Some(Model::__sampling_req)"),
            "fn __noted_irq(&self) -> bool { self.irq.is_noted() }",
            &format!(
                "fn __drain_irq(&mut self, fx: &mut ::sim_periph::model::Effects<'_>) {{
                    while let ::core::option::Option::Some(note) = {store}::pop(&mut self.irq) {{
                        self.lines(fx, note);
                    }}
                }}"
            ),
            &format!(
                "fn __drain_req(&mut self, _fx: &mut ::sim_periph::model::Effects<'_>) {{
                    while let ::core::option::Option::Some(_) = {store}::pop(&mut self.req) {{
                        self.reqs();
                    }}
                }}"
            ),
            "fn __sampling_req(&self) -> ::sim_periph::Anchored<::sim_periph::Clock> { *self.hclk }",
            "fn irq(&self, port: <Line as ::sim_periph::model::PortIndex>::Key)
                -> ::sim_periph::InputHandle<Lamp, Level>",
            "type Inputs = ();",
            "reactions: &[],",
        ],
    );
    assert!(!out.contains("on_noted"), "the attribute is taken off");
    assert!(
        !squash(&out).contains("#[noted]"),
        "the attribute is taken off"
    );
}

#[test]
fn a_noted_attribute_goes_once_on_a_polled_input() {
    let place = "`#[noted]` goes on a polled input";
    refused("#[noted] pub t: Sampled<u8>,", "", place);
    refused("#[noted] c: State<u8>,", "", place);
    refused("#[noted] pub s: Stream<u8>,", "", place);
    refused(
        "#[noted] #[noted] pub v: Polled<u8>,",
        "",
        "a field has one `#[noted]`",
    );
    refused("#[noted(x)] pub v: Polled<u8>,", "", "compile_error");
    let wake = "or as the wake clock `#[sampled(clock = <expr>)]` on a noted one";
    refused(
        "#[noted] #[sampled(edges = 2)] pub v: Polled<u8>,",
        "",
        wake,
    );
    refused("#[noted] #[sampled()] pub v: Polled<u8>,", "", wake);
    refused(
        "#[noted] #[sampled(clock = *self.hclk, edges = 2)] pub v: Polled<u8>, pub hclk: Polled<Clock>,",
        "",
        wake,
    );
    refused(
        "#[sampled(clock = *self.hclk)] pub v: Polled<u8>, pub hclk: Polled<Clock>,",
        "",
        wake,
    );
}

#[test]
fn a_noted_input_has_one_on_noted_reaction() {
    let fields = "#[noted] pub v: Polled<u8>, pub w: Polled<u8>, pub t: Sampled<u8>,";
    let ok = "#[on_noted(v)] fn f(&mut self) {}";
    refused(
        fields,
        "",
        "a noted input has one `#[on_noted(x)]` reaction, which takes its changes",
    );
    refused(
        fields,
        &format!("{ok} #[on_noted(v)] fn g(&mut self) {{}}"),
        "a noted input has one `#[on_noted(x)]` reaction",
    );
    let names = "`#[on_noted(x)]` names a noted input of `Model`";
    refused(
        fields,
        &format!("{ok} #[on_noted(w)] fn g(&mut self) {{}}"),
        names,
    );
    refused(
        fields,
        &format!("{ok} #[on_noted(nope)] fn g(&mut self) {{}}"),
        names,
    );
    refused(fields, "#[on_noted(1)] fn f(&mut self) {}", "compile_error");
    refused(
        fields,
        "#[on_noted(v)] #[on_noted(v)] fn f(&mut self) {}",
        "a method has one `#[on_noted(..)]`",
    );
    let alone = "an `#[on_noted(..)]` method is no `#[on]`, read, or write method";
    refused(fields, "#[on_noted(v)] #[on(t)] fn f(&mut self) {}", alone);
    refused(
        fields,
        "#[on_noted(v)] #[read(CR)] fn f(&self) -> u32 { 0 }",
        alone,
    );
    let params = "a noted reaction takes `fx` and `note`, by name, in this order";
    for sig in [
        "fn f(&mut self, note: Note<u8>, fx: &mut Effects) {}",
        "fn f(&mut self, fx: &mut Effects, fx: &mut Effects) {}",
        "fn f(&mut self, x: u8) {}",
        "fn f(&mut self, (a, b): (u8, u8)) {}",
    ] {
        refused(fields, &format!("#[on_noted(v)] {sig}"), params);
    }
    refused(
        fields,
        &format!("{ok} #[on(v)] fn g(&mut self) {{}}"),
        "a noted input's changes go to its `#[on_noted(x)]` reaction, not to `#[on(x)]`",
    );
    let taken = run(
        fields,
        "#[on_noted(v)] fn f(&mut self, fx: &mut Effects) {}",
        "",
    );
    has(
        &taken,
        &["Some(_) = ::sim_periph::model::noted::NotedLines::pop(&mut self.v) { self.f(fx); }"],
    );
}

/// A requester with its wake clock, and a handshake sampled at its second edge.
const CONNECTORS: &str = "#[sampled(clock = *self.hclk)] pub dma: Requester<Req>,
    #[sampled(clock = *self.hclk, edges = 2)] pub req: Handshake<Req>, pub hclk: Polled<Clock>,";

#[test]
fn a_requester_takes_its_acknowledges_as_a_noted_input_and_its_request_is_its_pub_fn() {
    let out = run(
        CONNECTORS,
        "pub fn dma(&self) -> Req { Req::default() }
         #[on_noted(dma)] fn acked(&mut self, note: Note<()>) {}",
        "",
    );
    has(
        &out,
        &[
            "::sim_periph::model::InputDef { name: \"dma\", count: 1, kind: ::sim_periph::model::InputKind::Noted {
                wake: ::core::option::Option::Some(Model::__sampling_dma), noted: Model::__noted_dma,
                drain: Model::__drain_dma, rejoin: Model::__rejoin_dma, }, survives: &[] }",
            "fn __noted_dma(&self) -> bool { self.dma.is_noted() }",
            "fn __rejoin_dma(&mut self, _at: ::sim_periph::Instant) { self.dma.acks_mut().rejoin(); }",
            "while let ::core::option::Option::Some(note) = self.dma.acks_mut().pop() { self.acked(note); }",
            "dma: Requester<Req>,",
            "self.dma.acks_mut().visit(v);",
            "self.dma.read(v);",
            "::sim_periph::model::OutputDef { name: \"dma\", which: LampOutput::Dma, count: 1 }",
            "fn dma(&self) -> ::sim_periph::ConnectorHandle<Lamp, ::sim_periph::model::Requester<Req>>",
        ],
    );
    assert!(
        !squash(&out).contains(&squash("fn dma(&self) -> ::sim_periph::OutputHandle")),
        "the request has no output handle of its own, the connector's handle carries it: {out}"
    );
    let silent = run(CONNECTORS, "", "");
    has(
        &silent,
        &[
            "fn __drain_dma(&mut self, _fx: &mut ::sim_periph::model::Effects<'_>) {
            while let ::core::option::Option::Some(_) = self.dma.acks_mut().pop() { } }",
        ],
    );
}

#[test]
fn a_handshake_samples_its_request_through_its_sampled_half() {
    let out = run(
        CONNECTORS,
        "#[on(req)] fn requested(&mut self, change: &Change<Req>) {}",
        "",
    );
    has(
        &out,
        &[
            "::sim_periph::model::InputDef { name: \"req\", count: 1, kind: ::sim_periph::model::InputKind::Sampled {
                clock: ::core::option::Option::Some(Model::__sampling_req),
                edges: ::core::num::NonZeroU32::MIN.saturating_add(1), }, survives: &[] }",
            "req: ::sim_periph::model::Kept<::sim_periph::Sampled<Req>>,",
            "v.slot(1, &mut self.req, m.req.req_mut());",
            "self.req.visit(v);",
            "self.req.read(v);",
            "call.call.inputs().req.change(call.call.port())",
        ],
    );
}

#[test]
fn a_handshake_s_acknowledges_are_a_stream_output_and_its_handle_carries_both_halves() {
    let out = run(CONNECTORS, "", "");
    has(
        &out,
        &[
            "streams: &[::sim_periph::model::StreamDef { name: \"req\", ports: 1, place: |m, _| m.req.acks().place(),
                count: |m, _| m.req.acks().count(), release: |m, _, seen| m.req.release(seen), }]",
            "pub const fn __stream_req() -> ::sim_periph::model::ModelStreamOutput<Model, ::sim_periph::model::Ack> {
                ::sim_periph::model::ModelStreamOutput { stream: 0, index: 0, field: |m, _| m.req.acks(), } }",
            "pub fn req(&self) -> ::sim_periph::ConnectorHandle<Lamp, ::sim_periph::model::Handshake<Req>> {
                ::sim_periph::ConnectorHandle::of(&self.part, (Model::__input_req(), Model::__stream_req())) }",
        ],
    );
    assert!(
        !squash(&out).contains(&squash("OutputHandle<Lamp, ::sim_periph::Stream")),
        "the acknowledges have no stream handle of their own: {out}"
    );
}

#[test]
fn a_request_group_is_noted_with_a_group_of_acknowledge_streams_and_a_group_handle() {
    let out = run(
        "pub tx: Stream<u8>, #[sampled(clock = *self.hclk)] pub req: Each<Line, Handshake<Req>>,
         pub hclk: Polled<Clock>,",
        "#[on_noted(req)] fn requested(&mut self, note: Note<Req>) {}",
        "",
    );
    has(
        &out,
        &[
            "req: ::sim_periph::model::NotedHandshake<Line, Req>,",
            "let req = ::core::default::Default::default();",
            "::sim_periph::model::InputDef { name: \"req\", count: <Line as ::sim_periph::model::PortIndex>::COUNT,
                kind: ::sim_periph::model::InputKind::Noted {
                wake: ::core::option::Option::Some(Model::__sampling_req), noted: Model::__noted_req,
                drain: Model::__drain_req, rejoin: Model::__rejoin_req, }, survives: &[] }",
            "fn __noted_req(&self) -> bool { self.req.is_noted() }",
            "fn __rejoin_req(&mut self, at: ::sim_periph::Instant) { self.req.req_mut().rejoin(at); }",
            "while let ::core::option::Option::Some(note) =
                ::sim_periph::model::noted::NotedLines::pop(self.req.req_mut()) { self.requested(note); }",
            "self.req.visit(v);",
            "self.req.read(v);",
            "pub const fn __input_req(index: usize) -> ::sim_periph::model::ModelInput<Model, Req> {
                ::sim_periph::model::ModelInput { input: 0, index: index,
                field: ::sim_periph::model::InputField::Noted(|m: &mut Model| m.req.req_mut()) } }",
            "streams: &[
                ::sim_periph::model::StreamDef { name: \"tx\", ports: 1, place: |m, _| m.tx.place(),
                    count: |m, _| m.tx.count(), release: |m, _, seen| m.tx.release(seen), },
                ::sim_periph::model::StreamDef { name: \"req\",
                    ports: <Line as ::sim_periph::model::PortIndex>::COUNT,
                    place: |m, i| m.req.acks_at(i).place(),
                    count: |m, i| m.req.acks_at(i).count(),
                    release: |m, i, seen| m.req.release_at(i, seen), }],",
            "pub const fn __stream_req(index: usize)
                -> ::sim_periph::model::ModelStreamOutput<Model, ::sim_periph::model::Ack> {
                ::sim_periph::model::ModelStreamOutput { stream: 1, index: index,
                field: |m, i| m.req.acks_at(i), } }",
            "pub fn req(&self, port: <Line as ::sim_periph::model::PortIndex>::Key)
                -> ::sim_periph::ConnectorHandle<Lamp, ::sim_periph::model::Handshake<Req>> {
                ::sim_periph::ConnectorHandle::of_at(&self.part,
                |__i| (Model::__input_req(__i), Model::__stream_req(__i)),
                <Line as ::sim_periph::model::PortIndex>::key_at(port)) }",
        ],
    );
    refused(
        "pub req: Each<Line, Handshake<Req>>,",
        "",
        "a noted input has one `#[on_noted(x)]` reaction",
    );
    refused(
        "#[sampled(clock = *self.hclk, edges = 2)] pub req: Each<Line, Handshake<Req>>, pub hclk: Polled<Clock>,",
        "#[on_noted(req)] fn requested(&mut self) {}",
        "or a `Requester<R>`",
    );
}

#[test]
fn a_connector_is_one_field_its_attributes_those_of_its_input_half() {
    refused(
        "pub dma: Each<Line, Requester<Req>>,",
        "",
        "a port array of requesters isn't built",
    );
    refused(
        "#[noted] pub dma: Requester<Req>,",
        "",
        "`#[noted]` goes on a polled input",
    );
    refused(
        "#[sampled(clock = *self.hclk, edges = 2)] pub dma: Requester<Req>, pub hclk: Polled<Clock>,",
        "",
        "or a `Requester<R>`",
    );
}

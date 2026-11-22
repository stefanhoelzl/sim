//! Unit tests of the port handles (the behavior in a real crate is in `tests/compile/module/` and `sim-machine`'s
//! `tests/ports/`).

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

#[test]
fn each_input_and_each_value_output_gets_a_handle_named_after_it() {
    let out = run(
        "count: State<u8>, pub trg: Sampled<Level>, pub lines: Each<Line, Sampled<bool>>, pub vin: Polled<u16>,",
        "pub fn irq(&self) -> Level { Level::Low }
        pub fn event(&self, e: Event) -> Level { Level::Low }
        pub fn wave(&self) -> impl Timeline<Value = Level> + Copy + 'static { todo() }",
    );
    let key = "<Line as ::sim_periph::model::PortIndex>";
    has(
        &out,
        &[
            "impl Lamp {",
            "#[doc = \" The input `trg`: the end of a wire.\"]
            pub fn trg(&self) -> ::sim_periph::InputHandle<Lamp, Level> {
                ::sim_periph::InputHandle::of(&self.part, Model::__input_trg())
            }",
            &format!(
                "pub fn lines(&self, port: {key}::Key) -> ::sim_periph::InputHandle<Lamp, bool> {{
                    ::sim_periph::InputHandle::of_at(&self.part, Model::__input_lines, {key}::key_at(port))
                }}"
            ),
            "fn vin(&self) -> ::sim_periph::InputHandle<Lamp, u16> {
                ::sim_periph::InputHandle::of(&self.part, Model::__input_vin())
            }",
            "#[doc = \" The value output `irq`: `.to` wires it to inputs.\"]
            pub fn irq(&self) -> ::sim_periph::OutputHandle<Lamp, Level> {
                ::sim_periph::OutputHandle::of(&self.part, Model::__output_irq())
            }",
            "fn event(&self, port: <Event as ::sim_periph::model::PortIndex>::Key)
                -> ::sim_periph::OutputHandle<Lamp, Level> {
                ::sim_periph::OutputHandle::of_at(&self.part, Model::__output_event,
                    <Event as ::sim_periph::model::PortIndex>::key_at(port))
            }",
            "fn wave(&self) -> ::sim_periph::OutputHandle<Lamp, Level> {
                ::sim_periph::OutputHandle::of(&self.part, Model::__output_wave())
            }",
        ],
    );
}

#[test]
fn a_handle_has_the_visibility_of_its_description() {
    let module = "mod lamp { pub(crate) struct Lamp; struct Model { pub trg: Sampled<Level>, } }";
    let out = callback(format!("{{}} {{ {module} }} {{ }}").parse().unwrap()).to_string();
    has(&out, &["pub(crate) fn trg(&self)"]);
}

#[test]
fn a_model_without_ports_has_no_handles() {
    let out = run("count: State<u8>,", "fn helper(&self) -> bool { true }");
    assert!(!squash(&out).contains("implLamp{fn"), "{out}");
    assert!(!out.contains("Handle"), "{out}");
}

#[test]
fn a_value_output_that_changes_with_time_returns_a_timeline_of_its_value() {
    let refused = "returns `impl Timeline<Value = V>`";
    for returned in [
        "impl Copy",
        "impl Iterator<Item = u8>",
        "impl Timeline<u8>",
        "impl 'static + Timeline",
        "impl Seek<Value = u8>",
    ] {
        let out = run("", &format!("pub fn irq(&self) -> {returned} {{ todo() }}"));
        assert!(out.contains("compile_error"), "{returned}: {out}");
        assert!(
            out.contains(refused),
            "{returned}: `{out}` lacks `{refused}`"
        );
    }
}

#[test]
fn each_input_has_its_typed_entry_in_its_form() {
    let out = run(
        "pub trg: Sampled<Level>, pub vin: Polled<u16>, pub clk: Polled<Clock>,
         pub lines: Each<Line, Sampled<bool>>, #[noted] pub irq: Each<Line, Polled<Level>>,
         pub rx: Sampled<Stream<u8>>, pub levels: Each<Line, Polled<u8>>,",
        "#[on_noted(irq)] fn noted(&mut self) {}",
    );
    let p = "::sim_periph::model";
    has(
        &out,
        &[
            &format!(
                "pub const fn __input_trg() -> {p}::ModelInput<Model, <Level as {p}::Sampleable>::Held> {{ {p}::ModelInput {{ input: 0,
                index: 0, field: {p}::InputField::Sampled(|i: &mut LampInputs, m: &mut Model, p|
                i.trg.at(p, &mut m.trg)) }} }}"
            ),
            &format!(
                "pub const fn __input_vin() -> {p}::ModelInput<Model, <u16 as {p}::Pollable>::Source> {{
                {p}::ModelInput {{ input: 1, index: 0, field: {p}::InputField::Polled(|m: &mut Model, _|
                m.vin.cell()) }} }}"
            ),
            "pub const fn __input_clk()",
            &format!(
                "pub const fn __input_lines(index: usize) -> {p}::ModelInput<Model, <bool as {p}::Sampleable>::Held> {{
                {p}::ModelInput {{ input: 3, index: index,"
            ),
            &format!(
                "pub const fn __input_irq(index: usize) -> {p}::ModelInput<Model, Level> {{
                {p}::ModelInput {{ input: 4, index: index,
                field: {p}::InputField::Noted(|m: &mut Model| &mut m.irq) }} }}"
            ),
            &format!(
                "pub const fn __input_rx() -> {p}::ModelStream<Model, u8> {{ {p}::ModelStream {{ input: 5,
                field: {p}::StreamInput::Sampled((|i: &mut LampInputs| &mut i.rx, |m: &mut Model|
                &mut m.rx)) }} }}"
            ),
            "pub fn rx(&self) -> ::sim_periph::InputHandle<Lamp, Stream<u8>> {
                ::sim_periph::InputHandle::stream(&self.part, Model::__input_rx()) }",
            "pub fn clk(&self) -> ::sim_periph::InputHandle<Lamp, Clock> {
                ::sim_periph::InputHandle::clock(&self.part, Model::__input_clk()) }",
            &format!(
                "pub const fn __input_levels(index: usize) -> {p}::ModelInput<Model, <u8 as {p}::Pollable>::Source> {{
                {p}::ModelInput {{ input: 6, index: index, field: {p}::InputField::Polled(|m: &mut Model, p|
                m.levels.port_mut(p).cell()) }} }}"
            ),
            "::sim_periph::InputHandle::of_at(&self.part, Model::__input_levels,",
        ],
    );
}

#[test]
fn a_requester_and_a_handshake_have_connector_handles_with_both_halves() {
    let out = run(
        "#[sampled(clock = *self.hclk)] pub dma: Requester<Req>, pub hclk: Polled<Clock>,
         pub req: Handshake<Req>, pub tx: Stream<u8>,",
        "pub fn dma(&self) -> Req { Req }",
    );
    let p = "::sim_periph::model";
    has(
        &out,
        &[
            &format!(
                "pub const fn __input_dma() -> {p}::ModelStream<Model, {p}::Ack> {{ {p}::ModelStream {{
                input: 0, field: {p}::StreamInput::Noted(|m: &mut Model| m.dma.acks_mut()) }} }}"
            ),
            &format!(
                "pub fn dma(&self) -> ::sim_periph::ConnectorHandle<Lamp, {p}::Requester<Req>> {{
                ::sim_periph::ConnectorHandle::of(&self.part, (Model::__input_dma(), Model::__output_dma())) }}"
            ),
            &format!(
                "pub const fn __input_req() -> {p}::ModelInput<Model, <Req as {p}::Sampleable>::Held> {{ {p}::ModelInput {{ input: 2,
                index: 0, field: {p}::InputField::Sampled(|i: &mut LampInputs, m: &mut Model, p|
                i.req.at(p, m.req.req_mut())) }} }}"
            ),
            "pub fn tx(&self) -> ::sim_periph::OutputHandle<Lamp, ::sim_periph::Stream<u8>> {
                ::sim_periph::OutputHandle::stream(&self.part, Model::__stream_tx()) }",
            &format!(
                "pub fn req(&self) -> ::sim_periph::ConnectorHandle<Lamp, {p}::Handshake<Req>> {{
                ::sim_periph::ConnectorHandle::of(&self.part, (Model::__input_req(), Model::__stream_req())) }}"
            ),
        ],
    );
}

/// Every clock input handle carries its typed end: a sampled clock's, and in a polled clock group the element's.
#[test]
fn a_clock_input_and_a_clock_input_group_have_typed_handles() {
    let out = run(
        "pub c: Sampled<Clock>, pub lines: Each<Line, Polled<Clock>>,",
        "",
    );
    let p = "::sim_periph::model";
    has(
        &out,
        &[
            "pub fn c(&self) -> ::sim_periph::InputHandle<Lamp, Clock> {
                ::sim_periph::InputHandle::clock(&self.part, Model::__input_c()) }",
            &format!(
                "pub const fn __input_c() -> {p}::ModelInput<Model, <Clock as {p}::Sampleable>::Held> {{"
            ),
            "pub fn lines(&self, port: <Line as ::sim_periph::model::PortIndex>::Key)
                -> ::sim_periph::InputHandle<Lamp, Clock> {
                ::sim_periph::InputHandle::clock_at(&self.part, Model::__input_lines,
                <Line as ::sim_periph::model::PortIndex>::key_at(port)) }",
        ],
    );
    assert!(!out.contains("new_at"), "no handle of numbers only: {out}");
}

/// A stream input has no port array, so no handle of it lacks a typed end.
#[test]
fn a_stream_input_group_is_refused() {
    let out = run("pub rx: Each<Line, Sampled<Stream<u8>>>,", "");
    assert!(
        out.contains(
            "a stream input is one `Sampled<Stream<T>>` field: a port array of streams isn't built"
        ),
        "{out}"
    );
}

#[test]
fn a_pin_pair_has_a_pin_handle_typed_by_its_drive_and_its_drive_is_listed() {
    let out = run(
        "#[sampled(edges = 2)] pub sda: Pin<Sampled<Level>>, pub pads: Each<Line, Pin<Polled<Level>>>,",
        "pub fn sda(&self) -> Drive { todo() }
         pub fn pads(&self, n: Line) -> impl Timeline<Value = Drive> { todo() }",
    );
    let p = "::sim_periph::model";
    has(
        &out,
        &[
            &format!(
                "pub const fn __input_sda() -> {p}::ModelInput<Model, <Level as {p}::Sampleable>::Held> {{ {p}::ModelInput {{ input: 0,
                index: 0, field: {p}::InputField::Sampled(|i: &mut LampInputs, m: &mut Model, p|
                i.sda.at(p, m.sda.input_mut())) }} }}"
            ),
            &format!(
                "pub const fn __input_pads(index: usize) -> {p}::ModelInput<Model, <Level as {p}::Pollable>::Source> {{
                {p}::ModelInput {{ input: 1, index: index, field: {p}::InputField::Polled(|m: &mut Model, p|
                m.pads.port_mut(p).input_mut().cell()) }} }}"
            ),
            "pub fn sda(&self) -> ::sim_periph::PinHandle<Lamp, Drive> {
                ::sim_periph::PinHandle::of(&self.part, (Model::__input_sda(), Model::__output_sda())) }",
            "::sim_periph::PinHandle::of_at(&self.part, |__i| (Model::__input_pads(__i), Model::__output_pads(__i)),",
            "type Drives = (Drive, (Drive, ()));",
            "sda: ::sim_periph::model::Kept<::sim_periph::Sampled<Level>>,",
            "v.slot(0, &mut self.sda, m.sda.input_mut());",
            "v.sampled(self.sda.input_mut());",
            "v.cell(self.sda.input().cell_ref());",
            "v.cell(self.pads[__i].input_mut().cell());",
        ],
    );
    assert!(
        !squash(&out).contains("OutputHandle<Lamp,Drive>"),
        "the drives are the pins' output halves: {out}"
    );
}

#[test]
fn a_pin_pair_s_cell_of_the_resolution_is_visited_and_found_by_its_input() {
    let out = run(
        "count: State<u8>, pub sda: Pin<Sampled<Level>>, pub pads: Each<Line, Pin<Polled<Level>>>,",
        "pub fn sda(&self) -> Drive { todo() }
         pub fn pads(&self, n: Line) -> impl Timeline<Value = Drive> { todo() }",
    );
    has(
        &out,
        &[
            "v.sampled(self.sda.input_mut()); v.cell(self.sda.resolved_mut());",
            "v.cell(self.sda.input().cell_ref()); v.cell(self.sda.resolved_ref());",
            "v.cell(self.pads[__i].input_mut().cell()); v.cell(self.pads[__i].resolved_mut());",
            "v.cell(self.pads[__i].input().cell_ref()); v.cell(self.pads[__i].resolved_ref());",
            "fn pin_resolved(&mut self, input: u16, index: usize,)
                -> ::core::option::Option<&mut ::sim_periph::State<::sim_periph::Resolved>> {
                let _ = index;
                match input {
                    0 => ::core::option::Option::Some(self.sda.resolved_mut()),
                    1 => ::core::option::Option::Some(self.pads.port_mut(index).resolved_mut()),
                    _ => ::core::option::Option::None,
                }
            }",
        ],
    );
}

#[test]
fn a_pin_pair_s_resolution_is_read_by_its_input() {
    let out = run(
        "count: State<u8>, pub sda: Pin<Sampled<Level>>, pub pads: Each<Line, Pin<Polled<Level>>>,",
        "pub fn sda(&self) -> Drive { todo() }
         pub fn pads(&self, n: Line) -> impl Timeline<Value = Drive> { todo() }",
    );
    has(
        &out,
        &["fn pin_level(&self, input: u16, index: usize,) -> ::core::option::Option<::sim_periph::Resolved> {
            let _ = index;
            match input {
                0 => ::core::option::Option::Some(self.sda.resolved()),
                1 => self.pads.iter().nth(index).map(|(_, pin)| pin.resolved()),
                _ => ::core::option::Option::None,
            }
        }"],
    );
}

#[test]
fn a_polled_pin_pair_s_lazy_mark_is_found_by_its_input_and_its_reset_resolves_it() {
    let out = run(
        "count: State<u8>, pub sda: Pin<Sampled<Level>>, pub io: Pin<Polled<Level>>, \
         pub pads: Each<Line, Pin<Polled<Level>>>,",
        "pub fn sda(&self) -> Drive { todo() }
         pub fn io(&self) -> Drive { todo() }
         pub fn pads(&self, n: Line) -> impl Timeline<Value = Drive> { todo() }",
    );
    has(
        &out,
        &[
            "fn pin_lazy(&mut self, input: u16, index: usize,)
                -> ::core::option::Option<&mut ::core::option::Option<u32>> {
                let _ = index;
                match input {
                    1 => ::core::option::Option::Some(self.io.lazy_mut()),
                    2 => ::core::option::Option::Some(self.pads.port_mut(index).lazy_mut()),
                    _ => ::core::option::Option::None,
                }
            }",
            "fn resolve_lone_pins(&mut self) {
                if self.io.is_lazy() {
                    let drive = self.io();
                    self.io.resolve_alone(&drive);
                }
                for n in 0..<Line as ::sim_periph::model::PortIndex>::COUNT {
                    if let ::core::option::Option::Some(port) =
                        <Line as ::sim_periph::model::PortIndex>::from_index(n)
                        && self.pads.port_mut(n).is_lazy()
                    {
                        let drive = ::sim_periph::__private::value_now(&self.pads(port));
                        self.pads.port_mut(n).resolve_alone(&drive);
                    }
                }
            }",
        ],
    );
}

#[test]
fn a_model_with_only_sampled_pins_marks_and_resolves_none() {
    let out = run(
        "pub sda: Pin<Sampled<Level>>,",
        "pub fn sda(&self) -> Drive { todo() }",
    );
    assert!(
        !squash(&out).contains("fnpin_lazy"),
        "the default has none: {out}"
    );
    assert!(
        !squash(&out).contains("fnresolve_lone_pins"),
        "the default resolves none: {out}"
    );
}

#[test]
fn the_description_lists_the_ends_of_a_pin_and_of_each_element_of_a_pin_array() {
    let out = run(
        "pub sda: Pin<Sampled<Level>>, pub pads: Each<Line, Pin<Polled<Level>>>,",
        "pub fn sda(&self) -> Drive { todo() }
         pub fn pads(&self, n: Line) -> Drive { todo() }",
    );
    let of = "::sim_periph::describe::PinEnds::of";
    has(
        &out,
        &[&format!(
            "fn pin_ends() -> ::std::vec::Vec<::sim_periph::describe::PinEnds> {{
                let mut ends = ::std::vec::Vec::new();
                ends.push({of}((Model::__input_sda(), Model::__output_sda())));
                ends.extend((0..<Line as ::sim_periph::model::PortIndex>::COUNT)
                    .map(|__i| {of}((Model::__input_pads(__i), Model::__output_pads(__i)))));
                ends
            }}"
        )],
    );
}

#[test]
fn a_model_without_a_pin_pair_has_no_cell_of_a_resolution() {
    let out = run("pub trg: Sampled<Level>,", "");
    assert!(
        !squash(&out).contains("fnpin_resolved"),
        "the default has none: {out}"
    );
    assert!(
        !squash(&out).contains("fnpin_level"),
        "the default has none: {out}"
    );
    assert!(
        !squash(&out).contains("fnpin_ends"),
        "the default lists none: {out}"
    );
    has(&out, &["type Drives = ();"]);
}

#[test]
fn a_pin_pair_without_its_drive_and_an_array_of_sampled_pins_are_refused() {
    let out = run("pub sda: Pin<Sampled<Level>>,", "");
    assert!(
        out.contains("the pin pair `sda` has a `pub fn sda` that returns its drive"),
        "{out}"
    );
    let out = run("pub pads: Each<Line, Pin<Sampled<Level>>>,", "");
    assert!(
        out.contains("a port array of sampled pins isn't built"),
        "{out}"
    );
}

#[test]
fn a_pin_without_an_input_kind_is_no_input() {
    for field in ["pub sda: Pin,", "pub sda: Pin<[u8; 2]>,"] {
        let out = run(field, "");
        assert!(!out.contains("__input_sda"), "{field}: {out}");
    }
}

/// The expansion of a model module with the fields `fields` and the further items `items`.
fn run_items(fields: &str, items: &str) -> String {
    let module = format!("mod gtzc {{ pub struct Gtzc; struct Model {{ {fields} }} {items} }}");
    callback(format!("{{}} {{ {module} }} {{ }}").parse().unwrap()).to_string()
}

#[test]
fn a_position_fn_becomes_the_handle_of_its_name_and_leaves_model() {
    let out = run_items(
        "",
        "#[derive(PortIndex)] pub enum GtzcBus { Apb1, FlashObserver }
        impl Model {
            #[position]
            pub fn apb1(&self) -> GtzcBus { GtzcBus::Apb1 }
            /// The observer.
            #[position]
            pub fn observer(&self) -> GtzcBus { GtzcBus::FlashObserver }
        }
        impl MemoryAccessMiddlewareMut<Ahb> for Model {
            type Position = GtzcBus;
            fn request(&mut self, fx: &mut Effects, pos: GtzcBus, req: &Request<Ahb>) -> Route<Ahb> { todo!() }
        }",
    );
    let handle = |attrs: &str, method: &str, variant: &str| {
        format!(
            "#[doc = \" The middleware at position `{variant}`: `.with` puts it on the access path.\"]
            {attrs}
            pub fn {method}(&self) -> ::sim_periph::MiddlewareHandle<Gtzc, Ahb> {{
                ::sim_periph::MiddlewareHandle::at(&self.part, GtzcBus::{variant},
                    ::sim_periph::describe::ResponseStep::Default,)
            }}"
        )
    };
    has(
        &out,
        &[
            "impl Gtzc {",
            &handle("", "apb1", "Apb1"),
            &handle("#[doc = \" The observer.\"]", "observer", "FlashObserver"),
        ],
    );
    assert!(!out.contains("fn middleware"), "{out}");
    assert!(!out.contains("fn flash_observer"), "{out}");
    assert!(!out.contains("#[position]"), "{out}");
    assert!(
        !out.contains("{ GtzcBus::Apb1 }"),
        "the fn leaves `Model`: {out}"
    );
    assert!(
        !out.contains("GtzcOutput"),
        "a position fn is no value output: {out}"
    );
}

#[test]
fn a_unit_position_gets_the_middleware_handle_and_a_written_response_its_flag() {
    let out = run_items(
        "",
        "impl sim_periph::middleware::MemoryAccessMiddleware<Ahb> for Model {
            fn response(&self, pos: (), req: &Request<Ahb>, reply: Reply<u32, BusError>) -> Reply<u32, BusError> {
                reply
            }
            type Position = ();
        }",
    );
    has(
        &out,
        &[
            "#[doc = \" The middleware at its one position: `.with` puts it on the access path.\"]
            pub fn middleware(&self) -> ::sim_periph::MiddlewareHandle<Gtzc, Ahb> {
                ::sim_periph::MiddlewareHandle::at(&self.part, (),
                    ::sim_periph::describe::ResponseStep::Written,)
            }",
        ],
    );
}

#[test]
fn a_generic_middleware_gives_generic_handles() {
    let out = run_items(
        "",
        "impl<M: MemorySystem> MemoryAccessMiddleware<M> for Model where M: Copy { type Position = (); }",
    );
    has(
        &out,
        &[
            "pub fn middleware<M: MemorySystem>(&self) -> ::sim_periph::MiddlewareHandle<Gtzc, M> where M: Copy {",
        ],
    );
}

#[test]
fn a_master_gets_its_port_handle() {
    let out = run_items("", "impl MasterPorts for Model { type Port = GpdmaPort; }");
    let port = "<Model as ::sim_periph::middleware::MasterPorts>::Port";
    has(
        &out,
        &[&format!(
            "#[doc = \" The master port `port`: `m.port(&handle)` gives its `MasterPort` in the built machine.\"]
            pub fn port(&self, port: {port}) -> ::sim_periph::PortHandle<{port}> {{
                ::sim_periph::PortHandle::of::<Self>(&self.part, port)
            }}"
        )],
    );
}

#[test]
fn a_master_lists_its_master_ports_and_no_other_model_does() {
    let out = run_items("", "impl MasterPorts for Model { type Port = GpdmaPort; }");
    let port = "<Model as ::sim_periph::middleware::MasterPorts>::Port";
    has(
        &out,
        &[&format!(
            "fn master_ports() -> ::std::vec::Vec<&'static str> {{
                (0..<{port} as ::sim_periph::model::PortIndex>::COUNT)
                    .filter_map(<{port} as ::sim_periph::model::PortIndex>::from_index)
                    .map(::sim_periph::model::PortIndex::name)
                    .collect()
            }}"
        )],
    );
    let other = run_items(
        "",
        "impl MasterPorts for Other { type Port = (); } struct Other;",
    );
    assert!(!other.contains("master_ports"), "{other}");
}

#[test]
fn other_items_give_no_trait_handles() {
    let out = run_items(
        "",
        "impl Default for Model { fn default() -> Self { todo!() } }
        impl MemoryAccessMiddleware<Ahb> for Other { type Position = (); }
        impl MasterPorts for Other { type Port = (); }
        struct Other;",
    );
    assert!(!out.contains("Handle"), "{out}");
}

#[test]
fn a_middleware_without_its_memory_system_or_positions_is_refused() {
    for (items, message) in [
        (
            "impl MemoryAccessMiddleware for Model { type Position = (); }",
            "a middleware names its memory system: `MemoryAccessMiddleware<M>`",
        ),
        (
            "impl MemoryAccessMiddleware<'static> for Model { type Position = (); }",
            "a middleware names its memory system: `MemoryAccessMiddleware<M>`",
        ),
        (
            "impl MemoryAccessMiddleware<Ahb> for Model {}",
            "a middleware names its positions: `type Position = ..;`",
        ),
        (
            "impl MemoryAccessMiddleware<Ahb> for Model { type Position = Elsewhere; }",
            "a position is `()` or a `#[derive(PortIndex)]` enum of the model module",
        ),
        (
            "impl MemoryAccessMiddleware<Ahb> for Model { type Position = (u8,); }",
            "a position is `()` or a `#[derive(PortIndex)]` enum of the model module",
        ),
    ] {
        let out = run_items("", items);
        assert!(out.contains("compile_error"), "{items}: {out}");
        assert!(out.contains(message), "{items}: {out}");
    }
}

/// The expansion of the RCC-like module with the position enum `BusGate { Usart1, Tim2 }`, a middleware at it, and
/// the methods `methods` of `impl Model`.
fn run_gate(methods: &str) -> String {
    let items = format!(
        "#[derive(PortIndex)] pub enum BusGate {{ Usart1, Tim2 }}
        impl Model {{ {methods} }}
        impl MemoryAccessMiddleware<Ahb> for Model {{ type Position = BusGate; }}"
    );
    run_items("", &items)
}

#[track_caller]
fn refused(out: &str, message: &str) {
    assert!(out.contains("compile_error"), "{out}");
    assert!(out.contains(message), "`{message}` missing in {out}");
}

/// The handles of both positions of [`run_gate`].
const BOTH: &str = "#[position] pub fn usart1_bus(&self) -> BusGate { BusGate::Usart1 }
    #[position] pub fn tim2_bus(&self) -> BusGate { BusGate::Tim2 }";

#[test]
fn a_position_fn_names_its_handle_freely() {
    let out = run_gate(BOTH);
    has(
        &out,
        &[
            "pub fn usart1_bus(&self) -> ::sim_periph::MiddlewareHandle<Gtzc, Ahb> {
                ::sim_periph::MiddlewareHandle::at(&self.part, BusGate::Usart1,",
            "pub fn tim2_bus(&self) -> ::sim_periph::MiddlewareHandle<Gtzc, Ahb> {
                ::sim_periph::MiddlewareHandle::at(&self.part, BusGate::Tim2,",
        ],
    );
    assert!(!out.contains("fn usart1(&self)"), "{out}");
    assert!(!out.contains("compile_error"), "{out}");
}

#[test]
fn a_position_fn_of_another_form_is_refused() {
    let form = "a position handle is `#[position] pub fn <name>(&self) -> <Position> { <Position>::<Variant> }`";
    for usart1 in [
        "#[position] fn usart1_bus(&self) -> BusGate { BusGate::Usart1 }",
        "#[position] pub(crate) fn usart1_bus(&self) -> BusGate { BusGate::Usart1 }",
        "#[position(x)] pub fn usart1_bus(&self) -> BusGate { BusGate::Usart1 }",
        "#[position] #[position] pub fn usart1_bus(&self) -> BusGate { BusGate::Usart1 }",
        "#[position] pub fn usart1_bus(&mut self) -> BusGate { BusGate::Usart1 }",
        "#[position] pub fn usart1_bus(&self, n: u8) -> BusGate { BusGate::Usart1 }",
        "#[position] pub fn usart1_bus<T>(&self) -> BusGate { BusGate::Usart1 }",
        "#[position] pub const fn usart1_bus(&self) -> BusGate { BusGate::Usart1 }",
        "#[position] pub fn usart1_bus(&self) -> Other { BusGate::Usart1 }",
        "#[position] pub fn usart1_bus(&self) { BusGate::Usart1 }",
        "#[position] pub fn usart1_bus(&self) -> BusGate { crate::BusGate::Usart1 }",
        "#[position] pub fn usart1_bus(&self) -> BusGate { Usart1 }",
        "#[position] pub fn usart1_bus(&self) -> BusGate { BusGate::Usart1; }",
        "#[position] pub fn usart1_bus(&self) -> BusGate { let x = 1; BusGate::Usart1 }",
        "#[position] pub fn usart1_bus(&self) -> BusGate { if true { BusGate::Usart1 } else { BusGate::Tim2 } }",
        "#[position] pub fn usart1_bus(&self) -> BusGate { }",
    ] {
        let methods =
            format!("{usart1} #[position] pub fn tim2_bus(&self) -> BusGate {{ BusGate::Tim2 }}");
        refused(&run_gate(&methods), form);
    }
}

#[test]
fn each_variant_has_exactly_one_handle() {
    refused(
        &run_gate("#[position] pub fn usart1_bus(&self) -> BusGate { BusGate::Usart1 }"),
        "the position `Tim2` has its handle: \
         `#[position] pub fn <name>(&self) -> BusGate { BusGate::Tim2 }`",
    );
    let two = format!("{BOTH} #[position] pub fn usart1(&self) -> BusGate {{ BusGate::Usart1 }}");
    refused(
        &run_gate(&two),
        "the position `Usart1` has one handle: `usart1_bus` is its first",
    );
}

#[test]
fn a_position_fn_without_its_position_enum_is_refused() {
    let stray = "a `#[position]` fn returns a variant of the position enum of the model's middleware \
                 (`type Position = ()` has the handle `x.middleware()`)";
    let usart1 =
        "impl Model { #[position] pub fn usart1_bus(&self) -> BusGate { BusGate::Usart1 } }";
    for items in [
        usart1.to_owned(),
        format!("{usart1} impl MemoryAccessMiddleware<Ahb> for Model {{ type Position = (); }}"),
        format!(
            "{usart1} #[derive(PortIndex)] pub enum Side {{ Front }}
            impl Model {{ #[position] pub fn front(&self) -> Side {{ Side::Front }} }}
            impl MemoryAccessMiddleware<Ahb> for Model {{ type Position = Side; }}"
        ),
    ] {
        refused(&run_items("", &items), stray);
    }
}

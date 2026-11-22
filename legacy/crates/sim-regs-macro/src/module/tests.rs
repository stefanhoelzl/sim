//! Unit tests of the `#[model]` expansion (the behavior in a real crate is in `tests/compile/module/` and
//! `sim-periph`'s `tests/model.rs`).

use super::*;

/// Token text without spaces, for robust `contains` checks.
fn squash(s: &str) -> String {
    s.split_whitespace().collect()
}

/// The expansion of `module` with the register list `list`.
fn run(module: &str, list: &str) -> String {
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
fn fails(module: &str, list: &str, message: &str) {
    let out = run(module, list);
    assert!(out.contains("compile_error"), "{out}");
    assert!(out.contains(message), "`{out}` lacks `{message}`");
}

const LIST: &str = "CR @ 0x0 reset 0x2 {
        EN @ 0 rw;
        MODE @ 1:2 rw values { A = 0, B = 1, C = 2, D = 3 };
        DIV @ 8:8 rw;
        WIDE @ 16:12 rw;
        ALL @ 28:4 rw values { X = 0 };
    }
    SR @ 0x4 reset 0 survives(System) { FULL @ 0 ro; TC @ 1 rw + w1c; ERR @ 2 ro; }
    CH[4] @ 0x10 index Channel reset 0 { ON @ 0 rw; KEEP @ 1 rw survives(System, Backup); }
    LINES @ 0x20 reset 0 { L[8] @ 0 rw index Line; }";

/// `LIST` without its `survives`, for a model with one reset kind.
const ONE_KIND_LIST: &str = "CR @ 0x0 reset 0x2 {
        EN @ 0 rw;
        MODE @ 1:2 rw values { A = 0, B = 1, C = 2, D = 3 };
        DIV @ 8:8 rw;
        WIDE @ 16:12 rw;
        ALL @ 28:4 rw values { X = 0 };
    }
    SR @ 0x4 reset 0 { FULL @ 0 ro; TC @ 1 rw + w1c; ERR @ 2 ro; }
    CH[4] @ 0x10 index Channel reset 0 { ON @ 0 rw; KEEP @ 1 rw; }
    LINES @ 0x20 reset 0 { L[8] @ 0 rw index Line; }";

fn module(model_fields: &str, methods: &str) -> String {
    format!(
        "pub mod lamp {{
            #[derive(ResetKind)] pub enum Reset {{ System, Backup }}
            pub struct Lamp {{ fast: Feature, #[default(3)] depth: u8 }}
            struct Model {{ {model_fields} }}
            impl Model {{ {methods} }}
            impl Lamp {{ fn helper() {{}} }}
        }}"
    )
}

#[test]
fn the_attribute_hands_the_module_to_the_list_or_expands_it() {
    let out = model(
        &"regs = lamp_regs".parse().unwrap(),
        "mod lamp { pub struct Lamp; struct Model; }"
            .parse()
            .unwrap(),
    );
    has(
        &out.to_string(),
        &["lamp_regs! { @model { regs = lamp_regs } { mod lamp {"],
    );
    let out = model(
        &TokenStream::new(),
        "mod lamp { pub struct Lamp; struct Model; }"
            .parse()
            .unwrap(),
    )
    .to_string();
    has(
        &out,
        &[
            "impl ::sim_periph::model::Description for Lamp",
            "const REGISTERS: ::core::option::Option<::sim_periph::__private::MappedMemory<Self>> = \
             ::core::option::Option::None;",
        ],
    );
    let bad =
        |attr: &str| model(&attr.parse().unwrap(), "mod lamp {}".parse().unwrap()).to_string();
    assert!(bad("block = x").contains("each once"));
    for args in ["core, core", "regs = x, regs = y"] {
        assert!(bad(args).contains("each once"), "{args}");
    }
    assert!(bad("regs = x core").contains("expected `,`"));
    assert!(bad("regs = x more").contains("expected `,`"));
    has(
        &bad("regs = x, unmapped = Fault"),
        &["x! { @model { regs = x, unmapped = Fault } { mod lamp"],
    );
}

#[test]
fn the_options_handed_back_are_refused_when_unknown_repeated_or_malformed() {
    let refused = |args: &str| {
        callback(
            format!("{{ {args} }} {{ mod lamp {{}} }} {{}}")
                .parse()
                .unwrap(),
        )
        .to_string()
    };
    for args in [
        "x = A",
        "size = LanesSilent",
        "window = 0x400",
        "core, core",
        "regs = x, regs = y",
        "check = A::a, check = A::b",
        "unmapped = Fault, unmapped = RazWi",
    ] {
        assert!(refused(args).contains("each once"), "{args}");
    }
    assert!(refused("unmapped A").contains("expected `=`"));
    for args in ["regs = 4", "check = 3", "unmapped = 3"] {
        assert!(refused(args).contains("expected"), "{args}");
    }
    assert!(refused("4").contains("expected identifier"));
    assert!(refused("unmapped = A check = a").contains("expected `,`"));
}

#[test]
fn the_register_list_sets_the_window() {
    let module = module("", "");
    has(
        &run(&module, &format!("window 0x400; {LIST}")),
        &[
            "const WINDOW: ::core::option::Option<u32> = ::core::option::Option::Some(0x400);",
            "::core::option::Option::Some(::sim_periph::__private::registers::<Self>())",
        ],
    );
    let plain = run(&module, LIST);
    assert!(
        !plain.contains("const WINDOW"),
        "the default: the list's extent"
    );
}

#[test]
fn the_check_and_the_unmapped_policy_become_constants_and_the_check_takes_the_image_away() {
    let module = module("", "");
    let with = |args: &str| {
        callback(
            format!("{{ {args} }} {{ {module} }} {{ {LIST} }}")
                .parse()
                .unwrap(),
        )
        .to_string()
    };
    let checked = with("check = Model::check, unmapped = Fault");
    has(
        &checked,
        &[
            "const UNMAPPED: ::sim_periph::regs::Unmapped = ::sim_periph::regs::Unmapped::Fault;",
            "const CHECK: ::core::option::Option<fn(&Self, ::core::option::Option<::sim_periph::regs::Access>, \
             ::sim_periph::Attrs, bool,) -> ::core::result::Result<(), ::sim_periph::BusError>,> = \
             ::core::option::Option::Some(|model, at, attrs, write| { \
             ::sim_periph::__private::access_check(Model::check, model, at, attrs, write) });",
            "const IMAGE_HOOKS: &'static [u8] = &[::sim_periph::__private::checked_allowance(\
             ::sim_periph::__private::image_allowance((false, true, false), false)),",
        ],
    );
    let plain = run(&module, LIST);
    assert!(
        !plain.contains("UNMAPPED")
            && !plain.contains("CHECK")
            && !plain.contains("checked_allowance"),
        "the defaults: {plain}"
    );
}

#[test]
fn the_register_list_names_a_constant_per_register_in_its_module() {
    let module = module("", "");
    let out = callback(
        format!("{{ regs = crate::regs::lamp_regs, }} {{ {module} }} {{ {LIST} }}")
            .parse()
            .unwrap(),
    )
    .to_string();
    has(
        &out,
        &[
            "mod lamp_regs {",
            "pub(super) const CR: ::sim_periph::regs::RegId = super::__LampBlock::CR;",
            "pub(super) const SR: ::sim_periph::regs::RegId = super::__LampBlock::SR;",
            "pub(super) const CH: ::sim_periph::regs::RegArray = super::__LampBlock::CH;",
            "pub(super) const LINES: ::sim_periph::regs::RegId = super::__LampBlock::LINES;",
        ],
    );
    assert!(
        !run(&module, LIST).contains("mod lamp_regs"),
        "no list name"
    );
}

/// A core's module: its description and a model with the processor clock input `clock`.
fn core_module(clock: &str) -> String {
    format!("pub mod cpu {{ pub struct Cpu {{}} struct Model {{ {clock} }} }}")
}

#[test]
fn the_core_argument_goes_through_the_register_list() {
    let out = model(
        &"core, regs = cpu_regs".parse().unwrap(),
        core_module("").parse().unwrap(),
    );
    has(
        &out.to_string(),
        &["cpu_regs! { @model { core, regs = cpu_regs } { pub mod cpu {"],
    );
    let out = model(
        &"regs = cpu_regs, core".parse().unwrap(),
        core_module("").parse().unwrap(),
    );
    has(
        &out.to_string(),
        &["cpu_regs! { @model { regs = cpu_regs, core } {"],
    );
}

#[test]
fn the_description_of_a_core_hands_itself_to_the_build_as_a_core() {
    let clock = "pub processor_clock: Polled<Clock>,";
    let out = callback(
        format!("{{ core }} {{ {} }} {{}}", core_module(clock))
            .parse()
            .unwrap(),
    );
    has(
        &out.to_string(),
        &[
            "fn visit_part<V: ::sim_periph::model::PartVisitor<Self>>(visitor: V) -> V::Out",
            "visitor.core(Model::__input_processor_clock())",
            "impl ::sim_periph::CoreType for Cpu {}",
        ],
    );
    let out = model(&TokenStream::new(), core_module(clock).parse().unwrap()).to_string();
    assert!(!out.contains("visit_part"), "not a core: {out}");
    assert!(!out.contains("CoreType"), "not a core: {out}");
}

#[test]
fn a_core_has_one_polled_processor_clock() {
    let message = "has its processor clock as `pub processor_clock: Polled<Clock>`";
    for clock in [
        "",
        "pub processor_clock: Sampled<Clock>,",
        "pub processor_clock: Each<Line, Polled<Clock>>,",
    ] {
        let out = callback(
            format!("{{ core }} {{ {} }} {{}}", core_module(clock))
                .parse()
                .unwrap(),
        );
        assert!(out.to_string().contains(message), "{clock}: {out}");
    }
}

#[test]
fn the_description_gets_a_typestate_builder() {
    let out = run(&module("", ""), LIST);
    has(
        &out,
        &[
            "pub struct Lamp { params: LampParams, part: ::std::rc::Rc<::sim_periph::describe::PartState>, }",
            "pub struct __MissingFast;",
            "pub type Complete = (Feature,);",
            "pub fn builder() -> LampBuilder<(__MissingFast,)> { \
             LampBuilder { required: (__MissingFast,), depth: 3, } }",
            "pub fn fast(self, fast: Feature) -> LampBuilder<(Feature,)> { let (_,) = self.required;",
            "pub fn depth(self, depth: u8) -> Self { Self { depth, ..self } }",
            "impl LampBuilder<Complete> {",
            "part: ::sim_periph::describe::PartState::new(),",
        ],
    );
    assert!(
        !out.contains("Default for Lamp"),
        "a required parameter: no Default"
    );
    let out = run(
        "mod lamp { pub struct Lamp { #[default(1)] a: u8 } struct Model {} }",
        "",
    );
    has(
        &out,
        &[
            "impl ::core::default::Default for Lamp",
            "pub type Complete = ();",
        ],
    );
    let out = run(
        "mod gpio_port { pub struct GpioPort { a: u8, b: u8 } struct Model; }",
        "",
    );
    has(
        &out,
        &[
            "impl<S0, S1> GpioPortBuilder<(S0, S1,)>",
            "-> GpioPortBuilder<(S0, u8,)> { let (s0, _,)",
        ],
    );
    let out = run("mod r#type { pub struct Type; struct Model; }", "");
    has(&out, &["pub struct Type"]);
}

#[test]
fn model_holds_parameters_cells_and_the_block() {
    let out = run(
        &module(
            "#[default(*self.depth * 2)] level: State<u8>, #[survives(System)] kept: State<u32>, seen: Stamp, \
             each: Each<Channel, State<u16>>, pub trg: Sampled<Level>, pub pins: Each<Line, Polled<Level>>",
            "",
        ),
        LIST,
    );
    has(
        &out,
        &[
            "pub struct Model { pub(super) fast: ::sim_periph::__private::Param<Feature>, \
             pub(super) depth: ::sim_periph::__private::Param<u8>,",
            "pub(super) trg: Sampled<Level>, pub(super) pins: Each<Line, Polled<Level>>, \
             pub(super) __regs: __LampBlock, pub(super) __reset: ::sim_periph::model::ResetRequest, }",
            "let level = ::sim_periph::__private::CellInit::init({ let depth = &depth; *(*depth) * 2 });",
            "let seen = ::sim_periph::__private::CellInit::init(());",
            "let trg = ::core::default::Default::default();",
            "if !::core::matches!(kind, Reset::System) { ::sim_periph::__private::CellInit::reset(&mut self.kept,",
            "pub fn reset(&mut self, kind: Reset) { :: sim_periph :: __private :: resolve_lone_pins(self); \
             self.__reset_cells(kind); :: sim_periph :: __private :: restart_anchors(self, kind); \
             self.__reset.request(kind); }",
            "reset_word(&mut self.__regs, 1, 0x0, match kind { Reset::System => 7u32, _ => 0 }, 0);",
            "reset_word(&mut self.__regs, 2, 0x0, \
             match kind { Reset::System => 2u32, Reset::Backup => 2u32, _ => 0 }, 0);",
            "reset_word(&mut self.__regs, 0, 0x2, 0, 0);",
            "type Reset = Reset;",
            "#[doc = \" `C`.\"] C = 2u32,",
        ],
    );
    let out = run(
        "mod lamp { pub struct Lamp; /// Doc.\n struct Model { a: State<u8> } }",
        "R @ 0 reset 0 { F @ 0 rw; }",
    );
    has(
        &out,
        &[
            "fn __reset_cells(&mut self, _kind: ())",
            "pub fn reset(&mut self) { :: sim_periph :: __private :: resolve_lone_pins(self); \
             self.__reset_cells(()); :: sim_periph :: __private :: restart_anchors(self, ()); \
             self.__reset.request(()); }",
        ],
    );
    assert!(
        !out.contains("The model, created"),
        "the author's docs stay"
    );
}

#[test]
fn field_paths_become_field_cells() {
    let out = run(
        &module(
            "",
            "fn f(&mut self, c: Channel, n: Line) {
                *self.cr.en = true;
                *self.cr.div += 1;
                let _ = &mut *self.cr.wide;
                *self.sr.tc = false;
                *self.sr.err = true;
                let _ = *self.sr.err;
                *self.ch[c].on = *self.lines.l[n];
                let _ = *self.cr.all;
                let _ = (*self.cr.mode, self.other.x, self.cr.nope, other.cr.en, self.ch.on, self.cr.0);
            }",
        ),
        LIST,
    );
    has(
        &out,
        &[
            "*::sim_periph::__private::field_mut::<bool, _>(&mut self.__regs, 0, 0, 1u32) = true;",
            "*::sim_periph::__private::field_mut::<u8, _>(&mut self.__regs, 0, 8, 8u32) += 1;",
            "&mut *::sim_periph::__private::field_mut::<u16, _>(&mut self.__regs, 0, 16, 12u32)",
            "*::sim_periph::__private::field_mut::<bool, _>(&mut self.__regs, 1, 1, 1u32) = false;",
            "*::sim_periph::__private::field_mut::<bool, _>(&mut self.__regs, 1, 2, 1u32) = true;",
            "*::sim_periph::__private::field::<bool, _>(&self.__regs, 1, 2, 1u32);",
            "field_mut::<bool, _>(&mut self.__regs, \
             { let table: &[_; <Channel as ::sim_periph::model::PortIndex>::COUNT] = &[2, 3, 4, 5]; table }\
             [::sim_periph::__private::element::<Channel>(c)], 0, 1u32) = \
             *::sim_periph::__private::field::<bool, _>(&self.__regs, 6, \
             { let table: &[_; <Line as ::sim_periph::model::PortIndex>::COUNT] = \
             &[0, 1, 2, 3, 4, 5, 6, 7]; table }[::sim_periph::__private::element::<Line>(n)], 1u32);",
            "field::<u8, _>(&self.__regs, 0, 28, 4u32)",
            "field::<CrMode, _>(&self.__regs, 0, 1, 2u32), self.other.x, self.cr.nope, other.cr.en, self.ch.on, \
             self.cr.0",
        ],
    );
}

/// A field path in the index of another becomes a field cell too, in the register's index and in the field's.
#[test]
fn a_field_path_inside_an_index_becomes_a_field_cell() {
    let out = run(
        &module(
            "",
            "fn f(&mut self) { *self.ch[*self.cr.div].on = *self.lines.l[usize::from(*self.cr.wide)]; }",
        ),
        LIST,
    );
    has(
        &out,
        &[
            "[::sim_periph::__private::element::<Channel>(*::sim_periph::__private::field::<u8, _>(&self.__regs, 0, 8, \
             8u32))], 0, 1u32) =",
            "[::sim_periph::__private::element::<Line>(usize::from(\
             *::sim_periph::__private::field::<u16, _>(&self.__regs, 0, 16, 12u32)))], 1u32);",
        ],
    );
}

#[test]
fn an_element_table_is_borrowed_so_an_access_builds_no_array() {
    let out = run(
        &module("", "fn f(&self, n: Line) { let _ = *self.lines.l[n]; }"),
        LIST,
    );
    has(
        &out,
        &[
            "{ let table: &[_; <Line as ::sim_periph::model::PortIndex>::COUNT] = &[0, 1, 2, 3, 4, 5, 6, 7]; table }",
        ],
    );
    assert!(
        !squash(&out).contains(&squash("COUNT] = [0, 1")),
        "no array value per access"
    );
}

#[test]
fn read_and_write_methods_move_into_the_hidden_trait() {
    let out = run(
        &module(
            "",
            "#[read(SR.FULL)] pub fn full(&self) -> bool { *self.sr.full }
             #[read(SR.ERR)] fn err(&self) -> bool { true }
             #[write(CR.DIV)] fn div(&mut self, req: FieldWrite<LampCr, u8>) { *self.cr.div = req.written(); }
             #[read(CH[n])] fn ch(&self, n: usize) -> u32 { 0 }
             #[read(LINES.L[n])] fn l(&self, n: usize) -> bool { true }
             #[read(CR.EN)] fn en(&mut self) -> bool { true }
             #[write(CR)] fn cr(&mut self, req: LampCrWrite) {}
             fn plain(&self) -> bool { self.sr().full() }",
        ),
        LIST,
    );
    has(
        &out,
        &[
            "mod __hooks { use super::*; pub(super) trait Hooks { fn full(&self) -> bool;",
            "fn full(&self) -> bool { *self.sr.full }",
            "pub struct __SrView<'a>(&'a Model);",
            "pub fn full(&self) -> bool { <Model as __hooks::Hooks>::full(self.0) }",
            "pub fn err(&self) -> bool { <Model as __hooks::Hooks>::err(self.0) }",
            "fn sr(&self) -> __SrView<'_> { __SrView(self) }",
            "fn plain(&self) -> bool { self.sr().full() }",
        ],
    );
    assert!(!out.contains("__CrView"), "a read action: no accessor");
    assert!(!out.contains("__ChView"), "an array: no accessor");
    assert!(
        !out.contains("__LinesView"),
        "a field array's method: no accessor"
    );
}

/// The port table numbers the inputs, the value outputs, and the streams in 16 bits: a position past `u16::MAX` is
/// refused, not numbered `u16::MAX`.
#[test]
fn a_position_past_16_bits_is_refused() {
    let span = proc_macro2::Span::call_site();
    assert_eq!(position(65535, span, "inputs").unwrap(), u16::MAX);
    let refused = position(65536, span, "streams").unwrap_err().to_string();
    assert_eq!(
        refused,
        "a model has at most 65536 streams: the port table numbers them in 16 bits"
    );
}

#[test]
fn malformed_modules_are_refused() {
    fails("mod lamp;", "", "with its items inline");
    fails(
        "mod lamp { struct Model; }",
        "",
        "holds its description, `pub struct Lamp`",
    );
    fails("mod lamp { pub struct Lamp; }", "", "holds `struct Model`");
    fails(
        "mod lamp { pub struct Lamp<T>(T); struct Model; }",
        "",
        "a description has no generics",
    );
    fails(
        "mod lamp { pub struct Lamp(u8); struct Model; }",
        "",
        "named fields",
    );
    fails(
        "mod lamp { pub struct Lamp { #[default(1)] #[default(2)] a: u8 } struct Model; }",
        "",
        "at most one",
    );
    fails(
        "mod lamp { pub struct Lamp; struct Model<T>(T); }",
        "",
        "`Model` has no generics",
    );
    fails(
        "mod lamp { pub struct Lamp; struct Model(u8); }",
        "",
        "`Model` has named fields",
    );
    fails(
        "mod lamp { pub struct Lamp; struct Model { a: u8 } }",
        "",
        "is a cell",
    );
    fails(
        "mod lamp { pub struct Lamp; struct Model { a: [u8; 2] } }",
        "",
        "is a cell",
    );
    fails(
        "mod lamp { pub struct Lamp { a: u8 } struct Model { a: State<u8> } }",
        "",
        "the name of a parameter",
    );
    fails(
        "mod lamp { pub struct Lamp; struct Model { #[default(1)] a: Stamp } }",
        "",
        "gives a `State` cell",
    );
}

/// A `survives` names a reset kind: in a model with one kind only (no reset enum), one on a cell, on a register of
/// the list, or on a field of the list is refused with one message, not dropped.
#[test]
fn a_survives_in_a_model_with_one_kind_is_refused_wherever_it_stands() {
    for (module, list) in [
        (
            "mod lamp { pub struct Lamp; struct Model { #[survives(A)] a: State<u8> } }",
            "",
        ),
        (
            "mod lamp { pub struct Lamp; struct Model {} }",
            "CR @ 0 reset 0 survives(A) { EN @ 0 rw; }",
        ),
        (
            "mod lamp { pub struct Lamp; struct Model {} }",
            "CR @ 0 reset 0 { EN @ 0 rw; DIV @ 1 rw survives(A); }",
        ),
    ] {
        fails(
            module,
            list,
            "`survives` names a reset kind: the model has one kind only",
        );
    }
}

/// A second description, `struct Model`, or reset-kind enum is refused, not taken in place of the first.
#[test]
fn a_part_of_the_module_is_there_once() {
    fails(
        "mod lamp { pub struct Lamp; pub struct Lamp; struct Model; }",
        "",
        "a model module holds one description",
    );
    fails(
        "mod lamp { pub struct Lamp; struct Model; struct Model; }",
        "",
        "a model module holds one `struct Model`",
    );
    fails(
        "mod lamp { #[derive(ResetKind)] enum A { X } #[derive(ResetKind)] enum B { Y } \
         pub struct Lamp; struct Model; }",
        "",
        "a model has one `#[derive(ResetKind)]` enum",
    );
}

#[test]
fn a_field_of_model_is_a_cell_or_a_port_with_each_attribute_once() {
    fails(
        "mod lamp { pub struct Lamp; struct Model { #[default(1)] #[default(2)] a: State<u8> } }",
        "",
        "a field has one `#[default]`",
    );
    // `Anchors` is no field type of `Model` (the anchors of `#[continuous]` methods are a hidden field), and a port
    // array is an `Each` of a port.
    for field in [
        "a: Anchors",
        "a: Each<Line, Anchors>",
        "a: Each<Line, u8>",
        "a: Each<Line>",
    ] {
        fails(
            &format!("mod lamp {{ pub struct Lamp; struct Model {{ {field} }} }}"),
            "",
            "is a cell",
        );
    }
}

#[test]
fn malformed_methods_are_refused() {
    let list = "R @ 0 reset 0 { F @ 0 ro; } A[2] @ 4 reset 0 { E[2] @ 0 rw; }";
    let method = |m: &str| {
        run(
            &format!("mod lamp {{ pub struct Lamp; struct Model; impl Model {{ {m} }} }}"),
            list,
        )
    };
    let refused = |m: &str, message: &str| {
        let out = method(m);
        assert!(out.contains(message), "`{out}` lacks `{message}`");
    };
    refused("#[read(X)] fn x(&self) {}", "no such register");
    refused("#[read(R.X)] fn x(&self) {}", "no such field");
    refused("#[read(A)] fn x(&self) {}", "a register array is named");
    refused("#[read(A[n].E)] fn x(&self) {}", "a field array is named");
    refused(
        "#[write(R)] fn x(&mut self) {}",
        "without bus-writable bits",
    );
    refused(
        "#[write(R.F)] fn x(&mut self) {}",
        "without bus-writable bits",
    );
    refused(
        "#[read(R)] #[write(R)] fn x(&self) {}",
        "one `#[read]` or `#[write]`",
    );
}

#[test]
fn reset_kinds_derive_their_traits() {
    let out = derive_reset_kind("enum Reset { System, Backup }".parse().unwrap()).to_string();
    has(
        &out,
        &[
            "const ALL: &'static [Self] = &[Self::System, Self::Backup];",
            "match self { Self::System => 0usize, Self::Backup => 1usize, }",
        ],
    );
    let refused = |item: &str| derive_reset_kind(item.parse().unwrap()).to_string();
    assert!(refused("struct Reset;").contains("is for a fieldless enum"));
    assert!(refused("enum Reset { A(u8), B }").contains("a reset kind has no fields"));
    assert!(refused("enum Reset {}").contains("one or more kinds"));
    has(
        &refused("enum Reset { System }"),
        &["match self { Self::System => 0usize, }"],
    );
    let kinds = |n: usize| {
        let kinds: Vec<String> = (0..n).map(|k| format!("K{k}")).collect();
        format!("enum Reset {{ {} }}", kinds.join(", "))
    };
    assert!(refused(&kinds(65)).contains("at most 64 kinds"));
    has(&refused(&kinds(64)), &["Self::K63 => 63usize,"]);
}

#[test]
fn every_attribute_and_field_form_is_taken() {
    let out = run(
        "mod lamp {
            #[derive(Hash, ResetKind)] enum Reset { A, B }
            pub struct Lamp { /// Doc.\n a: u8 }
            struct Model { /// Doc.\n #[survives(A)] x: State<u8>, pub y: Sampled<'static, Level> }
            impl Model {
                const N: u8 = 1;
                fn f(&mut self) { self.cr.en.clear(1); *self.sr.tc = true; let _ = (self.lines.l, self.0.x); }
            }
        }",
        "CR @ 0 reset 0 { EN @ 0 rw survives(A); DIV @ 1 rw survives(A); }
         SR @ 4 reset 0 { TC @ 0 rw + w1c; } LINES @ 8 reset 0 { L[2] @ 0 rw; }",
    );
    has(
        &out,
        &[
            "#[doc = \" Doc.\"] a: u8,",
            "#[doc = \" Doc.\"] pub(super) x: State<u8>,",
            "const N: u8 = 1;",
            "field::<bool, _>(&self.__regs, 0, 0, 1u32).clear(1);",
            "*::sim_periph::__private::field_mut::<bool, _>(&mut self.__regs, 1, 0, 1u32) = true;",
            "let _ = (self.lines.l, self.0.x);",
            "Reset::A => 3u32,",
            // A private reset-kind enum becomes `pub`: the description's `ModelDef` names it.
            "#[derive(Hash, ResetKind)] pub enum Reset { A, B }",
        ],
    );
}

#[test]
fn malformed_attributes_are_refused() {
    let attr =
        |args: &str, item: &str| model(&args.parse().unwrap(), item.parse().unwrap()).to_string();
    assert!(attr("", "fn f() {}").contains("expected `mod`"));
    assert!(attr("regs x", "mod m {}").contains("expected `=`"));
    fails(
        "mod lamp { pub struct Lamp; struct Model { #[default] a: State<u8> } }",
        "",
        "expected attribute arguments",
    );
    fails(
        "mod lamp { #[derive(ResetKind)] enum R { A, B } pub struct Lamp; struct Model { #[survives] a: State<u8> } }",
        "",
        "expected attribute arguments",
    );
    fails(
        "mod lamp { pub struct Lamp { #[default] a: u8 } struct Model; }",
        "",
        "expected attribute arguments",
    );
    let list = "R @ 0 reset 0 { F @ 0 rw; }";
    for target in ["", "R[]", "R[1]", "R.", "R.F[]", "1"] {
        let module = format!(
            "mod lamp {{ pub struct Lamp; struct Model; impl Model {{ #[read({target})] fn x(&self) {{}} }} }}"
        );
        assert!(
            run(&module, list).contains("compile_error"),
            "`{target}` taken"
        );
    }
}

#[test]
fn a_default_binds_each_parameter_it_reads_once() {
    let out = run(
        "mod lamp { pub struct Lamp { d: u8 } struct Model { #[default(*self.d + *self.d)] a: State<u8> } }",
        "",
    );
    has(&out, &["init({ let d = &d; *(*d) + *(*d) })"]);
}

#[test]
fn unparsable_input_is_refused() {
    let attr = |args: &str| model(&args.parse().unwrap(), "mod m {}".parse().unwrap()).to_string();
    assert!(attr("1").contains("expected identifier"));
    assert!(attr("regs = 1").contains("expected identifier"));
    assert!(
        callback("{} { fn f() {} } {}".parse().unwrap())
            .to_string()
            .contains("expected `mod`")
    );
    assert!(
        callback("{} { mod m {} } { R }".parse().unwrap())
            .to_string()
            .contains("expected `@`")
    );
    assert!(
        derive_reset_kind("fn f() {}".parse().unwrap())
            .to_string()
            .contains("compile_error")
    );
}

#[test]
fn the_visit_reaches_each_cell_in_order_then_the_fields() {
    let out = run(
        &module(
            "#[default([0; 40])] log: State<[u16; 40]>, level: State<u8>, seen: Stamp, pub trg: Sampled<Level>",
            "",
        ),
        LIST,
    );
    has(
        &out,
        &[
            "fn __visit_cells<V: ::sim_periph::model::ModelCellVisitor>(&mut self, v: &mut V) { let _ = &v; \
             v.array(&mut self.log); v.cell(&mut self.level); v.stamp(&mut self.seen); v.sampled(&mut self.trg); \
             v.fields(&mut self.__regs); }",
            "fn visit_cells<V: ::sim_periph::model::ModelCellVisitor>(&mut self, visitor: &mut V) { \
             self.__visit_cells(visitor); }",
            "fn __save_cells<V: ::sim_periph::model::CellReader>(&self, v: &mut V) { let _ = &v; \
             v.array(&self.log); v.cell(&self.level); v.stamp(&self.seen); v.cell(self.trg.cell_ref()); \
             v.fields(&self.__regs); }",
            "fn save_cells<V: ::sim_periph::model::CellReader>(&self, reader: &mut V) { self.__save_cells(reader); }",
        ],
    );
    let out = run(
        "mod lamp { pub struct Lamp; struct Model { a: Each<Channel, State<u8>>, b: Each<Channel, State<[u8; 2]>> } }",
        "",
    );
    let index = "<Channel as ::sim_periph::model::PortIndex>";
    has(
        &out,
        &[
            &format!(
                "fn __visit_cells<V: ::sim_periph::model::ModelCellVisitor>(&mut self, v: &mut V) {{ let _ = &v; \
                 for __i in (0..{index}::COUNT).filter_map({index}::from_index) {{ v.cell(&mut self.a[__i]); }} \
                 for __i in (0..{index}::COUNT).filter_map({index}::from_index) {{ v.array(&mut self.b[__i]); }} }}"
            ),
            &format!(
                "for __i in (0..{index}::COUNT).filter_map({index}::from_index) {{ v.cell(&self.a[__i]); }}"
            ),
        ],
    );
}

/// A list with fields that require the parameter `fast`, one with a read method, one write-1-to-clear.
const REQUIRES: &str = "CR @ 0x0 reset 0x3 {
        EN @ 0 rw requires(fast = Present);
        SPEED @ 1 rw requires(fast = Present);
        TC @ 2 rw + w1c requires(fast = Present);
        LVL @ 3 ro requires(fast = Present);
        ON @ 4 rw;
    }
    SR @ 0x4 reset 0 { FULL @ 0 ro; }";

#[test]
fn a_field_that_requires_a_parameter_is_absent_where_it_rules_it_out() {
    let out = run(
        &module(
            "",
            "fn set(&mut self) { *self.cr.en = true; *self.cr.tc = false; let _ = *self.cr.speed; }
             #[read(CR.LVL)] fn lvl(&self) -> bool { true }",
        ),
        REQUIRES,
    );
    let present = "::core::matches!(*self.fast, Feature::Present)";
    let absent = format!(
        "(if {present} {{ 0 }} else {{ 0x1 }}) | (if {present} {{ 0 }} else {{ 0x2 }}) | \
         (if {present} {{ 0 }} else {{ 0x4 }}) | (if {present} {{ 0 }} else {{ 0x8 }})"
    );
    has(
        &out,
        &[
            &format!("field_mut::<bool, _>(&mut self.__regs, 0, 0, 1u32).present({present})"),
            &format!(
                "field_mut::<bool, _>(&mut self.__regs, 0, 2, 1u32).present({present}) = false"
            ),
            "let _ = *::sim_periph::__private::field::<bool, _>(&self.__regs, 0, 1, 1u32);",
            &format!(
                "fn absent(&self, index: usize) -> u32 {{ match index {{ 0 => {absent}, _ => 0, }} }}"
            ),
            &format!("if {present} {{ word ="),
            &format!("reset_word(&mut self.__regs, 0, 0x3, 0, {absent});"),
            "reset_word(&mut self.__regs, 1, 0x0, 0, 0);",
            &format!(
                "let mut model = Self {{ fast, depth, __regs: __LampBlock::new(), \
                 __reset: ::core::default::Default::default() }}; \
                 ::sim_periph::__private::reset_word(&mut model.__regs, 0, 0x3, 0, {}); model }}",
                absent.replace("self.fast", "model.fast")
            ),
            "plain: false",
        ],
    );
}

#[test]
fn a_field_exists_where_any_alternative_of_its_condition_holds() {
    let out = run(
        "mod port { pub struct Port { sync: Feature, smart: Feature } struct Model;
            impl Model { fn set(&mut self) { *self.cr.clken = true; } } }",
        "CR @ 0 reset 0 { CLKEN @ 1 rw requires(sync = Present | smart = Present); }",
    );
    let present = "(::core::matches!(*self.sync, Feature::Present) || ::core::matches!(*self.smart, Feature::Present))";
    has(
        &out,
        &[
            &format!("field_mut::<bool, _>(&mut self.__regs, 0, 1, 1u32).present({present})"),
            &format!("(if {present} {{ 0 }} else {{ 0x2 }})"),
        ],
    );
}

/// A list whose `MODE` elements from 2 on require `wide`, with a write method on `ID[n]`.
const FROM: &str =
    "MODER @ 0 reset 0xFF { MODE[4] @ 0:2 rw index Pin requires(wide = Yes) from 2; }
    IDR @ 4 reset 0 { ID[4] @ 0 rw requires(wide = Yes) from 2; }";

#[test]
fn the_elements_before_from_always_exist() {
    let out = run(
        "mod port { pub struct Port { wide: Wide } struct Model;
            impl Model {
                fn set(&mut self, n: Pin) { *self.moder.mode[n] = 1; let _ = *self.moder.mode[n]; }
                #[read(IDR.ID[n])] fn id(&self, n: usize) -> bool { true }
            } }",
        FROM,
    );
    let present = "::core::matches!(*self.wide, Wide::Yes)";
    has(
        &out,
        &[
            &format!(
                "*{{ let __element = ::sim_periph::__private::element::<Pin>(n); \
                 ::sim_periph::__private::field_mut::<u8, _>(&mut self.__regs, 0, \
                 {{ let table: &[_; <Pin as ::sim_periph::model::PortIndex>::COUNT] = &[0, 2, 4, 6]; table }}\
                 [__element], 2u32)\
                 .present(__element < 2 || {present}) }} = 1;"
            ),
            "let _ = *::sim_periph::__private::field::<u8, _>(&self.__regs, 0, \
             { let table: &[_; <Pin as ::sim_periph::model::PortIndex>::COUNT] = &[0, 2, 4, 6]; table }\
             [::sim_periph::__private::element::<Pin>(n)], 2u32);",
            &format!("(if {present} {{ 0 }} else {{ 0xF0 }})"),
            &format!("(if {present} {{ 0 }} else {{ 0xC }})"),
            &format!("if {present} {{ word = ::sim_periph::__private::merge(word, 4, 2,"),
        ],
    );
    let out = squash(&out);
    assert!(
        !out.contains(&squash(&format!(
            "if {present} {{ word = ::sim_periph::__private::merge(word, 2, 1,"
        ))),
        "an element before `from` reads through its method unconditionally"
    );
}

#[test]
fn a_register_resets_to_the_value_its_parameters_choose() {
    let out = run(
        "mod port { pub struct Port { port: Name } struct Model; }",
        "MODER @ 0 reset 0xFF reset(port = A) 0xAB reset(port = B | port = C) 0xBF {}
         OTYPER @ 4 reset 0 {}",
    );
    let value = |this: &str| {
        format!(
            "if ::core::matches!(*{this}.port, Name::A) {{ 0xAB }} else if (::core::matches!(*{this}.port, Name::B) || \
             ::core::matches!(*{this}.port, Name::C)) {{ 0xBF }} else {{ 0xFF }}"
        )
    };
    has(
        &out,
        &[
            &format!("reset_word(&mut self.__regs, 0, {}, 0, 0);", value("self")),
            "reset_word(&mut self.__regs, 1, 0x0, 0, 0);",
            &format!(
                "__regs: __PortBlock::new(), __reset: ::core::default::Default::default() }}; \
                 ::sim_periph::__private::reset_word(&mut model.__regs, 0, {}, 0, 0); model }}",
                value("model")
            ),
            "reset: 0xFF,",
        ],
    );
}

#[test]
fn a_write_request_types_the_written_value_by_field() {
    let out = run(&module("", ""), LIST);
    has(
        &out,
        &[
            "pub struct LampCrWrite(::sim_periph::__private::AccessRequest, u32);",
            "pub const fn written(&self) -> LampCrWritten { LampCrWritten(self.1) }",
            "pub fn en(self) -> bool { <bool as ::sim_periph::__private::FieldValue>::from_bits((self.0 >> 0) & 0x1) }",
            "pub fn mode(self) -> CrMode { \
             <CrMode as ::sim_periph::__private::FieldValue>::from_bits((self.0 >> 1) & 0x3) }",
            "pub fn l(self, n: Line) -> bool { <bool as ::sim_periph::__private::FieldValue>::from_bits((self.0 >> \
             { let table: &[_; <Line as ::sim_periph::model::PortIndex>::COUNT] = &[0, 1, 2, 3, 4, 5, 6, 7]; table }\
             [::sim_periph::__private::element::<Line>(n)]) & 0x1) }",
            "pub struct LampChWrite(::sim_periph::__private::AccessRequest, u32);",
        ],
    );
}

#[test]
fn the_enum_of_a_1_bit_field_converts_with_bool() {
    let out = run(
        &module("", ""),
        "CR @ 0 reset 0 { DIR @ 0 rw values { In = 0, Out = 1 }; \
         MODE @ 1:2 rw values { A = 0, B = 1, C = 2, D = 3 }; }",
    );
    has(
        &out,
        &[
            "impl ::core::convert::From<CrDir> for bool { fn from(value: CrDir) -> bool { \
             ::sim_periph::__private::FieldValue::bits(value) == 1 } }",
            "impl ::core::convert::From<bool> for CrDir { fn from(value: bool) -> CrDir { \
             <CrDir as ::sim_periph::__private::FieldValue>::from_bits(u32::from(value)) } }",
        ],
    );
    assert!(
        !squash(&out).contains("From<CrMode>"),
        "a 2-bit field's enum has no `bool` conversion"
    );
}

#[test]
fn a_field_requires_a_parameter_of_an_enum_type() {
    fails(
        &module("", ""),
        "CR @ 0 reset 0 { EN @ 0 rw requires(slow = Present); }",
        "the description has no parameter `slow`",
    );
    fails(
        "mod lamp { pub struct Lamp { fast: [u8; 2] } struct Model; }",
        "CR @ 0 reset 0 { EN @ 0 rw requires(fast = Present); }",
        "a parameter a condition of the register list names has an enum type",
    );
    fails(
        &module("", ""),
        "CR @ 0 reset 0 reset(port = A) 1 { EN @ 0 rw; }",
        "the description has no parameter `port`",
    );
    fails(
        &module("", ""),
        "CR @ 0 reset 0 { EN @ 0 rw requires(fast = Present | slow = Present); }",
        "the description has no parameter `slow`",
    );
}

#[test]
fn each_on_method_is_a_reaction_in_source_order() {
    let out = run(
        "mod lamp { pub struct Lamp; struct Model { pub a: Sampled<Level>, pub b: Each<Line, Sampled<bool>> }
            impl Model { #[on(a)] fn first(&mut self, change: &Change<Level>, items: &[u8]) {} fn plain(&self) {} }
            impl Model { #[inline] #[on(b[n])] fn second_one(&mut self, fx: &mut Effects, n: Line) {} }
        }",
        "",
    );
    has(
        &out,
        &[
            "pub enum LampReaction { #[doc = \" The reaction `first`.\"] First, \
             #[doc = \" The reaction `second_one`.\"] SecondOne, }",
            "type Reaction = LampReaction;",
            "fx: &mut ::sim_periph::model::Effects<'_>,",
            "match call.which { LampReaction::First => self.first(call.call.inputs().a.change(call.call.port()),
                call.call.inputs().a.items()),
                LampReaction::SecondOne => self.second_one(fx, call.call.inputs().b.index(call.call.port())), }",
            "fn first(&mut self, change: &Change<Level>, items: &[u8]) {}",
            "#[inline] fn second_one",
        ],
    );
    let none = run("mod lamp { pub struct Lamp; struct Model; }", "");
    has(
        &none,
        &[
            "pub enum LampReaction { }",
            "_fx: &mut ::sim_periph::model::Effects<'_>,",
            "match call.which { }",
        ],
    );
}

#[test]
fn malformed_reactions_are_refused() {
    let refused = |m: &str, message: &str| {
        let out = run(
            &format!("mod lamp {{ pub struct Lamp; struct Model; impl Model {{ {m} }} }}"),
            "R @ 0 reset 0 { F @ 0 rw; }",
        );
        assert!(out.contains(message), "`{out}` lacks `{message}`");
    };
    refused("#[on(a)] #[on(b)] fn x(&mut self) {}", "one `#[on(..)]`");
    refused(
        "#[on(a)] #[read(R.F)] fn x(&self) -> bool { true }",
        "is no read or write method",
    );
    refused("#[on] fn x(&mut self) {}", "expected attribute arguments");
}

#[test]
fn a_reaction_that_takes_the_bus_makes_the_model_a_bus_master() {
    let module = |args: &str| {
        run(
            &format!(
                "mod lamp {{ pub struct Lamp; struct Model {{ pub a: Each<Line, Sampled<bool>> }}
                    impl Model {{ #[on(a[n])] fn go(&mut self, {args}) {{}} }} }}"
            ),
            "",
        )
    };
    let master = module("n: Line, bus: &mut dyn sim_periph::Bus");
    has(
        &master,
        &[
            "LampReaction::Go => self.go(call.call.inputs().a.index(call.call.port()), call.call.bus()),",
            "const BUS_MASTER: bool = true;",
        ],
    );
    has(&module("n: Line"), &["const BUS_MASTER: bool = false;"]);
    for other in [
        "bus: &dyn Bus",
        "bus: &mut dyn Send",
        "bus: &mut Bus",
        "bus: Bus",
    ] {
        assert!(module(other).contains("by name"), "{other}");
    }
}

#[test]
fn each_sampled_input_gets_a_kept_slot_at_its_index_among_the_inputs() {
    let out = run(
        "mod lamp { pub struct Lamp; struct Model {
            pub a: Sampled<Level>, pub v: Polled<u16>, pub b: Each<Line, Sampled<bool>>, c: State<u8>,
            pub s: Stream<u8>,
        } }",
        "",
    );
    has(
        &out,
        &[
            "pub struct LampInputs { a: ::sim_periph::model::Kept<Sampled<Level>>,
                b: ::sim_periph::model::Kept<Each<Line, Sampled<bool>>>, }",
            "v.slot(0, &mut self.a, &mut m.a); v.slot(2, &mut self.b, &mut m.b);",
            "v.slot(&self.a); v.slot(&self.b);",
            "type Inputs = LampInputs;",
        ],
    );
    has(
        &run("mod lamp { pub struct Lamp; struct Model; }", ""),
        &["type Inputs = ();", "type Outputs = ();"],
    );
}

#[test]
fn an_on_attribute_that_does_not_parse_is_refused() {
    let out = run(
        "mod lamp { pub struct Lamp; struct Model; impl Model { #[on(a b)] fn x(&mut self) {} } }",
        "",
    );
    assert!(out.contains("compile_error"), "{out}");
}

#[test]
fn a_keyword_is_a_raw_name_a_wide_field_a_u32_and_an_array_without_index_takes_a_usize() {
    let out = run(
        &module(
            "",
            "#[read(TYPE.MATCH)] fn hit(&self) -> bool { true }
             fn f(&mut self, buf: &mut [u8; 4], i: usize) {
                 *self.r#type.addr = 1;
                 buf[usize::from(*self.r#type.low)] = 0;
                 *self.arr[i].f[i] = true;
             }",
        ),
        "TYPE @ 0x0 reset 0 { MATCH @ 0 ro; LOW @ 1:2 rw; ADDR @ 4:20 rw; }
         ARR[2] @ 0x10 reset 0 { F[2] @ 0 rw; }",
    );
    has(
        &out,
        &[
            "pub fn r#match(&self) -> bool",
            "fn r#type(&self) -> __TypeView<'_>",
            "*::sim_periph::__private::field_mut::<u32, _>(&mut self.__regs, 0, 4, 20u32) = 1;",
            "buf[usize::from(*::sim_periph::__private::field::<u8, _>(&self.__regs, 0, 1, 2u32))] = 0;",
            "field_mut::<bool, _>(&mut self.__regs, (&[1, 2])[::sim_periph::__private::element::<usize>(i)], \
             (&[0, 1])[::sim_periph::__private::element::<usize>(i)], 1u32) = true;",
        ],
    );
}

#[test]
fn the_model_lives_in_a_private_module_and_its_outputs_keep_their_receiver() {
    let out = run(
        "mod lamp { pub struct Lamp {} struct Model { on: State<bool> }
            impl Model { pub fn lit(&self) -> bool { true } fn helper(&self) {} } }",
        "",
    );
    has(
        &out,
        &[
            "mod __model { use super::*;",
            "pub struct Model { pub(super) on: State<bool>,",
            "use __model::Model;",
        ],
    );
    assert_eq!(
        squash(&out).matches("clippy::unused_self").count(),
        1,
        "the output only"
    );
}

#[test]
fn a_deferral_field_and_its_catch_up_method_make_a_deferred_writer() {
    let writer = "mod lamp { pub struct Lamp; struct Model { d: Deferral } \
                  impl Model { #[catch_up] fn up(&mut self, req: CatchUpRequest, bus: &mut dyn Bus) {} } }";
    let out = run(writer, "");
    has(
        &out,
        &[
            "fn deferral(&mut self) -> ::core::option::Option<&mut ::sim_periph::Deferral> { \
             ::core::option::Option::Some(&mut self.d) }",
            "self.up(req, bus);",
            "fn up(&mut self, req: CatchUpRequest, bus: &mut dyn Bus) {}",
            "let _ = &v; v.deferral(&mut self.d); }",
            "let _ = &v; v.deferral(&self.d); }",
        ],
    );
    assert!(
        !squash(&out).contains("#[catch_up]"),
        "the attribute is taken off"
    );
    let plain = run("mod lamp { pub struct Lamp; struct Model; }", "");
    has(
        &plain,
        &[
            "::core::option::Option::None }",
            "_bus: &mut dyn ::sim_periph::Bus) {}",
        ],
    );
    fails(
        "mod lamp { pub struct Lamp; struct Model { d: Deferral } }",
        "",
        "a `Deferral` field goes with a `#[catch_up]` method",
    );
    fails(
        "mod lamp { pub struct Lamp; struct Model; impl Model { #[catch_up] fn up(&mut self) {} } }",
        "",
        "a `#[catch_up]` method goes with the `Deferral` field",
    );
    fails(
        "mod lamp { pub struct Lamp; struct Model { d: Deferral } \
         impl Model { #[catch_up] fn a(&mut self) {} #[catch_up] fn b(&mut self) {} } }",
        "",
        "a model has one `#[catch_up]` method",
    );
}

#[test]
fn an_alias_forwards_its_register_to_the_offset_of_its_expression() {
    let out = run(
        "mod lamp { pub struct Lamp; #[alias(SR, offset = u32::from(*self.cr.div) * 4)] struct Model; }",
        ONE_KIND_LIST,
    );
    has(
        &out,
        &[
            "fn alias(&self, index: usize) -> ::core::option::Option<u32> { match index { 1 => \
             ::core::option::Option::Some({ \
             u32::from(*::sim_periph::__private::field::<u8, _>(&self.__regs, 0, 8, 8u32)) * 4 }),",
            "image_allowance((true, false, false), true)",
        ],
    );
    assert!(
        !squash(&out).contains("#[alias"),
        "the attribute is taken off: {out}"
    );
    let plain = run("mod lamp { pub struct Lamp; struct Model; }", ONE_KIND_LIST);
    has(
        &plain,
        &[
            "fn alias(&self, index: usize) -> ::core::option::Option<u32> { match index { _ => \
           ::core::option::Option::None, } }",
        ],
    );
}

#[test]
fn malformed_aliases_are_refused() {
    let with = |alias: &str, methods: &str| {
        format!("mod lamp {{ pub struct Lamp; {alias} struct Model; impl Model {{ {methods} }} }}")
    };
    let form = "expected `#[alias(REG, offset = <expr>)]`";
    fails(&with("#[alias(SR)]", ""), ONE_KIND_LIST, form);
    fails(&with("#[alias(SR, at = 4)]", ""), ONE_KIND_LIST, form);
    fails(
        &with("#[alias(SR, offset = 4, 5)]", ""),
        ONE_KIND_LIST,
        form,
    );
    fails(
        &with("#[alias(NONE, offset = 4)]", ""),
        ONE_KIND_LIST,
        "an alias names a register of the model's register list",
    );
    fails(
        &with("#[alias(SR, offset = 4)]", ""),
        "",
        "an alias names a register of the model's register list",
    );
    fails(
        &with("#[alias(CH, offset = 4)]", ""),
        ONE_KIND_LIST,
        "an alias register is no array",
    );
    fails(
        &with("#[alias(SECCFGR, offset = 4)]", ""),
        &format!("{ONE_KIND_LIST} SECCFGR @ 0x30 reset 0 unmodeled {{ WUP1SEC @ 0 rw; }}"),
        "an alias register is no `unmodeled` register",
    );
    fails(
        &with(
            "#[alias(SR, offset = 4)]",
            "#[read(SR.ERR)] fn err(&self) -> bool { true }",
        ),
        ONE_KIND_LIST,
        "an alias register has no read or write method",
    );
    fails(
        &with("#[alias(SR, offset = 4)] #[alias(SR, offset = 8)]", ""),
        ONE_KIND_LIST,
        "a register is aliased once",
    );
}

/// A reset method becomes a hidden function of the parameters it reads: the build and every reset call it for the
/// register's reset value.
#[test]
fn a_reset_method_gives_its_register_s_reset_value() {
    let out = run(
        &module(
            "",
            "#[reset(SR)] fn sr_reset(&self) -> u32 { u32::from(*self.depth) }",
        ),
        LIST,
    );
    has(
        &out,
        &[
            "fn __reset_sr(depth: &::sim_periph::__private::Param<u8>) -> u32 { u32::from(*(*depth)) }",
            "reset_word(&mut self.__regs, 1, Model::__reset_sr(&self.depth), match kind",
            "::sim_periph::__private::reset_word(&mut model.__regs, 1, Model::__reset_sr(&model.depth), 0, 0);",
        ],
    );
}

#[test]
fn a_reset_method_is_refused_where_the_register_can_t_take_one() {
    let refused =
        |methods: &str, list: &str, message: &str| fails(&module("", methods), list, message);
    let good = "#[reset(SR)] fn a(&self) -> u32 { 0 }";
    refused(
        &format!("{good} #[reset(SR)] fn b(&self) -> u32 {{ 1 }}"),
        LIST,
        "a second reset method of `SR`: a register has one",
    );
    refused(
        "#[reset(CH[n])] fn a(&self) -> u32 { 0 }",
        LIST,
        "a reset method names a register: `#[reset(REG)]`",
    );
    refused(
        "#[reset(SR.TC)] fn a(&self) -> u32 { 0 }",
        LIST,
        "a reset method names a register: `#[reset(REG)]`",
    );
    refused(
        "#[reset(CH)] fn a(&self) -> u32 { 0 }",
        LIST,
        "a register array has no reset method",
    );
    refused(
        "#[reset(CR)] fn a(&self) -> u32 { 0 }",
        "CR @ 0 reset 0 reset(fast = Present) 1 { EN @ 0 rw; }",
        "a register with reset values by parameter (`reset(p = V)`) has no reset method",
    );
    refused(
        "#[reset(NOPE)] fn a(&self) -> u32 { 0 }",
        LIST,
        "no such register in the register list",
    );
    refused(
        "#[reset(1)] fn a(&self) -> u32 { 0 }",
        LIST,
        "expected identifier",
    );
    for sig in [
        "fn a(&mut self) -> u32",
        "fn a(&self, x: u8) -> u32",
        "fn a(&self) -> u8",
        "fn a(&self)",
    ] {
        refused(
            &format!("#[reset(SR)] {sig} {{ 0 }}"),
            LIST,
            "a reset method is `fn ..(&self) -> u32`",
        );
    }
}

/// An indexed register array becomes the view of its element, with a field cell per field that has a cell (a field
/// array's as an array); a register whose fields all have read methods has no view, and a path not on `self` stays.
#[test]
fn an_indexed_register_array_becomes_its_element_s_view() {
    let out = run(
        &module(
            "",
            "fn f(&self, c: usize) -> bool { let ch = &self.ch[c]; let _ = (other.ch[0], x[0], self.0[1], self.t[0], self.ro2[0]); *ch.on }
             #[read(RO[n].V)] fn ro(&self, n: usize) -> bool { true }",
        ),
        "CH[2] @ 0x0 reset 0 { ON @ 0 rw; L[2] @ 1 rw; } RO[2] @ 0x8 reset 0 { V @ 0 ro; } RO2 @ 0x10 reset 0 { V @ 0 rw; }",
    );
    has(
        &out,
        &[
            "let ch = &LampChElement::of(&self.__regs, (&[0, 1])[::sim_periph::__private::element::<usize>(c)]);",
            "let _ = (other.ch[0], x[0], self.0[1], self.t[0], self.ro2[0]);",
            "pub struct LampChElement<'a> { #[doc = \" The cell of `ON`.\"] \
             pub on: ::sim_periph::__private::ElementField<'a, bool, __LampBlock>, \
             #[doc = \" The cell of `L`.\"] pub l: [::sim_periph::__private::ElementField<'a, bool, __LampBlock>; 2], }",
            "l: [::sim_periph::__private::element_field(block, (index, word), 1u32, 1u32), \
             ::sim_periph::__private::element_field(block, (index, word), 2u32, 1u32)],",
        ],
    );
    assert!(!out.contains("LampRoElement"), "no view without a cell");
}

/// An element's view indexes a field array with a declared index type by that type, as the path
/// `*self.ch[c].l[n]` does; the type's port count is the cells' number, so a list of another count doesn't compile.
#[test]
fn an_element_view_indexes_a_field_array_by_its_declared_index_type() {
    let out = run(
        &module(
            "",
            "fn f(&self, c: usize, n: Line) -> bool { let ch = &self.ch[c]; *ch.l[n] }",
        ),
        "CH[2] @ 0x0 reset 0 { L[2] @ 1 rw index Line; }",
    );
    has(
        &out,
        &[
            "pub l: ::sim_periph::__private::ElementFields<Line, ::sim_periph::__private::ElementField<'a, bool, \
             __LampBlock>, { <Line as ::sim_periph::model::PortIndex>::COUNT }>,",
            "l: ::sim_periph::__private::ElementFields::new([::sim_periph::__private::element_field(block, (index, \
             word), 1u32, 1u32), ::sim_periph::__private::element_field(block, (index, word), 2u32, 1u32)]),",
        ],
    );
}

#[test]
fn a_selector_implementation_wires_the_model_s_selector() {
    let selector = "pub mod lamp {
            pub struct Lamp {}
            struct Model { on: sim_periph::State<bool> }
            impl sim_periph::Selector for Model { type Key = bool; fn key(&self) -> bool { *self.on } }
        }";
    has(
        &run(selector, ""),
        &[
            "const SELECTOR: ::core::option::Option<::sim_periph::__private::Select<Self>> = \
             ::core::option::Option::Some(::sim_periph::__private::select::<Self>);",
        ],
    );
    let plain = run(&module("", ""), LIST);
    assert!(!plain.contains("SELECTOR"), "the default: {plain}");
}

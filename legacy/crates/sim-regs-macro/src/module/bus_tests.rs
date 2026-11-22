//! Unit tests of the bus dispatch of a model's registers (the behavior is in `sim-periph`'s `tests/model.rs`).

use super::*;

const LIST: &str = "CR @ 0x0 reset 0 { GO @ 0 rw; SPEED @ 4:4 rw; }
    SR @ 0x4 reset 0 { BUSY @ 0 ro; LEVEL @ 4:8 ro; }
    DR @ 0x8 reset 0 { V @ 0:16 ro; }
    CMD @ 0xC reset 0 { ARG @ 0:32 rw; }
    ID[2] @ 0x10 stride 0x4 reset 0 { ID @ 0:32 rw; }
    PINS @ 0x18 reset 0 { P[4] @ 0 ro; }";

/// The expansion of a model with `methods` over `LIST`, without spaces.
fn run(methods: &str) -> String {
    let module =
        format!("mod pump {{ pub struct Pump {{}} struct Model {{}} impl Model {{ {methods} }} }}");
    let out = super::super::callback(format!("{{}} {{ {module} }} {{ {LIST} }}").parse().unwrap());
    out.to_string().split_whitespace().collect()
}

#[track_caller]
fn has(out: &str, parts: &[&str]) {
    for part in parts {
        let part: String = part.split_whitespace().collect();
        assert!(out.contains(&part), "`{part}` missing in {out}");
    }
}

/// The two ends of a formula hook of slot `slot` over the method's bits `bits` from bit `lsb`: the slot with the
/// descriptor's readable bits (its literal between the two), cut to `bits`; no place where they are all ones.
fn hook(slot: usize, bits: u32, lsb: u32) -> [String; 2] {
    [
        format!(
            "::core::option::Option::Some(({slot}, {{ const BITS: u32 = (::sim_periph::regs::RegDesc {{"
        ),
        format!(
            ").readable() & {bits}; if BITS == u32::MAX {{ ::core::option::Option::None }} else {{
                ::core::option::Option::Some((BITS, {lsb})) }} }}))"
        ),
    ]
}

/// The stored word of storage word `w` in the descriptor's readable bits: its start, the descriptor's literal after.
fn readable_word(w: usize) -> String {
    format!(
        "(::sim_periph::__private::RegisterBlock::word(&self.__regs, {w}) & const {{ (::sim_periph::regs::RegDesc {{"
    )
}

#[track_caller]
fn fails(methods: &str, message: &str) {
    let out = run(methods);
    let message: String = message.split_whitespace().collect();
    assert!(
        out.contains("compile_error") && out.contains(&message),
        "`{out}` lacks `{message}`"
    );
}

#[test]
fn every_method_form_gets_its_call() {
    let out = run("
        #[write(CR.SPEED)] fn speed(&mut self, fx: &mut Effects<'_>, req: FieldWrite<PumpCr, u8>) {}
        #[read(SR.BUSY)] fn busy(&self) -> bool { true }
        #[read(SR.LEVEL)] fn level(&self) -> Result<u8, BusError> { Ok(1) }
        #[read(DR)] fn pop(&mut self, fx: &mut sim_periph::model::Effects) -> impl Timeline<Value = u32> { x }
        #[write(CMD)] fn cmd(&mut self, req: PumpCmdWrite) -> Result<(), BusError> { Ok(()) }
        #[read(ID[n])] fn id(&self, n: usize) -> Reply<u32, BusError> { x }
        #[write(ID[n])] fn set_id(&mut self, n: usize, req: PumpIdWrite) -> Reply<(), BusError> { x }
        #[read(PINS.P[k])] fn pin(&self, k: usize) -> &bool { x }
    ");
    has(
        &out,
        &[
            "const WRITES: &'static [bool] = &[false, false, false, true, true, true, false];",
            "const KEPT: &'static [u32] = &[240u32, 0u32, 0u32, 4294967295u32, 4294967295u32, 4294967295u32, 0u32];",
            "mutates: true",
            "if lanes & 240 != 0 { <Model as __hooks::Hooks>::speed(self, fx, \
             ::sim_periph::__private::field_write::<PumpCr, _>(req, data, (240, 4))); }",
            "word = ::sim_periph::__private::merge(word, 1, 0, ::sim_periph::__private::FieldValue::bits(<Model as __hooks::Hooks>::busy(self)));",
            "word = ::sim_periph::__private::merge(word, 4080, 4, ::sim_periph::__private::answer_result(<Model as __hooks::Hooks>::level(self))?);",
            "::sim_periph::__private::merge(word, 4080, 4,",
            "::sim_periph::__private::answer_timeline(&<Model as __hooks::Hooks>::pop(self, fx))",
            "::sim_periph::__private::written_result(<Model as __hooks::Hooks>::cmd(self,",
            "5 => ::core::option::Option::Some(::core::result::Result::map(::sim_periph::__private::answer_reply(<Model as __hooks::Hooks>::id(self, ::sim_periph::__private::ElementIndex::from_element(1)), timing), |value| { value & const { (::sim_periph::regs::RegDesc {",
            "::sim_periph::__private::written_reply(<Model as __hooks::Hooks>::set_id(self, ::sim_periph::__private::ElementIndex::from_element(0), PumpIdWrite(req, data)), timing)?;",
            "::sim_periph::__private::merge(word, 8, 3, ::sim_periph::__private::FieldValue::bits(<Model as __hooks::Hooks>::pin(self, ::sim_periph::__private::ElementIndex::from_element(3))))",
            "Some(::sim_periph::__private::registers::<Self>())",
        ],
    );
}

#[test]
fn a_declared_index_type_names_the_index_argument_s_type() {
    let module = "mod pump { pub struct Pump {} struct Model {} impl Model {
        #[write(CH[c].ON)] fn on(&mut self, c: Upper, req: FieldWrite<PumpCh, bool>) {}
        #[read(LINES.L[n])] fn line(&self, n: Line) -> bool { true }
    } }";
    let list = "CH[4] @ 0x0 stride 0x4 index Upper reset 0 { ON @ 0 rw; }
        LINES @ 0x10 reset 0 { L[2] @ 0 rw index Line; }";
    let out = super::super::callback(format!("{{}} {{ {module} }} {{ {list} }}").parse().unwrap());
    let out: String = out.to_string().split_whitespace().collect();
    has(
        &out,
        &[
            "<Model as __hooks::Hooks>::on(self, <Upper as ::sim_periph::__private::ElementIndex>::from_element(3),",
            "<Model as __hooks::Hooks>::line(self, <Line as ::sim_periph::__private::ElementIndex>::from_element(1))",
        ],
    );
}

#[test]
fn malformed_methods_are_refused() {
    fails(
        "#[write(CMD)] fn cmd(&mut self, req: PumpCmdRequest) {}",
        "a write method takes its register's write request `PumpCmdWrite`",
    );
    fails(
        "#[read(DR)] fn dr(&self, req: PumpDrWrite) -> u32 { 0 }",
        "a read method takes its register's read request `PumpDrRequest`",
    );
    // A write method's written value comes from its request, never as a value parameter.
    fails(
        "#[write(CMD)] fn cmd(&mut self, arg: u32) {}",
        "a write method takes `fx`, its request, and its target's index, nothing else",
    );
    fails(
        "#[write(CR.SPEED)] fn speed(&mut self, fx: &mut Effects, speed: u8) {}",
        "a write method takes `fx`, its request, and its target's index, nothing else",
    );
    fails(
        "#[read(SR)] fn sr(&self) -> u32 { 0 } #[read(SR.BUSY)] fn busy(&self) -> bool { true }",
        "a register with a read method of its own has no field read methods",
    );
    fails(
        "#[read(SR.BUSY)] fn busy(&self, x: u8) -> bool { true }",
        "a read method takes `fx` (an action), its request, and its target's index, nothing else",
    );
    fails(
        "#[read(DR)] fn pop(&self, x: u8) -> u32 { 0 }",
        "a read method takes `fx` (an action), its request, and its target's index, nothing else",
    );
    // A formula's call is refused like any other read method's.
    fails(
        "#[read(DR)] fn ticks(&self, x: u8) -> Anchored<Counter> { x }",
        "a read method takes `fx` (an action), its request, and its target's index, nothing else",
    );
    fails(
        "#[read(SR.BUSY)] fn busy(&self) {}",
        "a read method returns the value it reads",
    );
    fails(
        "#[write(CMD)] fn cmd(&self, fx: &mut Effects) {}",
        "only a view or a method taking `&mut self` takes `fx`",
    );
    fails(
        "#[read(DR)] fn pop(&mut self) {}",
        "a read method returns the value it reads",
    );
    fails(
        "#[read(DR)] fn pop(&mut self) -> () {}",
        "a read method returns the value it reads",
    );
}

/// A view may take `fx` to warn (model.md "Effects"): its register is a view that warns (`WARNS`), read through
/// `read_warning_view` with the reader's effects, with no view or formula allowance in the register image; a field
/// view of it makes the register's read one, and a register without one stays in `read_view`. A field method that
/// takes `fx` tags its warnings with its field's bits; one without `fx`, and a register method, tag none.
#[test]
fn a_view_that_takes_fx_is_a_view_that_warns() {
    let p = "::sim_periph::__private";
    let out = run(
        "#[read(SR.BUSY)] fn busy(&self, fx: &mut Effects) -> bool { fx.warn(W); true }
         #[read(SR.LEVEL)] fn level(&self) -> u8 { 0 }
         #[read(DR)] fn dr(&self, fx: &mut Effects) -> impl Timeline<Value = Anchored<Counter>> { todo() }
         #[read(CMD)] fn cmd(&self) -> u32 { 0 }",
    );
    has(
        &out,
        &[
            "const WARNS: &'static [bool] = &[false, true, true, false, false, false, false];",
            &format!(
                "fn read_warning_view(&self, req: {p}::AccessRequest, fx: &mut ::sim_periph::model::Effects<'_>, \
                 raised: &mut {p}::FieldBits<'_>, timing: &mut {p}::Timing,)"
            ),
            "1 => ::core::option::Option::Some((|| -> ::sim_periph::Response {",
            &format!(
                "{p}::FieldValue::bits({{ let value = <Model as __hooks::Hooks>::busy(self, fx); \
                 raised.field(fx, 1); value }})"
            ),
            &format!("{p}::FieldValue::bits(<Model as __hooks::Hooks>::level(self))"),
            &format!("{p}::answer_timeline(&<Model as __hooks::Hooks>::dr(self, fx))"),
            &format!(
                "{p}::image_allowance((true, false, false), false), {p}::image_allowance((true, false, false), false), {p}::image_allowance((true, true, false), false)"
            ),
            "const FORMULA_SLOTS: usize = 0usize;",
        ],
    );
    let views = out.split("fnread_view(").nth(1).expect("read_view");
    let views = views.split("fnread_action(").next().expect("its arms");
    assert!(views.contains("3=>") && !views.contains("1=>"), "{views}");
    assert!(!run("#[read(SR.BUSY)] fn busy(&self) -> bool { true }").contains("WARNS"));
}

#[test]
fn a_return_type_that_is_no_path_is_a_value() {
    assert!(matches!(
        returns(&syn::parse_quote!(-> (u8,))),
        Returns::Value
    ));
    assert!(matches!(
        returns(&syn::parse_quote!(-> [u8; 2])),
        Returns::Value
    ));
}

#[test]
fn a_method_takes_its_register_s_request() {
    let out = run("
        #[read(DR)] fn dr(&self, req: PumpDrRequest) -> u32 { 0 }
        #[read(ID[n])] fn id(&self, req: self::PumpIdRequest, n: usize) -> u32 { 0 }
        #[write(CMD)] fn cmd(&mut self, fx: &mut Effects, req: PumpCmdWrite) {}
    ");
    has(
        &out,
        &[
            "pub struct PumpDrRequest(::sim_periph::__private::AccessRequest);",
            "pub struct PumpIdRequest(::sim_periph::__private::AccessRequest);",
            "<Model as __hooks::Hooks>::dr(self, PumpDrRequest(req))",
            "<Model as __hooks::Hooks>::id(self, PumpIdRequest(req), ::sim_periph::__private::ElementIndex::from_element(1))",
            "pub struct PumpCmdWrite(::sim_periph::__private::AccessRequest, u32);",
            "<Model as __hooks::Hooks>::cmd(self, fx, PumpCmdWrite(req, data))",
            "match req.index() {",
            "let (lanes, data) = (req.lanes() & !absent, data & !absent);",
            "3 => { let data = ::sim_periph::__private::lane_merged(req.lanes(), data, || \
             ::sim_periph::__private::RegisterBlock::word(&self.__regs, 2)) & !absent; \
             <Model as __hooks::Hooks>::cmd(",
        ],
    );
}

/// The lane merge is a write arm's: a model whose registers have no write method reads no word on a write.
#[test]
fn a_register_without_write_methods_merges_no_lanes() {
    let out = run("#[read(SR.BUSY)] fn busy(&self) -> bool { true }");
    has(&out, &["fn write_methods("]);
    assert!(!out.contains("lane_merged"), "{out}");
}

/// A field method takes its field request, of its register's marker type, which names the register's written value.
#[test]
fn a_field_method_takes_its_field_request() {
    let out = run("
        #[write(CR.SPEED)] fn speed(&mut self, req: FieldWrite<PumpCr, u8>) {}
        #[read(SR.BUSY)] fn busy(&self, req: sim_periph::FieldRead<PumpSr>) -> bool { true }
    ");
    has(
        &out,
        &[
            "if lanes & 240 != 0 { <Model as __hooks::Hooks>::speed(self, \
             ::sim_periph::__private::field_write::<PumpCr, _>(req, data, (240, 4))); }",
            "::sim_periph::__private::FieldValue::bits(<Model as __hooks::Hooks>::busy(self, \
             ::sim_periph::__private::field_read::<PumpSr>(req)))",
            "pub enum PumpCr {}",
            "impl ::sim_periph::__private::WrittenRegister for PumpCr { type Written = PumpCrWritten; \
             fn of_bits(bits: u32) -> PumpCrWritten { PumpCrWritten(bits) } }",
            "pub fn lanes(&self) -> u32 { self.0.recorded_lanes() }",
        ],
    );
}

#[test]
fn a_field_request_of_the_wrong_method_is_refused() {
    fails(
        "#[write(CMD)] fn cmd(&mut self, req: FieldWrite<PumpCmd, u32>) {}",
        "a register's method takes its register's request `PumpCmdWrite`",
    );
    fails(
        "#[read(DR)] fn dr(&mut self, req: FieldRead<PumpDr>) -> u32 { 0 }",
        "a register's method takes its register's request `PumpDrRequest`",
    );
    fails(
        "#[read(SR.BUSY)] fn busy(&self, req: FieldWrite<PumpSr, bool>) -> bool { true }",
        "a field's read method takes `FieldRead`, its write method `FieldWrite`",
    );
    // A field's method takes its field request, not its register's.
    fails(
        "#[read(SR.BUSY)] fn busy(&self, req: PumpSrRequest) -> bool { true }",
        "a field's read method takes `FieldRead`, its write method `FieldWrite`",
    );
    fails(
        "#[write(CR.GO)] fn go(&mut self, req: PumpCrWrite) {}",
        "a field's read method takes `FieldRead`, its write method `FieldWrite`",
    );
}

#[test]
fn a_request_type_drops_the_description_s_prefix() {
    let module = "mod pump { pub struct Pump {} struct Model {} }";
    let list = "PUMP_CR @ 0x0 reset 0 { GO @ 0 rw; } PUMPX @ 0x4 reset 0 { GO @ 0 rw; }";
    let out: String =
        super::super::callback(format!("{{}} {{ {module} }} {{ {list} }}").parse().unwrap())
            .to_string()
            .split_whitespace()
            .collect();
    has(
        &out,
        &["pub struct PumpCrRequest(", "pub struct PumpPumpxRequest("],
    );
}

#[test]
fn a_counter_read_method_of_a_register_is_a_formula() {
    let out = run("
        #[read(DR)] fn ticks(&self) -> sim_periph::Anchored<Counter> { x }
        #[read(CMD)] fn latch(&mut self) -> Anchored<Counter> { x }
        #[read(ID[n])] fn id(&self, n: usize) -> Anchored<Latch> { x }
        #[read(SR)] fn sr(&self) -> Anchored { x }
        #[read(CR)] fn cr(&self) -> Anchored<'static> { x }
        #[read(PINS)] fn pins(&self) -> Anchored<[u8; 2]> { x }
    ");
    let p = "::sim_periph::__private::image_allowance";
    let [start, end] = hook(0, u32::MAX, 0);
    has(
        &out,
        &[
            "const FORMULA_HOOKS: &'static [::core::option::Option<(usize, ::core::option::Option<(u32, u32)>)>] =
                &[::core::option::Option::None, ::core::option::Option::None,",
            &start,
            &format!(
                "{end}, ::core::option::Option::None, ::core::option::Option::None, ::core::option::Option::None,
                ::core::option::Option::None];"
            ),
            "const FORMULA_SLOTS: usize = 1usize;",
            &format!("const IMAGE_HOOKS: &'static [u8] = &[{p}((true, true, false), false),"),
            &format!("{p}((true, true, true), false), {p}((true, false, false), false),"),
            "2 => ::core::option::Option::Some((<Model as __hooks::Hooks>::ticks(self), 0)),",
            "::sim_periph::__private::answer_timeline(&<Model as __hooks::Hooks>::latch(self))",
        ],
    );
}

/// A counter read method of a field is a formula in its field: its hook takes the field's mask and lowest bit, cut to
/// the descriptor's readable bits, and has no place where they are all ones (`CMD.ARG`, each `ID[n]`). Its arm gives
/// the counter with the register's readable stored word where the field covers part of the register (`CR.SPEED`,
/// bits 4 to 7, beside the stored `GO`), or the reset value of a register its read methods serve whole (`DR.V`); one
/// that covers the word has no word in its arm.
#[test]
fn a_counter_read_method_of_a_field_is_a_formula_in_its_field() {
    let out = run("
        #[read(CR.SPEED)] fn speed(&self) -> Anchored<Counter> { x }
        #[read(DR.V)] fn v(&self) -> Anchored<Counter> { x }
        #[read(CMD.ARG)] fn arg(&self) -> Anchored<Counter> { x }
        #[read(ID[n].ID)] fn id(&self, n: usize) -> Anchored<Counter> { x }
    ");
    let p = "::sim_periph::__private::ElementIndex::from_element";
    let hooks = [
        hook(0, 0xF0, 4),
        hook(1, 0xFFFF, 0),
        hook(2, u32::MAX, 0),
        hook(3, u32::MAX, 0),
        hook(4, u32::MAX, 0),
    ];
    let hooks: Vec<&str> = hooks.iter().flatten().map(String::as_str).collect();
    has(&out, &hooks);
    has(
        &out,
        &[
            "const FORMULA_SLOTS: usize = 5usize;",
            &format!(
                "0 => ::core::option::Option::Some((<Model as __hooks::Hooks>::speed(self), {}",
                readable_word(0)
            ),
            "2 => ::core::option::Option::Some((<Model as __hooks::Hooks>::v(self), (0 & const {",
            "3 => ::core::option::Option::Some((<Model as __hooks::Hooks>::arg(self), 0)),",
            &format!(
                "5 => ::core::option::Option::Some((<Model as __hooks::Hooks>::id(self, {p}(1)), 0)),"
            ),
        ],
    );
}

/// The stored word beside a field's read method is the word a read gives: in the descriptor's readable bits, a const
/// of the arm, in a formula's arm and in a view's answer, which the register image serves past the bus read that
/// clears the others. A register's own method's view answers in the readable bits too.
#[test]
fn the_stored_word_beside_a_read_method_is_the_readable_word() {
    let module = "mod pump { pub struct Pump {} struct Model {} impl Model {
        #[read(TICK.V)] fn tick(&self) -> Anchored<Counter> { x }
        #[read(LEVEL.V)] fn level(&self) -> u8 { 0 }
        #[read(RAW)] fn raw(&self) -> u32 { 0 }
    } }";
    let list = "TICK @ 0x0 reset 0 { V @ 0:16 ro; K @ 31 wo; }
        LEVEL @ 0x4 reset 0 { V @ 0:8 ro; K @ 31 wo; }
        RAW @ 0x8 reset 0 { V @ 0:8 ro; K @ 31 wo; }";
    let out: String =
        super::super::callback(format!("{{}} {{ {module} }} {{ {list} }}").parse().unwrap())
            .to_string()
            .split_whitespace()
            .collect();
    has(
        &out,
        &[
            &format!(
                "0 => ::core::option::Option::Some((<Model as __hooks::Hooks>::tick(self), {}",
                readable_word(0)
            ),
            &format!("let mut word = {}", readable_word(1)),
            "::core::result::Result::map(::sim_periph::__private::answer(<Model as __hooks::Hooks>::raw(self)),
                |value| { value & const { (::sim_periph::regs::RegDesc {",
        ],
    );
}

/// A field's timeline or counter read method can't fail: the field takes its value's bits at the read instant, with
/// no error path; a fallible one (`Result`) ends the read with its error.
#[test]
fn a_field_read_from_a_timeline_or_a_counter_has_no_error_path() {
    let out = run("
        #[read(SR.BUSY)] fn busy(&self) -> impl Timeline<Value = bool> { x }
        #[read(SR.LEVEL)] fn level(&self) -> Result<u8, BusError> { Ok(1) }
        #[read(DR.V)] fn v(&self) -> Anchored<Counter> { x }
    ");
    let now =
        "::sim_periph::__private::FieldValue::bits(::sim_periph::time::Now::default().value(&";
    has(
        &out,
        &[
            &format!(
                "::sim_periph::__private::merge(word, 1, 0, {now}<Model as __hooks::Hooks>::busy(self))));"
            ),
            "::sim_periph::__private::merge(word, 4080, 4, ::sim_periph::__private::answer_result(<Model as \
             __hooks::Hooks>::level(self))?);",
            &format!(
                "::sim_periph::__private::merge(word, 65535, 0, {now}<Model as __hooks::Hooks>::v(self))));"
            ),
        ],
    );
}

/// `SR` and the array `ID` are unmodeled: three marks, at the offsets 0x4, 0x10, and 0x18.
const UNMODELED: &str = "CR @ 0x0 reset 0 { GO @ 0 rw; }
    SR @ 0x4 reset 0 unmodeled { BUSY @ 0 ro; }
    ID[2] @ 0x10 stride 0x8 reset 0 unmodeled { ID @ 0:32 rw; }";

/// The expansion of a model with `methods` over `UNMODELED`, without spaces.
fn unmodeled(methods: &str) -> String {
    let module =
        format!("mod pump {{ pub struct Pump {{}} struct Model {{}} impl Model {{ {methods} }} }}");
    let out = super::super::callback(
        format!("{{}} {{ {module} }} {{ {UNMODELED} }}")
            .parse()
            .unwrap(),
    );
    out.to_string().split_whitespace().collect()
}

#[test]
fn an_unmodeled_register_is_storage_whose_first_access_warns() {
    let out = unmodeled("");
    let p = "::sim_periph::__private::image_allowance";
    let warn = |slot: u32, offset: u32| {
        format!(
            "if !self.__unmodeled[{slot}] {{ self.__unmodeled[{slot}] = true; \
             fx.warn(::sim_periph::Warning::Unmodeled {{ offset: {offset} }}); }}"
        )
    };
    has(
        &out,
        &[
            "pub(super) __unmodeled: ::sim_periph::State<[bool; 3usize]>,",
            "__unmodeled: ::sim_periph::State::new([false; 3usize])",
            "v.array(&mut self.__unmodeled);",
            "v.array(&self.__unmodeled);",
            "const READS: &'static [::core::option::Option<::sim_periph::regs::ReadClass>] = &[::core::option::Option::None,
                ::core::option::Option::Some(::sim_periph::regs::ReadClass { value: ::sim_periph::regs::ReadValue::Plain,
                mutates: true, }),",
            "const WRITES: &'static [bool] = &[false, false, false, false];",
            "const KEPT: &'static [u32] = &[0u32, 0u32, 0u32, 0u32];",
            &format!("1 => {{ {} ::core::option::Option::None }},", warn(0, 4)),
            &format!("2 => {{ {} ::core::option::Option::None }},", warn(1, 16)),
            &format!("3 => {{ {} ::core::result::Result::Ok(()) }},", warn(2, 24)),
            &format!(
                "const IMAGE_HOOKS: &'static [u8] = &[{p}((false, true, false), false), \
                 {p}((true, false, false), true),"
            ),
        ],
    );
    assert!(
        !out.contains("CellInit::reset(&mutself.__unmodeled"),
        "no reset writes the marks"
    );
    assert!(
        !run("").contains("__unmodeled"),
        "a model without unmodeled registers has no marks"
    );
}

#[test]
fn a_method_on_an_unmodeled_register_is_refused() {
    let refused =
        "an `unmodeled` register has no read or write method: the framework serves it as storage";
    for methods in [
        "#[read(SR.BUSY)] fn busy(&self) -> bool { true }",
        "#[write(ID[n])] fn id(&mut self, n: usize) {}",
    ] {
        let out = unmodeled(methods);
        let message: String = refused.split_whitespace().collect();
        assert!(
            out.contains("compile_error") && out.contains(&message),
            "`{out}` lacks `{message}`"
        );
    }
}

/// A register served by read methods (`CR` by its register read method, `SR` by one read method per field) has no
/// word: its methods see its reset value from the list where they would see its word, the written lanes of a write
/// over it and the read methods' values over it, and the words after it move down (`CMD`'s word is 1, after `DR`'s).
#[test]
fn a_served_register_s_methods_see_its_reset_value_and_the_later_words_move_down() {
    let out = run("
        #[read(CR)] fn cr(&self) -> u32 { 0 }
        #[write(CR.GO)] fn go(&mut self, req: FieldWrite<PumpCr, bool>) {}
        #[read(SR.BUSY)] fn busy(&self) -> bool { true }
        #[read(SR.LEVEL)] fn level(&self) -> u8 { 0 }
        #[write(CMD)] fn cmd(&mut self, req: PumpCmdWrite) {}
    ");
    has(
        &out,
        &[
            "0 => { let data = ::sim_periph::__private::lane_merged(req.lanes(), data, || 0) & !absent;",
            "let mut word = (0 & const { (::sim_periph::regs::RegDesc {",
            "3 => { let data = ::sim_periph::__private::lane_merged(req.lanes(), data, || \
             ::sim_periph::__private::RegisterBlock::word(&self.__regs, 1)) & !absent;",
            "const REGISTERS: [usize; 5usize] = [2usize, 3usize, 4usize, 5usize, 6usize];",
        ],
    );
}

#[test]
fn a_served_register_has_no_reset_method() {
    fails(
        "#[reset(CR)] fn cr_reset(&self) -> u32 { 1 } #[read(CR)] fn cr(&self) -> u32 { 0 }",
        "a register served by read methods has no word: it has no reset method",
    );
}

/// A register served by read methods keeps no word, so none of its fields is `wonce`, `rc`, or `rs`.
#[test]
fn a_served_register_has_no_write_once_or_read_action_bits() {
    let list = "KEY @ 0x0 reset 0 { LOCK @ 0:8 rw + wonce; }";
    let module = "mod pump { pub struct Pump {} struct Model {} impl Model { \
                  #[read(KEY)] fn key(&self) -> u32 { 0 } } }";
    let out = super::super::callback(format!("{{}} {{ {module} }} {{ {list} }}").parse().unwrap())
        .to_string();
    assert!(
        out.contains("compile_error")
            && out.contains("none of its fields is `wonce`, `rc`, or `rs`"),
        "{out}"
    );
}

/// A register served by read methods keeps no word, so it has no reset value by parameter.
#[test]
fn a_served_register_has_no_reset_value_by_parameter() {
    let list = "STATUS @ 0x0 reset 0x1 reset(unit = One) 0x3 { READY @ 0 ro; }";
    let module = "mod pump { pub enum Unit { Zero, One } pub struct Pump { #[default(Unit::Zero)] unit: Unit } \
                  struct Model {} impl Model { #[read(STATUS)] fn status(&self) -> u32 { 1 } } }";
    let out = super::super::callback(format!("{{}} {{ {module} }} {{ {list} }}").parse().unwrap())
        .to_string();
    assert!(
        out.contains("compile_error") && out.contains("it has no reset value by parameter"),
        "{out}"
    );
}

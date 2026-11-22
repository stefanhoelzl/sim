//! Unit tests of the read and write methods' rules (the behavior in a real crate is in `tests/compile/module/`).

const LIST: &str = "SR @ 0x0 reset 0 { BUSY @ 0 ro; LEVEL @ 4:8 ro; }";

/// The expansion of a model with `methods` over `LIST`.
fn run(methods: &str) -> String {
    let module =
        format!("mod pump {{ pub struct Pump {{}} struct Model {{}} impl Model {{ {methods} }} }}");
    super::super::callback(format!("{{}} {{ {module} }} {{ {LIST} }}").parse().unwrap()).to_string()
}

/// A register or a field has one read method and a target one write method, the names in any case; a read and a
/// write method of one target, and methods of other targets, pass.
#[test]
fn a_register_or_a_field_has_one_read_method_and_a_target_one_write_method() {
    let run = |methods: &str| {
        let module = format!(
            "mod pump {{ pub struct Pump {{}} struct Model {{}} impl Model {{ {methods} }} }}"
        );
        let list = "CR @ 0x0 reset 0 { EN @ 0 rw; MODE @ 1:2 rw; }";
        super::super::callback(format!("{{}} {{ {module} }} {{ {list} }}").parse().unwrap())
            .to_string()
    };
    let read =
        |target: &str, name: &str| format!("#[read({target})] fn {name}(&self) -> u32 {{ 0 }}");
    let write = |target: &str, name: &str| format!("#[write({target})] fn {name}(&mut self) {{}}");
    for (methods, refused) in [
        (
            read("CR.EN", "a") + &read("cr.en", "b"),
            "a second `#[read]` method of `cr.en`",
        ),
        (
            read("CR", "a") + &read("CR", "b"),
            "a second `#[read]` method of `CR`",
        ),
        (
            write("CR.MODE", "a") + &write("CR.MODE", "b"),
            "a second `#[write]` method of `CR.MODE`",
        ),
        (
            write("CR", "a") + &write("Cr", "b"),
            "a second `#[write]` method of `Cr`",
        ),
    ] {
        let out = run(&methods);
        assert!(out.contains(refused), "{methods}: {out}");
        assert!(
            out.contains("a register or a field has one read method, a target one write method"),
            "{out}"
        );
    }
    let methods = [
        read("CR.EN", "a"),
        read("CR.MODE", "b"),
        read("CR", "c"),
        write("CR.EN", "d"),
        write("CR.MODE", "e"),
        write("CR", "f"),
    ]
    .concat();
    let out = run(&methods);
    assert!(!out.contains("a second"), "{out}");
}

const REFUSED: &str = "a view takes `fx` to warn only, as `fx.warn(..)`: \
                       a view that depends on time returns a timeline";

#[test]
fn a_view_that_uses_its_fx_other_than_to_warn_is_refused() {
    for body in [
        "fx.value(&self.t)",
        "if true { fx.warn(W); fx.value(&t) } else { false }",
        "Effects::value(fx, &self.t)",
        "let e = fx; e.value(&self.t)",
        "let _ = fx; true",
        "helper(fx)",
        "fx.warn",
        "fx.warn[0]",
        "fx . other(W)",
    ] {
        let out = run(&format!(
            "#[read(SR.BUSY)] fn busy(&self, fx: &mut Effects) -> bool {{ {body} }}"
        ));
        assert!(out.contains(REFUSED), "{body}: {out}");
    }
    let out = run("#[read(SR.BUSY)] fn busy(&self, e: &mut Effects) -> bool { e.value(&t) }");
    assert!(out.contains(REFUSED), "whatever its name: {out}");
}

#[test]
fn a_view_that_warns_an_action_that_reads_a_value_and_other_names_pass() {
    for method in [
        "#[read(SR.BUSY)] fn busy(&self, fx: &mut Effects) -> bool { fx.warn(W); if x { fx.warn(V) } true }",
        "#[read(SR.BUSY)] fn busy(&mut self, fx: &mut Effects) -> bool { fx.value(&t) }",
        "#[read(SR.BUSY)] fn busy(&self, _: &mut Effects) -> bool { value(&t) }",
        "#[read(SR.BUSY)] fn busy(&self, fx: &mut Effects) -> bool { other.value(&t) }",
        "#[read(SR.BUSY)] fn busy(&self) -> bool { fx.value(&t) }",
    ] {
        let out = run(method);
        assert!(!out.contains(REFUSED), "{method}: {out}");
    }
}

/// A target names its register and its field in any case: the method serves the field either way.
#[test]
fn a_target_names_its_register_and_field_in_any_case() {
    let method = |target: &str| {
        run(&format!(
            "#[read({target})] fn busy(&self) -> bool {{ true }}"
        ))
    };
    let exact = method("SR.BUSY");
    assert!(exact.contains("busy"), "{exact}");
    for target in ["sr.busy", "Sr.Busy", "SR.busy"] {
        assert_eq!(method(target), exact, "{target}");
    }
}

#[test]
fn a_receiver_is_mutable_shared_or_neither() {
    let sig = |s: &str| syn::parse_str::<syn::Signature>(s).unwrap();
    assert_eq!(super::mutable_receiver(&sig("fn f(&mut self)")), Some(true));
    assert_eq!(super::mutable_receiver(&sig("fn f(&self)")), Some(false));
    assert_eq!(super::mutable_receiver(&sig("fn f(self)")), None);
    assert_eq!(super::mutable_receiver(&sig("fn f(x: u8)")), None);
}

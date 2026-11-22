//! Unit tests of the access rules' expansion and their refusals (their behavior on a machine is in
//! `sim-machine`'s `tests/model/check.rs`).

/// The register list: a register with two fields and a field array, and a register array.
const LIST: &str = "CR @ 0x0 reset 0 { EN @ 0 rw; MODE @ 4:4 rw; CH[2] @ 8:2 rw; } \
                    BANK[2] @ 0x8 reset 0 { V @ 0:32 rw; }";

/// The expansion of a model with `methods` over `LIST`.
fn run(methods: &str) -> String {
    let module =
        format!("mod pump {{ pub struct Pump {{}} struct Model {{}} impl Model {{ {methods} }} }}");
    super::super::callback(format!("{{}} {{ {module} }} {{ {LIST} }}").parse().unwrap()).to_string()
}

/// The rule `#[access(targets)] fn rule(params) ..`.
fn rule(targets: &str, params: &str) -> String {
    format!(
        "#[access({targets})] fn rule({params}) -> RegisterAccess<BusError> {{ RegisterAccess::Allow }}"
    )
}

const ATTRS: &str = "&self, attrs: &NeutralAttrs";

/// The expansion of a register arm `range` whose rules are `calls` (each [`call`]).
fn arm(range: &str, calls: &[String]) -> String {
    format!("{range} => {{ {} }}", calls.join(" "))
}

/// The expansion of a rule call `call` that hides the bits `mask`: its refusal ends the arm.
fn call(mask: u32, call: &str) -> String {
    format!(
        "if let :: core :: result :: Result :: Err (e) = :: sim_periph :: __private :: rule (& mut hidden , {mask} , \
         {call}) {{ break 'rules :: core :: result :: Result :: Err (e) ; }}"
    )
}

/// What the generated `RULES` of `RegisterMethods` begins with: the rules of a model that has one.
const RULES: &str = "> = :: core :: option :: Option :: Some (| model , index , attrs | { let mut hidden = 0 ; \
                     let verdict = 'rules : { match index {";

/// What the generated `RULES` ends with: a register no rule covers answers `None`, every arm the bits it hid.
const TAIL: &str = "_ => return :: core :: option :: Option :: None , } :: core :: result :: Result :: Ok (hidden) } \
                    ; :: core :: option :: Option :: Some (verdict) }) ;";

/// What `ModelDef::RULES` of a model with registers is: its register table's.
const MODEL_RULES: &str =
    "> = < Self as :: sim_periph :: __private :: RegisterMethods > :: RULES ;";

/// Each rule over a register's fields runs in the arm of its register, in source order, with the bits of its
/// fields (a field array whole, a register all its bits); a rule over a register array's elements in a range of
/// arms, with the element when it takes one; a register no rule covers answers `None`; the registers under a rule
/// get the checked allowance, and the model's `ModelDef::RULES` are the table's.
#[test]
fn a_rule_runs_in_the_arm_of_each_register_it_covers() {
    let out = run(&(rule("CR.MODE, CR.CH", ATTRS)
        + &rule("BANK[n]", &format!("{ATTRS}, n: usize")).replace("fn rule", "fn bank")
        + &rule("CR", ATTRS).replace("fn rule", "fn whole")));
    assert!(out.contains(RULES), "{out}");
    assert!(out.contains(MODEL_RULES), "{out}");
    let cr = [
        call(4080, "Model :: rule (model , attrs)"),
        call(u32::MAX, "Model :: whole (model , attrs)"),
    ];
    assert!(
        out.contains(&arm("0", &cr)),
        "MODE and both CH elements: 0xFF0, then the whole register; {out}"
    );
    let bank = call(
        u32::MAX,
        "Model :: bank (model , attrs , < usize as :: sim_periph :: __private :: ElementIndex > :: from_element \
         (index - 1))",
    );
    assert!(
        out.contains(&(arm("1 ..= 2", &[bank]) + " " + TAIL)),
        "{out}"
    );
    assert_eq!(
        out.matches(":: sim_periph :: __private :: checked_allowance")
            .count(),
        3,
        "{out}"
    );
}

/// A rule over a register array at the front of the list gets the access's index as the element.
#[test]
fn an_array_first_in_the_list_gets_the_index() {
    let module = format!(
        "mod pump {{ pub struct Pump {{}} struct Model {{}} impl Model {{ {} }} }}",
        rule("BANK[n]", &format!("{ATTRS}, n: usize"))
    );
    let list = "BANK[2] @ 0x0 reset 0 { V @ 0:32 rw; }";
    let out = super::super::callback(format!("{{}} {{ {module} }} {{ {list} }}").parse().unwrap())
        .to_string();
    let element = call(
        u32::MAX,
        "Model :: rule (model , attrs , < usize as :: sim_periph :: __private :: ElementIndex > :: from_element \
         (index))",
    );
    assert!(out.contains(&arm("0 ..= 1", &[element])), "{out}");
}

/// A rule's element is the array's index type, as the list names it: a rule whose parameter is another type doesn't
/// compile (`fail_rule_element_type`).
#[test]
fn an_indexed_rule_takes_the_array_s_index_type() {
    let module = format!(
        "mod pump {{ pub struct Pump {{}} struct Model {{}} impl Model {{ {} }} }}",
        rule("BANK[n]", &format!("{ATTRS}, n: Upper"))
    );
    let list = "BANK[2] @ 0x0 index Upper reset 0 { V @ 0:32 rw; }";
    let out = super::super::callback(format!("{{}} {{ {module} }} {{ {list} }}").parse().unwrap())
        .to_string();
    assert!(
        out.contains("Model :: rule (model , attrs , < Upper as :: sim_periph :: __private :: ElementIndex > :: from_element (index))"),
        "{out}"
    );
}

/// A model without a rule keeps the trait's default (which its `ModelDef::RULES` names) and the image allowances as
/// they are, and its read actions ask no hidden bits; a register under a rule asks them before each field read action.
#[test]
fn no_rule_no_access_rules() {
    let action = "#[read(CR.EN)] fn en(&mut self) -> bool { true }";
    let out = run(action);
    assert!(!out.contains(RULES), "{out}");
    assert!(out.contains(MODEL_RULES), "the table's default: {out}");
    assert!(!out.contains("checked_allowance"), "{out}");
    assert!(!out.contains("req . shows"), "{out}");
    let out = run(&(rule("BANK[n]", ATTRS) + action));
    assert!(
        !out.contains("req . shows"),
        "another register's rule: {out}"
    );
    let out = run(&(rule("CR.MODE", ATTRS) + action));
    assert!(out.contains("if req . shows (1)"), "{out}");
}

/// The refusals: a target the list doesn't have, `[n]` where it isn't an array or missing where it is, an element
/// of a field array, a rule with the element over a register, and another signature.
#[test]
fn a_rule_names_what_the_list_has_with_its_signature() {
    let indexed = format!("{ATTRS}, n: usize");
    for (methods, refused) in [
        (rule("SR", ATTRS), "no such register in the register list"),
        (rule("CR.NOPE", ATTRS), "no such field in the register"),
        (
            rule("CR[n]", ATTRS),
            "a register array is named `REG[n]`, a register `REG`",
        ),
        (
            rule("BANK", ATTRS),
            "a register array is named `REG[n]`, a register `REG`",
        ),
        (
            rule("CR.CH[n]", ATTRS),
            "a rule covers a field array whole: `FIELD`",
        ),
        (
            rule("CR", &indexed),
            "a rule that takes the element covers register arrays only",
        ),
        (
            rule("CR", "&mut self, attrs: &NeutralAttrs"),
            "an access rule takes `&self`, the attributes, and the element of a register array, nothing else",
        ),
        (
            rule("CR", "&self"),
            "an access rule takes `&self`, the attributes, and the element of a register array, nothing else",
        ),
        (
            "#[access(CR CR)] fn rule(&self, a: &A) {}".to_owned(),
            "expected `,`",
        ),
        (
            "#[access = 1] fn rule(&self, a: &A) {}".to_owned(),
            "expected `(`",
        ),
    ] {
        let out = run(&methods);
        assert!(out.contains(refused), "{methods}: {out}");
    }
}

/// A rule over some fields of a register with a register read or write method doesn't compile: the method is the
/// method of every field. A rule over the whole register, or over some fields of a register with field methods,
/// passes.
#[test]
fn a_rule_over_some_fields_of_a_register_with_a_register_method_is_refused() {
    let refused = "a rule over some fields of a register with a register read or write method";
    let read = "#[read(CR)] fn cr(&mut self) -> u32 { 0 }";
    let write = "#[write(CR)] fn cr(&mut self, req: PumpCrWrite) {}";
    let field = "#[write(CR.EN)] fn en(&mut self, req: FieldWrite<PumpCr, bool>) {}";
    for methods in [read, write] {
        let out = run(&(rule("CR.MODE", ATTRS) + methods));
        assert!(out.contains(refused), "{methods}: {out}");
        let out = run(&(rule("CR.EN, CR.MODE, CR.CH", ATTRS) + methods));
        assert!(!out.contains(refused), "every field: {out}");
        let out = run(&(rule("CR", ATTRS) + methods));
        assert!(!out.contains(refused), "the register: {out}");
    }
    let out = run(&(rule("CR.MODE", ATTRS) + field));
    assert!(!out.contains(refused), "a field method: {out}");
}

/// The macro allows the lints the rule's signature trips: a rule may leave `self` unread and decide from the
/// attributes alone, and its memory system's attributes may be small and `Copy`.
#[test]
fn a_rule_allows_the_lints_its_signature_trips() {
    let out = run(&rule("CR", ATTRS));
    assert!(
        out.contains("# [allow (clippy :: unused_self , clippy :: trivially_copy_pass_by_ref , reason = \"the signature `#[access]` takes\")] fn rule"),
        "{out}"
    );
}

/// A rule that names every field of a register one by one covers the whole register, its reserved bits too: its
/// mask is all bits.
#[test]
fn a_rule_over_every_field_covers_the_whole_register() {
    let out = run(&rule("CR.EN, CR.MODE, CR.CH", ATTRS));
    assert!(
        out.contains(&call(u32::MAX, "Model :: rule (model , attrs)")),
        "{out}"
    );
}

/// A rule that names the only field of a register narrower than the word covers the whole register: its mask is all
/// bits, not the field's.
#[test]
fn a_rule_over_the_only_field_covers_the_whole_register() {
    let module = format!(
        "mod pump {{ pub struct Pump {{}} struct Model {{}} impl Model {{ {} }} }}",
        rule("SR.F", ATTRS)
    );
    let list = "SR @ 0x0 reset 0 { F @ 0:8 rw; }";
    let out = super::super::callback(format!("{{}} {{ {module} }} {{ {list} }}").parse().unwrap())
        .to_string();
    assert!(
        out.contains(&call(u32::MAX, "Model :: rule (model , attrs)")),
        "{out}"
    );
}

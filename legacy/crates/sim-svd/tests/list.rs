//! The register list (`<block>_regs!`): requirements of several parameters, field arrays folded from numbered
//! fields, and reset values chosen by the instance parameter.

/// The window of `P`, 0x400 bytes, which the peripherals derived from it share.
const BLOCK: &str =
    "<addressBlock><offset>0x0</offset><size>0x400</size><usage>registers</usage></addressBlock>";

/// A device with the peripheral `P` holding `regs` and the peripherals `others`, each derived from `P`.
fn svd(regs: &str, others: &[&str]) -> String {
    let derived: Vec<String> = (1_u32..)
        .zip(others)
        .map(|(n, name)| {
            format!(
                "<peripheral derivedFrom=\"P\"><name>{name}</name><baseAddress>{:#x}</baseAddress></peripheral>",
                0x4000_0000 + n * 0x400
            )
        })
        .collect();
    format!(
        r#"<?xml version="1.0"?>
<device schemaVersion="1.1">
  <name>D</name><version>1</version><description>d</description>
  <addressUnitBits>8</addressUnitBits><width>32</width><size>0x20</size>
  <access>read-write</access><resetValue>0x0</resetValue><resetMask>0xFFFFFFFF</resetMask>
  <peripherals>
    <peripheral><name>P</name><baseAddress>0x40000000</baseAddress>{BLOCK}<registers>{regs}</registers></peripheral>
    {}
  </peripherals>
</device>"#,
        derived.concat()
    )
}

/// Register `R` at 0 with the reset value `reset` and the fields `(name, lsb, width)`.
fn reg(reset: u32, fields: &[(&str, u32, u32)]) -> String {
    let fields: Vec<String> = fields
        .iter()
        .map(|(name, lsb, width)| {
            format!("<field><name>{name}</name><bitOffset>{lsb}</bitOffset><bitWidth>{width}</bitWidth></field>")
        })
        .collect();
    format!(
        "<register><name>R</name><addressOffset>0x0</addressOffset><resetValue>{reset:#x}</resetValue>\
         <fields>{}</fields></register>",
        fields.concat()
    )
}

/// `R` with `M0` to `M3` (2 bits each) and `X` at bit 8.
fn numbered() -> String {
    svd(
        &reg(
            0,
            &[
                ("M0", 0, 2),
                ("M1", 2, 2),
                ("M2", 4, 2),
                ("M3", 6, 2),
                ("X", 8, 1),
            ],
        ),
        &[],
    )
}

/// The `[block]` of the instances `instances`, with the extra lines `extra`.
fn block(instances: &[&str], extra: &str) -> String {
    let names: Vec<String> = instances.iter().map(|i| format!("\"{i}\"")).collect();
    format!(
        "[block]\nname = \"P\"\ninstances = [{}]\n{extra}\n",
        names.join(", ")
    )
}

/// One override entry for register `R`, citing a source.
fn entry(body: &str) -> String {
    format!("[[override]]\nsource = \"RM\"\nreg = \"R\"\n{body}\n")
}

/// A field fold of `fields` from `first`, `count` elements, into `MODE`, with the extra lines `extra`.
fn fold(fields: &str, first: u32, count: u32, extra: &str) -> String {
    format!(
        "[[field_fold]]\nreg = \"R\"\nfields = \"{fields}\"\nfirst = {first}\ncount = {count}\nname = \"MODE\"\n\
         source = \"RM\"\n{extra}\n"
    )
}

fn generate(svd: &str, overrides: &str) -> String {
    match sim_svd::generate(svd, overrides, "test") {
        Ok(module) => module,
        Err(e) => panic!("{e}"),
    }
}

#[track_caller]
fn has(module: &str, lines: &[&str]) {
    for line in lines {
        assert!(module.contains(line), "`{line}` missing in {module}");
    }
}

#[track_caller]
fn fails(svd: &str, overrides: &str, expect: &str) {
    match sim_svd::generate(svd, overrides, "test") {
        Ok(module) => panic!("unexpected success:\n{module}"),
        Err(e) => assert!(
            e.to_string().contains(expect),
            "`{e}` does not contain `{expect}`"
        ),
    }
}

#[test]
fn a_field_exists_where_any_listed_parameter_holds() {
    let overrides = format!(
        "{}{}{}",
        block(&["P"], ""),
        entry("field = \"M0\"\nrequires = [\"sync = Present\", \" smart=Present \"]"),
        entry("field = \"M1\"\nrequires = [\"sync = Present\"]"),
    );
    has(
        &generate(&numbered(), &overrides),
        &[
            "M0 @ 0:2 rw requires(sync = Present | smart = Present);",
            "M1 @ 2:2 rw requires(sync = Present);",
        ],
    );
}

#[test]
fn a_requirement_list_is_checked() {
    for (body, expect) in [
        (
            "requires = []",
            "override #1: `requires = []` names no `PARAM = VARIANT`",
        ),
        (
            "requires = [\"sync = Present\", \"smart\"]",
            "`requires = \"smart\"` is not `PARAM = VARIANT`",
        ),
        ("requires = 3", "overrides: "),
    ] {
        let overrides = format!(
            "{}{}",
            block(&["P"], ""),
            entry(&format!("field = \"M0\"\n{body}"))
        );
        fails(&numbered(), &overrides, expect);
    }
}

#[test]
fn a_field_fold_makes_numbered_fields_one_array() {
    let overrides = format!(
        "{}{}",
        block(&["P"], ""),
        fold("M%s", 0, 4, "index = \"crate::Pin\"")
    );
    let module = generate(&numbered(), &overrides);
    has(
        &module,
        &[
            "R @ 0x00 reset 0x0 {\n                MODE[4] @ 0:2 rw index crate::Pin;\n                X @ 8:1 rw;",
        ],
    );
    let overrides = format!("{}{}", block(&["P"], ""), fold("M%s", 1, 3, ""));
    has(
        &generate(&numbered(), &overrides),
        &["M0 @ 0:2 rw;\n                MODE[3] @ 2:2 rw;\n                X @ 8:1 rw;"],
    );
}

#[test]
fn a_fold_takes_the_requirement_of_its_elements() {
    let requires = |field: &str| {
        entry(&format!(
            "field = \"{field}\"\nrequires = \"pins = Sixteen\""
        ))
    };
    let later = format!(
        "{}{}{}{}",
        block(&["P"], ""),
        requires("M2"),
        requires("M3"),
        fold("M%s", 0, 4, "")
    );
    has(
        &generate(&numbered(), &later),
        &["MODE[4] @ 0:2 rw requires(pins = Sixteen) from 2;"],
    );
    let all: String = ["M0", "M1", "M2", "M3"].into_iter().map(requires).collect();
    let all = format!("{}{all}{}", block(&["P"], ""), fold("M%s", 0, 4, ""));
    has(
        &generate(&numbered(), &all),
        &["MODE[4] @ 0:2 rw requires(pins = Sixteen);"],
    );
}

#[test]
fn field_fold_errors() {
    let requires = entry("field = \"M1\"\nrequires = \"pins = Sixteen\"");
    let first = entry("field = \"M0\"\nrequires = \"pins = Sixteen\"");
    let ro = entry("field = \"M2\"\nmode = \"ro\"");
    let cases = [
        (
            fold("M%s", 0, 4, "").replace("\"RM\"", "\" \""),
            "field fold #1: P: `source` must cite",
        ),
        (fold("M", 0, 4, ""), "`fields` needs `%s`"),
        (fold("M%s", 0, 1, ""), "`count` at least 2"),
        (
            fold("M%s", 0, 2, "index = \"a b\""),
            "`index` names a type by its path",
        ),
        (
            fold("M%s", 0, 2, "index = \"crate::\""),
            "`index` names a type by its path",
        ),
        (
            fold("M%s", 0, 2, "").replace("reg = \"R\"", "reg = \"S\""),
            "unknown register S",
        ),
        (fold("M%s", 0, 5, ""), "unknown field R.M4"),
        (
            fold("M%s", 0, 2, "") + &fold("M%s", 1, 2, ""),
            "field fold #2: P: unknown field R.M1",
        ),
        (ro + &fold("M%s", 0, 4, ""), "field R.M2 differs from M0"),
        (requires.clone() + &first + &fold("M%s", 0, 2, ""), ""),
        (
            requires + &fold("M%s", 1, 3, ""),
            "the fields of MODE differ in their requirement",
        ),
        (
            first + &fold("M%s", 0, 2, ""),
            "the fields of MODE differ in their requirement",
        ),
        ("[[field_fold]]\nreg = \"R\"\n".to_owned(), "overrides: "),
    ];
    for (entries, expect) in cases {
        let overrides = format!("{}{entries}", block(&["P"], ""));
        if expect.is_empty() {
            generate(&numbered(), &overrides);
        } else {
            fails(&numbered(), &overrides, expect);
        }
    }
}

#[test]
fn a_field_fold_checks_positions() {
    let gap = svd(&reg(0, &[("M0", 0, 2), ("M1", 3, 2)]), &[]);
    fails(
        &gap,
        &format!("{}{}", block(&["P"], ""), fold("M%s", 0, 2, "")),
        "field R.M1 differs from M0",
    );
    let wide = svd(&reg(0, &[("M0", 0, 2), ("M1", 2, 3)]), &[]);
    fails(
        &wide,
        &format!("{}{}", block(&["P"], ""), fold("M%s", 0, 2, "")),
        "field R.M1 differs from M0",
    );
}

/// `R` (fields `A`, bits 0-3, and `B`, bits 4-7, reset `reset`) in `P` and the instances `others`.
fn two_fields(reset: u32, others: &[&str]) -> String {
    svd(&reg(reset, &[("A", 0, 4), ("B", 4, 4)]), others)
}

/// The override entry that sets the reset value of `R` in `instance` to `value`.
fn reset_of(instance: &str, value: u32) -> String {
    entry(&format!("peripheral = \"{instance}\"\nreset = {value:#x}"))
}

const PORTS: &str = "parameter = { name = \"port\", values = [\"A\", \"B\", \"C\", \"D\"] }";

#[test]
fn instances_that_agree_on_their_own_fields_share_one_reset_value() {
    let overrides = format!(
        "{}{}{}",
        block(&["P", "Q"], ""),
        entry("peripheral = \"P\"\nfield = \"B\"\nremove = true"),
        reset_of("P", 0x1),
    );
    has(
        &generate(&two_fields(0x21, &["Q"]), &overrides),
        &["R @ 0x00 reset 0x21 {"],
    );
}

#[test]
fn the_parameter_chooses_the_reset_values_that_differ() {
    let svd = two_fields(0x5, &["Q", "S", "T"]);
    let instances = ["P", "Q", "S", "T"];
    let overrides = format!(
        "{}{}{}",
        block(&instances, PORTS),
        reset_of("Q", 0x7),
        reset_of("S", 0x7)
    );
    has(
        &generate(&svd, &overrides),
        &["R @ 0x00 reset 0x5 reset(port = B | port = C) 0x7 {"],
    );
    let overrides = format!(
        "{}{}{}{}",
        block(&instances, PORTS),
        reset_of("P", 0x0),
        reset_of("Q", 0x7),
        reset_of("T", 0x7)
    );
    has(
        &generate(&svd, &overrides),
        &["R @ 0x00 reset 0x7 reset(port = A) 0x0 reset(port = C) 0x5 {"],
    );
}

#[test]
fn reset_values_that_differ_without_the_parameter_are_an_error() {
    let overrides = format!("{}{}", block(&["P", "Q"], ""), reset_of("Q", 0x7));
    fails(
        &two_fields(0x5, &["Q"]),
        &overrides,
        "block P: the instances differ in the reset value of R, and no `parameter` chooses it",
    );
}

#[test]
fn the_bits_of_a_field_that_requires_a_parameter_are_no_difference() {
    let overrides = format!(
        "{}{}{}",
        block(&["P", "Q"], ""),
        entry("field = \"B\"\nrequires = \"smart = Present\""),
        reset_of("Q", 0x05),
    );
    has(
        &generate(&two_fields(0x25, &["Q"]), &overrides),
        &["R @ 0x00 reset 0x25 {"],
    );
    let overrides = format!(
        "{}{}{}",
        block(&["P", "Q"], ""),
        entry("field = \"B\"\nrequires = \"smart = Present\""),
        reset_of("Q", 0x24),
    );
    fails(
        &two_fields(0x25, &["Q"]),
        &overrides,
        "the instances differ in the reset value of R",
    );
}

#[test]
fn the_parameter_is_checked() {
    let svd = two_fields(0x5, &["Q"]);
    for (parameter, expect) in [
        (
            "{ name = \"port\", values = [\"A\"] }",
            "block P: `parameter` has 1 values for 2 instances",
        ),
        (
            "{ name = \"1port\", values = [\"A\", \"B\"] }",
            "`parameter` has a name and distinct values",
        ),
        (
            "{ name = \"port\", values = [\"A\", \"B-\"] }",
            "`parameter` has a name and distinct values",
        ),
        (
            "{ name = \"port\", values = [\"A\", \"A\"] }",
            "`parameter` has a name and distinct values",
        ),
        ("{ name = \"port\" }", "overrides: "),
    ] {
        fails(
            &svd,
            &block(&["P", "Q"], &format!("parameter = {parameter}")),
            expect,
        );
    }
}

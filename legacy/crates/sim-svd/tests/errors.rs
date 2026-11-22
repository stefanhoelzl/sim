//! The generator rejects invalid SVDs, override files and layouts with a message naming the culprit.

/// A device with one peripheral `P` (plus `Q` derived from it) holding `regs`.
fn svd_with(base: &str, regs: &str) -> String {
    format!(
        r#"<?xml version="1.0"?>
<device schemaVersion="1.1">
  <name>D</name><version>1</version><description>d</description>
  <addressUnitBits>8</addressUnitBits><width>32</width><size>0x20</size>
  <access>read-write</access><resetValue>0x0</resetValue><resetMask>0xFFFFFFFF</resetMask>
  <peripherals>
    <peripheral><name>P</name><baseAddress>{base}</baseAddress><registers>{regs}</registers></peripheral>
    <peripheral derivedFrom="P"><name>Q</name><baseAddress>0x40000400</baseAddress></peripheral>
  </peripherals>
</device>"#
    )
}

/// [`svd_with`] at `0x4000_0000` with a window of 0x400 bytes, which `Q` derives.
fn svd(regs: &str) -> String {
    svd_with("0x40000000", regs).replacen(
        "<registers>",
        &format!("{}<registers>", block(0, 0x400)),
        1,
    )
}

/// Register `name` at `offset` with `extra` XML (fields, access, ...).
fn reg(name: &str, offset: u32, extra: &str) -> String {
    format!(
        "<register><name>{name}</name><addressOffset>{offset:#x}</addressOffset>{extra}</register>"
    )
}

fn field(name: &str, lsb: u32, width: u32, extra: &str) -> String {
    format!(
        "<field><name>{name}</name><bitOffset>{lsb}</bitOffset><bitWidth>{width}</bitWidth>{extra}</field>"
    )
}

fn fields(f: &[String]) -> String {
    format!("<fields>{}</fields>", f.concat())
}

const BLOCK: &str = "[block]\nname = \"P\"\ninstances = [\"P\"]\n";

/// One override entry for register `R`, citing a source.
fn entry(body: &str) -> String {
    format!("[[override]]\nsource = \"RM\"\n{body}\n")
}

fn error(svd: &str, overrides: &str) -> String {
    match sim_svd::generate(svd, overrides, "test") {
        Ok(module) => format!("unexpected success:\n{module}"),
        Err(e) => e.to_string(),
    }
}

fn simple() -> String {
    svd(&reg(
        "R",
        0,
        &fields(&[field("A", 0, 4, ""), field("B", 4, 4, "")]),
    ))
}

#[track_caller]
fn assert_error(svd: &str, overrides: &str, expect: &str) {
    let err = error(svd, overrides);
    assert!(err.contains(expect), "`{err}` does not contain `{expect}`");
}

#[test]
fn simple_block_generates() {
    let module = sim_svd::generate(&simple(), BLOCK, "test").unwrap();
    assert!(module.contains("pub enum PInstance {"), "{module}");
    let both = BLOCK.replace("[\"P\"]", "[\"P\", \"Q\"]");
    let module = sim_svd::generate(&simple(), &both, "test").unwrap();
    assert!(
        module.contains("pub const ALL: [Self; 2] = [Self::P, Self::Q];"),
        "{module}"
    );
    assert!(
        module.contains(
            "R @ 0x00 reset 0x0 {\n                A @ 0:4 rw;\n                B @ 4:4 rw;"
        ),
        "one register list for both instances: {module}"
    );
}

#[test]
fn svd_errors() {
    assert_error("<device>", BLOCK, "SVD: ");
    assert_error(
        &simple(),
        &BLOCK.replace("\"P\"]", "\"X\"]"),
        "X: no such peripheral in the SVD",
    );
    assert_error(
        &svd_with("0x140000000", ""),
        BLOCK,
        "P: base address does not fit 32 bits",
    );
    assert_error(
        &svd(&reg("R", 0, "<size>16</size>")),
        BLOCK,
        "P.R: unsupported register size 16",
    );
    assert_error(
        &svd(&reg("R", 0, "<resetValue>0x100000000</resetValue>")),
        BLOCK,
        "P.R: reset value 0x100000000 is wider than 32 bits",
    );
    let zero_to_set = fields(&[field(
        "A",
        0,
        1,
        "<modifiedWriteValues>zeroToSet</modifiedWriteValues>",
    )]);
    assert_error(
        &svd(&reg("R", 0, &zero_to_set)),
        BLOCK,
        "P.R: field A: unsupported modifiedWriteValues zeroToSet",
    );
    let ro_w1c = "<access>read-only</access><modifiedWriteValues>oneToClear</modifiedWriteValues>";
    assert_error(
        &svd(&reg("R", 0, ro_w1c)),
        BLOCK,
        "P.R: a read-only field has no write behavior",
    );
    let wo_rc = "<access>write-only</access><readAction>clear</readAction>";
    assert_error(
        &svd(&reg("R", 0, wo_rc)),
        BLOCK,
        "P.R: a write-only field has no read action",
    );
    let ro_once = "<access>read-only</access>";
    let svd_ro = svd(&reg("R", 0, ro_once));
    assert_error(
        &svd_ro,
        &format!("{BLOCK}{}", entry("reg = \"R\"\nmode = \"ro+wonce\"")),
        "mode `ro+wonce`",
    );
}

#[test]
fn svd_read_actions_without_a_defined_effect_are_rejected() {
    for action in ["modify", "modifyExternal"] {
        let f = fields(&[field(
            "A",
            0,
            2,
            &format!("<readAction>{action}</readAction>"),
        )]);
        assert_error(
            &svd(&reg("R", 0, &f)),
            BLOCK,
            &format!("P.R: field A: unsupported readAction {action}: "),
        );
    }
}

/// `(override entry body, expected error)` for one override on the `simple()` SVD.
fn assert_entry_errors(cases: &[(&str, &str)]) {
    for (body, msg) in cases {
        assert_error(&simple(), &format!("{BLOCK}{}", entry(body)), msg);
    }
}

#[test]
fn override_file_errors() {
    assert_error(&simple(), "[block]", "overrides: ");
    assert_error(
        &simple(),
        &format!("{BLOCK}[[override]]\nreg = \"R\"\nsource = \" \"\nremove = true\n"),
        "override #1: `source` must cite",
    );
    assert_entry_errors(&[
        (
            "peripheral = \"X\"\nreg = \"R\"\nremove = true",
            "override #1: unknown instance `X`",
        ),
        ("reg = \"R\"", "exactly one of"),
        ("reg = \"R\"\nremove = false", "exactly one of"),
        ("reg = \"R\"\nreset = 1\nrename = \"S\"", "exactly one of"),
        (
            "reg = \"R\"\nreset_class = \"sticky\"",
            "unknown field `reset_class`",
        ),
        (
            "reg = \"R\"\nfield = \"A\"\nreset = 1",
            "applies to registers, not fields",
        ),
        (
            "reg = \"R\"\nfield = \"C\"\nadd = { lsb = 8, access = \"rw\" }",
            "a field `add` takes",
        ),
        (
            "reg = \"S\"\nadd = { lsb = 8, offset = 4, access = \"rw\" }",
            "a register `add` takes",
        ),
    ]);
}

#[test]
fn override_mode_errors() {
    assert_entry_errors(&[
        (
            "reg = \"R\"\nmode = \"rx\"",
            "unknown mode token `rx` in `rx`",
        ),
        (
            "reg = \"R\"\nmode = \"ro+wo\"",
            "mode `ro+wo` sets one aspect twice",
        ),
        (
            "reg = \"R\"\nmode = \"ro+w1c\"",
            "a read-only field has no write behavior",
        ),
        (
            "reg = \"R\"\nmode = \"wo+rs\"",
            "a write-only field has no read action",
        ),
        (
            "reg = \"R\"\nfield = \"C\"\nadd = { lsb = 8, width = 1, access = \"xx\" }",
            "unknown mode token `xx`",
        ),
        (
            "reg = \"S\"\nadd = { offset = 4, access = \"yy\" }",
            "unknown mode token `yy`",
        ),
    ]);
}

#[test]
fn overrides_must_reference_existing_items() {
    let with = |body: &str| format!("{BLOCK}{}", entry(body));
    assert_error(
        &simple(),
        &with("reg = \"X\"\nremove = true"),
        "override #1: P: unknown register X",
    );
    assert_error(
        &simple(),
        &with("reg = \"R\"\nfield = \"X\"\nremove = true"),
        "P: unknown field R.X",
    );
    assert_error(
        &simple(),
        &with("reg = \"R\"\nadd = { offset = 4, access = \"rw\" }"),
        "register R already exists",
    );
    assert_error(
        &simple(),
        &with("reg = \"R\"\nfield = \"A\"\nadd = { lsb = 8, width = 1, access = \"rw\" }"),
        "field R.A already exists",
    );
}

/// `dim` elements of an array with `n` elements, `stride` bytes apart.
fn dim(n: u32, stride: u32) -> String {
    format!("<dim>{n}</dim><dimIncrement>{stride:#x}</dimIncrement>")
}

/// A cluster named `name` at `offset` with `extra` XML (dim, attributes) and the registers `regs`.
fn cluster(name: &str, offset: u32, extra: &str, regs: &str) -> String {
    format!(
        "<cluster>{extra}<name>{name}</name><addressOffset>{offset:#x}</addressOffset>{regs}</cluster>"
    )
}

#[test]
fn array_errors() {
    assert_error(
        &svd(&reg("R%s", 0, &dim(2, 2))),
        BLOCK,
        "P.R: array stride 0x2 is not a non-zero multiple of 4",
    );
    assert_error(
        &svd(&reg("R%s", 0, &dim(3, 0x8000_0000))),
        BLOCK,
        "P.R: the array leaves the 32-bit window",
    );
    let wide = format!("{}<size>16</size>", dim(2, 4));
    assert_error(
        &svd(&reg("R%s", 0, &wide)),
        BLOCK,
        "P.R%s: unsupported register size 16",
    );
    assert_error(
        &svd(&cluster(
            "C%s",
            0x10,
            &dim(2, 0x10),
            &reg("X", 0, "<size>8</size>"),
        )),
        BLOCK,
        "P.C%s.X: unsupported register size 8",
    );
    assert_error(
        &svd(&reg("R%s", 0xFFFF_FFF8, &dim(4, 4))),
        BLOCK,
        "P.R: the array leaves the 32-bit window",
    );
    assert_error(
        &svd(&format!(
            "{}{}",
            reg("R[%s]", 0, &dim(2, 4)),
            reg("S", 4, "")
        )),
        BLOCK,
        "P: registers R and S share offset 0x4",
    );
}

#[test]
fn cluster_and_derivation_errors() {
    let plain = reg("X", 0, "");
    assert_error(
        &svd(&cluster("C", 0x10, "", &plain)),
        BLOCK,
        "P: cluster C without `dim` is not supported",
    );
    let nested = reg("X%s", 0, &dim(2, 4));
    assert_error(
        &svd(&cluster("C%s", 0x10, &dim(2, 0x10), &nested)),
        BLOCK,
        "P.C%s: arrays and clusters inside a cluster array are not supported",
    );
    let derived = cluster("D%s", 0x40, &dim(2, 0x10), &plain)
        .replace("<cluster>", "<cluster derivedFrom=\"C%s\">");
    assert_error(
        &svd(&format!(
            "{}{derived}",
            cluster("C%s", 0x10, &dim(2, 0x10), &plain)
        )),
        BLOCK,
        "P.D%s: derivedFrom clusters are not supported",
    );
    let derived_reg = reg("S", 4, "").replace("<register>", "<register derivedFrom=\"R\">");
    assert_error(
        &svd(&format!("{}{derived_reg}", reg("R", 0, ""))),
        BLOCK,
        "P.S: derivedFrom registers are not supported",
    );
    let unknown_base = svd(&reg("R", 0, "")).replace("derivedFrom=\"P\"", "derivedFrom=\"Z\"");
    assert_error(
        &unknown_base,
        &BLOCK.replace("[\"P\"]", "[\"Q\"]"),
        "SVD: Q: peripheral Z not found",
    );
}

#[test]
fn layout_errors() {
    assert_error(
        &svd(&format!("{}{}", reg("R", 0, ""), reg("S", 0, ""))),
        BLOCK,
        "P: registers R and S share offset 0x0",
    );
    assert_error(
        &svd(&reg("R", 2, "")),
        BLOCK,
        "P.R: offset 0x2 is not word aligned",
    );
    assert_entry_errors(&[
        (
            "reg = \"S\"\nadd = { offset = 0, access = \"rw\" }\n[[override]]\nsource = \"x\"\nreg = \"S\"\nrename = \"R\"",
            "P: duplicate register name R",
        ),
        (
            "reg = \"R\"\nfield = \"B\"\nrename = \"A\"",
            "P.R: duplicate field name A",
        ),
        (
            "reg = \"R\"\nfield = \"C\"\nadd = { lsb = 30, width = 4, access = \"rw\" }",
            "P.R.C: bits outside the register",
        ),
        (
            "reg = \"R\"\nfield = \"C\"\nadd = { lsb = 8, width = 0, access = \"rw\" }",
            "P.R.C: bits outside the register",
        ),
        (
            "reg = \"R\"\nfield = \"C\"\nadd = { lsb = 2, width = 4, access = \"rw\" }",
            "overlaps another field",
        ),
        (
            "reg = \"R\"\nreset = 0x100",
            "P.R: reset value 0x00000100 sets bits outside the fields (0x000000ff)",
        ),
    ]);
}

#[test]
fn instance_errors() {
    assert_error(
        &simple(),
        "[block]\nname = \"P\"\ninstances = []\n",
        "block P: no instances",
    );
    let two = BLOCK.replace("[\"P\"]", "[\"P\", \"Q\"]");
    assert_error(
        &simple(),
        &format!(
            "{two}{}",
            entry("peripheral = \"Q\"\nreg = \"R\"\nrename = \"S\"")
        ),
        "Q: register layout differs from P",
    );
    assert_error(
        &simple(),
        &format!(
            "{two}{}",
            entry("peripheral = \"Q\"\nreg = \"R\"\nfield = \"A\"\nmode = \"ro\"")
        ),
        "Q.R.A: field differs from another instance",
    );
    let wider = simple().replace(
        "<name>Q</name><baseAddress>0x40000400</baseAddress>",
        &format!(
            "<name>Q</name><baseAddress>0x40000400</baseAddress>{}",
            block(0, 0x800)
        ),
    );
    assert_error(
        &wider,
        &two,
        "Q: window 0x800 differs from P's 0x400 (use a separate block)",
    );
    let blockless = svd_with("0x40000000", &reg("R", 0, ""));
    assert_error(
        &blockless,
        BLOCK,
        "P: a window needs exactly one addressBlock, at offset 0",
    );
}

#[test]
fn the_register_list_has_the_window_of_its_instances() {
    let module = sim_svd::generate(&simple(), BLOCK, "test").unwrap();
    assert!(
        module.contains("{ $($module)* } {\n            window 0x400;\n            R @ 0x00"),
        "{module}"
    );
}

/// Flat channel registers: `C0R` @ 0x0, `C1R` @ 0x8, `C2R` @ 0x10 fold; `D0R`/`D1R` differ in fields, `F0R..F2R`
/// in stride, `G0R`/`G1R` in reset value; `H1` is an array.
fn flat() -> String {
    let a = fields(&[field("A", 0, 4, "")]);
    let ab = fields(&[field("A", 0, 4, ""), field("B", 4, 4, "")]);
    let reset1 = format!("<resetValue>0x1</resetValue>{a}");
    svd(&[
        reg("C0R", 0, &a),
        reg("C1R", 8, &a),
        reg("C2R", 0x10, &a),
        reg("D0R", 0x20, &ab),
        reg("D1R", 0x24, &a),
        reg("F0R", 0x40, &a),
        reg("F1R", 0x44, &a),
        reg("F2R", 0x4C, &a),
        reg("G0R", 0x50, &reset1),
        reg("G1R", 0x54, &a),
        reg("H1%s", 0x60, &format!("{}{a}", dim(2, 4))),
    ]
    .concat())
}

/// One fold entry over `regs` from `first`, `count` elements, citing a source.
fn fold(regs: &str, first: u32, count: u32) -> String {
    format!(
        "[[fold]]\nregs = \"{regs}\"\nfirst = {first}\ncount = {count}\nname = \"CxR\"\nsource = \"RM\"\n"
    )
}

#[test]
fn folds_make_flat_registers_one_array() {
    let module =
        sim_svd::generate(&flat(), &format!("{BLOCK}{}", fold("C%sR", 0, 3)), "test").unwrap();
    assert!(
        module.contains("CXR[3] @ 0x00 stride 0x08 reset 0x0 {"),
        "{module}"
    );
    assert!(!module.contains("C1R @"), "{module}");
    let module =
        sim_svd::generate(&flat(), &format!("{BLOCK}{}", fold("C%sR", 1, 2)), "test").unwrap();
    assert!(
        module.contains("C0R @ 0x00 reset") && module.contains("CXR[2] @ 0x08 stride 0x08"),
        "a fold from element 1: {module}"
    );
    let removed = entry("reg = \"D0R\"\nfield = \"B\"\nremove = true");
    let after = format!("{BLOCK}{}{removed}", fold("D%sR", 0, 2));
    let module = sim_svd::generate(&flat(), &after, "test").unwrap();
    assert!(
        module.contains("CXR[2] @ 0x20 stride 0x04"),
        "folds apply after the overrides: {module}"
    );
}

#[test]
fn an_indexed_fold_hands_its_index_type_to_the_register_list() {
    let indexed = fold("C%sR", 0, 3).replace("source", "index = \"crate::Channel\"\nsource");
    let module = sim_svd::generate(&flat(), &format!("{BLOCK}{indexed}"), "test").unwrap();
    assert!(
        module.contains("CXR[3] @ 0x00 stride 0x08 index crate::Channel reset 0x0 {"),
        "{module}"
    );
    assert!(
        module.contains("H1[2] @ 0x60 stride 0x04 reset 0x0 {"),
        "an array of the SVD has no index type: {module}"
    );
    let plain = sim_svd::generate(&flat(), &format!("{BLOCK}{}", fold("C%sR", 0, 3)), "test");
    assert!(
        plain
            .unwrap()
            .contains("CXR[3] @ 0x00 stride 0x08 reset 0x0 {"),
        "a fold without `index`: indexed by `usize`"
    );
}

#[test]
fn fold_errors() {
    let with = |entry: String| format!("{BLOCK}{entry}");
    let differs = "differs from";
    let cases = [
        (
            fold("C%sR", 0, 3).replace("\"RM\"", "\" \""),
            "fold #1: P: `source` must cite",
        ),
        (fold("CR", 0, 3), "`regs` needs `%s`"),
        (fold("C%sR", 0, 1), "`count` at least 2"),
        (fold("C%sR", 0, 4), "fold #1: P: unknown register C3R"),
        (
            fold("C%sR", 0, 2) + &fold("C%sR", 1, 2),
            "fold #2: P: unknown register C1R",
        ),
        (fold("D%sR", 0, 2), "register D1R differs from D0R"),
        (fold("F%sR", 0, 3), "register F2R differs from F0R"),
        (fold("G%sR", 0, 2), differs),
        (fold("H%s", 1, 2), "register H1 is already an array"),
        (
            fold("C%sR", 0, 3).replace("source", "index = \"a::\"\nsource"),
            "fold #1: P: `index` names a type by its path",
        ),
        ("[[fold]]\nregs = \"C%sR\"\n".to_owned(), "overrides: "),
    ];
    for (entry, expect) in cases {
        assert_error(&flat(), &with(entry), expect);
    }
}

#[test]
fn every_override_mode_reaches_the_register_list() {
    let svd = svd(&reg(
        "R",
        0,
        &fields(&[
            field("A", 0, 1, ""),
            field("B", 1, 1, ""),
            field("C", 2, 1, ""),
            field("D", 3, 1, ""),
            field("E", 4, 1, ""),
        ]),
    ));
    let modes = [
        ("A", "w0c"),
        ("B", "w1s"),
        ("C", "w1t"),
        ("D", "ro + rc"),
        ("E", "rw+rs"),
    ];
    let overrides: String = modes
        .iter()
        .map(|(f, m)| entry(&format!("reg = \"R\"\nfield = \"{f}\"\nmode = \"{m}\"")))
        .collect();
    let module = sim_svd::generate(&svd, &format!("{BLOCK}{overrides}"), "test").unwrap();
    for part in [
        "A @ 0:1 rw + w0c;",
        "B @ 1:1 rw + w1s;",
        "C @ 2:1 rw + w1t;",
        "D @ 3:1 ro + rc;",
        "E @ 4:1 rw + rs;",
    ] {
        assert!(module.contains(part), "`{part}` missing: {module}");
    }
}

#[test]
fn error_variants_display() {
    let io = sim_svd::Error::Io {
        path: "p".to_owned(),
        source: std::io::Error::other("boom"),
    };
    assert_eq!(io.to_string(), "p: boom");
    assert_eq!(
        sim_svd::Error::Usage.to_string(),
        "usage: svd2regs <device.svd> <block.overrides.toml> <out.rs> | svd2regs --map <device.svd> <out.rs> | svd2regs --stubs <device.svd> <stubs.toml> <models.rs> <board.rs>"
    );
    assert!(format!("{:?}", sim_svd::Error::Invalid("x".to_owned())).contains("Invalid"));
}

/// The window map of [`svd_with`] (base `base`) with `block` as `P`'s address block(s); the error text.
fn map_error(base: &str, block: &str) -> String {
    let doc = svd_with(base, "").replace(
        "<registers></registers>",
        &format!("{block}<registers></registers>"),
    );
    match sim_svd::memory_map(&doc, "test") {
        Ok(module) => format!("unexpected success:\n{module}"),
        Err(e) => e.to_string(),
    }
}

fn block(offset: u32, size: u32) -> String {
    format!(
        "<addressBlock><offset>{offset:#x}</offset><size>{size:#x}</size><usage>registers</usage></addressBlock>"
    )
}

#[test]
fn a_window_is_one_address_block_at_the_base_address() {
    let one = block(0, 0x400);
    assert!(map_error("0x40000000", &one).starts_with("unexpected success"));
    let needs_one = "P: a window needs exactly one addressBlock, at offset 0";
    assert_eq!(map_error("0x40000000", ""), needs_one, "no block");
    assert_eq!(
        map_error("0x40000000", &block(0x10, 0x400)),
        needs_one,
        "a block at an offset"
    );
    assert_eq!(
        map_error("0x40000000", &format!("{one}{}", block(0x400, 0x400))),
        needs_one,
        "two blocks are not merged"
    );
    assert_eq!(
        map_error("0x140000000", &one),
        "P: base address does not fit 32 bits"
    );
    let unknown_base = svd_with("0x40000000", "")
        .replace(
            "<registers></registers>",
            &format!("{one}<registers></registers>"),
        )
        .replace("derivedFrom=\"P\"", "derivedFrom=\"Z\"");
    assert_eq!(
        sim_svd::memory_map(&unknown_base, "test")
            .unwrap_err()
            .to_string(),
        "SVD: Q: peripheral Z not found"
    );
    let words = svd_with("0x40000000", "").replace(
        "<addressUnitBits>8</addressUnitBits>",
        "<addressUnitBits>16</addressUnitBits>",
    );
    assert_eq!(
        sim_svd::memory_map(&words, "test").unwrap_err().to_string(),
        "addressUnitBits 16: only byte addressing is supported"
    );
    assert!(
        sim_svd::memory_map("<device>", "test")
            .unwrap_err()
            .to_string()
            .starts_with("SVD: ")
    );
}

#[test]
fn requires_and_survives_reach_the_register_list() {
    let overrides = format!(
        "{BLOCK}{}{}{}",
        entry("reg = \"R\"\nfield = \"A\"\nrequires = \" fast=Present \""),
        entry("reg = \"R\"\nsurvives = [\"System\"]"),
        entry("reg = \"R\"\nfield = \"B\"\nsurvives = [\"System\", \"Backup\"]"),
    );
    let module = sim_svd::generate(&simple(), &overrides, "test").unwrap();
    for line in [
        "R @ 0x00 reset 0x0 survives(System) {",
        "A @ 0:4 rw requires(fast = Present);",
        "B @ 4:4 rw survives(System, Backup);",
    ] {
        assert!(module.contains(line), "`{line}` missing in {module}");
    }
}

#[test]
fn requires_and_survives_are_checked() {
    assert_entry_errors(&[
        (
            "reg = \"R\"\nrequires = \"fast = Present\"",
            "`requires` applies to fields, not registers",
        ),
        (
            "reg = \"R\"\nfield = \"A\"\nrequires = \"fast\"",
            "`requires = \"fast\"` is not `PARAM = VARIANT`",
        ),
        (
            "reg = \"R\"\nfield = \"A\"\nrequires = \"1x = Present\"",
            "is not `PARAM = VARIANT`",
        ),
        (
            "reg = \"R\"\nfield = \"A\"\nrequires = \"fast = \"",
            "is not `PARAM = VARIANT`",
        ),
        (
            "reg = \"R\"\nfield = \"A\"\nrequires = \"fast = Pre-sent\"",
            "is not `PARAM = VARIANT`",
        ),
        (
            "reg = \"R\"\nsurvives = []",
            "`survives` lists one or more reset kinds by name",
        ),
        (
            "reg = \"R\"\nfield = \"A\"\nsurvives = [\"Sys tem\"]",
            "`survives` lists one or more reset kinds by name",
        ),
        (
            "reg = \"R\"\nfield = \"A\"\nrequires = \"fast = Present\"\nmode = \"ro\"",
            "exactly one of",
        ),
        (
            "reg = \"R\"\nfield = \"Z\"\nsurvives = [\"System\"]",
            "unknown field R.Z",
        ),
    ]);
}

#[test]
fn every_instance_requires_and_survives_alike() {
    let two = BLOCK.replace("[\"P\"]", "[\"P\", \"Q\"]");
    assert_error(
        &simple(),
        &format!(
            "{two}{}",
            entry("peripheral = \"Q\"\nreg = \"R\"\nfield = \"A\"\nrequires = \"fast = Present\"")
        ),
        "Q.R.A: field differs from another instance",
    );
    assert_error(
        &simple(),
        &format!(
            "{two}{}",
            entry("peripheral = \"Q\"\nreg = \"R\"\nfield = \"A\"\nsurvives = [\"System\"]")
        ),
        "Q.R.A: field differs from another instance",
    );
    assert_error(
        &simple(),
        &format!(
            "{two}{}",
            entry("peripheral = \"Q\"\nreg = \"R\"\nsurvives = [\"System\"]")
        ),
        "Q: register layout differs from P",
    );
}

#[test]
fn an_unmodeled_register_is_marked_in_the_register_list() {
    let overrides = format!(
        "{BLOCK}{}{}",
        entry("reg = \"R\"\nunmodeled = true"),
        entry("reg = \"R\"\nsurvives = [\"System\"]"),
    );
    let module = sim_svd::generate(&simple(), &overrides, "test").unwrap();
    let line = "R @ 0x00 reset 0x0 survives(System) unmodeled {";
    assert!(module.contains(line), "`{line}` missing in {module}");
    let plain = sim_svd::generate(&simple(), BLOCK, "test").unwrap();
    assert!(
        !plain.contains("unmodeled"),
        "a register without the mark: {plain}"
    );
}

#[test]
fn the_unmodeled_mark_is_checked() {
    assert_entry_errors(&[
        (
            "reg = \"R\"\nfield = \"A\"\nunmodeled = true",
            "`unmodeled = true` applies to registers, not fields",
        ),
        ("reg = \"R\"\nunmodeled = false", "exactly one of"),
        ("reg = \"R\"\nunmodeled = true\nreset = 1", "exactly one of"),
        ("reg = \"Z\"\nunmodeled = true", "unknown register Z"),
    ]);
    let two = BLOCK.replace("[\"P\"]", "[\"P\", \"Q\"]");
    assert_error(
        &simple(),
        &format!(
            "{two}{}",
            entry("peripheral = \"Q\"\nreg = \"R\"\nunmodeled = true")
        ),
        "Q: register layout differs from P",
    );
}

#[test]
fn a_fold_of_unmodeled_registers_is_an_unmodeled_array() {
    let marks = |regs: &[&str]| -> String {
        regs.iter()
            .map(|r| entry(&format!("reg = \"{r}\"\nunmodeled = true")))
            .collect()
    };
    let all = format!(
        "{BLOCK}{}{}",
        marks(&["C0R", "C1R", "C2R"]),
        fold("C%sR", 0, 3)
    );
    let module = sim_svd::generate(&flat(), &all, "test").unwrap();
    let line = "CXR[3] @ 0x00 stride 0x08 reset 0x0 unmodeled {";
    assert!(module.contains(line), "`{line}` missing in {module}");
    let one = format!("{BLOCK}{}{}", marks(&["C1R"]), fold("C%sR", 0, 3));
    assert_error(
        &flat(),
        &one,
        "register C1R differs from C0R in fields, reset value, unmodeled mark or stride",
    );
}

#[test]
fn remove_false_is_no_action() {
    let reset = format!("{BLOCK}{}", entry("reg = \"R\"\nremove = false\nreset = 5"));
    let module = sim_svd::generate(&simple(), &reset, "test").unwrap();
    assert!(
        module.contains("R @ 0x00 reset 0x5 {"),
        "the register stays, with its reset value: {module}"
    );
    let rename = format!(
        "{BLOCK}{}",
        entry("reg = \"R\"\nfield = \"A\"\nremove = false\nrename = \"X\"")
    );
    let module = sim_svd::generate(&simple(), &rename, "test").unwrap();
    assert!(
        module.contains("X @ 0:4 rw;"),
        "the field stays, renamed: {module}"
    );
}

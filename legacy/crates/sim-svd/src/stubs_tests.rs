//! Unit tests of the Default Stubs (`svd2regs --stubs`): one per rule of [`stubs`], [`layout`], and the two
//! emitters of `stub_emit.rs`.

use super::*;
use std::fmt::Write as _;

/// A device with the peripherals `body` (inside `<peripherals>`).
fn device(body: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<device schemaVersion=\"1.1\"><name>DEV</name><version>1</version>\
         <description>d</description><addressUnitBits>8</addressUnitBits><width>32</width><size>0x20</size>\
         <access>read-write</access><resetValue>0x0</resetValue><resetMask>0xFFFFFFFF</resetMask>\
         <peripherals>{body}</peripherals></device>"
    )
}

/// A peripheral `name` at `base` with a block of `size` bytes and the registers `regs`.
fn sized(name: &str, base: u32, size: u32, regs: &str) -> String {
    format!(
        "<peripheral><name>{name}</name><baseAddress>{base:#x}</baseAddress><addressBlock><offset>0x0</offset>\
         <size>{size:#x}</size><usage>registers</usage></addressBlock><registers>{regs}</registers></peripheral>"
    )
}

/// A peripheral `name` at `base` with a 0x400-byte block and the registers `regs`.
fn periph(name: &str, base: u32, regs: &str) -> String {
    sized(name, base, 0x400, regs)
}

/// A peripheral `name` at `base` derived from `from`.
fn derived(name: &str, from: &str, base: u32) -> String {
    format!(
        "<peripheral derivedFrom=\"{from}\"><name>{name}</name><baseAddress>{base:#x}</baseAddress></peripheral>"
    )
}

/// A register without fields.
fn reg(name: &str, offset: u32, extra: &str) -> String {
    format!(
        "<register><name>{name}</name><addressOffset>{offset:#x}</addressOffset>{extra}</register>"
    )
}

/// A one-bit field `name` at `bit` with the extra elements `mode`.
fn field(name: &str, bit: u32, mode: &str) -> String {
    format!(
        "<field><name>{name}</name><bitOffset>{bit}</bitOffset><bitWidth>1</bitWidth>{mode}</field>"
    )
}

/// One `[[stub]]` entry per `(name, instance)`, without a secure alias.
fn list(entries: &[(&str, &str)]) -> String {
    entries.iter().fold(String::new(), |mut s, (n, i)| {
        writeln!(s, "[[stub]]\nname = \"{n}\"\ninstance = \"{i}\"").unwrap();
        s
    })
}

/// The stubs of `body` and `toml`.
fn of(body: &str, toml: &str) -> Result<Stubs, Error> {
    stubs(&svd::widened(&svd::parse(&device(body))?), toml)
}

/// Both generated files of `body` and `toml`.
fn generated(body: &str, toml: &str) -> (String, String) {
    crate::stubs(&device(body), toml, "`dev.svd` and `stubs.toml`").unwrap()
}

/// The models module of the one peripheral `P` with the registers `regs`.
fn model_of(regs: &str) -> String {
    generated(&periph("P", 0x4000_0000, regs), &list(&[("p", "P")])).0
}

/// The message of an invalid input.
fn error(body: &str, toml: &str) -> String {
    match crate::stubs(&device(body), toml, "`x`") {
        Err(Error::Invalid(msg)) => msg,
        other => panic!("expected an invalid input, got {other:?}"),
    }
}

/// A plain register for the module test: one rw field.
const CR: &str = "<register><name>CR</name><addressOffset>0x0</addressOffset><resetValue>0x8</resetValue>\
                  <fields><field><name>EN</name><bitOffset>0</bitOffset><bitWidth>4</bitWidth></field></fields>\
                  </register>";

#[test]
fn a_module_lists_every_register_unmodeled_with_its_fields_and_modes() {
    let fields = format!(
        "<fields>{}{}{}</fields>",
        field("EN", 0, ""),
        field("F", 1, "<access>read-only</access>"),
        field(
            "C",
            2,
            "<modifiedWriteValues>oneToClear</modifiedWriteValues>"
        )
    );
    let m = model_of(&format!("{CR}{}", reg("SR", 0x4, &fields)));
    assert!(
        m.contains("            CR @ 0x0 reset 0x8 unmodeled {\n                EN @ 0:4 rw;\n"),
        "{m}"
    );
    assert!(
        m.contains("SR @ 0x4 reset 0x0 unmodeled {\n                EN @ 0:1 rw;\n                F @ 1:1 ro;\n                C @ 2:1 rw + w1c;\n"),
        "{m}"
    );
    assert!(
        m.contains("macro_rules! p_regs {")
            && m.contains("{ $($module)* } {\n            window 0x400;\n            CR @"),
        "{m}"
    );
    assert!(m.contains("#[sim_regs_macro::model(regs = p_regs)]\npub mod p {"));
    assert!(m.contains("pub struct P {}"));
    assert!(
        m.contains("The Default Stub of `P`: 2 registers in a window of `0x400` bytes"),
        "{m}"
    );
}

#[test]
fn a_narrow_register_of_a_register_group_is_its_word_too() {
    let cluster = "<cluster><dim>2</dim><dimIncrement>0x8</dimIncrement><name>CH%s</name>\
                   <addressOffset>0x20</addressOffset>\
                   <register><name>CR</name><addressOffset>0x0</addressOffset><size>16</size></register></cluster>";
    let m = model_of(&format!("{CR}{cluster}"));
    assert!(
        m.contains("CH_CR0 @ 0x20 reset 0x0 unmodeled {\n                CH_CR @ 0:32 rw;"),
        "{m}"
    );
    assert!(m.contains("CH_CR1 @ 0x28 reset"), "{m}");
}

#[test]
fn array_elements_are_registers_of_their_own() {
    let dim = "<dim>2</dim><dimIncrement>0x4</dimIncrement>";
    let m = model_of(&format!(
        "{CR}<register>{dim}<name>D%s</name><addressOffset>0x10</addressOffset></register>"
    ));
    assert!(m.contains("D0 @ 0x10 reset"), "{m}");
    assert!(m.contains("D1 @ 0x14 reset"), "{m}");
    assert!(m.contains(": 3 registers in"), "{m}");
}

#[test]
fn of_alternates_the_first_in_document_order_stands_for_the_word() {
    let regs = format!(
        "{CR}{}{}",
        reg("ISR_A", 0x4, "<resetValue>0x1</resetValue>"),
        reg("ISR_B", 0x4, "")
    );
    let m = model_of(&regs);
    assert!(m.contains("ISR_A @ 0x4 reset 0x1"), "{m}");
    assert!(!m.contains("ISR_B"));
}

#[test]
fn reset_bits_outside_the_fields_are_read_only_fields() {
    let fields = format!(
        "<resetValue>0x1A</resetValue><fields>{}</fields>",
        field("A", 0, "")
    );
    let m = model_of(&format!("{CR}{}", reg("R", 0x4, &fields)));
    assert!(
        m.contains("R @ 0x4 reset 0x1A unmodeled {\n                A @ 0:1 rw;\n                RESET_1 @ 1:1 ro;\n                RESET_3 @ 3:2 ro;\n"),
        "{m}"
    );
}

#[test]
fn a_narrow_register_is_its_word() {
    let fields = format!(
        "<size>16</size><resetValue>0x1</resetValue><fields>{}</fields>",
        field("CEN", 0, "")
    );
    let m = model_of(&reg("CR1", 0x0, &fields));
    assert!(
        m.contains("CR1 @ 0x0 reset 0x1 unmodeled {\n                CEN @ 0:1 rw;\n            }"),
        "{m}"
    );
}

#[test]
fn a_register_the_window_cannot_hold_is_refused() {
    let p = |regs: &str| error(&periph("P", 0x4000_0000, regs), &list(&[("p", "P")]));
    assert_eq!(
        p(&reg("R", 0x400, "")),
        "P.R: offset 0x400 is not a word inside the 0x400-byte window"
    );
    assert_eq!(
        p(&reg("R", 0x2, "")),
        "P.R: offset 0x2 is not a word inside the 0x400-byte window"
    );
    let wide = "<dim>2</dim><dimIncrement>0x80000000</dimIncrement>";
    assert_eq!(
        p(&format!(
            "<register>{wide}<name>D%s</name><addressOffset>0x80000000</addressOffset></register>"
        )),
        "P.D: the array leaves the 32-bit window"
    );
}

#[test]
fn the_errors_of_the_document_and_its_windows_are_reported() {
    assert!(matches!(
        crate::stubs("<device>", "", "`x`"),
        Err(Error::Svd(_))
    ));
    let blockless = "<peripheral><name>P</name><baseAddress>0x40000000</baseAddress></peripheral>";
    assert_eq!(
        error(blockless, &list(&[("p", "P")])),
        "P: a window needs exactly one addressBlock, at offset 0"
    );
    let wide = periph("P", 0x4000_0000, &reg("R", 0x0, "<size>64</size>"));
    assert_eq!(
        error(&wide, &list(&[("p", "P")])),
        "P.R: unsupported register size 64"
    );
}

#[test]
fn the_list_names_each_part_and_instance_once_and_only_svd_peripherals() {
    let body = format!(
        "{}{}",
        periph("A", 0x4000_0000, CR),
        periph("B", 0x4000_0400, CR)
    );
    assert_eq!(
        error(&body, &list(&[("a", "A"), ("a", "B")])),
        "stubs.toml: name a comes twice"
    );
    assert_eq!(
        error(&body, &list(&[("a", "A"), ("b", "A")])),
        "stubs.toml: instance A comes twice"
    );
    let alias = "[[stub]]\nname = \"a\"\ninstance = \"A\"\nsecure = \"A\"\n";
    assert_eq!(error(&body, alias), "stubs.toml: instance A comes twice");
    assert_eq!(
        error(&body, &list(&[("c", "C")])),
        "stubs.toml: C: no such peripheral in the SVD"
    );
    assert!(matches!(
        of(&body, "[[stub]]\nname = \"a\"\n"),
        Err(Error::Toml(_))
    ));
    assert!(matches!(
        of(
            &body,
            "[[stub]]\nname = \"a\"\ninstance = \"A\"\nslots = 1\n"
        ),
        Err(Error::Toml(_))
    ));
}

#[test]
fn a_secure_alias_is_the_same_registers_at_its_own_base() {
    let body = format!(
        "{}{}{}",
        periph("A", 0x4000_0000, CR),
        derived("SEC_A", "A", 0x5000_0000),
        periph("SEC_B", 0x5000_0400, &reg("X", 0x0, ""))
    );
    let s = of(
        &body,
        "[[stub]]\nname = \"a\"\ninstance = \"A\"\nsecure = \"SEC_A\"\n",
    )
    .unwrap();
    let at = |base| At { base, size: 0x400 };
    assert_eq!(s.placed[0].window, at(0x4000_0000));
    assert_eq!(s.placed[0].secure, Some(at(0x5000_0000)));
    assert_eq!(
        error(
            &body,
            "[[stub]]\nname = \"a\"\ninstance = \"A\"\nsecure = \"SEC_B\"\n"
        ),
        "stubs.toml: SEC_B: the registers differ from those of A"
    );
    let alias =
        |name: &str| format!("[[stub]]\nname = \"a\"\ninstance = \"A\"\nsecure = \"{name}\"\n");
    assert_eq!(
        error(&body, &alias("SEC_C")),
        "stubs.toml: SEC_C: no such peripheral in the SVD"
    );
    let bad = format!(
        "{body}{}{}",
        periph("SEC_W", 0x5000_0800, &reg("R", 0x0, "<size>64</size>")),
        sized("SEC_O", 0x5000_0C00, 0x800, &reg("R", 0x400, ""))
    );
    assert_eq!(
        error(&bad, &alias("SEC_W")),
        "SEC_W.R: unsupported register size 64"
    );
    assert_eq!(
        error(&bad, &alias("SEC_O")),
        "SEC_O.R: offset 0x400 is not a word inside the 0x400-byte window",
        "the alias's registers in its peripheral's window"
    );
}

#[test]
fn a_slot_sets_the_window_and_equal_layouts_share_a_module() {
    let body = format!(
        "{}{}{}{}",
        sized("UART1", 0x4000_0000, 0x40, CR),
        derived("UART2", "UART1", 0x4000_0400),
        derived("UART3", "UART1", 0x4000_0800),
        periph("TIM15", 0x4000_1000, &reg("CNT", 0x0, ""))
    );
    let toml = format!(
        "{}[[stub]]\nname = \"uart3\"\ninstance = \"UART3\"\nslot = {{ size = 0x400, cite = \"RM p.1\" }}\n{}",
        list(&[("uart1", "UART1"), ("uart2", "UART2")]),
        "[[stub]]\nname = \"tim15\"\ninstance = \"TIM15\"\ncomposite = false\n"
    );
    let s = of(&body, &toml).unwrap();
    let names: Vec<(&str, usize)> = s
        .placed
        .iter()
        .map(|p| (p.name.as_str(), p.module))
        .collect();
    assert_eq!(
        names,
        [("uart1", 0), ("uart2", 0), ("uart3", 1), ("tim15", 2)],
        "another slot, another module"
    );
    assert_eq!(
        s.placed[2].window,
        At {
            base: 0x4000_0800,
            size: 0x400
        }
    );
    assert_eq!(s.placed[2].cite.as_deref(), Some("RM p.1"));
    assert_eq!(s.placed[0].secure, None);
    assert!(s.placed[0].composite && !s.placed[3].composite);
    let modules: Vec<&str> = s.modules.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(
        modules,
        ["uart1", "uart3", "tim"],
        "a shared stem keeps the digits; a lone one drops them"
    );
}

#[test]
fn the_placement_table_has_a_row_per_entry() {
    let body = format!(
        "{}{}",
        periph("A", 0x4000_0000, CR),
        derived("SEC_A", "A", 0x5000_0000)
    );
    let toml = format!(
        "[[stub]]\nname = \"a\"\ninstance = \"A\"\nsecure = \"SEC_A\"\n{}",
        "[[stub]]\nname = \"b\"\ninstance = \"SEC_B\"\n"
    );
    let body = format!("{body}{}", derived("SEC_B", "A", 0x5000_0400));
    let (m, _) = generated(&body, &toml);
    assert!(m.contains("pub const STUBS: [StubPlacement; 2] = ["), "{m}");
    assert!(
        m.contains("name: \"a\",\n        module: \"a\",\n        window: Window {\n            base: Addr::new(0x4000_0000),\n            size: 0x400,\n        },\n        secure: Some(Window {\n            base: Addr::new(0x5000_0000),"),
        "{m}"
    );
    assert!(m.contains("name: \"b\",\n        module: \"a\","), "{m}");
    assert!(m.contains("        secure: None,\n"), "{m}");
    assert!(
        m.contains("The Default Stub of `A` and `SEC_B` (and the secure alias):"),
        "{m}"
    );
}

#[test]
fn each_module_gets_a_test_of_a_plain_register_and_a_word_without_one() {
    let m = model_of(&format!(
        "{}{}{}",
        reg(
            "RO",
            0x0,
            &format!(
                "<fields>{}</fields>",
                field("F", 0, "<access>read-only</access>")
            )
        ),
        reg(
            "WO",
            0x4,
            &format!(
                "<fields>{}</fields>",
                field("F", 0, "<access>write-only</access>")
            )
        ),
        CR.replace(
            "<addressOffset>0x0</addressOffset>",
            "<addressOffset>0x8</addressOffset>"
        )
    ));
    assert!(m.contains("    fn p_stores_warns_and_resets() {"), "{m}");
    assert!(
        m.contains("reg: 0x8,\n                reset: 0x8,\n                stored: 0x7,\n                unmapped: 0xC,"),
        "the first register of plain fields with a rw bit, the first word without a register: {m}"
    );
}

#[test]
fn a_module_its_test_cannot_check_is_refused() {
    let ro = reg(
        "RO",
        0x0,
        &format!(
            "<fields>{}</fields>",
            field("F", 0, "<access>read-only</access>")
        ),
    );
    assert_eq!(
        error(&periph("P", 0x4000_0000, &ro), &list(&[("p", "P")])),
        "stub p: no register of read-write and read-only fields for its test"
    );
    assert_eq!(
        error(&sized("P", 0x4000_0000, 0x4, CR), &list(&[("p", "P")])),
        "stub p: no word without a register for its test"
    );
}

#[test]
fn the_board_file_holds_the_composite_entries_and_places_both_windows() {
    let body = format!(
        "{}{}{}{}",
        periph("A", 0x4000_0000, CR),
        derived("SEC_A", "A", 0x5000_0000),
        periph("OTG_FS", 0x4200_0000, &reg("X", 0x0, "")),
        periph("EXTI", 0x4600_0000, CR)
    );
    let toml = format!(
        "[[stub]]\nname = \"a\"\ninstance = \"A\"\nsecure = \"SEC_A\"\n{}{}",
        list(&[("otg_fs", "OTG_FS")]),
        "[[stub]]\nname = \"exti\"\ninstance = \"EXTI\"\ncomposite = false\n"
    );
    let (_, b) = generated(&body, &toml);
    assert!(b.contains("    pub(crate) a: u585_stubs::a::A,\n    /// `OTG_FS`.\n    pub(crate) otg_fs: u585_stubs::otg_fs::OtgFs,\n}"), "{b}");
    assert!(!b.contains("exti"), "{b}");
    assert_eq!(b.matches("&stubs.a,").count(), 2, "both windows: {b}");
    assert_eq!(
        b.matches("&stubs.otg_fs,").count(),
        1,
        "no secure alias: {b}"
    );
    assert!(b.contains("reset.clone().to(stubs.a.reset());"), "{b}");
    assert!(b.contains("base: Addr::new(0x5000_0000),"), "{b}");
}

#[test]
fn the_users_of_a_module_are_listed_in_a_sentence() {
    let body = format!(
        "{}{}{}",
        periph("A", 0x4000_0000, CR),
        derived("B", "A", 0x4000_0400),
        derived("C", "A", 0x4000_0800)
    );
    let three = generated(&body, &list(&[("a", "A"), ("b", "B"), ("c", "C")])).0;
    assert!(
        three.contains("The Default Stub of `A`, `B`, and `C`: 1 register in"),
        "{three}"
    );
    let two = generated(&body, &list(&[("a", "A"), ("b", "B")])).0;
    assert!(two.contains("The Default Stub of `A` and `B`: "), "{two}");
}

#[test]
fn the_secure_aliases_are_counted_and_the_description_names_its_instances() {
    let body = format!(
        "{}{}{}{}",
        periph("A", 0x4000_0000, CR),
        derived("B", "A", 0x4000_0400),
        derived("SEC_A", "A", 0x5000_0000),
        derived("SEC_B", "A", 0x5000_0400)
    );
    let both = "[[stub]]\nname = \"a\"\ninstance = \"A\"\nsecure = \"SEC_A\"\n\
                [[stub]]\nname = \"b\"\ninstance = \"B\"\nsecure = \"SEC_B\"\n";
    let m = generated(&body, both).0;
    assert!(
        m.contains("The Default Stub of `A` and `B` (and the secure aliases): "),
        "{m}"
    );
    assert!(
        m.contains(
            "    /// The Default Stub of `A` and `B`: no parameters, the instances are alike.\n"
        ),
        "{m}"
    );
    let one = "[[stub]]\nname = \"a\"\ninstance = \"A\"\nsecure = \"SEC_A\"\n";
    let m = generated(&body, one).0;
    assert!(
        m.contains("The Default Stub of `A` (and the secure alias): "),
        "{m}"
    );
    assert!(
        m.contains("    /// The Default Stub of `A`: no parameters, one instance.\n"),
        "{m}"
    );
}

#[test]
fn a_generated_doc_comment_breaks_between_words_within_its_width() {
    let words = ["word"; 40].join(" ");
    let wrapped = crate::stub_emit::doc("    ", &words);
    let lines: Vec<&str> = wrapped.lines().collect();
    assert!(lines.len() > 1, "{wrapped}");
    for line in &lines {
        assert!(line.starts_with("    /// ") && line.len() <= 120, "{line}");
    }
    assert_eq!(
        lines[0].len(),
        4 + 3 + 22 * 5,
        "as many words as fit: {}",
        lines[0]
    );
    let joined: Vec<&str> = lines
        .iter()
        .flat_map(|l| l.split_whitespace().skip(1))
        .collect();
    assert_eq!(joined.join(" "), words, "every word kept, in order");
    let long = "x".repeat(130);
    assert_eq!(
        crate::stub_emit::doc("", &format!("a {long} b")),
        format!("/// a\n/// {long}\n/// b\n")
    );
}

#[test]
fn an_override_corrects_the_peripheral_and_its_secure_alias() {
    let body = format!(
        "{}{}",
        periph("A", 0x4000_0000, CR),
        derived("SEC_A", "A", 0x5000_0000)
    );
    let toml = |o: &str| {
        format!(
            "[[stub]]\nname = \"a\"\ninstance = \"A\"\nsecure = \"SEC_A\"\n\n[[stub.override]]\n{o}\n"
        )
    };
    let s = of(
        &body,
        &toml("reg = \"CR\"\nfield = \"EN\"\nmode = \"wo\"\nsource = \"RM p.1\""),
    )
    .unwrap();
    let modes: Vec<Mode> = s.modules[0].layout.entries[0]
        .fields
        .iter()
        .map(|f| f.mode)
        .collect();
    assert_eq!(modes, [Mode::parse("wo").unwrap()]);
    assert_eq!(
        s.placed[0].secure,
        Some(At {
            base: 0x5000_0000,
            size: 0x400
        }),
        "the alias, corrected alike, has the same registers"
    );
    let message = |o: &str| of(&body, &toml(o)).unwrap_err().to_string();
    assert_eq!(
        message("reg = \"CR\"\nmode = \"ro\"\nsource = \" \""),
        "override #1: `source` must cite the document"
    );
    for p in ["A", "SEC_A", "B"] {
        assert_eq!(
            message(&format!(
                "peripheral = \"{p}\"\nreg = \"CR\"\nmode = \"ro\"\nsource = \"RM p.1\""
            )),
            "override #1: a stub's override applies to the peripheral and its secure alias alike: \
             `peripheral` is not taken",
            "{p}: an override of one of the two would leave the alias's registers apart"
        );
    }
    assert!(
        message("reg = \"NO\"\nmode = \"ro\"\nsource = \"RM p.1\"").starts_with("override #1: A: "),
        "an override that doesn't apply"
    );
}

/// A stub has no parameters and one reset kind, and every register of it is `unmodeled`: an override with
/// `requires`, `survives`, or `unmodeled` is refused, not dropped, also after an entry that applies.
#[test]
fn a_stub_override_takes_no_requires_survives_or_unmodeled() {
    let body = periph("A", 0x4000_0000, CR);
    let message = |o: &str| {
        let toml = format!(
            "[[stub]]\nname = \"a\"\ninstance = \"A\"\n\n\
             [[stub.override]]\nreg = \"CR\"\nmode = \"ro\"\nsource = \"RM p.1\"\n\n[[stub.override]]\n{o}\n"
        );
        of(&body, &toml).unwrap_err().to_string()
    };
    for (o, refused) in [
        (
            "reg = \"CR\"\nfield = \"EN\"\nrequires = \"sync = Present\"",
            "`requires`: a stub has no parameters",
        ),
        (
            "reg = \"CR\"\nsurvives = [\"System\"]",
            "`survives`: a stub has one reset kind",
        ),
        (
            "reg = \"CR\"\nfield = \"EN\"\nsurvives = [\"System\"]",
            "`survives`: a stub has one reset kind",
        ),
        (
            "reg = \"CR\"\nunmodeled = true",
            "`unmodeled`: every register of a stub is unmodeled",
        ),
    ] {
        assert_eq!(
            message(&format!("{o}\nsource = \"RM p.1\"")),
            format!("override #2: a stub's override takes no {refused}"),
            "{o}"
        );
    }
}

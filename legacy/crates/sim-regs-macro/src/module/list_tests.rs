//! Unit tests of the register list's parser.

use super::*;

fn parse(text: &str) -> syn::Result<List> {
    syn::parse_str(text)
}

#[track_caller]
fn fails(text: &str, message: &str) {
    match parse(text) {
        Ok(_) => panic!("`{text}` parsed"),
        Err(e) => assert!(e.to_string().contains(message), "`{e}` lacks `{message}`"),
    }
}

const CR: &str = "/// doc\nCR @ 0x4 reset 0x2 survives(System) {
    EN @ 0 rw;
    MODE @ 1:2 ro + rc values { A = 0, B = 1, C = 2, D = 3 } requires(fast = Present);
    FLAG @ 4 wo + wonce survives(Backup, System);
    CLR @ 5 w1c; Z @ 6 w0c; S @ 7 w1s + rs; T @ 8 w1t;
}";

fn cr() -> Reg {
    parse(CR).unwrap().regs.remove(0)
}

/// The alternatives of `cond` as `PARAM = VARIANT`.
fn names(cond: &Cond) -> Vec<String> {
    cond.0.iter().map(|(p, v)| format!("{p} = {v}")).collect()
}

#[test]
fn a_condition_holds_where_any_alternative_does() {
    let list =
        parse("CR @ 0 reset 0 { CLKEN @ 11 rw requires(sync = Present | smart = Present); }")
            .unwrap();
    let r = list.regs[0].fields[0].requires.as_ref().unwrap();
    assert_eq!(names(&r.when), ["sync = Present", "smart = Present"]);
    assert_eq!(r.from, 0);
}

#[test]
fn a_requirement_from_an_element_on_decides_only_the_later_elements() {
    let list =
        parse("MODER @ 0 reset 0 { MODE[16] @ 0:2 rw index Pin requires(pins = Sixteen) from 8; }")
            .unwrap();
    let f = &list.regs[0].fields[0];
    assert_eq!(f.required_bits(), 0xFFFF_0000);
    assert!(
        f.condition(7).is_none(),
        "an element before `from` always exists"
    );
    assert_eq!(
        f.condition(8).map(names),
        Some(vec!["pins = Sixteen".into()])
    );
    assert_eq!(f.bits(), u32::MAX);
}

#[test]
fn a_register_takes_reset_values_by_parameter() {
    let list = parse(
        "MODER @ 0 reset 0xFFFF_FFFF reset(port = A) 0xABFF_FFFF reset(port = B | port = C) 0xFFFF_FEBF survives(System) {}",
    )
    .unwrap();
    let reg = &list.regs[0];
    let resets: Vec<(Vec<String>, u32)> = reg.resets.iter().map(|(c, v)| (names(c), *v)).collect();
    assert_eq!(
        resets,
        [
            (vec!["port = A".into()], 0xABFF_FFFF),
            (vec!["port = B".into(), "port = C".into()], 0xFFFF_FEBF)
        ]
    );
    assert_eq!((reg.reset, reg.survives.len()), (0xFFFF_FFFF, 1));
    assert!(parse("R @ 0 reset 0 {}").unwrap().regs[0].resets.is_empty());
}

#[test]
fn malformed_conditions_are_refused() {
    let message = "`from` names an element of the field array after its first";
    fails(
        "R @ 0 reset 0 { F @ 0 rw requires(p = V) from 1; }",
        message,
    );
    fails(
        "R @ 0 reset 0 { F[4] @ 0 rw requires(p = V) from 4; }",
        message,
    );
    assert!(parse("R @ 0 reset 0 { F[4] @ 0 rw requires(p = V) from 0; }").is_ok());
    fails(
        "R @ 0 reset 0 { F @ 0 rw requires(p = V q); }",
        "expected `|` or the end of the condition",
    );
    for text in [
        "R @ 0 reset 0 { F @ 0 rw requires(); }",
        "R @ 0 reset 0 { F @ 0 rw requires(p = V |); }",
        "R @ 0 reset 0 { F[2] @ 0 rw requires(p = V) from; }",
        "R @ 0 reset 0 reset {}",
        "R @ 0 reset 0 reset(p = V) {}",
        "R @ 0 reset 0 reset() 1 {}",
    ] {
        assert!(parse(text).is_err(), "`{text}` parsed");
    }
}

#[test]
fn a_register_holds_its_fields_with_their_access_types() {
    let reg = &cr();
    assert_eq!(
        (reg.name.to_string(), reg.offset, reg.reset),
        ("CR".into(), 4, 2)
    );
    assert_eq!(reg.docs.len(), 1);
    assert_eq!(reg.survives.len(), 1);
    let f = &reg.fields;
    assert_eq!(f[0].mode, Mode::default());
    assert_eq!(
        (f[1].lsb, f[1].width, f[1].mode.access, f[1].mode.read),
        (1, 2, Access::ReadOnly, ReadAction::Clear)
    );
    assert!(f[1].complete_values());
}

#[test]
fn a_field_holds_its_marks_and_write_modes() {
    let reg = &cr();
    let f = &reg.fields;
    let requires = f[1].requires.as_ref().map(|r| (names(&r.when), r.from));
    assert_eq!(requires, Some((vec!["fast = Present".into()], 0)));
    assert_eq!((f[1].required_bits(), f[0].required_bits()), (0x6, 0));
    assert!(!f[1].mode.writable());
    assert_eq!(
        (f[2].mode.access, f[2].mode.wonce, f[2].survives.len()),
        (Access::WriteOnly, true, 2)
    );
    let writes: Vec<WriteMod> = f[3..].iter().map(|f| f.mode.write).collect();
    assert_eq!(
        writes,
        [
            WriteMod::OneToClear,
            WriteMod::ZeroToClear,
            WriteMod::OneToSet,
            WriteMod::OneToToggle
        ]
    );
    assert_eq!(f[5].mode.read, ReadAction::Set);
}

#[test]
fn arrays_take_their_count_stride_and_index() {
    let list =
        parse("CH[4] @ 0x10 stride 0x8 index Channel reset 0 { L[8] @ 0:2 rw index Line; } X[2] @ 0x40 reset 0 {}")
            .unwrap();
    let (dim, stride) = list.regs[0].array.as_ref().unwrap();
    assert_eq!((dim.count, *stride, dim.index.is_some()), (4, 8, true));
    let f = &list.regs[0].fields[0];
    assert_eq!(f.array.as_ref().map(|d| d.count), Some(8));
    assert_eq!((f.mask(3), f.bits()), (0xC0, 0xFFFF));
    let (dim, stride) = list.regs[1].array.as_ref().unwrap();
    assert_eq!(
        (dim.index.is_none(), *stride),
        (true, 4),
        "the default stride is a word"
    );
}

#[test]
fn values_that_leave_a_pattern_out_are_not_complete() {
    let list =
        parse("R @ 0 reset 0 { M @ 0:2 rw values { A = 0, B = 3 }; W @ 2:9 rw values { A = 0 }; }")
            .unwrap();
    assert!(!list.regs[0].fields[0].complete_values());
    assert!(
        !list.regs[0].fields[1].complete_values(),
        "too wide for an enum of every pattern"
    );
}

#[test]
fn malformed_lists_are_refused() {
    fails(
        "R @ 0 stride 8 reset 0 {}",
        "`stride` and `index` belong to a register array",
    );
    fails(
        "R @ 0 index usize reset 0 {}",
        "`stride` and `index` belong to a register array",
    );
    fails("R @ 0 {}", "expected `reset`");
    fails("R @ 0 reset 0 { F @ 0 xx; }", "unknown access type");
    fails("R @ 0 reset 0 { F @ 0 rw + ro; }", "sets one aspect twice");
    fails(
        "R @ 0 reset 0 { F @ 0 rw index Line; }",
        "`index` belongs to a field array",
    );
    fails(
        "R @ 0 reset 0 { F @ 30:4 rw; }",
        "leaves the register's 32 bits",
    );
    fails(
        "R @ 0 reset 0 { F @ 0:0 rw; }",
        "leaves the register's 32 bits",
    );
    fails(
        "R @ 0 reset 0 { F[0] @ 0 rw; }",
        "leaves the register's 32 bits",
    );
    fails(
        "R @ 0 reset 0 { F[9] @ 0:4 rw; }",
        "leaves the register's 32 bits",
    );
}

#[test]
fn every_truncation_of_a_register_is_refused() {
    let full = "/// d\n R [ 2 ] @ 0x0 stride 8 index Ch reset 0 survives ( A , B ) { /// f\n F [ 2 ] @ 0 : 2 rw + w1c index L \
                values { X = 0 , Y = 1 } requires ( p = V ) survives ( A ) ; }";
    let tokens: Vec<&str> = full.split(' ').collect();
    for n in 1..tokens.len() {
        let prefix = tokens[..n].join(" ");
        assert!(parse(&prefix).is_err(), "`{prefix}` parsed");
    }
    assert!(parse(full).is_ok());
    fails("R @ 0x1_0000_0000 reset 0 {}", "number too large");
    fails("R @ 0 reset 0 survives ( 1 ) {}", "expected identifier");
}

#[test]
fn every_truncation_of_a_field_is_refused() {
    let field = "/// f\n F [ 2 ] @ 0 : 2 rw + w1c index L values { X = 0 , Y = 1 } requires ( p = V ) survives ( A ) ;";
    let tokens: Vec<&str> = field.split(' ').collect();
    for n in 1..tokens.len() {
        let text = format!("R @ 0 reset 0 {{ {} }}", tokens[..n].join(" "));
        // A cut inside a group leaves its delimiter open, which the lexer refuses before the parser.
        if text.parse::<proc_macro2::TokenStream>().is_ok() {
            assert!(parse(&text).is_err(), "`{text}` parsed");
        }
    }
    let inner = [
        "F [ ] @ 0 rw ;",
        "F @ 0 rw values { X } ;",
        "F @ 0 rw values { X = } ;",
        "F @ 0 rw values { X = 0 Y = 1 } ;",
        "F @ 0 rw requires ( p ) ;",
        "F @ 0 rw requires ( 1 = V ) ;",
        "F @ 0 rw values { 1 = 0 } ;",
        "F @ 0 rw requires ( p = ) ;",
        "F @ 0 rw survives ( 1 ) ;",
        "F @ 0 1 ;",
        "# x F @ 0 rw ;",
    ];
    for f in inner {
        let text = format!("R @ 0 reset 0 {{ {f} }}");
        assert!(parse(&text).is_err(), "`{text}` parsed");
    }
    fails("# x R @ 0 reset 0 {}", "expected square brackets");
    fails("R [ x ] @ 0 reset 0 {}", "expected integer literal");
}

#[test]
fn a_name_no_raw_identifier_spells_is_refused() {
    let message = "can't be a path segment";
    fails("SELF @ 0x0 reset 0 { EN @ 0 rw; }", message);
    fails("CR @ 0x0 reset 0 { SUPER @ 0 rw; }", message);
    fails("CR @ 0x0 reset 0 { Crate @ 0 rw; }", message);
    assert!(parse("TYPE @ 0x0 reset 0 { FN @ 0 rw; }").is_ok());
}

#[test]
fn an_unmodeled_register_is_marked() {
    let list = parse(
        "SR @ 0x8 reset 0 survives(System) unmodeled { BUSY @ 0 ro; }
         ID[2] @ 0x10 stride 0x8 reset 0 unmodeled { ID @ 0:32 rw; }",
    )
    .unwrap();
    assert!(list.regs.iter().all(|r| r.unmodeled));
    assert_eq!(list.regs[0].survives.len(), 1);
    assert!(!cr().unmodeled, "a register without the mark");
    fails(
        "SR @ 0 reset 0 unmodeled survives(System) {}",
        "expected curly braces",
    );
}

#[test]
fn a_window_before_the_registers_sizes_the_window_and_covers_the_list() {
    let window = |text: &str| parse(text).unwrap().window.map(|w| w.to_string());
    assert_eq!(
        window("window 0x400; CR @ 0x0 reset 0 {}"),
        Some("0x400".to_owned())
    );
    assert_eq!(window("CR @ 0x0 reset 0 {}"), None, "without one");
    assert_eq!(
        window("window 0x8;"),
        Some("0x8".to_owned()),
        "no registers"
    );
    assert_eq!(
        window("window 0x18; CH[2] @ 0x10 stride 0x4 reset 0 {}"),
        Some("0x18".to_owned()),
        "the end of the last element"
    );
    fails(
        "window 0x14; CH[2] @ 0x10 stride 0x4 reset 0 {}",
        "the window of 0x14 bytes ends before the register list, at 0x18",
    );
    fails("window 0x400 CR @ 0x0 reset 0 {}", "expected `;`");
    fails("window 0x1_0000_0000;", "number too large");
    fails("window x;", "expected integer literal");
    fails("CR 0x4 reset 0 {}", "expected `@`");
}

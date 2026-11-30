use super::*;

/// What the tables find for `insn`: the instruction's and the encoding's index.
fn found(insn: Insn) -> Option<(usize, usize)> {
    match insn {
        Insn::Narrow(hw) => TABLES.find16(hw),
        Insn::Wide(hw1, hw2) => TABLES.find32(hw1, hw2),
    }
}

/// `insn` as one word, `hw1:hw2` for a 32-bit one.
fn word(insn: Insn) -> u32 {
    match insn {
        Insn::Narrow(hw) => u32::from(hw),
        Insn::Wide(hw1, hw2) => u32::from(hw1) << 16 | u32::from(hw2),
    }
}

fn itstate_of(state: &State) -> u32 {
    (state.xpsr >> 25 & 0b11) | (state.xpsr >> 10 & 0x3F) << 2
}

#[test]
fn the_classes_are_the_described_instructions_and_the_undefined_words() {
    let all = Class::all();
    assert_eq!(all.len(), Armv8m::INSTRUCTIONS.len() + 1);
    assert_eq!(all[0], Class::Described(0));
    assert_eq!(*all.last().unwrap(), Class::Undefined);
    for (class, entry) in all.iter().zip(Armv8m::INSTRUCTIONS) {
        assert_eq!(class.name(), entry.name());
        let names: Vec<&str> = entry.encodings().iter().map(Encoding::name).collect();
        assert_eq!(class.encodings(), names);
    }
    assert_eq!(Class::Undefined.name(), "undefined");
    assert_eq!(Class::Undefined.encodings(), ["T16", "T32"]);
}

#[test]
fn a_class_is_found_by_its_slug() {
    let slug = |name: &str| {
        let class = Class::all().into_iter().find(|c| c.name() == name).unwrap();
        class.slug()
    };
    assert_eq!(slug("ADD (immediate)"), "add-immediate");
    assert_eq!(slug("PLD, PLDW (immediate)"), "pld-pldw-immediate");
    assert_eq!(
        slug("MOV, MOVS (register-shifted register)"),
        "mov-movs-register-shifted-register"
    );
    assert_eq!(Class::Undefined.slug(), "undefined");
    let mut slugs: Vec<String> = Class::all().into_iter().map(Class::slug).collect();
    for (s, class) in slugs.iter().zip(Class::all()) {
        assert_eq!(Class::find(s), Some(class), "{s}");
    }
    slugs.sort();
    slugs.dedup();
    assert_eq!(slugs.len(), Class::all().len(), "the slugs are unique");
    assert_eq!(Class::find("no-such-class"), None);
}

/// Every encoding of every described instruction, at every position, the cases it can have.
fn every_case(seed: u64) -> Vec<(usize, usize, Position, Option<Case>)> {
    let mut rng = Rng::new(seed);
    let mut all = Vec::new();
    for (i, entry) in Armv8m::INSTRUCTIONS.iter().enumerate() {
        for e in 0..entry.encodings().len() {
            for position in POSITIONS {
                all.push((
                    i,
                    e,
                    position,
                    draw_row(&mut rng, Class::Described(i), e, position, None),
                ));
            }
        }
    }
    all
}

#[test]
fn each_kept_word_is_its_encodings_and_stands_where_the_rules_let_it() {
    for (i, e, position, case) in every_case(1) {
        let entry = Armv8m::INSTRUCTIONS[i];
        let Some(case) = case else { continue };
        let encoding = entry.encodings()[e].name();
        assert_eq!(case.encoding, encoding);
        assert_eq!(
            found(case.insn),
            Some((i, e)),
            "{} {encoding} {}",
            entry.name(),
            case.insn
        );
        let rule = rule(entry.name(), encoding).unwrap();
        assert!(
            allowed(rule, Fields::new(word(case.insn), rule.pattern), position),
            "{} {}",
            entry.name(),
            case.insn
        );
        let it = itstate_of(&case.state);
        match position {
            Position::Outside => assert_eq!(it, 0),
            Position::Left(n) => assert_eq!(
                it & 0xF,
                it & 0xF & !((1 << (4 - n)) - 1),
                "{position:?} {it:#x}"
            ),
        }
    }
}

#[test]
fn every_encoding_gets_a_case_outside_an_it_block_and_last_in_one() {
    let cases = every_case(2);
    for (i, e, position, case) in &cases {
        if matches!(position, Position::Outside) {
            let entry = Armv8m::INSTRUCTIONS[*i];
            assert!(
                case.is_some(),
                "{} {}",
                entry.name(),
                entry.encodings()[*e].name()
            );
        }
    }
    // Every encoding but the conditional branches, CBZ, IT, CPS, and the unshifted MOV, which an IT block makes
    // UNPREDICTABLE, has a case in an IT block too.
    let last_ones = cases
        .iter()
        .filter(|(_, _, p, c)| *p == Position::Left(1) && c.is_some())
        .count();
    assert!(last_ones > cases.len() / 5 - 12, "{last_ones}");
}

#[test]
fn a_pc_write_stands_only_last_in_an_it_block_and_a_compare_anywhere() {
    for (i, e, position, case) in every_case(3) {
        let (Position::Left(2..), Some(case)) = (position, case) else {
            continue;
        };
        let entry = Armv8m::INSTRUCTIONS[i];
        let rule = rule(entry.name(), entry.encodings()[e].name()).unwrap();
        assert!(
            !(rule.writes_pc)(Fields::new(word(case.insn), rule.pattern)),
            "{} {}",
            entry.name(),
            case.insn
        );
    }
    let tst = Class::all()
        .into_iter()
        .position(|c| c.name() == "TST (register)")
        .unwrap();
    for n in 1..=4 {
        for e in 0..2 {
            assert!(
                draw_row(
                    &mut Rng::new(4),
                    Class::Described(tst),
                    e,
                    Position::Left(n),
                    None
                )
                .is_some(),
                "TST at {n}"
            );
        }
    }
}

#[test]
fn itstate_takes_only_the_values_an_it_instruction_produces() {
    let mut rng = Rng::new(5);
    assert_eq!(itstate(&mut rng, Position::Outside), 0);
    for n in 1..=4u8 {
        let mut bases = [false; 8];
        let mut lows = [false; 2];
        for _ in 0..500 {
            let it = itstate(&mut rng, Position::Left(n));
            let mark = 1 << (4 - n);
            assert_eq!(it & (2 * mark - 1), mark, "{n} {it:#x}: the end mark");
            let base = it >> 5;
            assert!(base < 7 || it == 0xE8 && n == 1, "{n} {it:#x}");
            bases[base as usize] = true;
            lows[(it >> 4 & 1) as usize] = true;
        }
        assert!(bases[..7].iter().all(|b| *b), "{n}: every base condition");
        assert_eq!(bases[7], n == 1, "{n}: AL only alone");
        assert!(lows.iter().all(|b| *b));
    }
}

#[test]
fn the_special_registers_are_drawn_within_what_this_isa_keeps() {
    let mut seen = (vec![false; 16], vec![false; 4]);
    for (_, _, _, case) in every_case(6) {
        let Some(case) = case else { continue };
        let s = &case.state;
        assert!(s.primask == 0 && s.faultmask == 0 && s.control < 4);
        assert_eq!(s.basepri & !0xF0, 0, "{:#x}: 4 priority bits", s.basepri);
        for sp in [s.msp, s.psp] {
            assert_eq!(sp % 4, 0);
            assert!((layout::STACK..layout::STACK_TOP).contains(&sp), "{sp:#x}");
        }
        let selected = if s.control & SPSEL == 0 { s.msp } else { s.psp };
        assert_eq!(s.regs[13], selected);
        seen.0[(s.basepri >> 4) as usize] = true;
        seen.1[s.control as usize] = true;
    }
    assert!(seen.0.iter().chain(&seen.1).all(|b| *b), "{seen:?}");
}

#[test]
fn the_pc_is_a_halfword_of_the_code_window_and_a_word_where_the_rule_says() {
    for (i, e, _, case) in every_case(7) {
        let Some(case) = case else { continue };
        let pc = case.state.regs[15];
        assert!((layout::CODE..layout::CODE + layout::CODE_SIZE - 4).contains(&pc));
        assert_eq!(pc % 2, 0);
        let entry = Armv8m::INSTRUCTIONS[i];
        let rule = rule(entry.name(), entry.encodings()[e].name()).unwrap();
        if (rule.roles.pc_aligned)(Fields::new(case.insn.word(), rule.pattern)) {
            assert_eq!(pc % 4, 0, "{}", entry.name());
        }
        assert_eq!(case.state.xpsr & 0x1FF, 0, "IPSR 0");
        assert_eq!(case.state.xpsr >> 24 & 1, 1, "T");
    }
}

/// Whether `case` of `rule` has a base register, which holds an address in the data window and is kept.
fn has_base(case: &Case, rule: &Rule) -> bool {
    let f = Fields::new(word(case.insn), rule.pattern);
    let Some(base) = rule
        .roles
        .base
        .map(|c| f.get(c) as usize)
        .filter(|&n| n < 13)
    else {
        return false;
    };
    let addr = case.state.regs[base];
    let data = layout::DATA..layout::DATA + layout::DATA_SIZE;
    assert!(data.contains(&addr), "{} {addr:#x}", rule.instruction);
    assert!(case.keep.contains(&base));
    true
}

/// Whether `case` of `rule` is a store-exclusive with the monitor set, set for its address and size; no monitor
/// where the rule leaves it open.
fn has_store_monitor(case: &Case, rule: &Rule) -> bool {
    let f = Fields::new(word(case.insn), rule.pattern);
    match (rule.roles.monitor, case.state.exclusive) {
        (Monitor::Store { size, imm }, Some(m)) => {
            let base = case.state.regs[f.get('n') as usize];
            let offset = imm.map_or(0, |c| f.get(c) * 4);
            assert_eq!(
                (m.addr, m.size),
                (base.wrapping_add(offset), size),
                "{}",
                rule.instruction
            );
            true
        }
        (Monitor::Open, m) => {
            assert_eq!(m, None, "{}", rule.instruction);
            false
        }
        _ => false,
    }
}

#[test]
fn the_roles_put_bases_in_the_data_window_and_a_store_exclusives_monitor_on_its_address() {
    let (mut bases, mut stores) = (0, 0);
    for (i, e, _, case) in every_case(8) {
        let Some(case) = case else { continue };
        let entry = Armv8m::INSTRUCTIONS[i];
        let rule = rule(entry.name(), entry.encodings()[e].name()).unwrap();
        bases += usize::from(has_base(&case, rule));
        stores += usize::from(has_store_monitor(&case, rule));
    }
    assert!(bases > 100 && stores > 0, "{bases} {stores}");
}

#[test]
fn an_undefined_word_is_none_of_the_tables_nor_an_instruction_they_leave_out() {
    let mut rng = Rng::new(9);
    let cases = [(0, false), (1, true)]
        .into_iter()
        .flat_map(|ew| POSITIONS.into_iter().map(move |p| (ew, p)));
    for ((e, wide), position) in cases {
        let case = draw_row(&mut rng, Class::Undefined, e, position, None).unwrap();
        assert_eq!(found(case.insn), None, "{}", case.insn);
        assert_eq!(matches!(case.insn, Insn::Wide(..)), wide);
        assert_eq!(case.encoding, if wide { "T32" } else { "T16" });
        assert!(!foreign(case.insn), "{}", case.insn);
    }
}

#[test]
fn sg_tt_bxns_and_blxns_are_left_out_by_the_tables() {
    for (insn, what) in [
        (Insn::Wide(0xE97F, 0xE97F), "SG"),
        (Insn::Wide(0xE84A, 0xF080), "TT"),
        (Insn::Narrow(0x4734), "BXNS"),
        (Insn::Narrow(0x47B4), "BLXNS"),
    ] {
        assert!(foreign(insn), "{what}");
    }
    assert!(!foreign(Insn::Narrow(0x4730)));
}

#[test]
fn an_undefined_word_raises_undefinstr_but_nocp_in_the_coprocessor_space() {
    assert_eq!(
        undefined_outcome(Insn::Narrow(0xB650)),
        Exception::UndefInstr
    );
    assert_eq!(
        undefined_outcome(Insn::Wide(0xEE00, 0x0000)),
        Exception::NoCp
    );
    // hw1[9:8] 11: the vector instructions of the MVE, not a coprocessor's [DDI0553 rB.z §C2.3.1].
    assert_eq!(
        undefined_outcome(Insn::Wide(0xEF00, 0x0000)),
        Exception::UndefInstr
    );
    assert_eq!(
        undefined_outcome(Insn::Wide(0xF7F0, 0x8000)),
        Exception::UndefInstr
    );
}

#[test]
fn msr_writes_control_without_the_fpus_and_the_security_extensions_bits() {
    let msr = Class::all()
        .into_iter()
        .find(|c| c.name() == "MSR (register)")
        .unwrap();
    let mut rng = Rng::new(14);
    let mut control = 0;
    for _ in 0..400 {
        let Some(case) = draw_row(&mut rng, msr, 0, Position::Outside, None) else {
            continue;
        };
        let Insn::Wide(hw1, hw2) = case.insn else {
            continue;
        };
        if hw2 & 0xFF == 20 {
            assert_eq!(
                case.state.regs[usize::from(hw1 & 0xF)] & 0b1100,
                0,
                "{}",
                case.insn
            );
            control += 1;
        }
    }
    assert!(control > 0);
}

#[test]
fn the_same_seed_draws_the_same_cases() {
    let add = Class::Described(0);
    let a = draw_row(&mut Rng::new(10), add, 2, Position::Left(3), None);
    assert!(a.is_some());
    assert_eq!(
        a,
        draw_row(&mut Rng::new(10), add, 2, Position::Left(3), None)
    );
}

/// The class counts of `rule`'s fields.
fn counts(rule: &Rule) -> Vec<usize> {
    rule.fields()
        .iter()
        .map(|(_, kind, bits)| kind.classes(bits.len()))
        .collect()
}

/// Every pair of classes of two fields of `counts`: the fields' indices and their classes.
fn pairs(counts: &[usize]) -> Vec<(usize, usize, usize, usize)> {
    let fields = || counts.iter().copied().enumerate();
    fields()
        .flat_map(|(f1, n1)| fields().skip(f1 + 1).map(move |(f2, n2)| (f1, n1, f2, n2)))
        .flat_map(|(f1, n1, f2, n2)| {
            (0..n1).flat_map(move |c1| (0..n2).map(move |c2| (f1, c1, f2, c2)))
        })
        .collect()
}

#[test]
fn the_rows_cover_every_pair_of_two_fields_classes_in_about_the_product_of_the_two_largest() {
    let mut rng = Rng::new(12);
    for rule in &crate::rules::RULES {
        let (counts, rows) = (counts(rule), rows(&mut rng, rule));
        let name = format!("{} {}", rule.instruction, rule.encoding);
        assert!(rows.iter().all(|row| row.len() == counts.len()), "{name}");
        assert!(
            rows.iter()
                .flatten()
                .zip(counts.iter().cycle())
                .all(|(c, n)| c < n),
            "{name}"
        );
        for (f1, c1, f2, c2) in pairs(&counts) {
            assert!(
                rows.iter().any(|r| r[f1] == c1 && r[f2] == c2),
                "{name}: ({f1} {c1}, {f2} {c2})"
            );
        }
        let mut sorted = counts.clone();
        sorted.sort_unstable_by(|a, b| b.cmp(a));
        let bound = sorted.first().copied().unwrap_or(1) * sorted.get(1).copied().unwrap_or(1);
        assert!(
            rows.len() <= bound * 3 / 2 + 2,
            "{name}: {} rows, bound {bound}",
            rows.len()
        );
        assert!(
            counts.len() != 1 || rows.len() == counts[0],
            "{name}: one field, each class once"
        );
    }
}

#[test]
fn a_register_field_has_the_low_and_high_registers_sp_lr_and_pc() {
    let mut rng = Rng::new(13);
    assert!((0..20).all(|_| value(&mut rng, Kind::Reg, 4, 0).0 < 8));
    assert!((0..20).all(|_| (8..13).contains(&value(&mut rng, Kind::Reg, 4, 1).0)));
    assert_eq!(
        [2, 3, 4].map(|c| value(&mut rng, Kind::Reg, 4, c).0),
        [13, 14, 15]
    );
    assert!((0..20).all(|_| value(&mut rng, Kind::Reg, 3, 0).0 < 8));
    assert_eq!(value(&mut rng, Kind::Cond, 4, 9).0, 9);
}

#[test]
fn a_shift_has_its_types_with_the_amounts_0_and_others() {
    let mut rng = Rng::new(13);
    let mut shift = |class| value(&mut rng, Kind::Shift('i'), 2, class);
    assert_eq!(shift(0), (0, Some(0)), "LSL #0");
    assert_eq!(shift(2), (1, Some(0)), "LSR #32");
    assert_eq!(shift(6), (3, Some(0)), "RRX");
    let (ror, amount) = shift(7);
    assert!(ror == 3 && (1..32).contains(&amount.unwrap()), "ROR #n");
}

#[test]
fn an_immediate_has_its_edges_and_a_modified_one_its_forms() {
    let mut rng = Rng::new(13);
    assert_eq!(value(&mut rng, Kind::ModImm, 12, 2).0 >> 8, 2, "XY00XY00");
    assert!(value(&mut rng, Kind::ModImm, 12, 4).0 >> 7 >= 8, "rotated");
    assert_eq!([0, 1].map(|c| value(&mut rng, Kind::Imm, 5, c).0), [0, 31]);
    assert!((0..20).all(|_| (1..31).contains(&value(&mut rng, Kind::Imm, 5, 2).0)));
    assert_eq!(value(&mut rng, Kind::Imm, 1, 1).0, 1);
}

#[test]
fn a_list_a_set_of_values_and_an_it_mask_have_their_classes() {
    let mut rng = Rng::new(13);
    assert_eq!(value(&mut rng, Kind::List, 8, 0).0.count_ones(), 1);
    assert_eq!(value(&mut rng, Kind::List, 8, 1).0, 0xFF);
    assert_eq!(value(&mut rng, Kind::Values(&[4, 9]), 4, 1).0, 9);
    for (k, zeros) in [(0, 3), (1, 2), (2, 1), (3, 0)] {
        assert_eq!(
            value(&mut rng, Kind::Mask, 4, k).0.trailing_zeros(),
            zeros,
            "a block of {}",
            k + 1
        );
    }
    assert_eq!(value(&mut rng, Kind::Amount, 5, 0).0 >> 5, 0);
}

/// A word of a shift's rule holds the class's type and amount: none for an even class, 1 to 31 for an odd one; the
/// amount field's own draw stays out of it.
#[test]
fn a_word_holds_its_shifts_type_and_amount() {
    for (instruction, encoding, kind) in
        [("ADD (register)", "T3", 'y'), ("MOV (register)", "T2", 'o')]
    {
        let rule = crate::rules::rule(instruction, encoding).unwrap();
        let fields = rule.fields();
        let shift = fields.iter().position(|f| f.0 == kind).unwrap();
        for (class, seed) in (0..8).flat_map(|c| (0..64).map(move |s| (c, s))) {
            let mut row = vec![0; fields.len()];
            row[shift] = class;
            let word = super::word(&mut Rng::new(seed), rule, &row);
            let f = Fields::new(word, rule.pattern);
            let name = format!("{instruction} class {class} seed {seed}: {word:08x}");
            assert_eq!(f.get(kind) as usize, class / 2, "{name}");
            let amount = f.get('i');
            assert_eq!(amount != 0, class % 2 == 1, "{name}");
        }
    }
}

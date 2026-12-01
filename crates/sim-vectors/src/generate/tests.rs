use super::*;
use crate::toy::Toy;

fn class(name: &str) -> Class {
    Class::all().into_iter().find(|c| c.name() == name).unwrap()
}

fn config(random: usize, seed: u64) -> Config {
    Config {
        random,
        seed,
        records: 1,
    }
}

fn agreeing() -> Vec<Box<dyn Oracle>> {
    vec![Toy::new("a", true).boxed(), Toy::new("b", false).boxed()]
}

#[test]
fn agreeing_oracles_give_vectors_of_every_encoding_at_every_position() {
    let g = generate(class("ADD (register)"), &config(2, 5), &mut agreeing()).unwrap();
    let f = &g.file;
    assert_eq!(
        (f.format, f.class.as_str(), f.seed),
        (FORMAT, "ADD (register)", 5)
    );
    assert_eq!(f.oracles, ["a", "b"]);
    assert_eq!((g.disagreements.len(), g.unexpected.len()), (0, 0));
    for encoding in ["T1", "T2", "T3"] {
        let of: Vec<_> = f.tests.iter().filter(|v| v.encoding == encoding).collect();
        // The pairs of classes and the 2 random cases at each position.
        assert!(of.len() > 2 * POSITIONS.len(), "{encoding}");
        let left = |v: &&Vector| {
            let it = (v.initial.xpsr >> 25 & 0b11) | (v.initial.xpsr >> 10 & 0x3F) << 2;
            (it != 0).then(|| 4 - (it & 0xF).trailing_zeros())
        };
        let positions: std::collections::BTreeSet<Option<u32>> = of.iter().map(left).collect();
        assert_eq!(
            positions.len(),
            POSITIONS.len(),
            "{encoding}: {positions:?}"
        );
    }
    assert!(
        f.tests[0].name.starts_with("add-register/0000 T1 "),
        "{}",
        f.tests[0].name
    );
    assert_eq!(f.tests[1].name.split(' ').next(), Some("add-register/0001"));
    let again = generate(class("ADD (register)"), &config(2, 5), &mut agreeing()).unwrap();
    assert_eq!(again.file, g.file, "the same seed, the same vectors");
}

#[test]
fn a_load_gets_the_memory_it_touched_as_its_blocks() {
    let g = generate(class("LDR (immediate)"), &config(2, 1), &mut agreeing()).unwrap();
    let with_memory = g
        .file
        .tests
        .iter()
        .filter(|v| !v.initial.mem.is_empty())
        .count();
    assert!(with_memory > 0);
    for v in &g.file.tests {
        for block in &v.initial.mem {
            assert_eq!((block.addr % 4, block.data.len() % 4), (0, 0), "{}", v.name);
        }
    }
}

#[test]
fn a_case_that_touches_memory_outside_the_windows_is_dropped() {
    let mut far = Toy::new("a", true);
    far.read_at = Some(0x2000_0000);
    let mut oracles = vec![far.boxed(), Toy::new("b", false).boxed()];
    let g = generate(class("ADD (register)"), &config(1, 1), &mut oracles).unwrap();
    assert_eq!(g.file.tests.len(), 0);
    assert_eq!(g.rejected, g.attempts);
    assert!(g.attempts > 0);
}

#[test]
fn a_platform_fault_both_oracles_agree_on_is_dropped() {
    for kind in [
        Exception::BusFault,
        Exception::MemManage,
        Exception::SecureFault,
    ] {
        let mut a = Toy::new("a", true);
        a.raises = Some(kind.clone());
        let mut b = Toy::new("b", false);
        b.raises = Some(kind);
        let g = generate(
            class("ADD (register)"),
            &config(1, 1),
            &mut [a.boxed(), b.boxed()],
        )
        .unwrap();
        assert_eq!(g.file.tests.len(), 0);
        assert_eq!(g.rejected, g.attempts);
    }
    let mut a = Toy::new("a", true);
    a.raises = Some(Exception::UndefInstr);
    let mut b = Toy::new("b", false);
    b.raises = Some(Exception::UndefInstr);
    let g = generate(
        class("ADD (register)"),
        &config(1, 1),
        &mut [a.boxed(), b.boxed()],
    )
    .unwrap();
    assert_ne!(g.file.tests.len(), 0, "an UNDEFINSTR both give is a vector");
}

#[test]
fn faultmask_is_set_only_where_the_case_completes() {
    let g = generate(class("ADD (register)"), &config(8, 2), &mut agreeing()).unwrap();
    assert!(g.file.tests.iter().any(|v| v.initial.faultmask == 1));
    assert!(g.file.tests.iter().any(|v| v.initial.faultmask == 0));
    let mut a = Toy::new("a", true);
    a.raises = Some(Exception::UndefInstr);
    let mut b = Toy::new("b", false);
    b.raises = Some(Exception::UndefInstr);
    let raising = generate(
        class("ADD (register)"),
        &config(8, 2),
        &mut [a.boxed(), b.boxed()],
    )
    .unwrap();
    assert!(raising.file.tests.iter().all(|v| v.initial.faultmask == 0));
}

#[test]
fn primask_is_set_only_where_the_case_completes() {
    let g = generate(class("ADD (register)"), &config(8, 2), &mut agreeing()).unwrap();
    assert!(g.file.tests.iter().any(|v| v.initial.primask == 1));
    assert!(g.file.tests.iter().any(|v| v.initial.primask == 0));
    let mut a = Toy::new("a", true);
    a.raises = Some(Exception::UndefInstr);
    let mut b = Toy::new("b", false);
    b.raises = Some(Exception::UndefInstr);
    let raising = generate(
        class("ADD (register)"),
        &config(8, 2),
        &mut [a.boxed(), b.boxed()],
    )
    .unwrap();
    assert!(raising.file.tests.iter().all(|v| v.initial.primask == 0));
}

#[test]
fn a_load_of_the_pc_from_an_unaligned_address_is_dropped() {
    let mut a = Toy::new("a", true);
    a.read_at = Some(crate::oracle::layout::DATA + 0x8002);
    let mut oracles = vec![a.boxed(), Toy::new("b", false).boxed()];
    let g = generate(class("LDR (immediate)"), &config(4, 3), &mut oracles).unwrap();
    // Only the pc's loads: the other loads from the same address stay.
    assert_ne!(g.file.tests.len(), 0);
    for v in &g.file.tests {
        let rule = crate::rules::rule("LDR (immediate)", &v.encoding).unwrap();
        let writes_pc = (rule.writes_pc)(Fields::new(v.insn.word(), rule.pattern));
        assert!(!writes_pc, "{}: LDR pc from an unaligned address", v.name);
    }
    assert!(g.rejected > 0);
}

#[test]
fn disagreements_are_shrunk_recorded_and_capped() {
    let mut quirky = Toy::new("b", false);
    quirky.quirk = true;
    let mut oracles = vec![Toy::new("a", true).boxed(), quirky.boxed()];
    let g = generate(class("ADD (register)"), &config(6, 2), &mut oracles).unwrap();
    let total: usize = g.counts.values().sum();
    assert!(total > g.disagreements.len(), "{total}");
    assert!(g.disagreements.len() <= 3, "one record per encoding");
    let d = &g.disagreements[0];
    assert!(d.id.starts_with("add-register-s2-"), "{}", d.id);
    assert_eq!(d.initial.regs[1], 1, "R1 shrinks to the simplest odd value");
    assert_eq!(d.initial.xpsr & 0xF80F_0000, 1 << 31, "only N stays");
    assert_eq!(
        (d.initial.primask, d.initial.basepri),
        (0, 0),
        "the special registers shrink to 0"
    );
    assert_eq!(d.outcomes.len(), 2);
    assert!(matches!(
        d.outcomes["b"],
        Outcome::Exception(Exception::Other(_))
    ));
}

#[test]
fn an_undefined_word_whose_outcome_isnt_its_own_is_listed() {
    let mut a = Toy::new("a", true);
    a.raises = Some(Exception::UndefInstr);
    let mut b = Toy::new("b", false);
    b.raises = Some(Exception::UndefInstr);
    let g = generate(Class::Undefined, &config(1, 1), &mut [a.boxed(), b.boxed()]).unwrap();
    assert_eq!(g.file.class, "undefined");
    assert_eq!(g.file.tests.len(), 2 * POSITIONS.len() * UNDEFINED_CASES);
    assert_eq!(g.unexpected, Vec::<String>::new());
    // Oracles that complete the words: no vector, each word listed.
    let completing = generate(Class::Undefined, &config(1, 1), &mut agreeing()).unwrap();
    assert_eq!(completing.file.tests.len(), 0);
    assert_eq!(
        completing.unexpected.len(),
        2 * POSITIONS.len() * UNDEFINED_CASES
    );
    assert_eq!(completing.rejected, completing.unexpected.len());
    assert!(
        completing.unexpected[0].starts_with("T16 "),
        "{}",
        completing.unexpected[0]
    );
}

#[test]
fn the_first_oracle_must_trace_and_there_must_be_one() {
    let mut untraced = vec![Toy::new("a", false).boxed()];
    assert_eq!(
        generate(class("ADD (register)"), &config(1, 1), &mut untraced).unwrap_err(),
        OracleError::Engine("a traces no accesses".into())
    );
    assert_eq!(
        generate(class("ADD (register)"), &config(1, 1), &mut []).unwrap_err(),
        OracleError::Engine("no oracle".into())
    );
}

#[test]
fn every_oracle_failure_surfaces() {
    let mut k = 1;
    loop {
        let mut failing = Toy::new("a", true);
        failing.fail_at = k;
        let mut quirky = Toy::new("b", false);
        quirky.quirk = true;
        match generate(
            class("CLREX"),
            &config(3, 2),
            &mut [failing.boxed(), quirky.boxed()],
        ) {
            Ok(g) => {
                assert_ne!(g.disagreements.len(), 0);
                break;
            }
            Err(e) => assert_eq!(e, OracleError::Engine("injected".into())),
        }
        k += 1;
    }
    assert!(k > 20, "{k}");
}

#[test]
fn the_touched_bytes_become_word_aligned_blocks_merged_where_they_overlap() {
    let windows = [Block {
        addr: 0x100,
        data: (0..32).collect(),
    }];
    let read = |addr, size| Access {
        addr,
        size,
        write: false,
    };
    let block = |addr, range: std::ops::Range<u8>| Block {
        addr,
        data: range.collect(),
    };
    assert_eq!(
        reduce(&windows, &[read(0x105, 2), read(0x10a, 1), read(0x110, 4)]),
        Some(vec![block(0x104, 4..12), block(0x110, 16..20)])
    );
    assert_eq!(
        reduce(&windows, &[read(0x11e, 4)]),
        None,
        "outside the window"
    );
    assert_eq!(reduce(&windows, &[]), Some(vec![]));
}

#[test]
fn shrinking_clears_the_special_registers_and_main_stacks_control() {
    let mut state = State {
        regs: [5; 16],
        xpsr: 1 << 31,
        msp: 0x1030_0800,
        psp: 0x1030_0400,
        primask: 1,
        faultmask: 1,
        basepri: 0x10,
        control: 2,
        mem: vec![],
        exclusive: None,
    };
    state.regs[13] = state.psp;
    let simpler = candidates(&state, &[0]);
    assert!(simpler.iter().any(|c| c.primask == 0 && c.faultmask == 1));
    assert!(simpler.iter().any(|c| c.faultmask == 0 && c.primask == 1));
    assert!(simpler.iter().any(|c| c.basepri == 0));
    assert!(
        simpler
            .iter()
            .any(|c| c.control == 0 && c.regs[13] == c.msp)
    );
    assert!(simpler.iter().any(|c| c.xpsr == 0), "N cleared");
    assert!(simpler.iter().all(|c| c.regs[0] == 5), "R0 kept");
    assert_eq!(simpler_values(1), [0]);
    assert_eq!(simpler_values(0), Vec::<u32>::new());
}

/// Toys that raise `a` and `b` for every instruction, `a` tracing.
fn raising(a: Exception, b: Exception) -> Vec<Box<dyn Oracle>> {
    let mut first = Toy::new("a", true);
    first.raises = Some(a);
    let mut second = Toy::new("b", false);
    second.raises = Some(b);
    vec![first.boxed(), second.boxed()]
}

#[test]
fn a_rule_set_outcome_is_stored_named_and_its_disagreement_recorded_once_per_case() {
    let forced = Exception::Other("forced".into());
    let g = generate(
        class("BKPT"),
        &config(1, 1),
        &mut raising(Exception::Bkpt, forced.clone()),
    )
    .unwrap();
    assert_ne!(g.file.tests.len(), 0);
    let bkpt = Outcome::Exception(Exception::Bkpt);
    let others = BTreeMap::from([("b".to_owned(), Outcome::Exception(forced.clone()))]);
    let rule = "BKPT T1: DDI0553 rB.z §B13.4.1";
    let rule_set = |v: &Vector| {
        v.outcome == bkpt
            && v.ruled
                .as_ref()
                .is_some_and(|r| r.rule.starts_with(rule) && r.others == others)
    };
    assert!(g.file.tests.iter().all(rule_set), "{:?}", g.file.tests[0]);
    // Each case counted once as a disagreement, the first `records` (1) of them recorded.
    assert_eq!(g.counts["T1"], g.file.tests.len());
    assert_eq!(g.disagreements.len(), 1);
    let d = &g.disagreements[0];
    assert_eq!(
        (&d.outcomes["a"], &d.outcomes["b"]),
        (
            &Outcome::Exception(Exception::Bkpt),
            &Outcome::Exception(forced.clone())
        )
    );
    // The oracle that gives the rule's outcome second: the same.
    let swapped = generate(
        class("BKPT"),
        &config(1, 1),
        &mut raising(forced, Exception::Bkpt),
    )
    .unwrap();
    assert_eq!(swapped.file.tests.len(), g.file.tests.len());
    let others = &swapped.file.tests[0].ruled.as_ref().unwrap().others;
    assert_eq!(others.keys().collect::<Vec<_>>(), ["a"]);
}

#[test]
fn an_agreed_outcome_other_than_the_rules_is_listed_not_stored() {
    let g = generate(
        class("BKPT"),
        &config(1, 1),
        &mut raising(Exception::Svc, Exception::Svc),
    )
    .unwrap();
    assert_eq!(g.file.tests.len(), 0);
    assert_ne!(g.unexpected.len(), 0);
    assert_eq!(g.rejected, g.unexpected.len());
    assert!(
        g.unexpected[0].starts_with("T1 be")
            && g.unexpected[0].ends_with("Svc), not Exception(Bkpt)"),
        "{}",
        g.unexpected[0]
    );
    let completing = generate(class("BKPT"), &config(1, 1), &mut agreeing()).unwrap();
    assert_eq!(completing.file.tests.len(), 0);
    assert_ne!(completing.unexpected.len(), 0);
}

#[test]
fn a_rule_sets_no_outcome_where_the_oracles_agree_or_neither_gives_it() {
    let agreed = generate(
        class("BKPT"),
        &config(1, 1),
        &mut raising(Exception::Bkpt, Exception::Bkpt),
    )
    .unwrap();
    assert_ne!(agreed.file.tests.len(), 0);
    assert!(agreed.file.tests.iter().all(|v| v.ruled.is_none()));
    assert!(agreed.counts.is_empty());
    let neither = generate(
        class("BKPT"),
        &config(1, 1),
        &mut raising(Exception::Other("x".into()), Exception::Svc),
    )
    .unwrap();
    assert_eq!(neither.file.tests.len(), 0);
    assert_eq!(neither.disagreements.len(), 1);
    // UDF's rule sets no outcome: a BKPT one oracle gives is a disagreement there.
    let plain = generate(
        class("UDF"),
        &config(1, 1),
        &mut raising(Exception::Bkpt, Exception::Svc),
    )
    .unwrap();
    assert_eq!(plain.file.tests.len(), 0);
    assert_ne!(plain.disagreements.len(), 0);
}

/// A load of the pc from such an address is UNPREDICTABLE [DDI0553 rB.z §C2.4.78 p.670].
#[test]
fn only_a_word_read_is_an_unaligned_word() {
    for (addr, size, write, unaligned) in [
        (0x100, 4, false, false),
        (0x101, 4, false, true),
        (0x102, 4, false, true),
        (0x102, 2, false, false),
        (0x103, 1, false, false),
    ] {
        let access = Access { addr, size, write };
        assert_eq!(unaligned_word(&[access]), unaligned, "{access:?}");
    }
    assert!(!unaligned_word(&[]));
}

/// tests/vectors/README.md: ±4 KiB around the pc and R13, ±9 KiB around the data window's middle.
#[test]
fn the_windows_have_their_reach_and_the_instruction_at_the_pc() {
    let mut rng = Rng::new(1);
    let case = draw_row(&mut rng, class("ADR"), 1, Position::Outside, None).unwrap();
    let mut state = case.state;
    state.regs[15] = layout::CODE + 0x5002;
    state.regs[13] = layout::STACK + 0x804;
    let windows = windows(&mut rng, &state, Insn::Wide(0x1234, 0x5678));
    let data = layout::DATA + layout::DATA_SIZE / 2;
    for (at, reach) in [
        (state.regs[15], 0x1000),
        (state.regs[13], 0x1000),
        (data, 0x2400),
    ] {
        for addr in [at - reach, at, at + reach - 4] {
            assert!(windows.iter().any(|b| b.contains(addr, 4)), "{addr:#x}");
        }
    }
    let pc = state.regs[15];
    let code = windows.iter().find(|b| b.contains(pc, 4)).unwrap();
    let at = (pc - code.addr) as usize;
    assert_eq!(code.data[at..at + 4], [0x34, 0x12, 0x78, 0x56]);
}

#[test]
fn primask_and_faultmask_take_their_four_pairs() {
    let g = generate(class("ADD (register)"), &config(8, 2), &mut agreeing()).unwrap();
    let masks: std::collections::BTreeSet<_> = g
        .file
        .tests
        .iter()
        .map(|v| (v.initial.primask, v.initial.faultmask))
        .collect();
    assert_eq!(masks.len(), 4, "{masks:?}");
}

#[test]
fn every_seed_gives_vectors_of_its_own() {
    let runs = [0, 1, 2, 4, 8, 16].map(|seed| {
        let g = generate(class("CLREX"), &config(1, seed), &mut agreeing()).unwrap();
        g.file.tests
    });
    for (k, run) in runs.iter().enumerate() {
        assert!(!runs[..k].contains(run), "{k}");
    }
}

#[test]
fn every_case_tried_is_a_vector_a_rejected_one_or_a_disagreement() {
    let mut unaligned = Toy::new("a", true);
    unaligned.read_at = Some(layout::DATA + 0x8002);
    let mut quirky = Toy::new("b", false);
    quirky.quirk = true;
    let mut oracles = [unaligned.boxed(), quirky.boxed()];
    let g = generate(class("LDR (immediate)"), &config(4, 3), &mut oracles).unwrap();
    let disagreements: usize = g.counts.values().sum();
    assert!(g.rejected > 0 && disagreements > 0);
    assert_eq!(g.attempts, g.file.tests.len() + g.rejected + disagreements);
}

/// The address the exclusive access of `v` accesses.
fn exclusive_address(v: &Vector) -> u32 {
    let w = v.insn.word();
    let offset = if v.name.starts_with("strex/") {
        (w & 0xFF) * 4
    } else {
        0
    };
    v.initial.regs[(w >> 16 & 15) as usize].wrapping_add(offset)
}

/// DDI0553 rB.z §E2.1.125 p.1976: an unaligned store-exclusive raises UNALIGNED, whatever the monitor. Oracles that
/// complete it give no vector; an aligned one's is kept.
#[test]
fn an_unaligned_store_exclusive_the_oracles_complete_is_listed_not_stored() {
    let outside = |v: &&Vector| v.initial.xpsr & 0x0600_FC00 == 0;
    for (name, size) in [("STREX", 4), ("STREXH", 2), ("STLEX", 4), ("STLEXH", 2)] {
        let g = generate(class(name), &config(8, 1), &mut agreeing()).unwrap();
        assert_ne!(g.unexpected.len(), 0, "{name}");
        assert!(g.rejected >= g.unexpected.len(), "{name}");
        let reason = "not Exception(Unaligned)";
        assert!(g.unexpected.iter().all(|l| l.ends_with(reason)), "{name}");
        let kept = g.file.tests.iter().filter(outside);
        let kept: Vec<u32> = kept.map(exclusive_address).collect();
        assert_ne!(kept.len(), 0, "{name}");
        assert!(kept.iter().all(|a| a.is_multiple_of(size)), "{name}");
    }
}

/// A byte's is always aligned, a load-exclusive's check is the access's own, and oracles that raise UNALIGNED give
/// DDI0553's outcome [DDI0553 rB.z §B7.6 p.228 RCWNS].
#[test]
fn a_byte_a_load_exclusive_and_an_agreed_unaligned_are_vectors() {
    let complete = ["STREXB", "STLEXB", "LDREX", "LDAEX"].map(|name| (name, agreeing()));
    let raise = ["STREX", "LDREX"].map(|name| {
        let oracles = raising(Exception::Unaligned, Exception::Unaligned);
        (name, oracles)
    });
    for (name, mut oracles) in complete.into_iter().chain(raise) {
        let g = generate(class(name), &config(8, 1), &mut oracles).unwrap();
        assert_eq!(g.unexpected, Vec::<String>::new(), "{name}");
        let unaligned = |v: &Vector| !exclusive_address(v).is_multiple_of(4);
        assert!(g.file.tests.iter().any(unaligned), "{name}");
    }
}

use super::*;
use crate::toy::Toy;

fn class(name: &str) -> Class {
    Class::all().into_iter().find(|c| c.name() == name).unwrap()
}

static GO_ON: AtomicBool = AtomicBool::new(false);

fn config() -> Config<'static> {
    Config {
        records: 1,
        stop: &GO_ON,
    }
}

fn agreeing() -> Oracles {
    Oracles::new(Toy::new("a"), Toy::new("b"))
}

/// Outside an IT block, last in one, and further in.
#[test]
fn agreeing_oracles_give_vectors_of_every_encoding_outside_and_in_it_blocks() {
    let g = generate(class("CMP (register)"), &config(), &mut agreeing()).unwrap();
    let f = &g.file;
    assert_eq!(f.class, "CMP (register)");
    assert_eq!(f.oracles, ["a", "b"]);
    assert_eq!((g.disagreements.len(), g.unexpected.len()), (0, 0));
    for encoding in ["T1", "T2", "T3"] {
        let of: Vec<_> = f.tests.iter().filter(|v| v.encoding == encoding).collect();
        let left = |v: &&Vector| {
            let it = (v.initial.xpsr >> 25 & 0b11) | (v.initial.xpsr >> 10 & 0x3F) << 2;
            (it != 0).then(|| 4 - (it & 0xF).trailing_zeros())
        };
        let positions: std::collections::BTreeSet<Option<u32>> = of.iter().map(left).collect();
        assert!(
            positions.contains(&None) && positions.contains(&Some(1)) && positions.len() >= 3,
            "{encoding}: {positions:?}"
        );
    }
    assert_eq!(f.tests[0].name, "000");
    let again = generate(class("CMP (register)"), &config(), &mut agreeing()).unwrap();
    assert_eq!(again.file, g.file, "the same rules, the same vectors");
}

#[test]
fn a_load_gets_the_memory_it_touched_as_its_blocks() {
    let g = generate(class("LDR (immediate)"), &config(), &mut agreeing()).unwrap();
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
    let mut far = Toy::new("a");
    far.read_at = Some(0x2000_0000);
    let mut oracles = Oracles::new(far, Toy::new("b"));
    let g = generate(class("CPS"), &config(), &mut oracles).unwrap();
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
        let mut a = Toy::new("a");
        a.raises = Some(kind.clone());
        let mut b = Toy::new("b");
        b.raises = Some(kind);
        let g = generate(class("CPS"), &config(), &mut Oracles::new(a, b)).unwrap();
        assert_eq!(g.file.tests.len(), 0);
        assert_eq!(g.rejected, g.attempts);
    }
    let mut a = Toy::new("a");
    a.raises = Some(Exception::UndefInstr);
    let mut b = Toy::new("b");
    b.raises = Some(Exception::UndefInstr);
    let g = generate(class("CPS"), &config(), &mut Oracles::new(a, b)).unwrap();
    assert_ne!(g.file.tests.len(), 0, "an UNDEFINSTR both give is a vector");
}

#[test]
fn faultmask_is_set_only_where_the_case_completes() {
    let g = generate(class("CMP (register)"), &config(), &mut agreeing()).unwrap();
    assert!(g.file.tests.iter().any(|v| v.initial.faultmask == 1));
    assert!(g.file.tests.iter().any(|v| v.initial.faultmask == 0));
    let mut a = Toy::new("a");
    a.raises = Some(Exception::UndefInstr);
    let mut b = Toy::new("b");
    b.raises = Some(Exception::UndefInstr);
    let raising = generate(class("CMP (register)"), &config(), &mut Oracles::new(a, b)).unwrap();
    assert!(raising.file.tests.iter().all(|v| v.initial.faultmask == 0));
}

#[test]
fn primask_is_set_only_where_the_case_completes() {
    let g = generate(class("CMP (register)"), &config(), &mut agreeing()).unwrap();
    assert!(g.file.tests.iter().any(|v| v.initial.primask == 1));
    assert!(g.file.tests.iter().any(|v| v.initial.primask == 0));
    let mut a = Toy::new("a");
    a.raises = Some(Exception::UndefInstr);
    let mut b = Toy::new("b");
    b.raises = Some(Exception::UndefInstr);
    let raising = generate(class("CMP (register)"), &config(), &mut Oracles::new(a, b)).unwrap();
    assert!(raising.file.tests.iter().all(|v| v.initial.primask == 0));
}

#[test]
fn a_load_of_the_pc_from_an_unaligned_address_is_dropped() {
    let mut a = Toy::new("a");
    a.read_at = Some(crate::oracle::layout::DATA + 0x2002);
    let mut oracles = Oracles::new(a, Toy::new("b"));
    let g = generate(class("LDR (immediate)"), &config(), &mut oracles).unwrap();
    // Only the pc's loads: the other loads from the same address stay.
    assert_ne!(g.file.tests.len(), 0);
    for v in &g.file.tests {
        let rule = crate::rules::rule("LDR (immediate)", &v.encoding).unwrap();
        let writes_pc = (rule.writes_pc)(rule.fields_of(v.insn.word()));
        assert!(!writes_pc, "{}: LDR pc from an unaligned address", v.name);
    }
    assert!(g.rejected > 0);
}

#[test]
fn disagreements_are_shrunk_recorded_and_capped() {
    let mut quirky = Toy::new("b");
    quirky.quirk = true;
    let mut oracles = Oracles::new(Toy::new("a"), quirky);
    let g = generate(class("CMP (register)"), &config(), &mut oracles).unwrap();
    let total: usize = g.counts.values().sum();
    assert!(total > g.disagreements.len(), "{total}");
    assert!(g.disagreements.len() <= 3, "one record per encoding");
    let d = &g.disagreements[0];
    assert!(d.id.starts_with("cmp-register-T"), "{}", d.id);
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
    let mut a = Toy::new("a");
    a.raises = Some(Exception::UndefInstr);
    let mut b = Toy::new("b");
    b.raises = Some(Exception::UndefInstr);
    let g = generate(Class::Undefined, &config(), &mut Oracles::new(a, b)).unwrap();
    assert_eq!(g.file.class, "undefined");
    let words = undefined(false).len() + undefined(true).len();
    assert_eq!(g.file.tests.len(), words);
    assert_eq!(g.unexpected, Vec::<String>::new());
    // Oracles that complete the words: no vector, each word listed.
    let completing = generate(Class::Undefined, &config(), &mut agreeing()).unwrap();
    assert_eq!(completing.file.tests.len(), 0);
    assert_eq!(completing.unexpected.len(), words);
    assert_eq!(completing.rejected, completing.unexpected.len());
    assert!(
        completing.unexpected[0].starts_with("T16 "),
        "{}",
        completing.unexpected[0]
    );
}

#[test]
fn every_oracle_failure_surfaces() {
    let mut k = 1;
    loop {
        let mut failing = Toy::new("a");
        failing.fail_at = k;
        let mut quirky = Toy::new("b");
        quirky.quirk = true;
        match generate(
            class("CLREX"),
            &config(),
            &mut Oracles::new(failing, quirky),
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
    let windows = [(0x100, 0x120)];
    let read = |addr, size| Access {
        addr,
        size,
        write: false,
    };
    let block = |addr, range: std::ops::Range<u8>| Block {
        addr,
        data: range.collect(),
    };
    let byte = |addr: u32| u8::try_from(addr - 0x100).unwrap();
    assert_eq!(
        reduce(
            &windows,
            &[read(0x105, 2), read(0x10a, 1), read(0x110, 4)],
            byte
        ),
        Some(vec![block(0x104, 4..12), block(0x110, 16..20)])
    );
    for outside in [read(0x11e, 4), read(0xfe, 2), read(0xFFFF_FFFE, 4)] {
        assert_eq!(
            reduce(&windows, &[outside], byte),
            None,
            "outside the window"
        );
    }
    assert_eq!(reduce(&windows, &[], byte), Some(vec![]));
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
fn raising(a: Exception, b: Exception) -> Oracles {
    let mut first = Toy::new("a");
    first.raises = Some(a);
    let mut second = Toy::new("b");
    second.raises = Some(b);
    Oracles::new(first, second)
}

#[test]
fn a_rule_set_outcome_is_stored_named_and_its_disagreement_recorded_once_per_case() {
    let forced = Exception::Other("forced".into());
    let g = generate(
        class("BKPT"),
        &config(),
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
        &config(),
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
        &config(),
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
    let completing = generate(class("BKPT"), &config(), &mut agreeing()).unwrap();
    assert_eq!(completing.file.tests.len(), 0);
    assert_ne!(completing.unexpected.len(), 0);
}

#[test]
fn a_rule_sets_no_outcome_where_the_oracles_agree_or_neither_gives_it() {
    let agreed = generate(
        class("BKPT"),
        &config(),
        &mut raising(Exception::Bkpt, Exception::Bkpt),
    )
    .unwrap();
    assert_ne!(agreed.file.tests.len(), 0);
    assert!(agreed.file.tests.iter().all(|v| v.ruled.is_none()));
    assert!(agreed.counts.is_empty());
    let neither = generate(
        class("BKPT"),
        &config(),
        &mut raising(Exception::Other("x".into()), Exception::Svc),
    )
    .unwrap();
    assert_eq!(neither.file.tests.len(), 0);
    assert_eq!(neither.disagreements.len(), 1);
    // UDF's rule sets no outcome: a BKPT one oracle gives is a disagreement there.
    let plain = generate(
        class("UDF"),
        &config(),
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

/// tests/vectors/README.md: ±4 KiB around the pc within the code window, the whole data window, and ±4 KiB around R13
/// within the stack window; the instruction's bytes before the memory's.
#[test]
fn the_windows_have_their_reach_and_the_instruction_at_the_pc() {
    let adr = class("ADR");
    let plan = Plan::new(adr, 1, adr.rule(1).unwrap());
    let mut prepared = plan.case(&plan.design().rows[0], 0).unwrap();
    let state = &mut prepared.case.state;
    state.regs[15] = layout::CODE + 0x5002;
    state.regs[13] = layout::STACK + 0x804;
    let windows = windows(state);
    let pc = state.regs[15];
    for (low, high) in [
        (pc - 0x1000, pc + 0x1000),
        (layout::STACK, layout::STACK_TOP),
        (layout::DATA, layout::DATA + layout::DATA_SIZE),
    ] {
        for addr in [low, high - 4] {
            assert!(
                windows.iter().any(|w| w.0 <= addr && addr + 4 <= w.1),
                "{addr:#x}"
            );
        }
    }
    for outside in [layout::DATA - 4, layout::STACK_TOP] {
        assert!(
            windows.iter().all(|w| outside + 4 <= w.0 || w.1 <= outside),
            "{outside:#x}"
        );
    }
    prepared.case.insn = Insn::Wide(0x1234, 0x5678);
    prepared.memory = Memory::Word(0xA1B2_C3D4);
    let touched = touched(
        &prepared,
        &[Access {
            addr: layout::CODE + 0x5000,
            size: 8,
            write: false,
        }],
    );
    let data = vec![0xD4, 0xC3, 0x34, 0x12, 0x78, 0x56, 0xB2, 0xA1];
    let block = Block {
        addr: layout::CODE + 0x5000,
        data,
    };
    assert_eq!(touched, Some(vec![block]));
}

#[test]
fn primask_and_faultmask_take_their_four_pairs() {
    let g = generate(class("CMP (register)"), &config(), &mut agreeing()).unwrap();
    let masks: std::collections::BTreeSet<_> = g
        .file
        .tests
        .iter()
        .map(|v| (v.initial.primask, v.initial.faultmask))
        .collect();
    assert_eq!(masks.len(), 4, "{masks:?}");
}

#[test]
fn every_case_tried_is_a_vector_a_rejected_one_or_a_disagreement() {
    let mut unaligned = Toy::new("a");
    unaligned.read_at = Some(layout::DATA + 0x2002);
    let mut quirky = Toy::new("b");
    quirky.quirk = true;
    let mut oracles = Oracles::new(unaligned, quirky);
    let g = generate(class("LDR (immediate)"), &config(), &mut oracles).unwrap();
    let disagreements: usize = g.counts.values().sum();
    assert!(g.rejected > 0 && disagreements > 0);
    let rows = g.file.tests.len();
    assert_eq!(g.attempts, rows + g.rejected + disagreements);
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
        let g = generate(class(name), &config(), &mut agreeing()).unwrap();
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
        let g = generate(class(name), &config(), &mut oracles).unwrap();
        assert_eq!(g.unexpected, Vec::<String>::new(), "{name}");
        let unaligned = |v: &Vector| !exclusive_address(v).is_multiple_of(4);
        assert!(g.file.tests.iter().any(unaligned), "{name}");
    }
}

/// The windows of a state whose pc is `pc` and R13 `sp`, and whether a word at `addr` is inside one.
fn word_inside(pc: u32, sp: u32, addr: u32) -> bool {
    let class = class("ADR");
    let plan = Plan::new(class, 1, class.rule(1).unwrap());
    let mut state = plan.case(&plan.design().rows[0], 0).unwrap().case.state;
    (state.regs[15], state.regs[13]) = (pc, sp);
    windows(&state)
        .iter()
        .any(|w| w.0 <= addr && addr + 4 <= w.1)
}

/// The reach around the pc ends at the code window's ends: a word below it or after it is outside every window.
#[test]
fn the_reach_around_the_pc_stops_at_the_code_windows_ends() {
    let (first, last) = (layout::CODE + 0x10, layout::CODE + layout::CODE_SIZE - 0x10);
    let sp = layout::STACK + 0x800;
    assert!(word_inside(first, sp, layout::CODE));
    assert!(!word_inside(first, sp, layout::CODE - 4));
    assert!(word_inside(last, sp, layout::CODE + layout::CODE_SIZE - 4));
    assert!(!word_inside(last, sp, layout::CODE + layout::CODE_SIZE));
}

/// The reach around R13 ends at the stack window's ends: a word after it is outside every window, and so is one that
/// crosses from the data window into the stack window.
#[test]
fn the_reach_around_r13_stops_at_the_stack_windows_ends() {
    let pc = layout::CODE + 0x8000;
    let top = layout::STACK_TOP - 0x10;
    assert!(word_inside(pc, top, layout::STACK_TOP - 4));
    assert!(!word_inside(pc, top, layout::STACK_TOP));
    let bottom = layout::STACK + 0x10;
    assert!(word_inside(pc, bottom, layout::STACK));
    assert!(word_inside(pc, bottom, layout::STACK - 4));
    assert!(!word_inside(pc, bottom, layout::STACK - 2));
}

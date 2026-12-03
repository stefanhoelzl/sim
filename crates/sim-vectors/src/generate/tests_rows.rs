//! The tests of the systematic run on toy oracles: a change of one rule changes only its encoding's rows, a row stops
//! at its first known cause, the pairs are shown or named, and the undefined words.

use super::*;
use crate::format::Final;
use crate::rules::{Ruling, rule};
use crate::toy::Toy;

static GO_ON: AtomicBool = AtomicBool::new(false);

fn config() -> Config<'static> {
    Config {
        records: 2,
        stop: &GO_ON,
    }
}

fn class(slug: &str) -> Class {
    Class::find(slug).unwrap()
}

fn agreeing() -> Vec<Box<dyn Oracle>> {
    vec![Toy::new("a", true).boxed(), Toy::new("b", false).boxed()]
}

/// The vectors of `g` by their encoding and name, as their lines.
fn by_name(g: &Generated) -> BTreeMap<(String, String), Vector> {
    g.file
        .tests
        .iter()
        .map(|v| ((v.encoding.clone(), v.name.clone()), v.clone()))
        .collect()
}

/// MVN (register) T2 with Rd 12 UNPREDICTABLE as well: the spike's locality table, on toys. The other encodings'
/// vectors stay byte for byte; of T2's, every design row whose word hasn't Rd 12 stays.
#[test]
fn a_change_of_one_rule_changes_only_its_encodings_rows() {
    let class = class("mvn-register");
    let rules: Vec<Option<Rule>> = (0..2).map(|e| class.rule(e).copied()).collect();
    let mut changed = rules.clone();
    changed[1].as_mut().unwrap().unpredictable = |f| {
        let t2 = rule("MVN (register)", "T2").unwrap();
        (t2.unpredictable)(f) || f.get('d') == 12
    };
    let before = generate_rules(class, &rules, &config(), &mut agreeing()).unwrap();
    let after = generate_rules(class, &changed, &config(), &mut agreeing()).unwrap();
    let (old, new) = (by_name(&before), by_name(&after));
    let d12 = |v: &Vector| v.insn.word() >> 8 & 15 == 12;
    let mut kept = 0;
    for ((encoding, name), v) in &old {
        let stays = encoding != "T2" || !name.contains('+') && !name.starts_with('e') && !d12(v);
        if stays {
            assert_eq!(
                new.get(&(encoding.clone(), name.clone())),
                Some(v),
                "{encoding} {name}"
            );
            kept += 1;
        }
    }
    assert!(old.values().any(|v| v.encoding == "T2" && d12(v)));
    assert!(!new.values().any(|v| v.encoding == "T2" && d12(v)));
    let total = old.len();
    assert!(kept > total / 2, "{kept} of {total}");
}

#[test]
fn the_same_rules_give_the_same_vectors() {
    let a = generate(class("udiv"), &config(), &mut agreeing()).unwrap();
    let b = generate(class("udiv"), &config(), &mut agreeing()).unwrap();
    assert_eq!(a.file, b.file);
    assert_ne!(a.file.tests.len(), 0);
}

/// A vector's name is its row's: the design row's number, a replacement's pair, a triple's, the others'.
#[test]
fn a_vectors_name_is_its_rows() {
    let g = generate(
        class("mov-movs-register-shifted-register"),
        &config(),
        &mut agreeing(),
    )
    .unwrap();
    let names: Vec<&str> = g.file.tests.iter().map(|v| v.name.as_str()).collect();
    assert!(names.contains(&"000"), "{names:?}");
    assert!(names.iter().any(|n| n.starts_with('e')));
    assert!(names.contains(&"it-run-last"));
    assert!(names.contains(&"it-skip-inner"));
    let unique: std::collections::BTreeSet<(&str, &str)> = g
        .file
        .tests
        .iter()
        .map(|v| (v.encoding.as_str(), v.name.as_str()))
        .collect();
    assert_eq!(unique.len(), g.file.tests.len());
}

/// Toys that disagree on every case: a row tries once and stops, its disagreements recorded twice per encoding.
#[test]
fn a_row_stops_at_its_first_disagreement() {
    let mut b = Toy::new("b", false);
    b.r0 = Some(0xDEAD);
    let g = generate(
        class("clz"),
        &config(),
        &mut [Toy::new("a", true).boxed(), b.boxed()],
    )
    .unwrap();
    assert_eq!(g.file.tests.len(), 0);
    // A rejected case (a random register in the data window outside the memory windows) tries again.
    assert!(g.rejected > 0);
    assert_eq!(g.attempts, g.rows + g.again + g.rejected);
    assert_eq!(g.counts.values().sum::<usize>(), g.attempts - g.rejected);
    assert_eq!(g.disagreements.len(), 2);
    assert_eq!(g.disagreements[0].id, "clz-T1-1");
    assert_eq!(g.disagreements[1].id, "clz-T1-2");
    assert_ne!(g.left.len(), 0);
    // Each lost pair's row stopped at its first disagreement (after a rejected case, at most).
    assert!(
        g.left.iter().all(|l| l.contains(": 1 oracles disagree")),
        "{:?}",
        g.left
    );
}

/// Toys that read outside the windows: a row tries 8 times, then is left with its reason.
#[test]
fn a_row_dropped_for_another_reason_tries_again() {
    let mut a = Toy::new("a", true);
    a.read_at = Some(0x2000_0000);
    let g = generate(
        class("cps"),
        &config(),
        &mut [a.boxed(), Toy::new("b", false).boxed()],
    )
    .unwrap();
    assert_eq!(g.file.tests.len(), 0);
    assert_eq!(g.attempts, (g.rows + g.again) * ATTEMPTS as usize);
    assert!(g.again > 0);
    assert_ne!(g.left.len(), 0);
    // Every case of a lost pair's row dropped: its 8 attempts counted.
    assert!(
        g.left
            .iter()
            .all(|l| l.ends_with(": 8 outside the windows")),
        "{:?}",
        g.left
    );
}

/// An outcome other than the one a ruling sets stops a row too.
#[test]
fn a_row_stops_at_an_unexpected_outcome() {
    let g = generate(class("strt"), &config(), &mut agreeing()).unwrap();
    assert_ne!(g.unexpected.len(), 0);
    assert!(g.attempts < g.rows * ATTEMPTS as usize);
}

/// Toys that disagree on some cases: every pair is shown by a vector or left with a reason, counted.
#[test]
fn the_pairs_are_shown_or_left() {
    let mut quirky = Toy::new("b", false);
    quirky.quirk = true;
    let g = generate(
        class("udiv"),
        &config(),
        &mut [Toy::new("a", true).boxed(), quirky.boxed()],
    )
    .unwrap();
    assert!(g.pairs.shown < g.pairs.of, "{:?}", g.pairs);
    assert!(g.pairs.left > 0);
    assert_eq!(g.pairs.shown + g.pairs.left, g.pairs.of, "{:?}", g.pairs);
    assert!(g.file.tests.iter().any(|v| v.name.starts_with("again")));
    let agreeing = generate(class("udiv"), &config(), &mut agreeing()).unwrap();
    assert_eq!(
        agreeing.pairs.shown + agreeing.pairs.left,
        agreeing.pairs.of
    );
    assert!(agreeing.pairs.shown >= g.pairs.shown);
    // The pairs left: a `left` line each, and the `never` lines' counts.
    let never: usize = g
        .never
        .iter()
        .flat_map(|l| l.split(", "))
        .filter_map(|part| part.split_once(" pairs: "))
        .map(|(n, _)| n.rsplit(' ').next().unwrap().parse::<usize>().unwrap())
        .sum();
    assert!(never > 0);
    assert_eq!(never + g.left.len(), g.pairs.left, "{:?}", g.never);
}

/// The triples of an operation: those claimed, shown by the vectors' rows, and left, counted per class.
#[test]
fn the_triples_are_counted() {
    let class = class("mov-movs-register-shifted-register");
    let g = generate(class, &config(), &mut agreeing()).unwrap();
    let wanted: usize = (0..class.encodings().len())
        .map(|e| Plan::new(class, e, class.rule(e).unwrap()).wanted().len())
        .sum();
    assert_eq!(g.triples.of, wanted);
    assert!(g.triples.shown > 0);
    assert_eq!(g.triples.shown + g.triples.left, g.triples.of);
    let mut b = Toy::new("b", false);
    b.r0 = Some(0xDEAD);
    let lost = generate(
        class,
        &config(),
        &mut [Toy::new("a", true).boxed(), b.boxed()],
    )
    .unwrap();
    assert_eq!((lost.triples.shown, lost.triples.left), (0, wanted));
}

/// 64 words of each width, one in eight last in an IT block of AL, the others outside one.
#[test]
fn the_undefined_words_stand_outside_it_blocks_or_under_al() {
    let raise = |name| {
        let mut t = Toy::new(name, name == "a");
        t.raises = Some(Exception::UndefInstr);
        t.boxed()
    };
    let g = generate(Class::Undefined, &config(), &mut [raise("a"), raise("b")]).unwrap();
    assert_eq!((g.file.tests.len(), g.rows, g.attempts), (128, 128, 128));
    let al = g.file.tests.iter().filter(|v| undefined_state(v)).count();
    assert_eq!(al, 16);
    let pcs: BTreeSet<u32> = g.file.tests.iter().map(|v| v.initial.regs[15]).collect();
    let basepri: BTreeSet<u32> = g.file.tests.iter().map(|v| v.initial.basepri).collect();
    assert!(
        pcs.len() > 120 && pcs.last().unwrap() - pcs.first().unwrap() > 0x1_0000,
        "{pcs:x?}"
    );
    assert!(basepri.len() > 8, "{basepri:?}");
    assert_eq!(g.file.tests[0].name, "00");
}

/// A ruling of every word: an UNDEFINED the first toy raises and the second doesn't.
const ALWAYS: Ruling = Ruling {
    exception: &Exception::UndefInstr,
    reason: "every word",
    when: |_, _| true,
};

/// A failure of an oracle surfaces from an undefined word's run and from the shrinking of a ruled vector's case.
#[test]
fn an_oracle_failure_surfaces_from_the_undefined_words_and_the_records() {
    for at in 1..=3 {
        let mut a = Toy::new("a", true);
        a.raises = Some(Exception::UndefInstr);
        a.fail_at = at;
        let mut b = Toy::new("b", false);
        b.raises = Some(Exception::UndefInstr);
        let err = generate(Class::Undefined, &config(), &mut [a.boxed(), b.boxed()]).unwrap_err();
        assert_eq!(err, OracleError::Engine("injected".into()), "{at}");
    }
    let class = class("udiv");
    let mut ruled = *class.rule(0).unwrap();
    ruled.rulings = &[ALWAYS];
    let mut a = Toy::new("a", true);
    a.raises = Some(Exception::UndefInstr);
    let g = generate_rules(
        class,
        &[Some(ruled)],
        &config(),
        &mut [a.boxed(), Toy::new("b", false).boxed()],
    )
    .unwrap();
    assert!(g.file.tests[0].ruled.is_some());
    assert_eq!(g.disagreements.len(), 2);
    for at in 2..=6 {
        let mut a = Toy::new("a", true);
        a.raises = Some(Exception::UndefInstr);
        let mut b = Toy::new("b", false);
        b.fail_at = at;
        let err = generate_rules(
            class,
            &[Some(ruled)],
            &config(),
            &mut [a.boxed(), b.boxed()],
        )
        .unwrap_err();
        assert_eq!(err, OracleError::Engine("injected".into()), "{at}");
    }
}

/// A toy that completes every instruction with bits 1:0 of SP set.
struct OddSp;

impl Oracle for OddSp {
    fn name(&self) -> &'static str {
        "b"
    }

    fn step(&mut self, initial: &State, insn: Insn) -> Result<Outcome, OracleError> {
        let mut regs = initial.regs;
        regs[13] |= 1;
        regs[15] += insn.size();
        Ok(Outcome::Final(Box::new(Final {
            regs,
            xpsr: initial.xpsr,
            msp: initial.msp,
            psp: initial.psp,
            primask: initial.primask,
            faultmask: initial.faultmask,
            basepri: initial.basepri,
            control: initial.control,
            writes: Vec::new(),
        })))
    }
}

/// A case after which an oracle leaves SP not a multiple of 4 is dropped: no vector, and the pairs left say why.
#[test]
fn a_case_that_leaves_sp_unaligned_is_dropped() {
    let g = generate(
        class("cps"),
        &config(),
        &mut [Toy::new("a", true).boxed(), Box::new(OddSp)],
    )
    .unwrap();
    assert_eq!(g.file.tests.len(), 0);
    assert_ne!(g.left.len(), 0);
    assert!(
        g.left.iter().all(|l| l.contains("SP not a multiple of 4")),
        "{:?}",
        g.left
    );
}

/// An encoding without a word names its triples with the pairs, as no word holds both values.
#[test]
fn the_triples_no_word_shows_are_named() {
    let class = class("cmp-register");
    let mut rules: Vec<Option<Rule>> = (0..3).map(|e| class.rule(e).copied()).collect();
    rules[2] = rules[2].map(|r| r.u(|_| true));
    let g = generate_rules(class, &rules, &config(), &mut agreeing()).unwrap();
    let t3 = g.never.iter().find(|l| l.starts_with("T3: ")).unwrap();
    assert!(t3.contains(" triples: no word holds both values"), "{t3}");
    assert!(t3.contains(" pairs: no word the rules let stand"), "{t3}");
}

/// Checks an undefined word's vector: its width, R13, pc, stack pointers, T, and BASEPRI, and ITSTATE AL, last, for
/// every eighth; whether it is in an IT block.
fn undefined_state(v: &Vector) -> bool {
    let s = &v.initial;
    let it = (s.xpsr >> 25 & 3) | (s.xpsr >> 10 & 0x3F) << 2;
    assert!(it == 0 || it == 0xE8, "{}: {it:#x}", v.name);
    let index = usize::from_str_radix(&v.name, 16).unwrap();
    assert_eq!(it == 0xE8, index % 8 == 7, "{}", v.name);
    assert_eq!(v.insn.size() == 4, v.encoding == "T32");
    assert!(s.sp_is_selected(), "{}", v.name);
    assert_eq!((s.xpsr >> 24 & 1, s.basepri & !0xF0), (1, 0), "{}", v.name);
    let code = layout::CODE + 0x2000..layout::CODE + 0x1_E000;
    let pc = s.regs[15];
    assert!(
        pc.is_multiple_of(2) && code.contains(&pc),
        "{}: {pc:#x}",
        v.name
    );
    let stack = layout::STACK + 0x600..layout::STACK + 0xA00;
    for sp in [s.msp, s.psp] {
        assert!(
            sp.is_multiple_of(4) && stack.contains(&sp),
            "{}: {sp:#x}",
            v.name
        );
    }
    it == 0xE8
}

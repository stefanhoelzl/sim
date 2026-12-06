//! The merge on toy oracles: each reason in its order, the masks, the rulings, the counts of pairs and triples, and
//! the errors of inputs or results that aren't the plan's.

use std::sync::atomic::AtomicBool;

use super::*;
use crate::format::{Final, Insn};
use crate::inputs::inputs_rules;
use crate::oracle::{Oracle, OracleError, layout};
use crate::plan::values::PCS;
use crate::record::record;
use crate::rules::{Function, NEVER, NO_SP_PC, Ruling, Sets};
use crate::toy::Toy;

mod ruled;

static GO_ON: AtomicBool = AtomicBool::new(false);

fn class(slug: &str) -> Class {
    Class::find(slug).unwrap()
}

/// The inputs of `class` with `rules`, their results on `oracles`, and what `expect` gives.
pub(super) fn merged(
    class: Class,
    rules: &[Option<Rule>],
    oracles: Vec<Box<dyn Oracle>>,
) -> (InputFile, Expectation) {
    let inputs = inputs_rules(class, rules);
    let results: Vec<ResultFile> = oracles
        .into_iter()
        .map(|mut o| record(&inputs, o.as_mut(), &GO_ON).unwrap())
        .collect();
    let e = expect_rules(class, rules, &inputs, &results).unwrap();
    (inputs, e)
}

/// [`merged`] with the class's own rules, on toys `a` and `b`.
fn run(slug: &str, a: Toy, b: Toy) -> (InputFile, Expectation) {
    let class = class(slug);
    merged(class, &rules_of(class), vec![Box::new(a), Box::new(b)])
}

/// Toys that raise `a` and `b` for every instruction.
fn raising(a: Option<Exception>, b: Option<Exception>) -> (Toy, Toy) {
    let mut first = Toy::new("a");
    first.raises = a;
    let mut second = Toy::new("b");
    second.raises = b;
    (first, second)
}

/// The cases with an expected outcome: each input with it.
pub(super) fn vectors((inputs, e): &(InputFile, Expectation)) -> Vec<(&Input, &ExpectedOutcome)> {
    let lines = inputs.inputs.iter().zip(&e.expected.lines);
    lines
        .filter_map(|(i, l)| match &l.expected {
            Expected::Outcome(o) => Some((i, o)),
            Expected::Skipped(_) => None,
        })
        .collect()
}

/// The reasons of the lines without an outcome, counted.
fn skipped(e: &Expectation) -> BTreeMap<Reason, usize> {
    e.totals().1
}

#[test]
fn agreeing_oracles_give_every_case_its_outcome_and_the_same_files_twice() {
    let first = run("cmp-register", Toy::new("a"), Toy::new("b"));
    let (inputs, e) = &first;
    assert_eq!(e.expected.oracles, ["a", "b"]);
    assert_eq!(e.totals(), (inputs.inputs.len(), BTreeMap::new()));
    assert_eq!((e.disagreements.lines.len(), e.counts.len()), (0, 0));
    let (again_inputs, again) = run("cmp-register", Toy::new("a"), Toy::new("b"));
    assert_eq!(&again_inputs, inputs);
    assert_eq!(
        again.expected.to_text(inputs).unwrap(),
        e.expected.to_text(inputs).unwrap()
    );
    assert_eq!(
        again.disagreements.to_text(inputs).unwrap(),
        e.disagreements.to_text(inputs).unwrap()
    );
}

/// An access outside the case's regions is `platform`, before anything else.
#[test]
fn an_access_outside_the_regions_is_platform() {
    let mut far = Toy::new("a");
    far.read_at = Some(layout::STACK_TOP);
    let mut quirky = Toy::new("b");
    quirky.r0 = Some(0xDEAD);
    let (inputs, e) = run("cps", far, quirky);
    assert_eq!(
        skipped(&e),
        BTreeMap::from([(Reason::Platform, inputs.inputs.len())])
    );
    assert_eq!(e.disagreements.lines, []);
}

/// A word of an access that crosses from the data window into the stack window is outside both regions.
#[test]
fn an_access_across_two_regions_is_outside_them() {
    let pc = layout::CODE + 0x8000;
    let word = |addr| Access {
        addr,
        size: 4,
        write: false,
    };
    assert!(inside(pc, &[word(layout::STACK - 4), word(layout::STACK)]));
    assert!(!inside(pc, &[word(layout::STACK - 2)]));
    assert!(!inside(pc, &[word(layout::STACK_TOP)]));
    assert!(inside(pc, &[word(pc - 0x1000), word(pc + 0x101C)]));
    assert!(!inside(pc, &[word(pc + 0x1020)]));
    assert!(inside(pc, &[]));
}

/// A load of the pc from an address that isn't a multiple of 4 is `unpredictable` [DDI0553 rB.z §C2.4.78 p.670]; the
/// other loads from it are vectors.
#[test]
fn a_load_of_the_pc_from_an_unaligned_address_is_unpredictable() {
    let mut a = Toy::new("a");
    a.read_at = Some(layout::DATA + 0x2002);
    let mut b = Toy::new("b");
    b.r0 = Some(0xDEAD);
    let (inputs, e) = run("ldr-immediate", a, b);
    let lines = inputs.inputs.iter().zip(&e.expected.lines);
    let mut seen = 0;
    for (i, line) in lines {
        let rule = crate::rules::rule("LDR (immediate)", &i.encoding).unwrap();
        let writes_pc = (rule.writes_pc)(rule.fields_of(i.insn.word()));
        let unpredictable = line.expected == Expected::Skipped(Reason::Unpredictable);
        assert_eq!(writes_pc, unpredictable, "{}", i.id());
        seen += usize::from(unpredictable);
    }
    assert_ne!(seen, 0);
    for (access, unaligned) in [((0x101, 4), true), ((0x102, 2), false), ((0x100, 4), false)] {
        let a = Access {
            addr: access.0,
            size: access.1,
            write: false,
        };
        assert_eq!(unaligned_word(&[a]), unaligned, "{a:?}");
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

/// An oracle that leaves SP not a multiple of 4 makes the case `unpredictable` [DDI0553 rB.z §C1.4.4 p.469 RDSDB],
/// before a ruling, and the pairs left say why.
#[test]
fn a_case_that_leaves_sp_unaligned_is_unpredictable() {
    let class = class("cps");
    let (inputs, e) = merged(
        class,
        &rules_of(class),
        vec![Box::new(Toy::new("a")), Box::new(OddSp)],
    );
    assert_eq!(
        skipped(&e),
        BTreeMap::from([(Reason::Unpredictable, inputs.inputs.len())])
    );
    assert_ne!(e.left.len(), 0);
    assert!(
        e.left.iter().all(|l| l.ends_with(": 1 unpredictable")),
        "{:?}",
        e.left
    );
}

/// A bus, memory-management, or secure fault both oracles give is `platform`; an UNDEFINSTR both give is the
/// outcome.
#[test]
fn a_platform_fault_both_oracles_agree_on_is_platform() {
    for kind in [
        Exception::BusFault,
        Exception::MemManage,
        Exception::SecureFault,
    ] {
        let (a, b) = raising(Some(kind.clone()), Some(kind));
        let (inputs, e) = run("cps", a, b);
        assert_eq!(
            skipped(&e),
            BTreeMap::from([(Reason::Platform, inputs.inputs.len())])
        );
    }
    let (a, b) = raising(Some(Exception::UndefInstr), Some(Exception::UndefInstr));
    let both = run("cps", a, b);
    assert_eq!(vectors(&both).len(), both.0.inputs.len());
}

/// The masks: a case both complete has the outcome with its own where both agree on it, those masks in its line; else
/// the one with 0; a case that faults has 0.
#[test]
fn the_masked_outcome_is_expected_where_both_agree_on_it() {
    let both = run("cmp-register", Toy::new("a"), Toy::new("b"));
    let masks: BTreeSet<(u32, u32)> = vectors(&both).iter().map(|(_, o)| o.masks).collect();
    assert_eq!(masks.len(), 4, "{masks:?}");
    for (input, o) in vectors(&both) {
        assert_eq!(o.masks, input.masks());
        let Outcome::Final(end) = &o.outcome else {
            panic!("a completion")
        };
        assert_eq!((end.primask, end.faultmask), input.masks());
    }
    let (a, b) = raising(Some(Exception::UndefInstr), Some(Exception::UndefInstr));
    let faults = run("cmp-register", a, b);
    assert!(vectors(&faults).iter().all(|(_, o)| o.masks == (0, 0)));
    // Oracles that agree with both masks 0 but not with the case's own: the outcome with 0.
    let (inputs, _) = &both;
    let results: Vec<ResultFile> = ["a", "b"]
        .into_iter()
        .map(|name| record(inputs, &mut Toy::new(name), &GO_ON).unwrap())
        .collect();
    let mut differing = results.clone();
    for r in &mut differing[1].results {
        r.masked = r.masked.take().map(|_| Outcome::Exception(Exception::Svc));
    }
    let class = class("cmp-register");
    let e = expect(class, inputs, &differing).unwrap();
    let pair = (inputs.clone(), e);
    let all = vectors(&pair);
    assert_eq!(all.len(), inputs.inputs.len());
    assert!(all.iter().all(|(_, o)| o.masks == (0, 0)));
    assert_eq!(pair.1.disagreements.lines, []);
}

/// Toys that disagree on every case: each is `disagree`, a line of the disagreements with each oracle's outcome, counted
/// by encoding; the pairs they lose are left with the reason.
#[test]
fn oracles_that_disagree_give_disagreements() {
    let mut b = Toy::new("b");
    b.r0 = Some(0xDEAD);
    let (inputs, e) = run("clz", Toy::new("a"), b);
    let n = inputs.inputs.len();
    assert_eq!(skipped(&e), BTreeMap::from([(Reason::Disagree, n)]));
    assert_eq!(e.counts, BTreeMap::from([("T1".to_owned(), n)]));
    assert_eq!(e.disagreements.lines.len(), n);
    let (id, outcomes) = &e.disagreements.lines[0];
    assert_eq!(id, &inputs.inputs[0].id());
    assert_eq!(outcomes.keys().collect::<Vec<_>>(), ["a", "b"]);
    assert_ne!(e.left.len(), 0);
    assert!(
        e.left.iter().all(|l| l.contains(": 1 disagree")),
        "{:?}",
        e.left
    );
}

/// An outcome both agree on that isn't DDI0553's is `unexpected` and listed.
#[test]
fn an_agreed_outcome_other_than_ddi0553s_is_unexpected() {
    let (a, b) = raising(Some(Exception::Svc), Some(Exception::Svc));
    let (inputs, e) = run("bkpt", a, b);
    assert_eq!(
        skipped(&e),
        BTreeMap::from([(Reason::Unexpected, inputs.inputs.len())])
    );
    assert_eq!(e.unexpected.len(), inputs.inputs.len());
    assert!(
        e.unexpected[0].starts_with("T1 be")
            && e.unexpected[0].ends_with("Svc), not Exception(Bkpt)"),
        "{}",
        e.unexpected[0]
    );
    let completing = run("bkpt", Toy::new("a"), Toy::new("b"));
    assert_eq!(vectors(&completing).len(), 0);
}

/// The undefined words must raise UNDEFINSTR, or NOCP in the coprocessor space: oracles that complete them give
/// `unexpected`, each word listed; oracles that raise it give every word its outcome.
#[test]
fn an_undefined_word_whose_outcome_isnt_its_own_is_unexpected() {
    let (a, b) = raising(Some(Exception::UndefInstr), Some(Exception::UndefInstr));
    let raised = run("undefined", a, b);
    let words = undefined_words();
    let nocp = |i: &Input| undefined_outcome(i.insn) == Exception::NoCp;
    let nocps = raised.0.inputs.iter().filter(|i| nocp(i)).count();
    assert_eq!(vectors(&raised).len(), words - nocps);
    assert_eq!(raised.1.unexpected.len(), nocps);
    let (inputs, completing) = run("undefined", Toy::new("a"), Toy::new("b"));
    assert_eq!(completing.unexpected.len(), words);
    assert_eq!(
        skipped(&completing),
        BTreeMap::from([(Reason::Unexpected, words)])
    );
    assert!(completing.unexpected[0].starts_with("T16 "));
    assert_eq!(inputs.inputs.len(), words);
    let pcs: BTreeSet<u32> = inputs.inputs.iter().map(|i| i.state.regs[15]).collect();
    assert_eq!(pcs, PCS.into());
}

/// The number of undefined words of both widths.
fn undefined_words() -> usize {
    crate::cases::undefined(false).len() + crate::cases::undefined(true).len()
}

/// Toys that disagree on some cases: every pair is shown by an expected outcome or left with a reason, counted.
#[test]
fn the_pairs_are_shown_or_left() {
    let mut quirky = Toy::new("b");
    quirky.quirk = true;
    let (_, e) = run("udiv", Toy::new("a"), quirky);
    assert!(e.pairs.shown < e.pairs.of, "{:?}", e.pairs);
    assert_eq!(e.pairs.shown + e.pairs.left, e.pairs.of, "{:?}", e.pairs);
    let (_, agreeing) = run("udiv", Toy::new("a"), Toy::new("b"));
    assert_eq!(
        agreeing.pairs.shown + agreeing.pairs.left,
        agreeing.pairs.of
    );
    assert!(agreeing.pairs.shown > e.pairs.shown);
    let never: usize = e
        .never
        .iter()
        .flat_map(|l| l.split(", "))
        .filter_map(|part| part.split_once(" pairs: "))
        .map(|(n, _)| n.rsplit(' ').next().unwrap().parse::<usize>().unwrap())
        .sum();
    assert!(never > 0);
    assert_eq!(never + e.left.len(), e.pairs.left, "{:?}", e.never);
}

/// Only the design's rows count for the pairs: where the oracles disagree on every design row and agree on the
/// triples' and the other rows, no pair is shown and every pair left has the design rows' reason.
#[test]
fn only_the_design_rows_show_pairs() {
    let class = class("mov-movs-register-shifted-register");
    let inputs = inputs_rules(class, &rules_of(class));
    let mut design = BTreeSet::new();
    for (e, rule) in rules_of(class).iter().enumerate() {
        let plan = Plan::new(class, e, rule.as_ref().unwrap());
        let rows = Rows::of(&plan);
        let encoding = plan.rule().encoding;
        design.extend(
            rows.design
                .rows
                .iter()
                .map(|r| format!("{encoding} {}", r.name)),
        );
        assert!(!rows.triples.rows.is_empty() || !rows.others.is_empty());
    }
    let mut results: Vec<ResultFile> = ["a", "b"]
        .into_iter()
        .map(|name| record(&inputs, &mut Toy::new(name), &GO_ON).unwrap())
        .collect();
    for r in &mut results[1].results {
        if design.contains(&r.id) {
            r.plain = Outcome::Exception(Exception::Svc);
        }
    }
    let e = expect(class, &inputs, &results).unwrap();
    assert_eq!(e.pairs.shown, 0, "{:?}", e.pairs);
    assert_ne!(e.left.len(), 0);
    assert!(
        e.left.iter().all(|l| l.ends_with(": 1 disagree")),
        "{:?}",
        e.left
    );
    assert_ne!(e.totals().0, 0, "the other rows have their outcome");
}

mod the_triples_are_counted {
    use super::check_triples;

    sim_test_support::test_each!(check_triples; [t1 = 0, t2 = 1]; [agreeing = true, disagreeing = false]);
}

/// The triples of an operation: those claimed, shown by the rows with an outcome, and left, counted, of one encoding.
fn check_triples(e: usize, agree: bool) {
    let class = class("mov-movs-register-shifted-register");
    let rules: Vec<Option<Rule>> = (0..2)
        .map(|k| {
            let rule = *class.rule(k).unwrap();
            Some(if k == e {
                rule
            } else {
                rule.functions(&[("d", NEVER)])
            })
        })
        .collect();
    let wanted: usize = (0..2)
        .map(|k| {
            Plan::new(class, k, rules[k].as_ref().unwrap())
                .wanted()
                .len()
        })
        .sum();
    let mut second = Toy::new("b");
    second.r0 = (!agree).then_some(0xDEAD);
    let (_, g) = merged(
        class,
        &rules,
        vec![Box::new(Toy::new("a")), Box::new(second)],
    );
    assert_eq!(g.triples.of, wanted);
    assert_eq!(g.triples.shown + g.triples.left, g.triples.of);
    assert_eq!(g.triples.shown > 0, agree);
}

/// An encoding without a word names its pairs, as no word the rules let stand; a field of no class is no column, so it
/// claims no triple of an operation.
#[test]
fn the_pairs_no_word_shows_are_named() {
    let class = class("cmp-register");
    let mut rules = rules_of(class);
    rules[2] = rules[2].map(|r| r.functions(&[("n", NEVER)]));
    let (_, g) = merged(
        class,
        &rules,
        vec![Box::new(Toy::new("a")), Box::new(Toy::new("b"))],
    );
    let t3 = g.never.iter().find(|l| l.starts_with("T3: ")).unwrap();
    assert!(!t3.contains(" triples: "), "{t3}");
    assert!(t3.contains(" pairs: no word the rules let stand"), "{t3}");
}

/// CMP (register) T3 with Rn SP alone: no word holds the triples' values, and they are named.
#[test]
fn the_triples_no_word_shows_are_named() {
    const SP: Function = Function::forbid(|_, n| n != 13);
    let class = class("cmp-register");
    let mut rules = rules_of(class);
    rules[2] = rules[2].map(|r| r.functions(&[("n", SP), ("m", NO_SP_PC)]));
    let (_, g) = merged(
        class,
        &rules,
        vec![Box::new(Toy::new("a")), Box::new(Toy::new("b"))],
    );
    let t3 = g.never.iter().find(|l| l.starts_with("T3: ")).unwrap();
    assert!(t3.contains(" triples: no word holds both values"), "{t3}");
}

/// MVN (register) T2 with Rd 12 UNPREDICTABLE as well: the other encoding's expected lines stay byte for byte.
#[test]
fn a_change_of_one_rule_changes_only_its_encodings_lines() {
    const D12: Function = Function::forbid(|_, d| matches!(d, 12 | 13 | 15));
    let class = class("mvn-register");
    let rules = rules_of(class);
    let mut changed = rules.clone();
    changed[1] = changed[1].map(|r| r.functions(&[("d", D12), ("m", NO_SP_PC)]));
    let toys =
        || -> Vec<Box<dyn Oracle>> { vec![Box::new(Toy::new("a")), Box::new(Toy::new("b"))] };
    let (before_inputs, before) = merged(class, &rules, toys());
    let (after_inputs, after) = merged(class, &changed, toys());
    let t1 = |(inputs, e): (&InputFile, &Expectation)| -> Vec<String> {
        let text = e.expected.to_text(inputs).unwrap();
        text.lines()
            .filter(|l| l.starts_with("T1 "))
            .map(String::from)
            .collect()
    };
    let old = t1((&before_inputs, &before));
    assert_ne!(old.len(), 0);
    assert_eq!(old, t1((&after_inputs, &after)));
    let d12 = |i: &&Input| i.encoding == "T2" && i.insn.word() >> 8 & 15 == 12;
    assert!(before_inputs.inputs.iter().any(|i| d12(&i)));
    assert!(!after_inputs.inputs.iter().any(|i| d12(&i)));
}

/// Inputs that aren't the plan's rows, or results that aren't those of the inputs, are errors.
#[test]
fn inputs_or_results_that_dont_match_are_errors() {
    let class = class("clrex");
    let (inputs, _) = run("clrex", Toy::new("a"), Toy::new("b"));
    let results = vec![record(&inputs, &mut Toy::new("a"), &GO_ON).unwrap()];
    assert!(expect(class, &inputs, &results).is_ok());
    let mut renamed = inputs.clone();
    renamed.inputs[1].row = "x".into();
    let mut stale = results.clone();
    stale[0].results[1].id = renamed.inputs[1].id();
    let e = expect(class, &renamed, &stale).unwrap_err();
    assert!(e.contains(": not the plan's row "), "{e}");
    let e = expect(class, &renamed, &results).unwrap_err();
    assert!(
        e.starts_with("the results of a aren't those of the inputs of CLREX"),
        "{e}"
    );
    let mut short = inputs.clone();
    short.inputs.pop();
    let mut fewer = results.clone();
    fewer[0].results.pop();
    let e = expect(class, &short, &fewer).unwrap_err();
    assert!(e.starts_with("no input of the plan's row "), "{e}");
    let mut long = inputs.clone();
    long.inputs.push(inputs.inputs[0].clone());
    let mut more = results.clone();
    more[0].results.push(results[0].results[0].clone());
    let e = expect(class, &long, &more).unwrap_err();
    assert!(e.ends_with(": no row of the plan"), "{e}");
    let mut other = results;
    other[0].class = "ADR".into();
    assert!(expect(class, &inputs, &other).is_err());
}

/// A ruling of every word: an UNDEFINED the first toy raises and the second doesn't.
const ALWAYS: Ruling = Ruling {
    sets: Sets::Raises(&Exception::UndefInstr),
    reason: "every word",
    when: |_, _| true,
};

/// A ruled case is an outcome with its rule and the others' outcomes, and a disagreement, counted.
#[test]
fn a_ruled_case_is_an_outcome_and_a_disagreement() {
    let class = class("udiv");
    let mut ruled = *class.rule(0).unwrap();
    ruled.rulings = &[ALWAYS];
    let mut a = Toy::new("a");
    a.raises = Some(Exception::UndefInstr);
    let pair = merged(
        class,
        &[Some(ruled)],
        vec![Box::new(a), Box::new(Toy::new("b"))],
    );
    let all = vectors(&pair);
    assert_eq!(all.len(), pair.0.inputs.len());
    let r = all[0].1.ruled.as_ref().unwrap();
    assert_eq!(r.rule, "UDIV T1: every word");
    assert_eq!(r.others.keys().collect::<Vec<_>>(), ["b"]);
    assert_eq!(pair.1.disagreements.lines.len(), all.len());
    assert_eq!(
        pair.1.counts,
        BTreeMap::from([("T1".to_owned(), all.len())])
    );
}

/// An expectation's totals: its lines with an outcome, and each reason's.
#[test]
fn the_totals_count_the_outcomes_and_each_reason() {
    let mut quirky = Toy::new("b");
    quirky.quirk = true;
    let (inputs, e) = run("udiv", Toy::new("a"), quirky);
    let (outcomes, reasons) = e.totals();
    assert_eq!(
        outcomes + reasons.values().sum::<usize>(),
        inputs.inputs.len()
    );
    assert!(reasons[&Reason::Disagree] > 0 && outcomes > 0);
}

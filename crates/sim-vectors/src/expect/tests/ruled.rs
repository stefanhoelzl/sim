//! The tests of the cases whose outcome a ruling sets ([`crate::rules::Ruling`]): where it holds, and where not.

use super::*;
use crate::cases::condition_passed;

/// A case with an expected outcome, as the tests read it.
struct Vector {
    name: String,
    encoding: String,
    insn: Insn,
    initial: State,
    outcome: Outcome,
    ruled: Option<Ruled>,
}

/// What toys `a` and `b` give, each raising an exception for every instruction or completing it.
fn ran(name: &str, raise: [Option<Exception>; 2]) -> (InputFile, Expectation) {
    run_some(name, |_| true, raise)
}

/// [`ran`] of the encodings `some` takes; the others have no word.
fn run_some(
    name: &str,
    some: impl Fn(&str) -> bool,
    raise: [Option<Exception>; 2],
) -> (InputFile, Expectation) {
    let [a, b] = raise;
    let (first, second) = raising(a, b);
    let class = Class::all().into_iter().find(|c| c.name() == name).unwrap();
    let encodings = class.encodings().into_iter().enumerate();
    let rules: Vec<Option<Rule>> = encodings
        .map(|(e, encoding)| {
            let rule = *class.rule(e).unwrap();
            Some(if some(encoding) {
                rule
            } else {
                rule.functions(&[("t", NEVER)])
            })
        })
        .collect();
    merged(class, &rules, vec![Box::new(first), Box::new(second)])
}

/// The cases with an outcome of `g`.
fn tests(g: &(InputFile, Expectation)) -> Vec<Vector> {
    vectors(g)
        .into_iter()
        .map(|(i, o)| Vector {
            name: i.row.clone(),
            encoding: i.encoding.clone(),
            insn: i.insn,
            initial: i.state.with_masks(o.masks),
            outcome: o.outcome.clone(),
            ruled: o.ruled.clone(),
        })
        .collect()
}

/// The word's base register: 4 bits.
fn base(v: &Vector) -> u32 {
    v.insn.word() >> 16 & 15
}

/// Whether the base isn't a multiple of `size`: the address isn't either, each offset is a multiple.
fn unaligned(v: &Vector, size: u32) -> bool {
    !v.initial.regs[base(v) as usize].is_multiple_of(size)
}

fn passed(v: &Vector) -> bool {
    condition_passed(v.initial.xpsr)
}

/// The values of `of` in the cases with an outcome of `g`.
fn seen<T: Ord>(g: &(InputFile, Expectation), of: impl Fn(&Vector) -> T) -> BTreeSet<T> {
    tests(g).iter().map(of).collect()
}

/// The tests of a store of each form: P, U, W, a 12-bit offset, a register, and unprivileged ones; each wide encoding
/// beside a narrow one, where there is one, whose base is no pc.
mod a_store_with_a_pc_base {
    use super::{check_completed, check_ruled};

    sim_test_support::test_each!(check_ruled; [
        str_immediate_t3_is_ruled = ("STR (immediate)", ["T1", "T3"]),
        str_immediate_t4_is_ruled = ("STR (immediate)", ["T2", "T4"]),
        strb_register_is_ruled = ("STRB (register)", ["T1", "T2"]),
        strt_is_ruled = ("STRT", ["T1", "T1"]),
        strht_is_ruled = ("STRHT", ["T1", "T1"]),
    ]);
    sim_test_support::test_each!(check_completed; [
        str_immediate_t3_completed_is_listed = ("STR (immediate)", ["T1", "T3"]),
        str_immediate_t4_completed_is_listed = ("STR (immediate)", ["T2", "T4"]),
        strb_register_completed_is_listed = ("STRB (register)", ["T1", "T2"]),
        strt_completed_is_listed = ("STRT", ["T1", "T1"]),
        strht_completed_is_listed = ("STRHT", ["T1", "T1"]),
    ]);
}

fn wide(v: &Vector) -> bool {
    matches!(v.insn, Insn::Wide(..))
}

/// Fails unless a ruling whose text starts with `rule` gave `v` its outcome `exception`, and the oracle `other` alone
/// completed.
fn is_ruled(v: &Vector, exception: &Exception, rule: &str, other: &str) {
    assert_eq!(v.outcome, Outcome::Exception(exception.clone()));
    let ruled = v.ruled.as_ref().unwrap();
    assert!(ruled.rule.starts_with(rule), "{}", ruled.rule);
    let others: Vec<_> = ruled.others.iter().collect();
    let completed = matches!(others[..], [(name, Outcome::Final(_))] if name == other);
    assert!(completed, "{others:?}");
}

/// "if Rn == '1111' then UNDEFINED" [DDI0553 rB.z §C2.4.224-236], a NOP where the condition fails [§C1.3.3 p.463
/// RPCJZ]: the cases of the oracles that disagree are those of the pc whose condition passes, each with its rule
/// and the other outcome.
fn check_ruled((name, encodings): (&str, [&str; 2])) {
    let raise = [Some(Exception::UndefInstr), None];
    let g = run_some(name, |e| encodings.contains(&e), raise);
    assert_ne!(tests(&g).len(), 0, "{name}");
    assert_eq!(
        seen(&g, |v| (wide(v), base(v), passed(v))),
        [(true, 15, true)].into()
    );
    for v in &tests(&g) {
        let rule = format!("{name} {}: DDI0553 rB.z §C2.4.224-236", v.encoding);
        is_ruled(v, &Exception::UndefInstr, &rule, "b");
    }
    assert_eq!(g.1.unexpected, Vec::<String>::new());
}

fn check_completed((name, encodings): (&str, [&str; 2])) {
    let g = run_some(name, |e| encodings.contains(&e), [None, None]);
    assert_ne!(g.1.unexpected.len(), 0, "{name}");
    let reason = "not Exception(UndefInstr)";
    assert!(g.1.unexpected.iter().all(|l| l.ends_with(reason)), "{name}");
    let kept = seen(&g, |v| (wide(v) && base(v) == 15, passed(v)));
    assert!(!kept.contains(&(true, true)), "{name}: executed");
    assert!(kept.contains(&(false, true)), "{name}: another base");
    assert!(tests(&g).iter().all(|v| v.ruled.is_none()));
    let lr = tests(&g).iter().any(|v| wide(v) && base(v) == 14);
    assert!(lr, "{name}: R14");
}

#[test]
fn an_outcome_both_oracles_give_is_not_ruled() {
    let g = ran(
        "STRT",
        [Some(Exception::UndefInstr), Some(Exception::UndefInstr)],
    );
    assert!(tests(&g).iter().any(|v| base(v) == 15 && passed(v)));
    assert!(tests(&g).iter().all(|v| v.ruled.is_none()));
    assert_eq!(g.1.counts.len(), 0);
}

/// Fails unless every case of `g` is `-disagree`, a disagreement line each, none ruled.
fn all_disagree(g: &(InputFile, Expectation)) {
    let n = g.0.inputs.len();
    assert_ne!(n, 0);
    assert_eq!(skipped(&g.1), BTreeMap::from([(Reason::Disagree, n)]));
    assert_eq!(g.1.disagreements.lines.len(), n);
    assert_eq!(tests(g).len(), 0);
}

/// A ruling sets no outcome where neither oracle gives it: BKPT's `bkpt` against an `other` and an SVC is
/// `-disagree`, not ruled.
#[test]
fn a_rule_sets_no_outcome_where_neither_oracle_gives_it() {
    let neither = ran(
        "BKPT",
        [Some(Exception::Other("x".into())), Some(Exception::Svc)],
    );
    all_disagree(&neither);
}

/// UDF's rule sets no outcome: a BKPT one oracle gives against another's SVC is `-disagree` there.
#[test]
fn udfs_rule_sets_no_outcome() {
    let plain = ran("UDF", [Some(Exception::Bkpt), Some(Exception::Svc)]);
    all_disagree(&plain);
}

/// The tests of some of the accesses that must be aligned, each with its size [DDI0553 rB.z §B7.6 p.228 RCWNS].
mod an_unaligned_access {
    use super::{check_unaligned_completed, check_unaligned_ruled};

    sim_test_support::test_each!(check_unaligned_ruled; [
        lda_is_ruled = ("LDA", 4),
        stlh_is_ruled = ("STLH", 2),
        strex_is_ruled = ("STREX", 4),
        stlexh_is_ruled = ("STLEXH", 2),
    ]);
    sim_test_support::test_each!(check_unaligned_completed; [
        lda_completed_is_listed = ("LDA", 4),
        stlh_completed_is_listed = ("STLH", 2),
        strex_completed_is_listed = ("STREX", 4),
        stlexh_completed_is_listed = ("STLEXH", 2),
    ]);
}

fn check_unaligned_ruled((name, size): (&str, u32)) {
    let g = ran(name, [None, Some(Exception::Unaligned)]);
    assert_eq!(
        seen(&g, |v| (unaligned(v, size), passed(v))),
        [(true, true)].into(),
        "{name}"
    );
    for v in &tests(&g) {
        let rule = format!("{name} T1: DDI0553 rB.z §B7.6 p.228 RCWNS");
        is_ruled(v, &Exception::Unaligned, &rule, "a");
    }
}

fn check_unaligned_completed((name, size): (&str, u32)) {
    let g = ran(name, [None, None]);
    assert_ne!(g.1.unexpected.len(), 0, "{name}");
    let reason = "not Exception(Unaligned)";
    assert!(g.1.unexpected.iter().all(|l| l.ends_with(reason)), "{name}");
    let kept = seen(&g, |v| (unaligned(v, size), passed(v)));
    // The rows in IT blocks have aligned bases; the rulings' unit tests skip an unaligned one (rules::rulings).
    let skipped = [(false, false), (false, true)];
    assert!(kept.is_superset(&skipped.into()), "{name} {kept:?}");
    assert!(!kept.contains(&(true, true)), "{name}: executed");
}

/// LDM's and STM's multiple accesses, of every encoding but PUSH's and POP's.
fn check_multiple((name, encodings): (&str, &[&str])) {
    let g = ran(name, [Some(Exception::Unaligned), None]);
    assert_eq!(
        seen(&g, |v| v.encoding.clone()),
        encodings.iter().map(ToString::to_string).collect(),
        "{name}"
    );
    for v in &tests(&g) {
        let n = match v.insn {
            Insn::Narrow(hw) => u32::from(hw >> 8 & 7),
            Insn::Wide(..) => base(v),
        };
        let base = v.initial.regs[n as usize];
        assert!(base % 4 != 0 && passed(v), "{}: {base:#x}", v.name);
    }
}

mod an_unaligned_multiple_access_is_ruled {
    use super::check_multiple;

    sim_test_support::test_each!(check_multiple; [
        ldm = ("LDM, LDMIA, LDMFD", &["T1", "T2"]),
        ldmdb = ("LDMDB, LDMEA", &["T1"]),
        stm = ("STM, STMIA, STMEA", &["T1", "T2"]),
        stmdb = ("STMDB, STMFD", &["T1"]),
    ]);
}

/// SMLAD's ruling sets Q: of a toy that doesn't set it and one that does (`xpsr` 1 << 27), or of two that don't, on the
/// corner row's words alone, four different low registers: both products 2^30 in Rn and Rm, the sum in Ra's hands.
fn smlad(xpsr: u32) -> (InputFile, Expectation) {
    const ONLY: Function = Function::forbid(|f, m| {
        let regs = [f.get('n'), m, f.get('a'), f.get('d')];
        let distinct = (0..4).all(|i| !regs[..i].contains(&regs[i]));
        !(distinct && regs.iter().all(|&r| r < 8))
    });
    let mut second = Toy::new("b");
    second.xpsr = xpsr;
    let class = Class::find("smlad-smladx").unwrap();
    let rule = class.rule(0).unwrap();
    let only = rule.functions(&[("m", ONLY)]);
    merged(
        class,
        &[Some(only)],
        vec![Box::new(Toy::new("a")), Box::new(second)],
    )
}

/// The case is an outcome with the Q of the sum, the other's outcome in it.
#[test]
fn smlads_q_is_the_rulings() {
    let g = smlad(1 << 27);
    let all = tests(&g);
    let ruled: Vec<&Vector> = all.iter().filter(|v| v.ruled.is_some()).collect();
    let by = |name: &str| -> BTreeSet<&str> {
        let of = |v: &&&Vector| v.ruled.as_ref().unwrap().others.contains_key(name);
        ruled.iter().filter(of).map(|v| v.name.as_str()).collect()
    };
    assert!(!by("a").is_empty() && !by("b").is_empty());
    for v in &ruled {
        let q = matches!(&v.outcome, Outcome::Final(end) if end.xpsr >> 27 & 1 == 1);
        assert_eq!(q, by("a").contains(v.name.as_str()), "{}", v.name);
    }
    // Two that don't set it: the cases whose sum doesn't fit are listed, the others have their outcome.
    let agreeing = smlad(0);
    let agreed = tests(&agreeing);
    assert!(agreed.iter().all(|v| v.ruled.is_none()));
    let kept: BTreeSet<&str> = agreed.iter().map(|v| v.name.as_str()).collect();
    assert!(kept.is_disjoint(&by("a")) && kept.is_superset(&by("b")));
    assert!(agreeing.1.unexpected[0].contains("SInt(R[a])"));
}

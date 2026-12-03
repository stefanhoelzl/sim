//! The tests of the cases whose outcome a ruling sets ([`crate::rules::Ruling`]): where it holds, and where not.

use super::*;
use crate::cases::condition_passed;
use crate::toy::Toy;

static GO_ON: AtomicBool = AtomicBool::new(false);

/// What a toy `a` and a toy `b` give, each raising an exception for every instruction or completing it.
fn run(name: &str, raise: [Option<Exception>; 2]) -> Generated {
    let config = Config {
        records: 1,
        stop: &GO_ON,
    };
    let [a, b] = raise;
    let mut first = Toy::new("a", true);
    first.raises = a;
    let mut second = Toy::new("b", false);
    second.raises = b;
    let class = Class::all().into_iter().find(|c| c.name() == name).unwrap();
    generate(class, &config, &mut [first.boxed(), second.boxed()]).unwrap()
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

/// The values of `of` in the vectors of `g`.
fn seen<T: Ord>(g: &Generated, of: impl Fn(&Vector) -> T) -> BTreeSet<T> {
    g.file.tests.iter().map(of).collect()
}

/// The tests of a store of each form: P, U, W, a 12-bit offset, a register, and unprivileged ones.
mod a_store_with_a_pc_base {
    use super::{check_completed, check_ruled};

    sim_test_support::test_each!(check_ruled; [
        str_immediate_is_ruled = "STR (immediate)",
        strb_register_is_ruled = "STRB (register)",
        strt_is_ruled = "STRT",
        strht_is_ruled = "STRHT",
    ]);
    sim_test_support::test_each!(check_completed; [
        str_immediate_completed_is_listed = "STR (immediate)",
        strb_register_completed_is_listed = "STRB (register)",
        strt_completed_is_listed = "STRT",
        strht_completed_is_listed = "STRHT",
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
/// RPCJZ]: the vectors of the oracles that disagree are those of the pc whose condition passes, each with its rule
/// and the other outcome.
fn check_ruled(name: &str) {
    let g = run(name, [Some(Exception::UndefInstr), None]);
    assert_ne!(g.file.tests.len(), 0, "{name}");
    assert_eq!(
        seen(&g, |v| (wide(v), base(v), passed(v))),
        [(true, 15, true)].into()
    );
    for v in &g.file.tests {
        let rule = format!("{name} {}: DDI0553 rB.z §C2.4.224-236", v.encoding);
        is_ruled(v, &Exception::UndefInstr, &rule, "b");
    }
    assert_eq!(g.unexpected, Vec::<String>::new());
}

fn check_completed(name: &str) {
    let g = run(name, [None, None]);
    assert_ne!(g.unexpected.len(), 0, "{name}");
    let reason = "not Exception(UndefInstr)";
    assert!(g.unexpected.iter().all(|l| l.ends_with(reason)), "{name}");
    let kept = seen(&g, |v| (wide(v) && base(v) == 15, passed(v)));
    assert!(!kept.contains(&(true, true)), "{name}: executed");
    assert!(kept.contains(&(false, true)), "{name}: another base");
    assert!(g.file.tests.iter().all(|v| v.ruled.is_none()));
    let lr = g.file.tests.iter().any(|v| wide(v) && base(v) == 14);
    assert!(lr, "{name}: R14");
}

#[test]
fn an_outcome_both_oracles_give_is_not_ruled() {
    let g = run(
        "STRT",
        [Some(Exception::UndefInstr), Some(Exception::UndefInstr)],
    );
    assert!(g.file.tests.iter().any(|v| base(v) == 15 && passed(v)));
    assert!(g.file.tests.iter().all(|v| v.ruled.is_none()));
    assert!(g.counts.is_empty());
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
    let g = run(name, [None, Some(Exception::Unaligned)]);
    assert_eq!(
        seen(&g, |v| (unaligned(v, size), passed(v))),
        [(true, true)].into(),
        "{name}"
    );
    for v in &g.file.tests {
        let rule = format!("{name} T1: DDI0553 rB.z §B7.6 p.228 RCWNS");
        is_ruled(v, &Exception::Unaligned, &rule, "a");
    }
}

fn check_unaligned_completed((name, size): (&str, u32)) {
    let g = run(name, [None, None]);
    assert_ne!(g.unexpected.len(), 0, "{name}");
    let reason = "not Exception(Unaligned)";
    assert!(g.unexpected.iter().all(|l| l.ends_with(reason)), "{name}");
    let kept = seen(&g, |v| (unaligned(v, size), passed(v)));
    // The rows in IT blocks have aligned bases; the rulings' unit tests skip an unaligned one (rules::rulings).
    let skipped = [(false, false), (false, true)];
    assert!(kept.is_superset(&skipped.into()), "{name} {kept:?}");
    assert!(!kept.contains(&(true, true)), "{name}: executed");
}

/// LDM's and STM's multiple accesses, of every encoding but PUSH's and POP's.
fn check_multiple((name, encodings): (&str, &[&str])) {
    let g = run(name, [Some(Exception::Unaligned), None]);
    assert_eq!(
        seen(&g, |v| v.encoding.clone()),
        encodings.iter().map(ToString::to_string).collect(),
        "{name}"
    );
    for v in &g.file.tests {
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

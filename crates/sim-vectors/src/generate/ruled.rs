//! The tests of the cases whose outcome a ruling sets ([`crate::rules::Ruling`]): where it holds, and where not.

use super::*;
use crate::cases::condition_passed;
use crate::rules::{Function, NEVER};
use crate::toy::Toy;

static GO_ON: AtomicBool = AtomicBool::new(false);

/// What a toy `a` and a toy `b` give, each raising an exception for every instruction or completing it.
fn run(name: &str, raise: [Option<Exception>; 2]) -> Generated {
    run_some(name, |_| true, raise)
}

/// [`run`] of the encodings `some` takes; the others have no word.
fn run_some(name: &str, some: impl Fn(&str) -> bool, raise: [Option<Exception>; 2]) -> Generated {
    let config = Config {
        records: 1,
        stop: &GO_ON,
    };
    let [a, b] = raise;
    let mut first = Toy::new("a");
    first.raises = a;
    let mut second = Toy::new("b");
    second.raises = b;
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
    let mut oracles = Oracles::new(first, second);
    generate_rules(class, &rules, &config, &mut oracles).unwrap()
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
/// RPCJZ]: the vectors of the oracles that disagree are those of the pc whose condition passes, each with its rule
/// and the other outcome.
fn check_ruled((name, encodings): (&str, [&str; 2])) {
    let raise = [Some(Exception::UndefInstr), None];
    let g = run_some(name, |e| encodings.contains(&e), raise);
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

fn check_completed((name, encodings): (&str, [&str; 2])) {
    let g = run_some(name, |e| encodings.contains(&e), [None, None]);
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

/// SMLAD's ruling sets Q: of a toy that doesn't set it and one that does (`xpsr` 1 << 27), or of two that don't, on the corner
/// row's words alone, four different low registers: both products 2^30 in Rn and Rm, the sum in Ra's hands.
fn smlad(xpsr: u32) -> Generated {
    const ONLY: Function = Function::forbid(|f, m| {
        let regs = [f.get('n'), m, f.get('a'), f.get('d')];
        let distinct = (0..4).all(|i| !regs[..i].contains(&regs[i]));
        !(distinct && regs.iter().all(|&r| r < 8))
    });
    let config = Config {
        records: 1,
        stop: &GO_ON,
    };
    let mut second = Toy::new("b");
    second.xpsr = xpsr;
    let class = Class::find("smlad-smladx").unwrap();
    let rule = class.rule(0).unwrap();
    let only = rule.functions(&[("m", ONLY)]);
    let mut oracles = Oracles::new(Toy::new("a"), second);
    generate_rules(class, &[Some(only)], &config, &mut oracles).unwrap()
}

/// The case is a vector with the Q of the sum, the other's outcome in it.
#[test]
fn smlads_q_is_the_rulings() {
    let g = smlad(1 << 27);
    let ruled: Vec<&Vector> = g.file.tests.iter().filter(|v| v.ruled.is_some()).collect();
    let by = |name: &str| -> BTreeSet<&str> {
        let of = |v: &&&Vector| v.ruled.as_ref().unwrap().others.contains_key(name);
        ruled.iter().filter(of).map(|v| v.name.as_str()).collect()
    };
    assert!(!by("a").is_empty() && !by("b").is_empty());
    for v in &ruled {
        let q = matches!(&v.outcome, Outcome::Final(end) if end.xpsr >> 27 & 1 == 1);
        assert_eq!(q, by("a").contains(v.name.as_str()), "{}", v.name);
    }
    // Two that don't set it: the cases whose sum doesn't fit are listed, the others are vectors.
    let agreeing = smlad(0);
    assert!(agreeing.file.tests.iter().all(|v| v.ruled.is_none()));
    let kept: BTreeSet<&str> = agreeing
        .file
        .tests
        .iter()
        .map(|v| v.name.as_str())
        .collect();
    assert!(kept.is_disjoint(&by("a")) && kept.is_superset(&by("b")));
    assert!(agreeing.unexpected[0].contains("SInt(R[a])"));
}

/// YIELD's ruling: of a toy that only moves the pc on and one that changes R0, the first's outcome is the vector's.
#[test]
fn yields_end_is_the_rulings() {
    let config = Config {
        records: 1,
        stop: &GO_ON,
    };
    let mut other = Toy::new("b");
    other.r0 = Some(0xDEAD);
    let class = Class::find("yield").unwrap();
    let g = generate(class, &config, &mut Oracles::new(Toy::new("a"), other)).unwrap();
    // The toy keeps ITSTATE: outside a block the ruling takes its end.
    let outside = |v: &&Vector| v.initial.xpsr & 0x0600_FC00 == 0;
    assert!(g.file.tests.iter().filter(outside).count() > 0);
    assert_eq!(
        g.file.tests.iter().filter(outside).count(),
        g.file.tests.len()
    );
    for v in &g.file.tests {
        assert!(
            v.ruled.as_ref().unwrap().others.contains_key("b"),
            "{}",
            v.name
        );
        assert!(matches!(&v.outcome, Outcome::Final(end) if end.regs[0] == v.initial.regs[0]));
    }
}

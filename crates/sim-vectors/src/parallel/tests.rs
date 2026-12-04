use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Barrier};

use super::*;
use crate::format::{Insn, Outcome, State};
use crate::oracle::{Access, Oracle, TracingOracle};
use crate::toy::Toy;

/// The class `slug`.
fn class(slug: &str) -> Class {
    Class::find(slug).unwrap()
}

fn jobs(n: usize) -> NonZeroUsize {
    NonZeroUsize::new(n).unwrap()
}

/// A toy that counts itself while it lives, and waits for another's first step before its own.
struct Counted {
    toy: Toy,
    living: Arc<AtomicUsize>,
    meet: Option<Arc<Barrier>>,
    fails_on: Option<Insn>,
}

impl Oracle for Counted {
    fn name(&self) -> &'static str {
        self.toy.name
    }

    fn step(&mut self, initial: &State, insn: Insn) -> Result<Outcome, OracleError> {
        if let Some(meet) = self.meet.take() {
            meet.wait();
        }
        if self.fails_on == Some(insn) {
            return Err(OracleError::Engine("this one".into()));
        }
        self.toy.step(initial, insn)
    }
}

impl TracingOracle for Counted {
    fn accesses(&self) -> &[Access] {
        self.toy.accesses()
    }
}

impl Drop for Counted {
    fn drop(&mut self) {
        self.living.fetch_sub(1, Ordering::SeqCst);
    }
}

/// The toys of a run: how many live, how many a thread made, and what they meet at, if they do.
#[derive(Clone, Default)]
struct Toys {
    living: Arc<AtomicUsize>,
    made: Arc<AtomicUsize>,
    meet: Option<Arc<Barrier>>,
    /// The step the tracing one fails at, 0 for none.
    fail_at: usize,
    /// The instruction the tracing one fails on.
    fails_on: Option<Insn>,
}

impl Toys {
    fn make(&self) -> Oracles {
        self.made.fetch_add(1, Ordering::SeqCst);
        let counted = |name| {
            self.living.fetch_add(1, Ordering::SeqCst);
            let mut toy = Toy::new(name);
            toy.fail_at = if name == "a" { self.fail_at } else { 0 };
            Counted {
                toy,
                living: Arc::clone(&self.living),
                meet: self.meet.clone().filter(|_| name == "a"),
                fails_on: self.fails_on,
            }
        };
        Oracles::new(counted("a"), counted("b"))
    }

    /// The run of `classes` on `n` threads, each with toys of its own; the classes' texts, or the error.
    fn run(&self, classes: &[&str], n: usize) -> Result<Vec<String>, String> {
        let config = Config {
            records: 1,
            stop: &AtomicBool::new(false),
        };
        let classes: Vec<Class> = classes.iter().map(|slug| class(slug)).collect();
        let toys = self.clone();
        let generated =
            generate_all(&classes, &config, jobs(n), &mut || Ok(toys.make())).map(|all| {
                let texts = all
                    .iter()
                    .map(|g| format!("{} {g:?}", g.file.to_text().unwrap()));
                texts.collect()
            });
        assert_eq!(
            self.living.load(Ordering::SeqCst),
            0,
            "every toy is dropped"
        );
        generated
    }
}

const CLASSES: [&str; 7] = ["uxtb", "adr", "clrex", "nop", "rev", "cps", "tst-immediate"];

mod several_threads_give_what_one_gives_in_the_classes_order {
    use super::{CLASSES, give_what_one_gives};

    sim_test_support::test_each!(give_what_one_gives; [
        a_few_threads = (&CLASSES, 2),
        fewer_threads_than_classes = (&CLASSES, 4),
        more_threads_than_classes = (&CLASSES, 20),
        undefined_words = (&["sdiv", "undefined"], 2),
        compares_and_products = (&["cmp-register", "mul"], 2),
    ]);
}

fn give_what_one_gives((classes, n): (&[&str], usize)) {
    let one = Toys::default().run(classes, 1).unwrap();
    assert_eq!(one.len(), classes.len());
    for (text, slug) in one.iter().zip(classes) {
        let name = class(slug).name();
        assert!(text.contains(&format!("class: \"{name}\"")), "{name}");
    }
    assert_eq!(Toys::default().run(classes, n).unwrap(), one, "{n} threads");
}

#[test]
fn a_thread_makes_its_oracles_once_and_no_thread_is_without_a_class() {
    let one = Toys::default();
    one.run(&CLASSES, 1).unwrap();
    assert_eq!(one.made.load(Ordering::SeqCst), 1);
    // Two threads for two classes: each waits in its first step for the other's, so they run at once.
    let two = Toys {
        meet: Some(Arc::new(Barrier::new(2))),
        ..Toys::default()
    };
    two.run(&["clrex", "nop"], 9).unwrap();
    assert_eq!(two.made.load(Ordering::SeqCst), 2);
}

/// Both classes fail in the step they meet in; the first in their order is named, either way around.
#[test]
fn the_first_failed_class_in_their_order_is_named_with_its_error() {
    for classes in [["sdiv", "adr"], ["adr", "sdiv"]] {
        let failing = Toys {
            meet: Some(Arc::new(Barrier::new(2))),
            fail_at: 1,
            ..Toys::default()
        };
        let failed = failing.run(&classes, 2);
        let error = format!("{}: oracle engine: injected", classes[0]);
        assert_eq!(failed, Err(error));
    }
}

/// The first class, which begins when the second fails, ends at its next case: no failure of its own.
#[test]
fn a_class_another_ones_failure_stops_is_not_named() {
    let failing = Toys {
        meet: Some(Arc::new(Barrier::new(2))),
        fails_on: Some(Insn::Narrow(0xBF00)),
        ..Toys::default()
    };
    let failed = failing.run(&["adr", "nop"], 2);
    assert_eq!(failed, Err("nop: oracle engine: this one".into()));
}

/// On one thread the second class fails: the first's result is dropped, the third isn't begun.
#[test]
fn after_a_failure_no_class_is_begun() {
    let steps = |fail_at| {
        let toys = Toys {
            fail_at,
            ..Toys::default()
        };
        toys.run(&["clrex", "nop", "sev"], 1)
    };
    let failed = (1..).step_by(17).map_while(|at| steps(at).err());
    let mut named: Vec<String> = failed.collect();
    named.dedup();
    let error = |slug| format!("{slug}: oracle engine: injected");
    assert_eq!(named, ["clrex", "nop", "sev"].map(error));
}

#[test]
fn oracles_that_dont_start_are_the_classes_error() {
    let config = Config {
        records: 1,
        stop: &AtomicBool::new(false),
    };
    let failed = generate_all(&[class("adr"), class("nop")], &config, jobs(2), &mut || {
        Err(OracleError::Io("no qemu".into()))
    });
    assert_eq!(failed.unwrap_err(), "adr: oracle I/O: no qemu");
    assert!(config.stop.load(Ordering::Relaxed));
}

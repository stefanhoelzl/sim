//! The one pattern of the benchmark tests (specs/architecture/benchmarks.md, "The checks"): four checks, each a
//! test that runs every entry of the list (`list.rs`) on the bench machine, within twice its stored end, and fails
//! with every failing entry's first divergence, a line each.
//! 1. Whole, the fast path on: `r0` 1, the verdict, and the cycles at `BKPT #1`, `#2`, and `#0` the stored ones.
//! 2. Whole, the fast path off (`without_fast_path`): the same.
//! 3. Split into slices at every 10 000 cycles and at seeded deadlines, the fast path on: each ends as one run with
//!    it on, in its output, the core's state, the chip, and its cycles.
//! 4. The same splits with the fast path off, each equal to the one run with it on.
//!
//! And the FP kernels whole in the other forms of the FP operations, without FMA and by the soft float alone, as check 1.
//!
//! They share one pool of `available_parallelism` threads, so that the test harness running them at once runs one
//! pool's worth of benchmarks, not one each.

use std::any::Any;
use std::io;
use std::num::NonZeroUsize;
use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

use sim::FpForm;
use sim_arch_armv8m::Armv8m;
use sim_engine::__private::{with_fp_form, without_fast_path};
use sim_engine::Translator;
use sim_model_bench::BenchMachine;

use crate::harness::{self, PS_PER_CYCLE};
use crate::{every, list, seeded, sliced, sliced_on};

/// A run of the pool.
type Job = Box<dyn FnOnce() + Send>;

/// A translator of the bench machine: `Translator::new` or `without_fast_path`.
type NewTranslator = fn() -> io::Result<Translator<Armv8m, BenchMachine>>;

/// The prefix of the pool threads' names, whose panics the panic hook leaves to the check that reports them.
const WORKER: &str = "benchmark-pool-";

/// The pool's queue, its threads started at the first use.
static POOL: OnceLock<Sender<Job>> = OnceLock::new();

/// The queue of the pool: `available_parallelism` threads, each running the queue's jobs one at a time.
fn pool() -> &'static Sender<Job> {
    POOL.get_or_init(|| {
        let (queue, jobs) = mpsc::channel::<Job>();
        let jobs = Arc::new(Mutex::new(jobs));
        quiet_workers();
        let threads = thread::available_parallelism().map_or(1, NonZeroUsize::get);
        for k in 0..threads {
            let jobs = Arc::clone(&jobs);
            thread::Builder::new()
                .name(format!("{WORKER}{k}"))
                .spawn(move || {
                    loop {
                        // The lock is held while waiting for a job, not while running it.
                        let next = jobs.lock().expect("no job panics outside its catch").recv();
                        let Ok(job) = next else { break };
                        job();
                    }
                })
                .expect("a thread of the pool starts");
        }
        queue
    })
}

/// A panic hook that prints the panics of every thread but the pool's, whose message the check reports.
fn quiet_workers() {
    let shown = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if !thread::current()
            .name()
            .is_some_and(|name| name.starts_with(WORKER))
        {
            shown(info);
        }
    }));
}

/// The message of a panic's payload on one line.
fn message(payload: &(dyn Any + Send)) -> String {
    let text = payload
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| payload.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("a panic without a message");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Runs `check` on every entry of the list on the pool; fails with each failing entry's message, in the list's order.
fn each(check: fn(&'static str, [u64; 3])) {
    each_of(&list::entries(), check);
}

/// Runs `check` on each of `entries`, as [`each`].
fn each_of(entries: &[(&'static str, [u64; 3])], check: fn(&'static str, [u64; 3])) {
    let (done, results) = mpsc::channel();
    for (k, &(name, stored)) in entries.iter().enumerate() {
        let done = done.clone();
        let job = move || {
            let result = panic::catch_unwind(AssertUnwindSafe(|| check(name, stored)));
            let failure = result.err().map(|payload| message(&*payload));
            done.send((k, failure))
                .expect("the check waits for its runs");
        };
        pool().send(Box::new(job)).expect("the pool runs");
    }
    drop(done);
    let ran: Vec<(usize, Option<String>)> = results.iter().collect();
    let missing: Vec<&str> = entries
        .iter()
        .enumerate()
        .filter(|(k, _)| !ran.iter().any(|(r, _)| r == k))
        .map(|(_, &(name, _))| name)
        .collect();
    assert!(
        missing.is_empty(),
        "{} of {} benchmarks gave no result: {missing:?}",
        missing.len(),
        entries.len()
    );
    let mut failures: Vec<(usize, String)> = ran
        .into_iter()
        .filter_map(|(k, failure)| failure.map(|f| (k, f)))
        .collect();
    failures.sort();
    let lines: Vec<String> = failures
        .iter()
        .map(|(k, failure)| format!("{}: {failure}", entries[*k].0))
        .collect();
    assert!(
        lines.is_empty(),
        "{} of {} benchmarks fail:\n{}",
        lines.len(),
        entries.len(),
        lines.join("\n")
    );
}

/// `name` whole on `translator`: `r0` 1 and the stored cycles (the harness), and the verdict.
fn whole(name: &str, stored: [u64; 3], translator: NewTranslator) {
    let out = harness::run_on(name, stored, translator());
    list::verdict(name, &out);
}

/// `name` split at every 10 000 cycles and at seeded deadlines on `translator` ends as its whole run with the fast
/// path on: its output, the core's state, the chip, and the cycles.
fn split(name: &str, translator: NewTranslator) {
    let one = sliced(name, || u64::MAX);
    assert_eq!(one.core.state().r[0], 1, "r0");
    for (how, split) in [
        (
            "every 10 000 cycles",
            sliced_on(name, every(10_000 * PS_PER_CYCLE), translator()),
        ),
        (
            "seeded",
            sliced_on(name, seeded(0x9E37_79B9_7F4A_7C15), translator()),
        ),
    ] {
        assert_eq!(split.out, one.out, "{how}: the output");
        assert_eq!(split.core.state(), one.core.state(), "{how}: the state");
        assert!(split.core.bus() == one.core.bus(), "{how}: the chip");
        assert_eq!(split.core.cycles(), one.core.cycles(), "{how}: the cycles");
    }
}

/// Check 1: each benchmark whole, the fast path on.
#[test]
fn each_benchmark_passes_its_verdict_at_its_stored_cycles() {
    each(|name, stored| whole(name, stored, Translator::new));
}

/// Check 2: each benchmark whole, the fast path off.
#[test]
fn each_benchmark_passes_its_verdict_at_its_stored_cycles_with_the_fast_path_off() {
    each(|name, stored| whole(name, stored, without_fast_path));
}

/// Check 3: each benchmark split into slices, the fast path on.
#[test]
fn each_benchmark_split_into_slices_ends_as_one_run() {
    each(|name, _| split(name, Translator::new));
}

/// Check 4: each benchmark split into slices, the fast path off, ends as one run with it on.
#[test]
fn each_benchmark_split_into_slices_with_the_fast_path_off_ends_as_one_run_with_it_on() {
    each(|name, _| split(name, without_fast_path));
}

/// The FP kernels, whose verdict and stored cycles hold in every form of the FP operations
/// (specs/planned/floating-point/native-paths.md, "Tests that decide done").
fn each_fp_kernel(check: fn(&'static str, [u64; 3])) {
    let mut kernels = list::entries();
    kernels.retain(|(name, _)| name.starts_with("fpbench"));
    assert_eq!(kernels.len(), 4, "{kernels:?}");
    each_of(&kernels, check);
}

/// Each FP kernel whole without FMA.
#[test]
fn each_fp_kernel_passes_its_verdict_at_its_stored_cycles_without_fma() {
    each_fp_kernel(|name, stored| {
        whole(name, stored, || {
            Translator::new().map(|translator| with_fp_form(translator, FpForm::NoFma))
        });
    });
}

/// Each FP kernel whole with the native paths off.
#[test]
fn each_fp_kernel_passes_its_verdict_at_its_stored_cycles_by_the_soft_float() {
    each_fp_kernel(|name, stored| {
        whole(name, stored, || {
            Translator::new().map(|translator| with_fp_form(translator, FpForm::Soft))
        });
    });
}

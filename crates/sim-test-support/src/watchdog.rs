//! The watchdog of the unit tests, Linux only: 300 ms of CPU and 30 s of wall time per test.
//!
//! A constructor starts one thread when a test binary loads. Every 2 ms it reads each thread's
//! `/proc/self/task/<tid>/stat`, and [`step`], a pure function of those readings, finds the first thread at a limit,
//! the main thread and the watchdog's own skipped. libtest runs each test on a thread named after the test, and a
//! thread the test starts is held to the limits on its own. The thread at a limit gets the watchdog's signal; its
//! handler writes its name to the standard error and aborts the process ([`abort`]).
//!
//! ```text
//!  ctor ──► mark ──► watch thread: every 2 ms
//!                      /proc/self/task/*/stat ──► step ──► a thread at a limit ──► tgkill ──► its handler:
//!                                                                                  name, abort
//! ```
//!
//! Where `SIM_WATCHDOG_MARKS` names a directory, the constructor writes an empty file named after the binary there:
//! the gate fails a unit-test binary without its mark.
//!
//! Where one of two switches is set, the binary's limits are [`UNLIMITED`] ([`limits`]), which no thread reaches:
//! - `SIM_WATCHDOG_MEMCHECK`, which only `./x memcheck` sets (testing.md, "Memcheck"). It also means "under
//!   valgrind" to the tests that relax a comparison there.
//! - `SIM_WATCHDOG_MUTANTS`, which only `./x mutants` sets (testing.md, "Mutation testing"). Only the watchdog reads
//!   it, so every test judges a mutant in full.

#[cfg(test)]
mod tests;

mod abort;
mod message;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::os::fd::RawFd;
use std::path::Path;
use std::thread;
use std::time::Duration;

/// The variable that names the directory of the marks.
const MARKS: &str = "SIM_WATCHDOG_MARKS";
/// The variable that lifts the limits under valgrind, set by `./x memcheck` only; tests read it too.
const MEMCHECK: &str = "SIM_WATCHDOG_MEMCHECK";
/// The variable that lifts the limits in the mutation run, set by `./x mutants` only; nothing else reads it.
const MUTANTS: &str = "SIM_WATCHDOG_MUTANTS";
/// The interval between two reads.
const POLL: Duration = Duration::from_millis(2);
/// The milliseconds of a clock tick of `/proc/*/stat`: `USER_HZ` is 100 on every Linux architecture.
const MS_PER_TICK: u64 = 10;
/// The 0-based indexes of `utime`, `stime`, and `starttime` among the fields after a stat line's name: `proc(5)`'s
/// fields 14, 15, and 22.
const UTIME: usize = 11;
const STIME: usize = 12;
const START: usize = 19;

/// A test thread's limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Limits {
    pub(crate) cpu: Duration,
    pub(crate) wall: Duration,
}

/// The limits of every unit test.
pub(crate) const LIMITS: Limits = Limits {
    cpu: Duration::from_millis(300),
    wall: Duration::from_secs(30),
};

/// The limits under `./x memcheck` and `./x mutants`, which no thread reaches.
pub(crate) const UNLIMITED: Limits = Limits {
    cpu: Duration::MAX,
    wall: Duration::MAX,
};

/// The limits of this binary's tests: [`LIMITS`], [`UNLIMITED`] where `memcheck`, the value of [`MEMCHECK`], or
/// `mutants`, the value of [`MUTANTS`], is set. `./x memcheck` sets the first and `./x mutants` the second; only the
/// first also means "under valgrind" to the tests that read it.
pub(crate) fn limits(memcheck: Option<&OsStr>, mutants: Option<&OsStr>) -> Limits {
    if memcheck.or(mutants).is_none() {
        LIMITS
    } else {
        UNLIMITED
    }
}

/// The limit a thread reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Over {
    Cpu,
    Wall,
}

/// One thread's reading: its CPU time, and the wall time since the watchdog first saw it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Reading {
    pub(crate) tid: i32,
    pub(crate) cpu: Duration,
    pub(crate) wall: Duration,
}

/// The first thread of `readings` at a limit, and the limit, the CPU first; the threads `skip` are never stopped.
pub(crate) fn step(readings: &[Reading], skip: [i32; 2], limits: Limits) -> Option<(i32, Over)> {
    readings
        .iter()
        .filter(|reading| !skip.contains(&reading.tid))
        .find_map(|reading| {
            let over = if reading.cpu >= limits.cpu {
                Some(Over::Cpu)
            } else {
                (reading.wall >= limits.wall).then_some(Over::Wall)
            };
            over.map(|over| (reading.tid, over))
        })
}

/// What the watchdog reads of a thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stat {
    /// The first 15 bytes of its name, the kernel's `comm`.
    pub(crate) comm: String,
    /// Its CPU time, user and system, to the clock tick.
    pub(crate) cpu: Duration,
    /// Its start in clock ticks after boot: a thread is its tid and its start, since the kernel reuses a tid.
    pub(crate) start: u64,
}

/// The [`Stat`] of a line of `/proc/<pid>/task/<tid>/stat`: its name in parentheses, which can hold any byte, then
/// the fields from the state on.
pub(crate) fn parse_stat(line: &str) -> Option<Stat> {
    let (head, tail) = line.rsplit_once(')')?;
    let (_, comm) = head.split_once('(')?;
    let fields: Vec<&str> = tail.split_whitespace().collect();
    let number = |index: usize| fields.get(index)?.parse::<u64>().ok();
    let ticks = number(UTIME)?.saturating_add(number(STIME)?);
    Some(Stat {
        comm: comm.to_owned(),
        cpu: Duration::from_millis(ticks.saturating_mul(MS_PER_TICK)),
        start: number(START)?,
    })
}

/// Writes the empty file named after this binary into `dir`, where there is one. A mark that can't be written stays
/// missing, and the gate names the binary.
fn mark(dir: Option<&OsStr>) {
    let name = std::env::current_exe()
        .ok()
        .and_then(|exe| exe.file_name().map(OsStr::to_owned));
    if let Some((dir, name)) = dir.zip(name) {
        drop(std::fs::write(Path::new(dir).join(name), b""));
    }
}

/// Writes each of `parts` to the file descriptor `fd`, without allocating; stops at the first error. Safe in a signal
/// handler: `write` is async-signal-safe.
fn write_all(fd: RawFd, parts: &[&[u8]]) {
    for part in parts {
        let mut rest = *part;
        while !rest.is_empty() {
            let Some(written) = write(fd, rest) else {
                break;
            };
            rest = rest.get(written..).unwrap_or_default();
        }
    }
}

/// The bytes of `bytes` that `write(2)` wrote to `fd`: none on an error or where it wrote nothing.
fn write(fd: RawFd, bytes: &[u8]) -> Option<usize> {
    #[expect(
        unsafe_code,
        reason = "the watchdog's write, safe in a signal handler (coding-guidelines.md, \"unsafe\")"
    )]
    // SAFETY: `bytes` is a live slice, and `write` reads at most its length from its start; a bad `fd` is an error.
    let written = unsafe { libc::write(fd, bytes.as_ptr().cast(), bytes.len()) };
    usize::try_from(written).ok().filter(|&written| written > 0)
}

/// The calling thread's id.
fn tid() -> i32 {
    #[expect(
        unsafe_code,
        reason = "the watchdog's thread ids (coding-guidelines.md, \"unsafe\")"
    )]
    // SAFETY: `gettid` has no preconditions.
    unsafe {
        libc::gettid()
    }
}

/// Holds the thread `found` names, if any, for its handler: its limit, its time there, and its `comm`; its tid.
fn prepare(
    found: Option<(i32, Over)>,
    readings: &[Reading],
    threads: &[(i32, Stat)],
) -> Option<i32> {
    let (tid, over) = found?;
    let reading = readings.iter().find(|reading| reading.tid == tid);
    let time = reading.map_or(Duration::ZERO, |reading| match over {
        Over::Cpu => reading.cpu,
        Over::Wall => reading.wall,
    });
    let comm = threads
        .iter()
        .find(|(each, _)| *each == tid)
        .map_or("", |(_, stat)| stat.comm.as_str());
    message::hold(over, time, comm.as_bytes());
    Some(tid)
}

/// Writes the message of the held thread to `fd`, by `rust`, its Rust name, else its `comm`, where it `answered` its
/// signal, else by its `comm`; allocates nothing.
fn report(fd: RawFd, rust: Option<&str>, answered: bool) {
    let held = message::held();
    let name = message::name(rust.filter(|_| answered), held.comm());
    let text = message::message(name, held.over, held.millis, answered);
    write_all(fd, &[text.as_bytes()]);
}

/// Installs the handler of the watchdog's signal.
fn install() {
    let handler = abort::on_signal as extern "C" fn(libc::c_int);
    #[expect(
        unsafe_code,
        reason = "the handler of the watchdog's signal (coding-guidelines.md, \"unsafe\")"
    )]
    // SAFETY: `on_signal` is an `extern "C"` function of one `c_int`, the type of a handler, and async-signal-safe.
    unsafe {
        libc::signal(libc::SIGRTMIN(), handler as libc::sighandler_t)
    };
}

/// The threads of this process with their stat, those that end while it reads them left out.
fn threads() -> Vec<(i32, Stat)> {
    let entries = std::fs::read_dir("/proc/self/task")
        .into_iter()
        .flatten()
        .flatten();
    entries
        .filter_map(|entry| {
            let tid = entry
                .file_name()
                .to_str()
                .and_then(|name| name.parse().ok());
            let stat = std::fs::read_to_string(entry.path().join("stat"))
                .ok()
                .and_then(|line| parse_stat(&line));
            tid.zip(stat)
        })
        .collect()
}

/// Reads every thread every [`POLL`] and stops the first at a limit of `limits`; `main` is the main thread, `own` the
/// watchdog.
#[expect(
    clippy::disallowed_types,
    reason = "the wall-time limit of a test is wall time: test support, not a model's time (coding-guidelines.md, \
              \"Determinism hygiene\")"
)]
fn watch(main: i32, own: i32, limits: Limits) {
    let mut seen: BTreeMap<(i32, u64), std::time::Instant> = BTreeMap::new();
    loop {
        thread::sleep(POLL);
        let now = std::time::Instant::now();
        let threads = threads();
        let firsts: Vec<_> = threads
            .iter()
            .map(|(tid, stat)| seen.get(&(*tid, stat.start)).copied().unwrap_or(now))
            .collect();
        seen = threads
            .iter()
            .zip(&firsts)
            .map(|((tid, stat), first)| ((*tid, stat.start), *first))
            .collect();
        let readings: Vec<Reading> = threads
            .iter()
            .zip(&firsts)
            .map(|((tid, stat), first)| Reading {
                tid: *tid,
                cpu: stat.cpu,
                wall: now.saturating_duration_since(*first),
            })
            .collect();
        let found = step(&readings, [main, own], limits);
        #[expect(
            clippy::option_map_unit_fn,
            reason = "`stop` doesn't return, and only a thread at a limit reaches it: an `if let` would add a region \
                      only an aborting process takes, which no coverage profile records"
        )]
        prepare(found, &readings, &threads).map(abort::stop);
    }
}

/// Marks the binary, installs the signal's handler, and starts the watch thread with the binary's limits.
fn start() {
    mark(std::env::var_os(MARKS).as_deref());
    install();
    let main = tid();
    let limits = limits(
        std::env::var_os(MEMCHECK).as_deref(),
        std::env::var_os(MUTANTS).as_deref(),
    );
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: a test binary starts its threads (a test binary that can't start a thread \
                  can't run its tests either; the panic aborts it before `main`)"
    )]
    thread::Builder::new()
        .name("sim-watchdog".into())
        .spawn(move || watch(main, tid(), limits))
        .expect("the watchdog's thread");
}

// SAFETY: the constructor runs once, before `main`, on the main thread with no other thread yet: it reads the
// environment, writes a file, installs a signal handler, and starts a thread, which std allows before `main`; it
// touches no state another constructor sets up. `ctor!` allows the `unsafe` of its own expansion.
ctor::declarative::ctor! {
    #[ctor(unsafe)]
    fn before_main() {
        start();
    }
}

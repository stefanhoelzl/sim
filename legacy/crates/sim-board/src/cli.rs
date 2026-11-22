//! The command lines of the board binaries (`u585-cpu-only`, `u585-bench`, `u585-full`, `armcm33`): run an ELF on a
//! [`Board`] of the binary's [`Assembly`] until the guest exits through semihosting.

use std::fmt::{Display, Write as _};
use std::io::Write;
use std::num::{NonZeroU16, NonZeroU32};
use std::path::Path;
use std::process::ExitCode;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use sha2::{Digest, Sha256};
use sim_cortex_m::CortexM;
use sim_gdb::Gdb;
use sim_loader::{Image, SymbolKind};
use sim_machine::{
    Compiler, Component, EngineConfig, Execution, Exit, Lockstep, Machine, MachineError, PinError,
    PinRecorder, PinTapId, ProbeId, Recorder, StopHandle, Warmup,
};
use sim_periph::{Drive, Instant, Level, Resolved};
use sim_profile::{Counter, View, render};
use sim_semihost::MemConsole;
use sim_types::{DebugAccess, DebugEvent, Freq, Probe, ProbeAction, SimDuration, Symbol};

use crate::gdb_front::{GdbSocket, Replies};
use crate::{Assembly, Board};

/// What a run printed and how it ended: the exit status, the guest's semihosting stdout, and stderr (the
/// guest's semihosting stderr, then the runner's own messages).
#[derive(Debug, PartialEq, Eq)]
pub struct Outcome {
    /// The process exit status: the guest's (`SYS_EXIT`: 0 for `ADP_Stopped_ApplicationExit`, 1 for other
    /// stop reasons, the status of `SYS_EXIT_EXTENDED`, truncated to 8 bits), 2 if the run failed without
    /// an exit request.
    pub code: u8,
    /// The guest's stdout.
    pub stdout: Vec<u8>,
    /// The guest's stderr and the runner's messages.
    pub stderr: Vec<u8>,
}

/// What the command line needs of an assembly `A`, without its type (the command line is one code for every
/// assembly: only these values depend on it).
struct Program {
    /// The binary that runs it ([`Assembly::PROGRAM`]).
    name: &'static str,
    /// What it does, for `--help` ([`Assembly::ABOUT`]).
    about: &'static str,
    /// Its description with the fixed clocks of `--hclk=` if given ([`Assembly::describe`]).
    describe: fn(Option<Clocks>) -> Option<Box<dyn Component>>,
}

/// The fixed HCLK and `SysTick` reference clock of `--hclk=`.
type Clocks = (Freq, Freq);

impl Program {
    fn of<A: Assembly>() -> Self {
        Self {
            name: A::PROGRAM,
            about: A::ABOUT,
            describe: |clocks| A::describe(clocks).map(|a| Box::new(a) as Box<dyn Component>),
        }
    }
}

/// The option that prints the help text ([`help`]) and runs nothing, whatever the other arguments are.
const HELP: &str = "--help";

/// The width of the option column of the help text, after its indent of two spaces.
const HELP_OPTION_WIDTH: usize = 25;

/// Which boards list an option in their help text.
#[derive(Clone, Copy)]
enum Listed {
    /// Every board.
    Always,
    /// The boards whose description takes fixed clocks (`--hclk=`).
    FixedClocks,
}

/// The options of the help text in their order: the option, its text (one line each), which boards list it. The
/// view names of `--profile-views=` are those of [`View::NAMES`].
const HELP_OPTIONS: [(&str, &[&str], Listed); 13] = [
    (
        "--stats",
        &["Print counters and the core end state to stderr."],
        Listed::Always,
    ),
    (
        "--for=<n>us|ms|s",
        &["End with status 0 after this simulated time."],
        Listed::Always,
    ),
    (
        "--hclk=<n>Hz|kHz|MHz",
        &["Fix the HCLK (default 4 MHz)."],
        Listed::FixedClocks,
    ),
    (
        "--gpio=<paths>",
        &["Print each level change of the pins of the named pin arrays (gpioh.pin)."],
        Listed::Always,
    ),
    (
        "--gdb=<port>",
        &["Serve GDB on 127.0.0.1:<port>; halt at reset."],
        Listed::Always,
    ),
    (
        "--gdb-no-wait",
        &["With --gdb, run until a debugger connects."],
        Listed::Always,
    ),
    (
        "--profile=<file>",
        &[
            "Write a pprof profile of the run to <file>.",
            "View it with: sim profile show <file>",
        ],
        Listed::Always,
    ),
    (
        "--profile-views=<views>",
        &["Also print views to stderr: summary, mmio, models, irq, memory."],
        Listed::Always,
    ),
    (
        "--workers=<n>",
        &["Background compile threads (default 1; 0: main)."],
        Listed::Always,
    ),
    (
        "--interpreter=on|off",
        &["Interpret blocks before compiling (default on)."],
        Listed::Always,
    ),
    (
        "--threshold=<k>|never",
        &["Runs before a block is compiled (default 1)."],
        Listed::Always,
    ),
    (
        "--lockstep=<l>",
        &[
            "Compile deterministically, l dispatches per job",
            "(default off).",
        ],
        Listed::Always,
    ),
    (
        "--regions=on|off",
        &["Loop regions (default on)."],
        Listed::Always,
    ),
];

/// The `--help` text of `program` (docs/reference/cli.md): the usage line, what it does, the options of
/// [`HELP_OPTIONS`] it accepts and the exit status. `--hclk=` is listed only where the description takes fixed
/// clocks: the other boards reject it when they run.
fn help(program: &Program) -> String {
    let fixed_clocks = frequency("4MHz")
        .and_then(|clocks| (program.describe)(Some(clocks)))
        .is_some();
    let mut text = format!(
        "Usage: {} [options] <firmware.elf>\n\n{}\n\nOptions:\n",
        program.name, program.about
    );
    for (option, lines, listed) in HELP_OPTIONS {
        let shown = match listed {
            Listed::Always => true,
            Listed::FixedClocks => fixed_clocks,
        };
        if !shown {
            continue;
        }
        for (i, line) in lines.iter().enumerate() {
            let head = if i == 0 { option } else { "" };
            let _ = writeln!(text, "  {head:<HELP_OPTION_WIDTH$}{line}"); // a String takes every write
        }
    }
    text.push_str(
        "\nExit status: the guest's (0 to 255), 2 for a bad command line or a run\n\
         that stops without an exit request, 130 after Ctrl-C with --profile.\n",
    );
    text
}

/// The outcome of the command line `args` of `program` when it asks for the help text (`--help`): the text on
/// stdout and exit status 0.
fn help_outcome(program: &Program, args: &[String]) -> Option<Outcome> {
    args.iter().any(|a| a == HELP).then(|| Outcome {
        code: 0,
        stdout: help(program).into_bytes(),
        stderr: Vec::new(),
    })
}

/// The `main` of the binary of assembly `A`: [`cli`] with the process arguments and files, its output written to
/// stdout and stderr, its exit status returned.
#[must_use]
pub fn main_with<A: Assembly>() -> ExitCode {
    main_of(&Program::of::<A>())
}

fn main_of(program: &Program) -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let out = signaled(program, &args, &|p| {
        std::fs::read(p).map_err(|e| e.to_string())
    });
    // Nothing is left to report a failed write of the output to.
    let _ = std::io::stdout().write_all(&out.stdout);
    let _ = std::io::stderr().write_all(&out.stderr);
    ExitCode::from(out.code)
}

/// The exit status of a run that a Ctrl-C or SIGTERM ended (128 + SIGINT, as shells report it).
pub(crate) const INTERRUPTED: i32 = 130;

/// The request to end a run from outside (a signal; a test), handed to the caller once the machine is built
/// (`cli_until`, `cli_signaled`).
///
/// [`Interrupt::raise`] asks the machine's [`StopHandle`] to end the running
/// `run_for` at its next stop granule and records that the end is a request of the process, which the run
/// reports as the exit status [`INTERRUPTED`]. Cheap to clone; callable from any thread.
#[derive(Clone, Debug)]
pub struct Interrupt {
    raised: Arc<AtomicBool>,
    stop: StopHandle,
}

impl Interrupt {
    /// The interrupt of the runs of `m`.
    #[must_use]
    pub fn of(m: &Machine) -> Self {
        Self {
            raised: Arc::new(AtomicBool::new(false)),
            stop: m.stop_handle(),
        }
    }

    /// Asks the run to end.
    pub fn raise(&self) {
        self.raised.store(true, Ordering::SeqCst);
        self.stop.stop();
    }

    /// Whether a request was made.
    #[must_use]
    pub(crate) fn is_raised(&self) -> bool {
        self.raised.load(Ordering::SeqCst)
    }
}

/// What a signal does while the run goes on (`--profile`): the first request raises `interrupt`, which ends the
/// run at its next stop granule; a second one, while the run did not end by then, ends the process at once with
/// [`INTERRUPTED`] by `exit`.
fn interrupt_handler(interrupt: Interrupt, exit: fn(i32) -> !) -> impl Fn() + Send + 'static {
    move || {
        let again = interrupt.is_raised();
        interrupt.raise();
        if again {
            exit(INTERRUPTED);
        }
    }
}

/// The parsed command line of program `name`.
struct Options<'a> {
    stats: bool,
    exec: Execution,
    /// Loop regions (`--regions=on|off`; default: the engine's).
    regions: bool,
    /// The description, with the fixed HCLK and `SysTick` reference of `--hclk=` if given.
    assembly: Box<dyn Component>,
    /// The file `--profile=` writes the profile to, if given.
    profile: Option<&'a str>,
    /// The views `--profile-views=` prints to stderr.
    views: Vec<View>,
    /// The GDB server of `--gdb=`, if given.
    gdb: Option<GdbOptions>,
    /// The simulated time `--for=` ends the run after, if given.
    budget: Option<SimDuration>,
    /// The pin-array paths whose pins `--gpio=` traces.
    gpio: Vec<&'a str>,
    path: &'a String,
}

/// The GDB server options: `--gdb=PORT` and `--gdb-no-wait`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GdbOptions {
    port: u16,
    /// The core halts at the reset handler until a debugger connects (the default; `--gdb-no-wait` clears it).
    wait: bool,
}

/// The options and firmware path of the command line `args` of `program`, or the message for a malformed one.
fn options<'a>(program: &Program, args: &'a [String]) -> Result<Options<'a>, String> {
    let name = program.name;
    let stats = args.iter().any(|a| a == "--stats");
    let mut hclk = None;
    for f in args.iter().filter_map(|a| a.strip_prefix(HCLK)) {
        hclk = Some(frequency(f).ok_or_else(|| {
            format!("{name}: bad frequency {f} (a whole number with unit Hz, kHz or MHz)\n")
        })?);
    }
    let assembly = (program.describe)(hclk)
        .ok_or_else(|| format!("{name}: {HCLK}: the RCC model clocks this machine\n"))?;
    let mut files = Vec::new();
    for arg in args {
        if !arg.starts_with("--") {
            files.push(arg);
        } else if arg != "--stats"
            && arg != GDB_NO_WAIT
            && !OPTIONS.iter().any(|o| arg.starts_with(o))
        {
            return Err(format!("{name}: unknown option {arg}\n"));
        }
    }
    let (profile, views) = profile_options(name, args)?;
    let gdb = gdb_options(name, args)?;
    let budget = budget_option(name, args)?;
    let gpio = gpio_option(name, args)?;
    if gdb.is_some() && budget.is_some() {
        return Err(format!("{name}: {FOR} and {GDB} exclude each other\n"));
    }
    match files.as_slice() {
        [path] => Ok(Options {
            stats,
            exec: execution(name, args)?,
            regions: regions(name, args)?,
            assembly,
            profile,
            views,
            gdb,
            budget,
            gpio,
            path,
        }),
        _ => Err(format!("usage: {name} [--stats] <firmware.elf>\n")),
    }
}

/// The simulated-time budget of a run: it ends (exit status 0) when the guest has run that long without exiting.
const FOR: &str = "--for=";

/// `--gpio=<paths>` (pin-array paths, for example `--gpio=gpioh.pin,gpioa.pin`) taps the pins `<path>[0]`,
/// `<path>[1]`, ... of each path after the build and appends one line per level change of them to stderr when the
/// run ends, in time order: `SIM-GPIO pin=gpioh.pin[7] level=high at=4.217000ms`. It shows what the
/// firmware drives on the pins, for example on the board LEDs that the corpus examples signal through
/// (tools/gate/l4.py).
const GPIO: &str = "--gpio=";

/// The pin-array paths of `--gpio=` (the last option wins; a path given twice is traced once, at its first place),
/// or the message for a malformed value.
fn gpio_option<'a>(name: &str, args: &'a [String]) -> Result<Vec<&'a str>, String> {
    let Some(value) = args.iter().rev().find_map(|a| a.strip_prefix(GPIO)) else {
        return Ok(Vec::new());
    };
    if value.is_empty() {
        return Err(format!(
            "{name}: {GPIO}: expected pin-array paths (gpioh.pin)\n"
        ));
    }
    let mut paths = Vec::new();
    for path in value.split(',') {
        if path.is_empty() {
            return Err(format!("{name}: {GPIO}{value}: empty path\n"));
        }
        if !path.split('.').all(is_segment) {
            return Err(format!(
                "{name}: {GPIO}{value}: bad path {path} (letters, digits, _ and . only)\n"
            ));
        }
        if !paths.contains(&path) {
            paths.push(path);
        }
    }
    Ok(paths)
}

/// Whether `segment` is a segment of a pin-array path: one or more ASCII letters, digits, and `_`.
fn is_segment(segment: &str) -> bool {
    !segment.is_empty()
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// A traced pin of `--gpio=`: its name (`<path>[<n>]`), its digital level after the build, and its tap.
type Traced<T> = (String, Level, T);

/// Taps the pins `p[0]`, `p[1]`, ... of each path `p` through `tap` (the pin's digital level and its tap, or the
/// error of [`Machine::add_pin_tap`]) until the first unknown index; the message for a path with no pin `p[0]`,
/// with a pin of another kind than [`Drive`], or with a pin whose tap fails otherwise (the error's text).
fn gpio_taps<T>(
    paths: &[&str],
    mut tap: impl FnMut(&str) -> Result<(Level, T), PinError>,
) -> Result<Vec<Traced<T>>, String> {
    let mut traced = Vec::new();
    for path in paths {
        for n in 0_u32.. {
            let pin = format!("{path}[{n}]");
            match tap(&pin) {
                Ok((level, id)) => traced.push((pin, level, id)),
                Err(PinError::Unknown(_)) if n > 0 => break,
                Err(PinError::Unknown(_)) => return Err(format!("{GPIO}{path}: no pin {pin}")),
                Err(PinError::Kind(_)) => {
                    return Err(format!("{GPIO}{path}: {pin} is not a digital pin"));
                }
                Err(e) => return Err(format!("{GPIO}{path}: {e}")),
            }
        }
    }
    Ok(traced)
}

/// Taps the pins of the `--gpio=` `paths` on `m` with a [`PinRecorder`] each ([`gpio_taps`]). A failed path
/// fails the run before it starts, so no tap of it is used.
fn gpio_trace(m: &mut Machine, paths: &[&str]) -> Result<Vec<Traced<PinTapId>>, String> {
    gpio_taps(paths, |pin| {
        let start = m.pin_level::<Drive>(pin);
        start.and_then(|start| {
            let tap = m.add_pin_tap(pin, PinRecorder::<Drive>::new());
            tap.map(|tap| (Level::from(start), tap))
        })
    })
}

/// The `SIM-GPIO` lines of the `traced` pins of `m` ([`gpio_lines`] of their recorders).
///
/// # Panics
/// Never: [`gpio_trace`] plugs in a `PinRecorder<Drive>` as each traced tap.
fn gpio_report(m: &Machine, traced: &[Traced<PinTapId>]) -> String {
    gpio_lines(traced, |tap| {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: probe-typed-id (`gpio_trace` plugs in a `PinRecorder<Drive>` as this \
                      tap id)"
        )]
        let recorder = m
            .pin_tap::<PinRecorder<Drive>>(tap)
            .expect("a PinRecorder<Drive>");
        recorder.edges()
    })
}

/// The `SIM-GPIO` lines of the `traced` pins, whose taps' `edges` hold their resolutions (time, level): one line
/// per change of a pin's digital level from its previous one (the first from its level after the build), in time
/// order; the sort is stable, so ties come in the order of `traced` and a pin's own changes in the order of its
/// edges.
fn gpio_lines<'a, T: Copy>(
    traced: &[Traced<T>],
    edges: impl Fn(T) -> &'a [(Instant, Resolved)],
) -> String {
    let mut lines = Vec::new();
    for (pin, start, tap) in traced {
        let mut last = *start;
        for &(at, resolved) in edges(*tap) {
            let level = Level::from(resolved);
            if level != last {
                lines.push((at, gpio_line(pin, level, at)));
                last = level;
            }
        }
    }
    lines.sort_by_key(|&(at, _)| at);
    lines.into_iter().map(|(_, line)| line).collect()
}

/// `SIM-GPIO pin=<pin> level=high|low at=<ms>ms`, the time in milliseconds with six decimals (the instant's
/// picoseconds cut to whole nanoseconds).
fn gpio_line(pin: &str, level: Level, at: Instant) -> String {
    let ns = at.as_ps() / 1_000;
    let level = match level {
        Level::High => "high",
        Level::Low => "low",
    };
    format!(
        "SIM-GPIO pin={pin} level={level} at={}.{:06}ms\n",
        ns / 1_000_000,
        ns % 1_000_000
    )
}

/// The option that sets the fixed HCLK of the CPU-only machine (default 4 MHz, the U585 reset clock).
const HCLK: &str = "--hclk=";

/// The budget of `--for=<n>us|ms|s` (the last wins), or the message for a bad one.
fn budget_option(name: &str, args: &[String]) -> Result<Option<SimDuration>, String> {
    let Some(text) = args.iter().rev().find_map(|a| a.strip_prefix(FOR)) else {
        return Ok(None);
    };
    let bad =
        || format!("{name}: {FOR}{text}: bad duration (a whole number with unit us, ms or s)\n");
    let (digits, unit) = text.split_at(text.find(|c: char| !c.is_ascii_digit()).ok_or_else(bad)?);
    let ns_per_unit = match unit {
        "us" => 1_000,
        "ms" => 1_000_000,
        "s" => 1_000_000_000,
        _ => return Err(bad()),
    };
    digits
        .parse::<u64>()
        .ok()
        .filter(|&n| n > 0)
        .and_then(|n| n.checked_mul(ns_per_unit))
        .and_then(SimDuration::from_ns)
        .map(Some)
        .ok_or_else(bad)
}

/// The GDB server options: the TCP port on localhost, and not waiting for the debugger.
const GDB: &str = "--gdb=";
const GDB_NO_WAIT: &str = "--gdb-no-wait";

/// The GDB server of `--gdb=PORT` (the last wins), or the message for a bad port or `--gdb-no-wait` without it.
fn gdb_options(name: &str, args: &[String]) -> Result<Option<GdbOptions>, String> {
    let wait = !args.iter().any(|a| a == GDB_NO_WAIT);
    match args.iter().rev().find_map(|a| a.strip_prefix(GDB)) {
        Some(port) => Ok(Some(GdbOptions {
            port: number(name, GDB, port)?,
            wait,
        })),
        None if !wait => Err(format!("{name}: {GDB_NO_WAIT} needs {GDB}<port>\n")),
        None => Ok(None),
    }
}

/// The profile options (profiling.md "Command line and library"): the file to write and the views to print.
const PROFILE: &str = "--profile=";
const VIEWS: &str = "--profile-views=";

/// The file of `--profile=` and the views of `--profile-views=` (the last of each wins), or the message for an
/// unknown view or views without a file.
fn profile_options<'a>(
    name: &str,
    args: &'a [String],
) -> Result<(Option<&'a str>, Vec<View>), String> {
    let profile = args.iter().rev().find_map(|a| a.strip_prefix(PROFILE));
    let list = args.iter().rev().find_map(|a| a.strip_prefix(VIEWS));
    let mut views = Vec::new();
    for view in list.into_iter().flat_map(|l| l.split(',')) {
        let known = View::parse(view).ok_or_else(|| {
            let names = View::NAMES.map(|(n, _)| n).join(", ");
            format!("{name}: {VIEWS}{view}: unknown view (known: {names})\n")
        })?;
        views.push(known);
    }
    if profile.is_none() && list.is_some() {
        return Err(format!("{name}: {VIEWS} needs {PROFILE}<file>\n"));
    }
    Ok((profile, views))
}

/// HCLK and the `SysTick` reference clock (HCLK / 8) of the frequency written `<n>Hz`, `<n>kHz` or `<n>MHz`
/// (whole `n`, non-zero).
fn frequency(text: &str) -> Option<(Freq, Freq)> {
    let (digits, unit) = text.split_at(text.find(|c: char| !c.is_ascii_digit())?);
    let scale = match unit {
        "Hz" => 1,
        "kHz" => 1_000,
        "MHz" => 1_000_000,
        _ => return None,
    };
    let hz = digits.parse::<u64>().ok()?.checked_mul(scale)?;
    Freq::hz(hz).ok().zip(Freq::new(hz, 8).ok())
}

/// The options that set the execution mode (specs/architecture/execution.md "Concepts", "Lockstep").
const WORKERS: &str = "--workers=";
const INTERPRETER: &str = "--interpreter=";
const THRESHOLD: &str = "--threshold=";
const LOCKSTEP: &str = "--lockstep=";
/// The option that switches loop regions (an engine setting; guest behavior is the same either way).
const REGIONS: &str = "--regions=";

/// Every option with a value.
const OPTIONS: [&str; 11] = [
    FOR,
    GPIO,
    REGIONS,
    GDB,
    HCLK,
    WORKERS,
    INTERPRETER,
    THRESHOLD,
    LOCKSTEP,
    PROFILE,
    VIEWS,
];

/// The execution mode that the options in `args` set (the last of each wins), or the message for a bad value or a
/// contradiction (`--interpreter=off` with `--threshold=never`: nothing could run whole blocks). The defaults are
/// those of [`EngineConfig::production`]. With `--interpreter=off` every block is compiled before its first run and
/// the other options are irrelevant; `--workers=0` compiles on the main thread, `--lockstep=` applies with workers.
fn execution(name: &str, args: &[String]) -> Result<Execution, String> {
    let mut interpreter = true;
    for on in args.iter().filter_map(|a| a.strip_prefix(INTERPRETER)) {
        interpreter = match on {
            "on" => true,
            "off" => false,
            _ => return Err(format!("{name}: {INTERPRETER}{on}: expected on or off\n")),
        };
    }
    let (mut threshold, mut workers, mut lockstep) = (Some(NonZeroU32::MIN), 1, None);
    for arg in args {
        if let Some(n) = arg.strip_prefix(WORKERS) {
            workers = number(name, WORKERS, n)?;
        } else if let Some(k) = arg.strip_prefix(THRESHOLD) {
            threshold = match k {
                "never" => None,
                _ => Some(number(name, THRESHOLD, k)?),
            };
        } else if let Some(latency) = arg.strip_prefix(LOCKSTEP) {
            lockstep = Some(Lockstep {
                latency: number(name, LOCKSTEP, latency)?,
            });
        }
    }
    match (interpreter, threshold) {
        (false, None) => Err(format!(
            "{name}: the interpreter is off and the threshold is never: no block could run\n"
        )),
        (false, Some(_)) => Ok(Execution::Compile { warmup: None }),
        (true, None) => Ok(Execution::Interpret),
        (true, Some(threshold)) => Ok(Execution::Compile {
            warmup: Some(Warmup {
                threshold,
                compiler: match NonZeroU16::new(workers) {
                    None => Compiler::MainThread,
                    Some(count) => Compiler::Workers { count, lockstep },
                },
            }),
        }),
    }
}

/// Whether loop regions are on: `--regions=on|off` (the last wins), else the engine default.
fn regions(name: &str, args: &[String]) -> Result<bool, String> {
    let mut on = EngineConfig::default().regions();
    for v in args.iter().filter_map(|a| a.strip_prefix(REGIONS)) {
        on = match v {
            "on" => true,
            "off" => false,
            _ => return Err(format!("{name}: {REGIONS}{v}: expected on or off\n")),
        };
    }
    Ok(on)
}

/// The engine configuration of a run: the execution mode and loop regions.
fn engine_config(exec: Execution, regions: bool) -> EngineConfig {
    EngineConfig::default()
        .with_execution(exec)
        .with_regions(regions)
}

/// The recorder of a run (profiling.md "Choosing the instantiation"): a full one for `--profile` (which counts as
/// well), a counting one for `--stats` alone, none otherwise.
const fn recorder(stats: bool, profile: bool) -> Recorder {
    match (stats, profile) {
        (_, true) => Recorder::full(),
        (true, false) => Recorder::counting(),
        (false, false) => Recorder::off(),
    }
}

/// The number `text` of `option`, or the message naming the option (the type `T` bounds the range).
#[expect(
    clippy::map_err_ignore,
    reason = "the message names the option and the range; the parse error says nothing more a user needs"
)]
fn number<T: FromStr>(name: &str, option: &str, text: &str) -> Result<T, String> {
    text.parse()
        .map_err(|_| format!("{name}: {option}{text}: expected a whole number in range\n"))
}

/// Runs a firmware ELF on a board of assembly `A`, reading the file with `read`.
///
/// The arguments are `[--stats] [--workers=N] [--interpreter=on|off] [--threshold=K|never] [--lockstep=L]
/// [--regions=on|off] <firmware.elf>`.
/// With `--stats`, the run appends one line of machine and JIT counters (`SIM-STATS key=value ...`) and one line of
/// the core's end state (`SIM-CORE exception=<IPSR> lockup=<0|1>`: the running context's exception number, 0 in
/// Thread mode, and whether the core is locked up; `SIM-CORE unreadable: <why>` if the core could not be read) to
/// stderr; it builds the machine with a counting recorder ([`Recorder::counting`]), which counts the blocks entered
/// by chaining too (one counter update per chained block).
/// `--hclk=<n>Hz|kHz|MHz` sets the fixed HCLK of the CPU-only machine (default 4 MHz; the guest does the same
/// work, only simulated time changes).
/// The execution mode (specs/architecture/execution.md "Concepts") starts as [`EngineConfig::production`]:
/// `--interpreter=off` compiles every block before its first run, `--threshold=K|never` is the execution count at
/// which an interpreted block is queued for compilation (`K` ≥ 1), `--workers=N` the background compile threads (0:
/// the main thread compiles), `--lockstep=L` makes background compilation deterministic and slower (a virtual
/// worker of `L` guest cycles per job; for reproducing and measuring). A setting that the others make irrelevant is
/// ignored; a contradiction is an error. Every mode gives the same guest behavior.
/// `--for=<n>us|ms|s` ends the run with exit status 0 after that much simulated time if the guest has not exited by
/// then (for firmware that never exits, such as the corpus images of the L4 runner; not with `--gdb=`).
/// `--gpio=<paths>` appends a `SIM-GPIO` line per level change of the pins of the named pin arrays to stderr when
/// the run ends (see [`GPIO`]).
/// `--regions=on|off` switches loop regions (execution.md "Loop regions"; default: the engine's) for wall-clock A/B
/// runs; it never changes guest behavior.
///
/// `--gdb=<port>` serves one GDB connection at a time on `127.0.0.1:<port>` (`target remote :<port>`; the Remote
/// Serial Protocol of [`sim_gdb::Gdb`]). The core halts at the reset handler and the run waits for the debugger;
/// `--gdb-no-wait` lets the core run until a debugger connects, which halts it. A halted core (a breakpoint, a
/// step, Ctrl-C) blocks the run until the debugger resumes it; `D`, a closed connection or `k` (exit status 0)
/// end a debugging session.
///
/// `--profile=<file>` profiles the run and writes the profile (gzipped pprof, profiling.md "The pprof file") to `file`
/// when it ends; `--profile-views=<view>,…` also prints those views of it to stderr. See [`cli_signaled`] for
/// Ctrl-C.
///
/// `--help` anywhere in `args` prints the help text of the binary to stdout (exit status 0) and runs nothing.
pub fn cli<A: Assembly, E: Display>(
    args: &[String],
    read: impl Fn(&str) -> Result<Vec<u8>, E>,
) -> Outcome {
    until(
        &Program::of::<A>(),
        args,
        &|path| read(path).map_err(|e| e.to_string()),
        &|_| Ok(()),
    )
}

/// [`cli`] for a process: a `--profile` run handles Ctrl-C and SIGTERM (the signals of any other run keep their
/// default behavior).
///
/// The first one makes the run end at its next stop granule with the profile written and the
/// exit status 130; a second one, if the run does not end by then, exits at once with 130 (profiling.md "Command line
/// and library"). A process can install the handler once: a second call with `--profile` is an error.
pub fn cli_signaled<A: Assembly>(
    args: &[String],
    read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Outcome {
    signaled(&Program::of::<A>(), args, read)
}

fn signaled(
    program: &Program,
    args: &[String],
    read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
) -> Outcome {
    if let Some(help) = help_outcome(program, args) {
        return help;
    }
    let handled = args.iter().any(|a| a.starts_with(PROFILE));
    let install = |interrupt: &Interrupt| {
        if handled {
            ctrlc::set_handler(interrupt_handler(interrupt.clone(), std::process::exit))
                .map_err(|e| format!("cannot handle Ctrl-C: {e}"))?;
        }
        Ok(())
    };
    until(program, args, read, &install)
}

/// [`cli`] that hands `ready` the [`Interrupt`] of the machine once it is built, before the run starts.
///
/// Raising it
/// (from any thread) ends the run at its next stop granule (with the profile written) and the exit status is 130.
pub fn cli_until<A: Assembly>(
    args: &[String],
    read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    ready: &dyn Fn(&Interrupt),
) -> Outcome {
    until(&Program::of::<A>(), args, read, &|interrupt| {
        ready(interrupt);
        Ok(())
    })
}

fn until(
    program: &Program,
    args: &[String],
    read: &dyn Fn(&str) -> Result<Vec<u8>, String>,
    ready: &dyn Fn(&Interrupt) -> Result<(), String>,
) -> Outcome {
    if let Some(help) = help_outcome(program, args) {
        return help;
    }
    let name = program.name;
    let Options {
        stats,
        exec,
        regions,
        assembly,
        profile,
        views,
        gdb,
        budget,
        gpio,
        path,
    } = match options(program, args) {
        Ok(options) => options,
        Err(message) => return failed(message),
    };
    let (mut socket, probe) = match listen(gdb) {
        Ok(Some((socket, probe))) => (Some(socket), Some(probe)),
        Ok(None) => (None, None),
        Err(msg) => return failed(format!("{name}: {msg}\n")),
    };
    let file = read(path);
    let image = file.and_then(|bytes| {
        let image = Image::from_elf(&bytes).map_err(|e| e.to_string())?;
        Ok((image, bytes))
    });
    let rec = recorder(stats, profile.is_some());
    let config = (engine_config(exec, regions), rec);
    let booted =
        image.and_then(|(img, bytes)| boot(assembly, &img, config, probe).map(|b| (b, img, bytes)));
    let ((mut board, (id, core_reader)), image, bytes) = match booted {
        Ok(booted) => booted,
        Err(msg) => return failed(format!("{name}: {path}: {msg}\n")),
    };
    let traced = gpio_trace(board.machine(), &gpio);
    let interrupt = Interrupt::of(board.machine());
    let traced = match traced.and_then(|traced| ready(&interrupt).map(|()| traced)) {
        Ok(traced) => traced,
        Err(msg) => return failed(format!("{name}: {msg}\n")),
    };
    if profile.is_some() {
        start_profiler(board.machine(), path, (&image, &bytes));
    }
    let ended = run(board.machine(), &interrupt, socket.as_mut().zip(id), budget);
    drop(socket);
    let mut out = outcome(&board, (name, path), ended);
    if stats {
        out.stderr.extend(stats_line(board.machine()).bytes());
        out.stderr
            .extend(core_line(board.machine(), core_reader).bytes());
    }
    out.stderr
        .extend(gpio_report(board.machine(), &traced).bytes());
    if let Some(file) = profile {
        append(&mut out, name, write_profile(board.machine(), file, &views));
    }
    out
}

/// Appends the report `text` to the stderr of `out`, or the program `name`'s message to it and makes the status 2.
fn append(out: &mut Outcome, name: &str, report: Result<String, String>) {
    match report {
        Ok(text) => out.stderr.extend(text.bytes()),
        Err(msg) => {
            out.stderr.extend(format!("{name}: {msg}\n").bytes());
            out.code = 2;
        }
    }
}

/// What the run of `path` on `board` printed and how it `ended` (the exit code, or the message for the program
/// `name` to report with the semihosting error, if any).
fn outcome(
    board: &Board<MemConsole>,
    (name, path): (&str, &str),
    ended: Result<i32, String>,
) -> Outcome {
    let sh = board.semihosting();
    let mut out = Outcome {
        code: 2,
        stdout: sh.console().stdout.clone(),
        stderr: sh.console().stderr.clone(),
    };
    match (ended, sh.error()) {
        (Ok(code), _) => out.code = code.to_le_bytes()[0],
        (Err(msg), None) => out
            .stderr
            .extend(format!("{name}: {path}: {msg}\n").bytes()),
        (Err(msg), Some(e)) => out
            .stderr
            .extend(format!("{name}: {path}: {msg} (semihosting: {e})\n").bytes()),
    }
    out
}

/// Names the firmware `path` (`image`, parsed from the file `bytes`), adds the commit of this build to the
/// context (the profile covers the whole run from build).
fn start_profiler(m: &mut Machine, path: &str, (image, bytes): (&Image, &[u8])) {
    let mut profiler = m.profiler();
    let loaded = image.span().unwrap_or(0..0);
    let functions = functions(image.symbols());
    profiler.set_firmware(path, &firmware_id(image, bytes), loaded, &functions);
    profiler.add_context("commit", env!("SIM_GIT_COMMIT"));
}

/// The function symbols of an ELF as the profiler's symbols (profiling.md "Function symbols").
fn functions(symbols: &[sim_loader::Symbol]) -> Vec<Symbol> {
    symbols
        .iter()
        .filter(|s| s.kind == SymbolKind::Function)
        .map(|s| Symbol {
            name: s.name.clone(),
            addr: s.addr.get(),
            size: s.size,
        })
        .collect()
}

/// The identity of a firmware file in lower-case hex: its GNU build-id, or the SHA-256 of the file where it has
/// no build-id note (profiling.md "The pprof file").
fn firmware_id(image: &Image, file: &[u8]) -> String {
    let hash;
    let id = if let Some(id) = image.build_id() {
        id
    } else {
        hash = Sha256::digest(file);
        hash.as_slice()
    };
    id.iter()
        .flat_map(|b| [b >> 4, b & 15])
        .filter_map(|nibble| char::from_digit(u32::from(nibble), 16))
        .collect()
}

/// Writes the profile of the run to `file` and renders `views` of it, or the message for a file that
/// cannot be written.
fn write_profile(m: &mut Machine, file: &str, views: &[View]) -> Result<String, String> {
    let profiler = m.profiler();
    profiler
        .write(Path::new(file))
        .map_err(|e| format!("{file}: {e}"))?;
    let profile = profiler.collect();
    Ok(views.iter().map(|&v| render(&profile, v, file)).collect())
}

fn failed(stderr: String) -> Outcome {
    Outcome {
        code: 2,
        stdout: Vec::new(),
        stderr: stderr.into_bytes(),
    }
}

/// The ids of the probes [`boot`] plugs in after semihosting: the GDB probe's, if there is one, and the
/// [`CoreReader`]'s.
type Probes = (Option<ProbeId>, ProbeId);

/// The board built with the engine configuration and recorder `jit`, `image` loaded, the GDB probe `gdb` plugged in
/// if there is one, then the [`CoreReader`] of the core line; with the ids of both ([`Probes`]).
fn boot(
    assembly: Box<dyn Component>,
    image: &Image,
    (jit, recorder): (EngineConfig, Recorder),
    gdb: Option<Gdb<Replies>>,
) -> Result<(Board<MemConsole>, Probes), String> {
    let (mut board, ids) = Board::build(assembly, MemConsole::new(), jit, |o| {
        o.profiler(recorder);
        (gdb.map(|g| o.probe(g)), o.probe(CoreReader::default()))
    });
    board.load(image).map_err(|e| e.to_string())?;
    Ok((board, ids))
}

/// Starts the GDB server of `--gdb=`: the socket and the probe that writes to it (halting the core when it
/// attaches unless `--gdb-no-wait`), or the message for a port that cannot be listened on.
fn listen(gdb: Option<GdbOptions>) -> Result<Option<(GdbSocket, Gdb<Replies>)>, String> {
    let Some(GdbOptions { port, wait }) = gdb else {
        return Ok(None);
    };
    let (socket, replies) = GdbSocket::listen(port).map_err(|e| format!("{GDB}{port}: {e}"))?;
    let probe = Gdb::new(replies);
    Ok(Some((socket, if wait { probe } else { probe.no_wait() })))
}

/// Runs until the guest's exit request; its exit code, or 0 once the simulated-time `budget` is used up, or
/// [`INTERRUPTED`] when the [`Interrupt`] stops the run. Otherwise the run's end (`Ok(Halted)`, `Ok(Lockup)`) or
/// host-side error (`Err(..)`), with the PC and time. It is one `run_for` call: the interrupt ends it through the
/// machine's stop handle. With a GDB server the debugger holds the core while it is halted, and the run waits for
/// it ([`GdbSocket::drive`]).
fn run(
    m: &mut Machine,
    interrupt: &Interrupt,
    gdb: Option<(&mut GdbSocket, ProbeId)>,
    budget: Option<SimDuration>,
) -> Result<i32, String> {
    if let Some((socket, id)) = gdb {
        return socket.drive(m, id, interrupt);
    }
    match m.run_for(budget.unwrap_or(SimDuration::from_ps(u64::MAX))) {
        Ok(Exit::Stopped) => Ok(INTERRUPTED),
        exit => ended(m, exit).unwrap_or(Ok(0)),
    }
}

/// How the run ends with `exit` (`None`: it reached its time): the guest's exit code, or the message for any other
/// end with the PC and time. A stop request ([`Exit::Stopped`]) is the caller's to tell apart.
pub(crate) fn ended(m: &Machine, exit: Result<Exit, MachineError>) -> Option<Result<i32, String>> {
    match exit {
        Ok(Exit::TimeReached) => None,
        Ok(Exit::ProbeExit(code)) => Some(Ok(code)),
        stopped => {
            #[expect(
                clippy::expect_used,
                reason = "invariant-not-enforced: board-core-cortex-m (the core of every board assembly is a \
                          CortexM)"
            )]
            let pc = m.core::<CortexM>().expect("a Cortex-M core").registers().r[15];
            Some(Err(format!(
                "stopped: {stopped:?} at pc {pc:#010x}, {:?}",
                m.now()
            )))
        }
    }
}

/// `ICSR`, whose `VECTACTIVE` (bits [8:0]) is the exception number of the running context, as `IPSR`
/// [DDI0553 rB.z §D1.2.126 p.1675-1679].
const ICSR: u32 = 0xE000_ED04;
/// `DHCSR`, whose `S_LOCKUP` (bit 19) says whether the core is locked up [DDI0553 rB.z §D1.2.39 p.1531-1537].
const DHCSR: u32 = 0xE000_EDF0;
/// `DHCSR.S_LOCKUP`.
const S_LOCKUP: u32 = 1 << 19;

/// The probe of the core line ([`core_line`]): at its host request it reads `ICSR` and `DHCSR` as a debugger does
/// (the read of `DHCSR` clears its sticky `S_RETIRE_ST` and `S_RESET_ST`, as GDB's reads do, harmless after the
/// run). It keeps the words, or why it has none.
#[derive(Debug)]
struct CoreReader(Result<(u32, u32), String>);

impl Default for CoreReader {
    /// No words yet: the request was not delivered.
    fn default() -> Self {
        Self(Err("not read".to_owned()))
    }
}

impl Probe for CoreReader {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        let DebugEvent::HostRequest(_) = ev else {
            return ProbeAction::Pass;
        };
        let words = t
            .read_word(ICSR)
            .and_then(|icsr| Ok((icsr, t.read_word(DHCSR)?)));
        self.0 = words.map_err(|fault| fault.to_string());
        ProbeAction::Continue
    }
}

/// `SIM-CORE exception=<n> lockup=<0|1>`: the exception number of the context the run ended in (`ICSR.VECTACTIVE`,
/// the `IPSR`: 0 in Thread mode, 3 in the `HardFault` handler) and whether the core is locked up
/// (`DHCSR.S_LOCKUP`), for the L4 runner (a firmware that faults after its set-up ends in a fault handler or locked
/// up). The [`CoreReader`] `reader` reads both at the run's end: a host request and a run for no time, which
/// delivers it at the end instant and moves no time. A failure of that run is the line's reason.
///
/// # Panics
/// Never: [`boot`] plugs in a [`CoreReader`] as `reader`.
fn core_line(m: &mut Machine, reader: ProbeId) -> String {
    m.host_request(reader, b"core");
    let ended = m.run_for(SimDuration::ZERO);
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: probe-typed-id (`boot` plugs in a `CoreReader` as this probe id)"
    )]
    let words = &m.probe::<CoreReader>(reader).expect("a CoreReader").0;
    core_words(
        ended.as_ref().map(|_| ()).map_err(ToString::to_string),
        words,
    )
}

/// The core line of the words `(ICSR, DHCSR)` after the reading run `ended`, or of why there are none: the run's
/// failure, else the reader's.
fn core_words(ended: Result<(), String>, words: &Result<(u32, u32), String>) -> String {
    match (ended, words) {
        (Err(why), _) => format!("SIM-CORE unreadable: the run failed: {why}\n"),
        (Ok(()), Ok((icsr, dhcsr))) => format!(
            "SIM-CORE exception={} lockup={}\n",
            icsr & 0x1FF,
            u8::from(dhcsr & S_LOCKUP != 0)
        ),
        (Ok(()), Err(why)) => format!("SIM-CORE unreadable: {why}\n"),
    }
}

/// `SIM-STATS` with simulated time, CPU cycles and the run counters ([`Counter::RUN`]) of the recorder.
fn stats_line(m: &mut Machine) -> String {
    let counts = m.profiler().counts();
    let mut s = String::from("SIM-STATS");
    let time = [
        ("sim_ps", m.now().as_ps()),
        ("cpu_cycles", m.cpu_cycles().get()),
    ];
    let run = Counter::RUN.map(|c| (c.name(), counts[c]));
    for (key, value) in time.into_iter().chain(run) {
        s.extend([" ", key, "=", &value.to_string()]);
    }
    s.push('\n');
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use sim_periph::DigitalLevel;

    /// A resolution of digital level `digital`.
    const fn res(digital: DigitalLevel) -> Resolved {
        Resolved::new(digital)
    }

    const HIGH: Resolved = res(DigitalLevel::Clean(Level::High));
    const LOW: Resolved = res(DigitalLevel::Clean(Level::Low));

    fn ps(ps: u64) -> Instant {
        Instant::from_ps(ps)
    }

    #[test]
    fn a_gpio_line_gives_the_pin_the_level_and_the_time_in_ms_with_six_decimals() {
        assert_eq!(
            gpio_line("gpioh.pin[7]", Level::High, ps(4_217_000_999)),
            "SIM-GPIO pin=gpioh.pin[7] level=high at=4.217000ms\n",
            "the picoseconds cut to whole nanoseconds"
        );
        assert_eq!(
            gpio_line("a.p[0]", Level::Low, ps(1_234_567_890_123)),
            "SIM-GPIO pin=a.p[0] level=low at=1234.567890ms\n"
        );
        assert_eq!(
            gpio_line("a.p[0]", Level::Low, Instant::ZERO),
            "SIM-GPIO pin=a.p[0] level=low at=0.000000ms\n"
        );
    }

    #[test]
    fn the_gpio_lines_are_the_level_changes_in_time_order_ties_in_pin_and_edge_order() {
        let edges: [&[(Instant, Resolved)]; 3] = [
            &[(ps(3_000_000), HIGH), (ps(3_000_000), LOW)],
            &[(ps(1_000_000), LOW), (ps(3_000_000), HIGH)],
            &[(ps(2_000_000), HIGH)],
        ];
        let traced = [
            ("a[0]".to_owned(), Level::Low, 0),
            ("a[1]".to_owned(), Level::High, 1),
            ("b[0]".to_owned(), Level::Low, 2),
        ];
        assert_eq!(
            gpio_lines(&traced, |i: usize| edges[i]),
            "SIM-GPIO pin=a[1] level=low at=0.001000ms\n\
             SIM-GPIO pin=b[0] level=high at=0.002000ms\n\
             SIM-GPIO pin=a[0] level=high at=0.003000ms\n\
             SIM-GPIO pin=a[0] level=low at=0.003000ms\n\
             SIM-GPIO pin=a[1] level=high at=0.003000ms\n"
        );
    }

    #[test]
    fn a_gpio_edge_that_keeps_the_digital_level_prints_nothing() {
        let floats = [
            (ps(1_000), res(DigitalLevel::Floating { last: Level::High })),
            (
                ps(2_000),
                res(DigitalLevel::Contention { last: Level::High }),
            ),
            (ps(3_000), HIGH),
            (ps(4_000), LOW),
            (ps(5_000), res(DigitalLevel::Undefined { last: Level::Low })),
        ];
        let traced = [("p[0]".to_owned(), Level::High, ())];
        assert_eq!(
            gpio_lines(&traced, |()| &floats[..]),
            "SIM-GPIO pin=p[0] level=low at=0.000004ms\n",
            "only the change from the start level and its last clean level"
        );
        assert_eq!(gpio_lines(&traced, |()| &[]), "", "no change, no line");
    }

    /// The taps of `paths` on fake pins: `a.pin[0..3]` and `b.x[0]` of `Drive`, `k.pin[0]` of `Drive` and `k.pin[1]`
    /// of another kind, `h.pin[0]` no host pin; the pins probed, in order.
    fn fake_taps(paths: &[&str]) -> (Result<Vec<Traced<usize>>, String>, Vec<String>) {
        let mut probed = Vec::new();
        let taps = gpio_taps(paths, |pin| {
            probed.push(pin.to_owned());
            let id = probed.len();
            match pin {
                "a.pin[0]" | "a.pin[2]" | "b.x[0]" | "k.pin[0]" => Ok((Level::Low, id)),
                "a.pin[1]" => Ok((Level::High, id)),
                "k.pin[1]" => Err(PinError::Kind(pin.to_owned())),
                "h.pin[0]" => Err(PinError::NotHost(pin.to_owned())),
                _ => Err(PinError::Unknown(pin.to_owned())),
            }
        });
        (taps, probed)
    }

    #[test]
    fn the_gpio_probe_taps_each_index_up_to_the_first_unknown_one() {
        let (taps, probed) = fake_taps(&["a.pin", "b.x"]);
        let want = [
            ("a.pin[0]".to_owned(), Level::Low, 1),
            ("a.pin[1]".to_owned(), Level::High, 2),
            ("a.pin[2]".to_owned(), Level::Low, 3),
            ("b.x[0]".to_owned(), Level::Low, 5),
        ];
        assert_eq!(taps.unwrap(), want);
        assert_eq!(
            probed,
            [
                "a.pin[0]", "a.pin[1]", "a.pin[2]", "a.pin[3]", "b.x[0]", "b.x[1]"
            ]
        );
    }

    #[test]
    fn a_gpio_path_with_no_pin_0_or_a_pin_of_another_kind_is_an_error() {
        let (taps, probed) = fake_taps(&["a.pin", "c.pin", "b.x"]);
        assert_eq!(taps.unwrap_err(), "--gpio=c.pin: no pin c.pin[0]");
        assert_eq!(probed.last().unwrap(), "c.pin[0]", "the probe stops there");
        let (taps, _) = fake_taps(&["k.pin"]);
        assert_eq!(
            taps.unwrap_err(),
            "--gpio=k.pin: k.pin[1] is not a digital pin"
        );
        let (taps, _) = fake_taps(&["h.pin"]);
        assert_eq!(
            taps.unwrap_err(),
            "--gpio=h.pin: h.pin[0] is no host pin",
            "any other error of a tap by its text"
        );
    }

    #[test]
    fn a_gpio_path_the_machine_has_no_pin_of_fails_the_run_before_it_starts() {
        let elf = fault_elf(true);
        let read = |_: &str| Ok::<_, String>(elf.clone());
        let out = cli::<crate::tiny::Tiny, String>(
            &args(&["--for=1ms", "--stats", "--gpio=gpioh.pin", "fw.elf"]),
            read,
        );
        let stderr = String::from_utf8(out.stderr).unwrap();
        assert_eq!(
            (out.code, stderr.as_str()),
            (2, "tiny: --gpio=gpioh.pin: no pin gpioh.pin[0]\n"),
            "no run: no stats line"
        );
    }

    #[test]
    fn the_gpio_option_takes_the_paths_of_its_last_occurrence_each_once() {
        let paths = |a: &[&str]| gpio_option("p", &args(a)).unwrap().join(" ");
        assert_eq!(paths(&["fw.elf"]), "", "no option, no path");
        assert_eq!(
            paths(&["--gpio=gpioh.pin,gpioa.pin"]),
            "gpioh.pin gpioa.pin"
        );
        assert_eq!(
            paths(&["--gpio=a.pin", "fw.elf", "--gpio=b.pin"]),
            "b.pin",
            "the last option wins"
        );
        assert_eq!(
            paths(&["--gpio=b.pin,Soc_1.p2,b.pin,x"]),
            "b.pin Soc_1.p2 x",
            "a path given twice is traced once, at its first place"
        );
    }

    #[test]
    fn a_malformed_gpio_option_is_a_one_line_usage_error() {
        let error = |a: &str| gpio_option("p", &args(&[a])).unwrap_err();
        assert_eq!(
            error("--gpio="),
            "p: --gpio=: expected pin-array paths (gpioh.pin)\n"
        );
        assert_eq!(
            error("--gpio=gpioh.pin,"),
            "p: --gpio=gpioh.pin,: empty path\n"
        );
        assert_eq!(error("--gpio=,,"), "p: --gpio=,,: empty path\n");
        for (value, path) in [
            ("gpioh.pin[7]", "gpioh.pin[7]"),
            ("a.pin,gpio h.pin", "gpio h.pin"),
            ("gpioh..pin", "gpioh..pin"),
            ("a.pin,.pin", ".pin"),
            ("gpioh.pin.", "gpioh.pin."),
            ("gpioh-pin", "gpioh-pin"),
            ("gpi\u{f6}h.pin", "gpi\u{f6}h.pin"),
        ] {
            assert_eq!(
                error(&format!("--gpio={value}")),
                format!("p: --gpio={value}: bad path {path} (letters, digits, _ and . only)\n"),
                "{value}"
            );
        }
        let program = Program::of::<crate::tiny::Tiny>();
        let message = options(&program, &args(&["--gpio=", "fw.elf"]))
            .err()
            .unwrap();
        assert_eq!(
            message,
            "tiny: --gpio=: expected pin-array paths (gpioh.pin)\n"
        );
    }

    #[test]
    fn only_function_symbols_become_profiler_symbols() {
        let elf = |name: &str, addr, kind| sim_loader::Symbol {
            name: name.into(),
            addr: sim_types::Addr::new(addr),
            size: 8,
            kind,
        };
        let all = [
            elf("main", 0x0800_0101, SymbolKind::Function),
            elf("table", 0x2000_0000, SymbolKind::Object),
            elf("_estack", 0x2002_0000, SymbolKind::Other),
        ];
        let expected = Symbol {
            name: "main".into(),
            addr: 0x0800_0101,
            size: 8,
        };
        assert_eq!(functions(&all), [expected]);
    }

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn the_command_line_passes_regions_on_and_rejects_a_bad_value() {
        let program = Program::of::<crate::tiny::Tiny>();
        let good = args(&["--regions=on", "fw.elf"]);
        assert!(options(&program, &good).is_ok_and(|o| o.regions));
        let bad = args(&["--regions=2", "fw.elf"]);
        let message = options(&program, &bad).err().unwrap();
        assert!(message.contains("--regions=2: expected on or off"));
    }

    #[test]
    fn regions_follow_the_option_and_default_to_the_engine() {
        let default = EngineConfig::default().regions();
        assert_eq!(regions("p", &args(&["fw.elf"])), Ok(default));
        assert_eq!(regions("p", &args(&["--regions=on"])), Ok(true));
        assert_eq!(
            regions("p", &args(&["--regions=on", "--regions=off"])),
            Ok(false)
        );
        assert!(
            regions("p", &args(&["--regions=maybe"]))
                .unwrap_err()
                .contains("expected on or off")
        );
    }

    #[test]
    fn the_budget_is_a_whole_nonzero_duration_and_excludes_gdb() {
        let budget = |a: &[&str]| budget_option("p", &args(a));
        assert_eq!(budget(&["fw.elf"]), Ok(None));
        let ms = SimDuration::from_ps(1_000_000_000);
        assert_eq!(budget(&["--for=1ms"]), Ok(Some(ms)));
        assert_eq!(budget(&["--for=1000us"]), Ok(Some(ms)));
        assert_eq!(
            budget(&["--for=1ms", "--for=2s"]),
            Ok(Some(SimDuration::from_ps(2_000_000_000_000)))
        );
        for bad in [
            "--for=",
            "--for=5",
            "--for=ms",
            "--for=0s",
            "--for=1h",
            "--for=1.5s",
            "--for=18446744073709551615s",
            "--for=18446744073709551ms",
        ] {
            let message = budget(&[bad]).unwrap_err();
            assert!(message.contains("bad duration"), "{bad}: {message}");
        }
        let program = Program::of::<crate::tiny::Tiny>();
        let message = options(&program, &args(&["--for=0s", "fw.elf"]))
            .err()
            .unwrap();
        assert!(message.contains("--for=0s: bad duration"));
        let both = args(&["--for=1ms", "--gdb=1234", "fw.elf"]);
        let message = options(&program, &both).err().unwrap();
        assert!(message.contains("--for= and --gdb= exclude each other"));
    }

    /// `Compile` with a warm-up at `threshold` and `compiler`.
    fn warm(threshold: u32, compiler: Compiler) -> Execution {
        Execution::Compile {
            warmup: Some(Warmup {
                threshold: NonZeroU32::new(threshold).unwrap(),
                compiler,
            }),
        }
    }

    fn pool(count: u16, latency: Option<u32>) -> Compiler {
        Compiler::Workers {
            count: NonZeroU16::new(count).unwrap(),
            lockstep: latency.map(|latency| Lockstep { latency }),
        }
    }

    #[test]
    fn the_execution_options_default_to_production_and_each_arm_maps_to_its_mode() {
        let mode = |a: &[&str]| execution("t", &args(a));
        // Defaults: those of production.
        assert_eq!(mode(&[]), Ok(EngineConfig::production().execution()));
        // Interpreter on, threshold never: interpret only (workers and lockstep are irrelevant).
        assert_eq!(
            mode(&["--threshold=never", "--workers=3", "--lockstep=5"]),
            Ok(Execution::Interpret)
        );
        // Interpreter off: compile first, whatever the other options say.
        assert_eq!(
            mode(&["--interpreter=off", "--threshold=7", "--workers=2"]),
            Ok(Execution::Compile { warmup: None })
        );
        // Interpreter on with a threshold: a warm-up with workers, in lockstep if asked.
        assert_eq!(
            mode(&["--threshold=4", "--workers=2"]),
            Ok(warm(4, pool(2, None)))
        );
        assert_eq!(mode(&["--lockstep=1024"]), Ok(warm(1, pool(1, Some(1024)))));
    }

    #[test]
    fn zero_workers_compile_on_the_main_thread_and_drop_the_lockstep() {
        let mode = |a: &[&str]| execution("t", &args(a));
        assert_eq!(
            mode(&["--workers=0", "--lockstep=9"]),
            Ok(warm(1, Compiler::MainThread))
        );
    }

    #[test]
    fn the_last_execution_option_wins_and_the_interpreter_flags_apply_first() {
        let mode = |a: &[&str]| execution("t", &args(a));
        assert_eq!(
            mode(&[
                "--workers=3",
                "--workers=2",
                "--threshold=never",
                "--threshold=6"
            ]),
            Ok(warm(6, pool(2, None)))
        );
        // The last --interpreter= decides, wherever the other options stand.
        assert_eq!(
            mode(&["--interpreter=off", "--threshold=2", "--interpreter=on"]),
            Ok(warm(2, pool(1, None)))
        );
        assert_eq!(
            mode(&["--interpreter=on", "--threshold=2", "--interpreter=off"]),
            Ok(Execution::Compile { warmup: None })
        );
    }

    #[test]
    fn the_execution_options_reject_a_contradiction_and_bad_values_with_their_messages() {
        let mode = |a: &[&str]| execution("t", &args(a));
        assert_eq!(
            mode(&["--interpreter=off", "--threshold=never"]),
            Err(
                "t: the interpreter is off and the threshold is never: no block could run\n"
                    .to_owned()
            )
        );
        assert_eq!(
            mode(&["--interpreter=maybe"]),
            Err("t: --interpreter=maybe: expected on or off\n".to_owned())
        );
        assert!(mode(&["--workers=x"]).unwrap_err().contains("--workers="));
        assert!(
            mode(&["--threshold=0"])
                .unwrap_err()
                .contains("--threshold=")
        );
    }

    #[test]
    fn the_engine_config_carries_regions_and_execution() {
        let exec = EngineConfig::compile_first().execution();
        let on = engine_config(exec, true);
        assert!(on.regions());
        assert_eq!(on.execution(), exec);
        assert!(!engine_config(exec, false).regions());
    }

    /// PROF1-2: `--stats` builds counting, `--profile` full (with or without `--stats`), neither off.
    #[test]
    fn prof1_2_the_options_choose_the_recorder() {
        assert_eq!(recorder(false, false), Recorder::off());
        assert_eq!(recorder(true, false), Recorder::counting());
        assert_eq!(recorder(false, true), Recorder::full());
        assert_eq!(recorder(true, true), Recorder::full());
    }

    /// The help text of `--help` for a board without `--hclk=` (the `armcm33` block of signed-off help text, with
    /// the program and the sentence of `Tiny`).
    const TINY_HELP: &str = "\
Usage: tiny [options] <firmware.elf>

Run firmware on the test machine until it exits.

Options:
  --stats                  Print counters and the core end state to stderr.
  --for=<n>us|ms|s         End with status 0 after this simulated time.
  --gpio=<paths>           Print each level change of the pins of the named pin arrays (gpioh.pin).
  --gdb=<port>             Serve GDB on 127.0.0.1:<port>; halt at reset.
  --gdb-no-wait            With --gdb, run until a debugger connects.
  --profile=<file>         Write a pprof profile of the run to <file>.
                           View it with: sim profile show <file>
  --profile-views=<views>  Also print views to stderr: summary, mmio, models, irq, memory.
  --workers=<n>            Background compile threads (default 1; 0: main).
  --interpreter=on|off     Interpret blocks before compiling (default on).
  --threshold=<k>|never    Runs before a block is compiled (default 1).
  --lockstep=<l>           Compile deterministically, l dispatches per job
                           (default off).
  --regions=on|off         Loop regions (default on).

Exit status: the guest's (0 to 255), 2 for a bad command line or a run
that stops without an exit request, 130 after Ctrl-C with --profile.
";

    /// A reader that finds no file: a run that reads the firmware fails with this message, `--help` reads none.
    fn no_file(path: &str) -> Result<Vec<u8>, String> {
        Err(format!("no file {path}"))
    }

    #[test]
    fn d89a_help_prints_the_text_on_stdout_with_status_0_and_nothing_else() {
        let out = cli::<crate::tiny::Tiny, String>(&args(&["--help"]), no_file);
        assert_eq!(String::from_utf8(out.stdout).unwrap(), TINY_HELP);
        assert_eq!((out.code, out.stderr), (0, Vec::new()));
        let read = cli::<crate::tiny::Tiny, String>(&args(&["fw.elf"]), no_file);
        let want = format!(
            "{}: fw.elf: no file fw.elf\n",
            Program::of::<crate::tiny::Tiny>().name
        );
        assert_eq!(
            (read.code, String::from_utf8(read.stderr).unwrap()),
            (2, want)
        );
    }

    #[test]
    fn d89b_help_wins_over_the_other_arguments_and_runs_nothing() {
        let program = Program::of::<crate::tiny::Tiny>();
        for a in [
            &["--help", "fw.elf"][..],
            &["fw.elf", "--help"],
            &["--profile=p.pb.gz", "--help", "fw.elf"],
            &["--for=0s", "--hclk=4MHz", "--nope", "--help"],
        ] {
            for out in [
                signaled(&program, &args(a), &no_file),
                cli::<crate::tiny::Tiny, String>(&args(a), no_file),
            ] {
                let got = (out.code, String::from_utf8(out.stdout).unwrap(), out.stderr);
                assert_eq!(got, (0, TINY_HELP.to_owned(), Vec::new()), "{a:?}");
            }
        }
    }

    #[test]
    fn d89a_help_lists_hclk_only_with_fixed_clocks_and_gpio_in_every_board() {
        let base = Program::of::<crate::tiny::Tiny>();
        let hclk = "  --hclk=<n>Hz|kHz|MHz     Fix the HCLK (default 4 MHz).\n";
        let gpio = "  --gpio=<paths>           Print each level change of the pins of the named pin arrays \
                    (gpioh.pin).\n";
        let after_for = "  --for=<n>us|ms|s         End with status 0 after this simulated time.\n";
        let fixed = Program {
            describe: |_| Some(Box::new(crate::tiny::Tiny::default()) as Box<dyn Component>),
            ..Program::of::<crate::tiny::Tiny>()
        };
        let text = help(&base);
        assert!(!text.contains("--hclk="), "{text}");
        assert!(text.contains(&format!("{after_for}{gpio}")), "{text}");
        assert!(help(&fixed).contains(&format!("{after_for}{hclk}{gpio}")));
    }

    #[test]
    fn d89a_the_defaults_the_help_names_are_the_parser_s() {
        // `--workers` 1, `--interpreter` on, `--threshold` 1, `--lockstep` off, `--regions` on
        assert_eq!(execution("p", &[]), Ok(warm(1, pool(1, None))));
        assert_eq!(regions("p", &[]), Ok(true));
        let names = View::NAMES.map(|(n, _)| n).join(", ");
        let text = help(&Program::of::<crate::tiny::Tiny>());
        assert!(text.contains(&format!("stderr: {names}.\n")), "{text}");
    }

    /// An exit that unwinds with the status, so that the test sees it.
    fn exit_with(code: i32) -> ! {
        std::panic::panic_any(code)
    }

    #[test]
    fn the_first_signal_sets_the_flag_and_the_second_ends_the_process() {
        let m = Machine::build(&crate::tiny::Tiny::default()).unwrap();
        let interrupt = Interrupt::of(&m);
        let handler = interrupt_handler(interrupt.clone(), exit_with);
        handler();
        assert!(interrupt.is_raised());
        assert!(m.stop_handle().is_requested());
        let second = std::panic::catch_unwind(handler).unwrap_err();
        assert_eq!(second.downcast_ref::<i32>(), Some(&INTERRUPTED));
    }

    /// The reset handler at `0x0800_0040`: `udf #0`, a fault; `b .` after it at `0x0800_0042`.
    const FAULT: [u16; 2] = [0xDE00, 0xE7FE];

    /// A `Tiny` firmware whose reset handler faults: the `HardFault` handler is the `b .` (`handled`) or the faulting
    /// reset handler itself, so the fault escalates to a lockup.
    fn fault_elf(handled: bool) -> Vec<u8> {
        let hard_fault = if handled { 0x0800_0043 } else { 0x0800_0041 };
        let vectors = [0x2001_0000, 0x0800_0041, 0x0800_0043, hard_fault];
        let mut flash: Vec<u8> = vectors.iter().flat_map(|w: &u32| w.to_le_bytes()).collect();
        flash.resize(0x40, 0);
        flash.extend(FAULT.iter().flat_map(|h| h.to_le_bytes()));
        let mut b = sim_loader::test_elf::ElfBuilder::new(sim_loader::test_elf::EM_ARM);
        b.phs = vec![sim_loader::test_elf::Ph::load(
            0x0800_0000,
            0x0800_0000,
            &flash,
            0x44,
        )];
        b.build()
    }

    /// The core line of a `--stats` run of [`fault_elf`] for 1 ms.
    fn core_line_of(handled: bool) -> String {
        let elf = fault_elf(handled);
        let read = |_: &str| Ok::<_, String>(elf.clone());
        let out =
            cli::<crate::tiny::Tiny, String>(&args(&["--for=1ms", "--stats", "fw.elf"]), read);
        let stderr = String::from_utf8(out.stderr).unwrap();
        let line = stderr.lines().find(|l| l.starts_with("SIM-CORE"));
        line.expect(&stderr).to_owned()
    }

    #[test]
    fn the_core_line_shows_a_fault_handler_and_a_lockup() {
        assert_eq!(core_line_of(true), "SIM-CORE exception=3 lockup=0");
        assert_eq!(core_line_of(false), "SIM-CORE exception=3 lockup=1");
    }

    #[test]
    fn the_core_line_s_exception_is_the_ipsr_that_gdb_reads() {
        let (mut board, id) = Board::with_probe(
            crate::tiny::Tiny::default(),
            MemConsole::new(),
            EngineConfig::default(),
            Gdb::new(Vec::new()).no_wait(),
        );
        let image = Image::from_elf(&fault_elf(true)).unwrap();
        board.load(&image).unwrap();
        let m = board.machine();
        let ran = m.run_for(SimDuration::from_ps(1_000_000_000)).unwrap();
        assert_eq!(ran, Exit::TimeReached);
        m.host_request(id, &[0x03]);
        let halted = m.run_for(SimDuration::from_ps(1_000_000)).unwrap();
        assert_eq!(halted, Exit::Halted, "Ctrl-C halts the core");
        let before = m.probe::<Gdb<Vec<u8>>>(id).unwrap().sink().len();
        m.host_request(id, b"$g#67");
        m.run_for(SimDuration::ZERO).unwrap();
        let reply = String::from_utf8_lossy(&m.probe::<Gdb<Vec<u8>>>(id).unwrap().sink()[before..])
            .into_owned();
        let body = reply.strip_prefix("+$").expect(&reply);
        let xpsr = u32::from_str_radix(&body[16 * 8..17 * 8], 16)
            .unwrap()
            .swap_bytes();
        assert_eq!(
            format!("SIM-CORE exception={} lockup=0", xpsr & 0x1FF),
            core_line_of(true)
        );
    }

    /// A debug access where nothing answers at `DHCSR`, and every other word reads 0.
    struct NoDhcsr;

    impl DebugAccess for NoDhcsr {
        fn read(&mut self, a: sim_types::Addr, buf: &mut [u8]) -> Result<(), sim_types::MemFault> {
            buf.fill(0);
            if a.get() == DHCSR {
                Err(sim_types::MemFault { addr: a })
            } else {
                Ok(())
            }
        }

        fn write(&mut self, _: sim_types::Addr, _: &[u8]) -> Result<(), sim_types::MemFault> {
            Ok(())
        }

        fn now(&self) -> sim_types::Instant {
            sim_types::Instant::ZERO
        }

        fn wake_at(&mut self, _: sim_types::Instant) {}
    }

    #[test]
    fn a_core_line_without_words_says_why() {
        let mut reader = CoreReader::default();
        let time = || Ok(());
        assert_eq!(
            core_words(time(), &reader.0),
            "SIM-CORE unreadable: not read\n"
        );
        let action = reader.on_event(DebugEvent::HostRequest(b"core"), &mut NoDhcsr);
        assert_eq!(action, ProbeAction::Continue);
        assert_eq!(
            core_words(time(), &reader.0),
            "SIM-CORE unreadable: guest memory fault at 0xe000edf0\n"
        );
        let mut idle = NoDhcsr;
        idle.wake_at(idle.now());
        assert_eq!(
            idle.write(sim_types::Addr::new(ICSR), &[]),
            Ok(()),
            "the fake's rest"
        );
        assert_eq!(
            core_words(time(), &Ok((0x0000_0803, S_LOCKUP))),
            "SIM-CORE exception=3 lockup=1\n",
            "VECTACTIVE only"
        );
    }

    #[test]
    fn a_core_line_after_a_failed_reading_run_gives_the_run_s_error() {
        let failed = Err("the JIT failed".to_owned());
        assert_eq!(
            core_words(failed, &Ok((0x0000_0803, S_LOCKUP))),
            "SIM-CORE unreadable: the run failed: the JIT failed\n",
            "the run's failure, not the reader's earlier words"
        );
    }
}

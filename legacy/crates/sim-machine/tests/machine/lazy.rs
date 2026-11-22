//! Lazy reconciliation (laziness.md "Touched slots", "Consumed outputs").
//!
//! Touched slots walked in slot order on the live set, a run of pure reads that advances the time, and outputs
//! nothing consumes never evaluated.

use std::cell::Cell;

use sim_machine::{EngineConfig, Exit, Handle, Machine, ProbeId, Recorder, TakenWarnings};
use sim_periph::{Instant, Level, SimDuration};
use sim_profile::{Counter, RunCounts};

use crate::desc::TestBoard;
use crate::models::watch::Watch;
use crate::models::{Access, DEBUG, DHCSR, Script, Scripted};
use crate::support::{A, B, CYCLE_NS, Testbed, testbed_with, us};

/// The firmware's programs (firmware.s): arm the ticker and poll its pure register, then exit; arm it and spin.
const PURE_POLL: u32 = 36;
const ARM_SPIN: u32 = 37;

/// A machine with a core at 1 kHz and nothing else.
fn minimal() -> TestBoard {
    TestBoard::clocked(1_000).0
}

/// Emits one value on `out` 1 us after the start.
#[sim_regs_macro::model]
pub mod kick {
    use sim_periph::Stream;

    /// The kick's description.
    pub struct Kick {}

    struct Model {
        pub out: Stream<u16>,
    }

    impl Model {
        #[on(crate::models::from_one_us())]
        fn go(&mut self) {
            self.out.push(0);
        }
    }
}

/// Answers every value on `inp` with its `tag` on `out`.
#[sim_regs_macro::model]
pub mod pass {
    use sim_periph::{Sampled, Stream};

    /// The pass's description.
    pub struct Pass {
        /// What it answers.
        #[default(0)]
        tag: u16,
    }

    struct Model {
        pub inp: Sampled<Stream<u16>>,
        pub out: Stream<u16>,
    }

    impl Model {
        #[on(inp)]
        fn inp(&mut self, items: &[u16]) {
            for _ in items {
                self.out.push(*self.tag);
            }
        }
    }

    impl Pass {
        /// Answering with `tag`.
        pub(crate) fn tagged(tag: u16) -> Self {
            Self::builder().tag(tag).build()
        }
    }
}

/// Logs the values it receives on either input.
#[sim_regs_macro::model]
pub mod log {
    use sim_periph::{Sampled, State, Stream};

    /// The log's description.
    pub struct Log {}

    struct Model {
        log: State<Vec<u16>>,
        pub a: Sampled<Stream<u16>>,
        pub b: Sampled<Stream<u16>>,
    }

    impl Model {
        #[on(a)]
        fn a(&mut self, items: &[u16]) {
            self.log.extend_from_slice(items);
        }

        #[on(b)]
        fn b(&mut self, items: &[u16]) {
            self.log.extend_from_slice(items);
        }
    }

    impl Model {
        /// The values received, in order.
        pub(crate) fn values(&self) -> &[u16] {
            &self.log
        }
    }
}

/// Each hop of the events takes one sampling (ports.md "Sampled inputs"): the kick's value reaches both passes one
/// sampling later, where each answers in its own pass whatever its slot, and both answers reach the log one sampling
/// after that, where its reactions run in source order.
#[test]
fn each_hop_of_events_takes_one_instant_and_a_receiver_reacts_in_source_order() {
    let mut d = minimal();
    let low = d.part("low", pass::Pass::tagged(1));
    let kick = d.part("kick", kick::Kick::default());
    let high = d.part("high", pass::Pass::tagged(2));
    let log = d.part("log", log::Log::default());
    kick.out().to(low.inp());
    kick.out().to(high.inp());
    low.out().to(log.a());
    high.out().to(log.b());
    let mut m = d.build().unwrap();
    m.run_for(us(2)).unwrap();
    assert_eq!(
        m.model(log.handle(&m)).values(),
        [1, 2],
        "a (low's) before b (high's), whatever the slots"
    );
}

/// The hops of the loops of [`looped`].
const BUDGET: u32 = 8;

/// From 1 us on, its value output `q` is the inverse of its input `d` for [`BUDGET`] changes of `d`, then follows
/// it: wired to itself, a loop of [`BUDGET`] hops, one sampling each.
#[sim_regs_macro::model]
pub mod flip {
    use sim_periph::{Level, Sampled, State};

    /// The flip's description.
    pub struct Flip {}

    struct Model {
        on: State<bool>,
        #[default(super::BUDGET)]
        budget: State<u32>,
        pub d: Sampled<Level>,
    }

    impl Model {
        #[on(crate::models::from_one_us())]
        fn go(&mut self) {
            *self.on = true;
        }

        #[on(d)]
        fn d(&mut self) {
            *self.budget -= 1;
        }

        /// The inverse of `d` while on and in budget.
        #[must_use]
        pub fn q(&self) -> Level {
            Level::from(*self.on && (*self.budget > 0) != self.d.is_high())
        }
    }

    impl Model {
        /// The hops left.
        pub(crate) fn budget(&self) -> u32 {
            *self.budget
        }
    }
}

/// A [`flip::Flip`] wired to itself, with a probe; the machine, the flip and the probe.
fn looped() -> (Machine, Handle<flip::Flip>, ProbeId) {
    let mut d = minimal();
    let flip = d.part("flip", flip::Flip::default());
    flip.q().to(flip.d());
    let probe = d.probe(Scripted::new(Script::default()));
    let m = d.build().unwrap();
    let flip = flip.handle(&m);
    (m, flip, probe)
}

/// A loop through the model's own input takes one sampling per hop (ports.md "Sampled inputs"): the timer's change
/// at 1 us reaches the input at the sampling one picosecond later, and each reaction takes one hop; no round bound,
/// no oscillation.
#[test]
fn a_loop_through_its_own_input_takes_one_instant_per_hop() {
    let (mut m, flip, _) = looped();
    m.run_for(us(1)).unwrap();
    assert_eq!(
        m.model(flip).budget(),
        BUDGET,
        "the first hop comes one sampling after the timer"
    );
    m.run_for(SimDuration::from_ps(3)).unwrap();
    assert_eq!(
        m.model(flip).budget(),
        BUDGET - 3,
        "three samplings, three hops"
    );
    m.run_for(us(1)).unwrap();
    assert_eq!(m.model(flip).budget(), 0, "settled");
}

/// A loop in flight when a run ends goes on in the next run: the instant of a host request in between has nothing
/// due and changes nothing, and the loop's hops follow one per sampling as in one run.
#[test]
fn a_loop_in_flight_at_the_end_of_a_run_goes_on_in_the_next() {
    let (mut m, flip, probe) = looped();
    m.run_for(SimDuration::from_ps(1_000_003)).unwrap();
    let in_flight = m.model(flip).budget();
    m.host_request(probe, b"nudge");
    m.run_for(SimDuration::from_ps(1)).unwrap();
    assert_eq!(m.model(flip).budget(), in_flight - 1, "the next hop");
    m.run_for(us(1)).unwrap();
    assert_eq!((in_flight, m.model(flip).budget()), (BUDGET - 3, 0));
}

thread_local! {
    /// The calls of [`counted::Counted`]'s output method on this thread.
    static CALLS: Cell<u32> = const { Cell::new(0) };
}

/// Goes high 1 us after the start; counts the calls of its output method in [`CALLS`].
#[sim_regs_macro::model]
pub mod counted {
    use sim_periph::{Level, State};

    use super::CALLS;

    /// The model's description.
    pub struct Counted {}

    struct Model {
        on: State<bool>,
    }

    impl Model {
        #[on(crate::models::from_one_us())]
        fn go(&mut self) {
            *self.on = true;
        }

        /// High once on; counts its calls.
        #[must_use]
        pub fn q(&self) -> Level {
            CALLS.with(|c| c.set(c.get() + 1));
            Level::from(*self.on)
        }
    }
}

/// How often the machine evaluated the output of a [`counted::Counted`] that changes once, wired to a watcher (or
/// not).
fn evaluations(wired: bool) -> u32 {
    CALLS.with(|c| c.set(0));
    let mut d = minimal();
    let counted = d.part("counted", counted::Counted::default());
    let watch = d.part("watch", Watch::default());
    if wired {
        counted.q().to(watch.a());
    }
    let mut m = d.build().unwrap();
    m.run_for(us(2)).unwrap();
    assert_eq!(m.model(watch.handle(&m)).log().len(), usize::from(wired));
    CALLS.with(Cell::get)
}

#[test]
fn outputs_nothing_consumes_are_never_evaluated() {
    assert!(evaluations(true) >= 2, "at start and after its timer");
    assert_eq!(evaluations(false), 0);
}

/// Where the ticker sits (the firmware's `TICKER`).
const TICKER: u32 = 0x4000_3000;
/// Its timer's delay (the firmware's ARM value), in ps.
const DELAY_PS: u64 = 100_000;

/// `COUNT` (0x0) and the write-only `ARM` (0x4) of [`ticker::Ticker`]; values in the model's cells.
macro_rules! ticker_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            COUNT @ 0x0 reset 0x0 { V @ 0:32 rw; }
            ARM @ 0x4 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A device with a pure-read register `COUNT` (its timer's expiries) and a write-only `ARM` (raises `armed` and
/// starts the timer, which counts and lowers `armed` [`DELAY_PS`] later).
#[sim_regs_macro::model(regs = ticker_regs, unmapped = Fault)]
pub mod ticker {
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{Level, SimDuration, State};

    use super::DELAY_PS;

    /// The ticker's description.
    pub struct Ticker {}

    struct Model {
        count: State<u32>,
        armed: State<bool>,
        tick: Stamp,
    }

    impl Model {
        #[on(Step::events(&self.tick))]
        fn tick(&mut self) {
            *self.count += 1;
            *self.armed = false;
        }

        /// High from a write of `ARM` to the timer's expiry.
        #[must_use]
        pub fn armed(&self) -> Level {
            Level::from(*self.armed)
        }

        /// A pure read.
        #[read(COUNT.V)]
        fn count_read(&self) -> u32 {
            *self.count
        }

        #[write(ARM.V)]
        fn arm_written(&mut self) {
            *self.armed = true;
            self.tick.record_after(SimDuration::from_ps(DELAY_PS));
        }
    }

    impl Model {
        /// The expiries so far.
        pub(crate) fn expiries(&self) -> u32 {
            *self.count
        }
    }
}

/// The firmware's test machine with a ticker at [`TICKER`], its `armed` output wired to a watcher (if `wired`), and
/// a probe that enables halting debug (the guest's `BKPT` then halts the core and tells the probe the time).
fn ticker_machine(
    program: u32,
    wired: bool,
    jit: EngineConfig,
) -> (Testbed, Handle<ticker::Ticker>, Handle<Watch>, ProbeId) {
    let mut handles = None;
    let t = testbed_with(program, jit, |d, _| {
        d.profiler(Recorder::counting());
        let ticker = d.mapped("ticker", ticker::Ticker::default(), TICKER, 0x10);
        let watch = d.part("watch", Watch::default());
        if wired {
            ticker.armed().to(watch.a());
        }
        let probe = d.probe(Scripted::new(Script {
            writes: vec![(DHCSR, DEBUG)],
            ..Script::default()
        }));
        handles = Some((ticker, watch, probe));
    });
    let (ticker, watch, probe) = handles.unwrap();
    let (ticker, watch) = (ticker.handle(&t.m), watch.handle(&t.m));
    (t, ticker, watch, probe)
}

/// The guest arms the ticker (a touched slot: the write must run its instant) and polls `COUNT` (pure reads
/// only), whose value changes in a timer handler that is due exactly when the run ends.
#[test]
fn a_write_runs_its_instant_and_an_entry_due_by_a_runs_end_is_fired_at_its_time() {
    let (mut t, ticker, watch, _) = ticker_machine(PURE_POLL, true, EngineConfig::default());
    assert_eq!(t.m.run_for(us(10)).unwrap(), Exit::Halted);
    let log = t.m.model(watch).log();
    assert_eq!(log.len(), 2, "armed, then lowered: {log:?}");
    assert_eq!((log[0].1, log[1].1), (true, false), "{log:?}");
    assert_eq!(
        log[1].0 - log[0].0,
        DELAY_PS,
        "the write's effect shows at the write's time, the timer's at its time"
    );
    assert_eq!(t.word(B), 1, "the guest saw the expiry");
    let seen_ps = u64::from(t.word(A)) * 1000;
    assert!(
        (log[1].0..log[1].0 + 1_000_000).contains(&seen_ps),
        "seen right after the expiry: {seen_ps} vs {log:?}"
    );
    assert_eq!(t.m.model(ticker).expiries(), 1);
}

/// A run of pure reads, then a `BKPT`: the probe is told a time that is not before the last read. A view's call
/// can't see its time, so the test reads the time from outside: the probe is told the instant of the core's
/// position at the `BKPT` (its cycles at 100 MHz), which comes after its last read, and the machine stands there.
#[test]
fn a_run_of_pure_reads_advances_the_time() {
    let (mut t, _, _, probe) = ticker_machine(PURE_POLL, false, EngineConfig::default());
    assert_eq!(t.m.run_for(us(10)).unwrap(), Exit::Halted);
    let stamped = u64::from(t.word(A)) * 1000;
    assert!(stamped > DELAY_PS, "the guest's stamp after the expiry");
    let at_bkpt = t.m.cpu_cycles().get() * CYCLE_NS * 1000;
    let log = &t.m.probe::<Scripted>(probe).unwrap().log;
    let halted = log.iter().find(|(_, event)| event == "Halted");
    let halted = halted.unwrap_or_else(|| panic!("{log:?}")).0;
    assert_eq!(
        (halted, t.m.now().as_ps()),
        (at_bkpt, at_bkpt),
        "the halt and the machine at the core's position, {} ps after the stamp",
        at_bkpt - stamped
    );
}

/// The changes of an output nothing consumes are not listed: no commit phase for them, no delivery.
#[test]
fn the_changes_of_an_unconsumed_output_are_not_committed() {
    let counters = |wired| {
        let (mut t, ..) = ticker_machine(ARM_SPIN, wired, EngineConfig::default());
        t.m.run_for(us(1)).unwrap();
        t.m.profiler().counts()
    };
    let (wired, unwired) = (counters(true), counters(false));
    assert!(
        wired[Counter::Deliveries] > unwired[Counter::Deliveries],
        "{wired:?} {unwired:?}"
    );
    assert!(
        wired[Counter::Commits] > unwired[Counter::Commits],
        "{wired:?} {unwired:?}"
    );
}

/// Where the poke sits.
const POKE: u32 = 0x4000_3100;
/// Its write-only registers: emit on the unconsumed `out`; count a note (changes nothing else); set the level
/// (bit 0) of the value output `lvl`; start a timer due at once; raise a model warning.
const EMIT: u32 = 0x0;
const NOTE: u32 = 0x4;
const LEVEL: u32 = 0x8;
const ZERO: u32 = 0xC;
const WARN: u32 = 0x10;

/// Write-only registers of [`poke::Poke`] at [`EMIT`] .. [`WARN`]; the values live in the model's cells.
macro_rules! poke_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            EMIT @ 0x0 reset 0x0 { V @ 0:32 rw; }
            NOTE @ 0x4 reset 0x0 { V @ 0:32 rw; }
            LEVEL @ 0x8 reset 0x0 { V @ 0:32 rw; }
            ZERO @ 0xC reset 0x0 { V @ 0:32 rw; }
            WARN @ 0x10 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A device whose register writes are handlers with different effects on the instant they run in.
#[sim_regs_macro::model(regs = poke_regs, unmapped = Fault)]
pub mod poke {
    use sim_periph::model::Effects;
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{FieldWrite, Level, SimDuration, State, Stream};
    use sim_regs_macro::ModelWarning;

    /// The warning of a write of `WARN`.
    #[derive(Debug, ModelWarning)]
    pub enum PokeWarning {
        /// `WARN` was written.
        Warned,
    }

    /// The poke's description.
    pub struct Poke {}

    struct Model {
        level: State<bool>,
        notes: State<u32>,
        /// The instants (ps) the timer started by `ZERO` expired.
        fired: State<Vec<u64>>,
        zero: Stamp,
        /// The instant of the last expiry.
        at: Stamp,
        pub out: Stream<u16>,
    }

    impl Model {
        /// The level `LEVEL` set.
        #[must_use]
        pub fn lvl(&self) -> Level {
            Level::from(*self.level)
        }

        #[on(Step::events(&self.zero))]
        fn zero(&mut self) {
            self.at.record();
            self.fired.push(self.at.expect("recorded").as_ps());
        }

        #[write(EMIT.V)]
        fn emit_written(&mut self) {
            self.out.push(1);
        }

        #[write(NOTE.V)]
        fn note_written(&mut self) {
            *self.notes += 1;
        }

        #[write(LEVEL.V)]
        fn level_written(&mut self, req: FieldWrite<PokeLevel, u32>) {
            *self.level = req.written() & 1 == 1;
        }

        #[write(ZERO.V)]
        fn zero_written(&mut self) {
            self.zero.record_after(SimDuration::ZERO);
        }

        #[write(WARN.V)]
        fn warn_written(&mut self, fx: &mut Effects) {
            fx.warn(PokeWarning::Warned);
        }
    }

    impl Model {
        /// The notes counted.
        pub(crate) fn notes(&self) -> u32 {
            *self.notes
        }

        /// The instants (ps) the timer expired.
        pub(crate) fn fired(&self) -> Vec<u64> {
            self.fired.to_vec()
        }

        /// The items `out` still keeps.
        pub(crate) fn kept(&self) -> Vec<u16> {
            self.out.since(0).to_vec()
        }
    }
}

/// What a run leaves of a poke machine.
#[derive(Debug, PartialEq)]
struct Poked {
    notes: u32,
    fired: Vec<u64>,
    watched: Vec<(u64, bool, bool)>,
    /// What the watcher's input `a` holds.
    level: Level,
    warnings: TakenWarnings,
    now: Instant,
    counters: RunCounts,
}

/// The firmware's test machine with a ticker (the program polls it, then halts) and a poke whose `lvl` is wired to
/// a watcher; the probe, once the core halted, writes the `(register, value)` pairs `accesses`, one after the
/// other. What is observable, and the items the poke's `out` keeps after it.
fn poked(accesses: &[(u32, u32)]) -> (Poked, Vec<u16>) {
    let mut handles = None;
    let mut t = testbed_with(PURE_POLL, EngineConfig::default(), |d, _| {
        d.profiler(Recorder::counting());
        d.mapped("ticker", ticker::Ticker::default(), TICKER, 0x10);
        let poke = d.mapped("poke", poke::Poke::default(), POKE, 0x20);
        let watch = d.part("watch", Watch::default());
        poke.lvl().to(watch.a());
        let halted = accesses
            .iter()
            .map(|&(register, value)| Access::Write(POKE + register, value))
            .collect();
        d.probe(Scripted::new(Script {
            writes: vec![(DHCSR, DEBUG)],
            halted,
            ..Script::default()
        }));
        handles = Some((poke, watch));
    });
    let (poke, watch) = handles.unwrap();
    let (poke, watch) = (poke.handle(&t.m), watch.handle(&t.m));
    assert_eq!(t.m.run_for(us(10)).unwrap(), Exit::Halted);
    let model = t.m.model(poke);
    let kept = model.kept();
    let poked = Poked {
        notes: model.notes(),
        fired: model.fired(),
        watched: t.m.model(watch).log().to_vec(),
        level: t.m.model(watch).a_level(),
        warnings: t.m.take_warnings(),
        now: t.m.now(),
        counters: t.m.profiler().counts(),
    };
    (poked, kept)
}

/// `poked`, and the items left over in the poke's `out` (none).
fn poked_emptied(accesses: &[(u32, u32)]) -> Poked {
    let (observed, kept) = poked(accesses);
    assert_eq!(kept, Vec::<u16>::new(), "emptied at the instant's end");
    observed
}

#[test]
fn handlers_that_change_nothing_the_instant_delivers_leave_no_trace() {
    let p = poked_emptied(&[(NOTE, 1), (NOTE, 1), (NOTE, 1)]);
    assert_eq!(p.notes, 3, "the handlers ran");
    assert_eq!(p.watched, [], "nothing delivered");
    assert_eq!(p.warnings, TakenWarnings::default());
}

#[test]
fn an_unconsumed_stream_output_is_emptied_at_the_end_of_a_clean_looking_instant() {
    // The poke's `out` is wired to nothing: no receiver samples it, so the stream must not keep the item.
    let p = poked_emptied(&[(EMIT, 1), (EMIT, 1)]);
    assert_eq!(p.watched, []);
}

#[test]
fn a_warning_of_a_handler_that_changed_nothing_else_is_stamped_with_its_instant() {
    let p = poked_emptied(&[(WARN, 1), (NOTE, 1), (WARN, 1)]);
    let kept = &p.warnings.kept;
    assert_eq!(kept.len(), 2, "{kept:?}");
    assert!(
        kept.iter().all(|w| w.time == p.now),
        "{kept:?} at {:?}",
        p.now
    );
}

/// The watcher's input is handed the net change of the instant (a delivery): it keeps it for its sampling one root
/// edge later, where its reaction would run (ports.md "Sampled inputs"), and time stands still while the core is
/// halted, so the input holds its last sampled value.
#[test]
fn a_value_output_that_changed_and_came_back_in_one_instant_delivers_nothing() {
    let back = poked_emptied(&[(LEVEL, 1), (LEVEL, 0)]);
    let changed = poked_emptied(&[(LEVEL, 1)]);
    let deliveries = |p: &Poked| p.counters[Counter::Deliveries];
    assert_eq!(
        deliveries(&changed),
        deliveries(&back) + 1,
        "A, B, A: no net change; A: one delivery"
    );
    assert_eq!(
        (back.level, changed.level),
        (Level::Low, Level::Low),
        "kept for the sampling"
    );
    assert_eq!(changed.watched, [], "its reaction waits for the sampling");
}

#[test]
fn a_timer_started_due_now_by_a_write_fires_in_that_instant() {
    let p = poked_emptied(&[(ZERO, 1)]);
    assert_eq!(*p.fired, [p.now.as_ps()], "at the write's time");
}

/// An inverter whose value output `q` is the inverse of its polled input `d`: wired to itself, a cycle of
/// derivations that the static wiring and the reset values close.
#[sim_regs_macro::model]
pub mod inverter {
    use sim_periph::{Level, Polled};

    /// The inverter's description.
    pub struct Inverter {}

    struct Model {
        pub d: Polled<Level>,
    }

    impl Model {
        /// The inverse of `d`.
        #[must_use]
        pub fn q(&self) -> Level {
            Level::from(!self.d.is_high())
        }
    }
}

/// PROF1-24-new-fails: a machine that fails to build (a cycle of derivations, ports.md "Cycles") fails with the same
/// error under every recorder (the counts of the failed build go with it).
#[test]
fn prof1_24_a_failing_build_fails_alike_in_every_recorder() {
    let build = |recorder: Recorder| {
        let mut d = minimal();
        let inverter = d.part("inverter", inverter::Inverter::default());
        inverter.q().to(inverter.d());
        d.profiler(recorder);
        d.build().map(drop).map_err(|e| e.to_string())
    };
    let off = build(Recorder::off());
    assert!(
        off.as_ref()
            .is_err_and(|e| e.contains("form a cycle through inverter")),
        "{off:?}"
    );
    for recorder in [Recorder::counting(), Recorder::full()] {
        assert_eq!(build(recorder), off, "{recorder:?}");
    }
}

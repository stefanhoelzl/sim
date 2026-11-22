//! Each run counter of a counting recorder counts exactly its events.
//!
//! The rules: profiling.md "Choosing the instantiation", "The engine's counters"; memory-access.md "Invalidation".
//! Each test makes `n` events of one kind and compares the whole `RunCounts`: before and after the events, or of the
//! same firmware with and without them. That counter grows by `n`, and every other one by what the event is by
//! definition as well (a commit of a level is a delivery too, a timer fires it), or not at all. The model events run
//! on a machine whose core has no clock, so nothing else happens; the CPU's run hand-assembled Thumb firmware.

use sim_iface::{DigitalLevel, Drive, Resolved};
use sim_machine::{
    EngineConfig, HostPin, Interest, Machine, Memory, PinNet, PinRecorder, Recorder, Tap,
};
use sim_periph::{Instant, Level, SimDuration};
use sim_profile::{Counter, RunCounts};

use crate::desc::{Held, TestBoard};
use crate::models::{clock_gate, copier};
use once::Once;
use reader::Reader;
use taker::Taker;
use ticker::{Kind, Ticker};
use unvisited::Unvisited;

/// The window of the [`Taker`].
const TAKER: u32 = 0x4000_0000;
/// The window of the processor clock's gate (closed: the core has no clock).
const GATE: u32 = 0x4000_0800;
/// The period of a [`Ticker`].
const PERIOD_NS: u64 = 100;

/// Fires `left` times, every [`PERIOD_NS`] from [`PERIOD_NS`] on, and does what its [`Kind`] says.
#[sim_regs_macro::model]
pub mod ticker {
    use sim_periph::model::Effects;
    use sim_periph::time::{Step, Timeline, TimelineExt};
    use sim_periph::{
        Bus, Clock, ClockEnable, Instant, Level, MasterAccess, Size, State, Stream,
        access::NeutralAttrs,
    };
    use sim_types::Addr;

    use super::{PERIOD_NS, TAKER};
    use crate::models::hz;

    /// What a [`Ticker`] does at each tick besides firing.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub(crate) enum Kind {
        /// Nothing.
        Quiet,
        /// Pushes an item into `go` (an event).
        Event,
        /// Toggles its `level` output.
        Level,
        /// Toggles its `clock` output (on and off).
        Clock,
        /// Writes a word to the taker's `DATA` through the bus (a DMA-like master on the generic path, its action
        /// taking the bus until phase 5's transfer masters): `left` at the first tick, one less at each further one.
        Write,
    }

    /// The ticker's description.
    pub struct Ticker {
        #[default(Kind::Quiet)]
        kind: Kind,
        /// How many times it fires.
        #[default(0)]
        left: u32,
    }

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        /// The ticks so far.
        fired: State<u32>,
        high: State<bool>,
        pub go: Stream<()>,
    }

    impl Model {
        /// True from the next tick on; never once it fired `left` times.
        fn tick_due(&self) -> impl Timeline<Value = bool> {
            if *self.fired < *self.left {
                let at = (u64::from(*self.fired) + 1) * PERIOD_NS * 1_000;
                Step::now(false).then_at(Instant::from_ps(at), true).left()
            } else {
                Step::now(false).right()
            }
        }

        #[on(self.tick_due())]
        fn tick(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {
            match *self.kind {
                Kind::Quiet => {}
                Kind::Event => self.go.push(()),
                Kind::Level | Kind::Clock => *self.high = !*self.high,
                Kind::Write => {
                    let access = MasterAccess {
                        addr: Addr::new(TAKER),
                        size: Size::Word,
                        now: fx.instant(),
                        attrs: NeutralAttrs::PRIVILEGED,
                    };
                    bus.on(())
                        .write(access, *self.left - *self.fired)
                        .unwrap_or(());
                }
            }
            *self.fired += 1;
        }

        /// High after an odd number of toggles.
        #[must_use]
        pub fn level(&self) -> Level {
            Level::from(*self.high)
        }

        /// 1 MHz while high, off while low.
        #[continuous]
        pub fn clock(&self) -> Clock {
            hz(1_000_000).gate(ClockEnable::from(*self.high))
        }
    }

    impl Ticker {
        /// Of `kind`, firing `left` times.
        pub(crate) fn of(kind: Kind, left: u32) -> Self {
            Self::builder().kind(kind).left(left).build()
        }
    }
}

/// The registers of a [`Taker`]: `DATA` (0x0), a write appends the word to the taker's.
macro_rules! taker_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DATA @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// Takes what a [`Ticker`] gives: its events, its level, its clock, and the words written to `DATA`.
#[sim_regs_macro::model(regs = taker_regs)]
pub mod taker {
    use sim_periph::{Clock, FieldWrite, Level, Polled, Sampled, State, Stream};

    /// The taker's description.
    pub struct Taker {}

    struct Model {
        events: State<u32>,
        levels: State<u32>,
        words: State<Vec<u32>>,
        pub go: Sampled<Stream<()>>,
        pub level: Sampled<Level>,
        pub clk: Polled<Clock>,
    }

    impl Model {
        #[on(go)]
        fn went(&mut self, items: &[()]) {
            for () in items {
                *self.events += 1;
            }
        }

        #[on(level)]
        fn level_changed(&mut self) {
            *self.levels += 1;
        }

        #[write(DATA.V)]
        fn data(&mut self, req: FieldWrite<TakerData, u32>) {
            self.words.push(req.written());
        }
    }

    impl Model {
        /// The events it took.
        pub(crate) fn events(&self) -> u32 {
            *self.events
        }

        /// The changes of `level` it took.
        pub(crate) fn levels(&self) -> u32 {
            *self.levels
        }

        /// The words written to `DATA`, in order.
        pub(crate) fn words(&self) -> &[u32] {
            &self.words
        }
    }
}

/// A machine whose core has no clock (its gate stays closed), with a [`Ticker`] of `kind` firing `n` times and the
/// [`Taker`], `wire`d.
fn still(
    kind: Kind,
    n: u32,
    wire: impl FnOnce(&Held<Ticker>, &Held<Taker>),
) -> (Machine, Held<Taker>) {
    let mut d = closed_core();
    let ticker = d.part("ticker", Ticker::of(kind, n));
    d.bus.input(ticker.port(()));
    // Smaller than a page at both page sizes the engine measures (1 KiB and 4 KiB).
    let taker = d.mapped("taker", Taker::default(), TAKER, 0x200);
    wire(&ticker, &taker);
    (d.build().unwrap(), taker)
}

/// A board built counting whose core's processor clock is a fixed clock behind a closed gate.
fn closed_core() -> TestBoard {
    let mut d = TestBoard::new();
    d.profiler(Recorder::counting());
    let hclk = d.clock("hclk", 100_000_000);
    let gate = d.mapped("gate", clock_gate::ClockGate::default(), GATE, 0x400);
    hclk.clock().to(gate.input());
    gate.out().to(d.cpu.processor_clock());
    d
}

/// The counters that grew from `before` to `m`'s counts now, with their growth.
fn grown(m: &mut Machine, before: &RunCounts) -> Vec<(Counter, u64)> {
    let counts = m.profiler().counts();
    assert!(
        before.0.iter().zip(counts.0).all(|(b, a)| a >= *b),
        "no count goes back: {before:?} {counts:?}"
    );
    let since = counts.since(before);
    Counter::ALL
        .into_iter()
        .filter(|&c| since[c] > 0)
        .map(|c| (c, since[c]))
        .collect()
}

/// The counters that grew in a run of `m` long enough for `n` ticks (after the build).
fn ticks(m: &mut Machine, n: u32) -> Vec<(Counter, u64)> {
    let before = m.profiler().counts();
    m.run_for(SimDuration::from_ns(PERIOD_NS * u64::from(n) + PERIOD_NS / 2).unwrap())
        .unwrap();
    grown(m, &before)
}

/// The events of each model test.
const N: u32 = 5;

/// PROF1-6-each-hook (timers): `n` timer firings that do nothing else are `n` timers, and nothing else counts.
#[test]
fn prof1_6_timers_count_each_firing() {
    let (mut m, _) = still(Kind::Quiet, N, |_, _| {});
    assert_eq!(ticks(&mut m, N), [(Counter::Timers, u64::from(N))]);
}

/// PROF1-6-each-hook (stream delivery): `n` items pushed into a stream output with one sampled reader are `n`
/// deliveries, besides the `n` timers that push them and the `n` reactions of the reader 1 ps later, fired as timers;
/// each push changes the stream's count, an output, so it is a commit phase too (ports.md "Stream outputs").
#[test]
fn prof1_6_event_deliveries_count_each_event() {
    let (mut m, taker) = still(Kind::Event, N, |ticker, taker| {
        ticker.go().to(taker.go());
    });
    let n = u64::from(N);
    assert_eq!(
        ticks(&mut m, N),
        [
            (Counter::Deliveries, n),
            (Counter::Timers, 2 * n),
            (Counter::Commits, n)
        ]
    );
    assert_eq!(m.model(taker.handle(&m)).events(), N);
}

/// PROF1-6-each-hook (commit net, commits): `n` changes of a level output on a net with one reader are `n` commit
/// phases, each delivering to the reader once, besides the `n` timers that make them and the `n` reactions of the
/// reader 1 ps later, fired as timers. Before them, the reader's first sampling of the build's level, 1 ps after the
/// start, is one timer (ports.md "Sampled inputs").
#[test]
fn prof1_6_commits_and_their_deliveries_count_each_change() {
    let (mut m, taker) = still(Kind::Level, N, |ticker, taker| {
        ticker.level().to(taker.level());
    });
    let before = m.profiler().counts();
    m.run_for(SimDuration::from_ns(PERIOD_NS / 2).unwrap())
        .unwrap();
    assert_eq!(grown(&mut m, &before), [(Counter::Timers, 1)]);
    let n = u64::from(N);
    assert_eq!(
        ticks(&mut m, N),
        [
            (Counter::Deliveries, n),
            (Counter::Timers, 2 * n),
            (Counter::Commits, n)
        ]
    );
    assert_eq!(m.model(taker.handle(&m)).levels(), N);
}

/// PROF1-6-each-hook (clock sink): `n` changes of a clock net with one sink are `n` deliveries to the sink, besides
/// the `n` triggers that make them; a clock input is polled, so it causes no reaction (ports.md "Polled inputs"), and
/// a clock net is no value output, so no commit phase counts.
#[test]
fn prof1_6_clock_sink_deliveries_count_each_change() {
    let (mut m, _) = still(Kind::Clock, N, |ticker, taker| {
        ticker.clock().to(taker.clk());
    });
    let n = u64::from(N);
    assert_eq!(
        ticks(&mut m, N),
        [(Counter::Deliveries, n), (Counter::Timers, n)]
    );
}

/// PROF1-6-each-hook (generic MMIO by a master): a master's `n` writes to a model's window through the generic path
/// are `n` admitted accesses, besides the `n` timers that make them (a master's routes are its per-master entries,
/// no keyed learns).
#[test]
fn prof1_6_generic_writes_count_each_admission() {
    let (mut m, taker) = still(Kind::Write, N, |_, _| {});
    let n = u64::from(N);
    assert_eq!(ticks(&mut m, N), [(Counter::Mmio, n), (Counter::Timers, n)]);
    assert_eq!(m.model(taker.handle(&m)).words(), [5, 4, 3, 2, 1]);
}

/// PROF1-6-each-hook (cache flip): a tap added on a window changes the Watch's cell, which no kept entry read here
/// (the master's writes to a window smaller than a page keep no per-master entry, and the machine has no page of
/// guest memory), so nothing counts, a flip neither; the tapped writes after it are admitted as before.
#[test]
fn prof1_6_a_tap_no_entry_read_flips_nothing() {
    let (mut m, _) = still(Kind::Write, 2 * N, |_, _| {});
    ticks(&mut m, N);
    let before = m.profiler().counts();
    m.add_tap(Tap {
        range: TAKER..TAKER + 4,
        interest: Interest::Accesses,
        master: None,
    });
    assert_eq!(grown(&mut m, &before), []);
    let n = u64::from(N);
    assert_eq!(ticks(&mut m, N), [(Counter::Mmio, n), (Counter::Timers, n)]);
    assert_eq!(m.take_tap_hits().len(), N as usize);
}

/// Reads a pin net: a sampled pin that drives nothing and counts the changes of its level.
#[sim_regs_macro::model]
pub mod reader {
    use sim_iface::Drive;
    use sim_periph::{Level, Pin, Sampled, State};

    /// The reader's description.
    pub struct Reader {}

    struct Model {
        pub level: Pin<Sampled<Level>>,
        seen: State<u32>,
    }

    impl Model {
        /// Released.
        #[must_use]
        pub fn level(&self) -> Drive {
            Drive::Released
        }

        #[on(level)]
        fn changed(&mut self) {
            *self.seen += 1;
        }
    }

    impl Model {
        /// The changes of the level it reacted to.
        pub(crate) fn seen(&self) -> u32 {
            *self.seen
        }
    }
}

/// PROF1-6-each-hook (pin net settle): `n` changes of a host pin's drive (`pin_set`, then a run) settle its net `n`
/// times, each delivering the changed level to its one sampled reader, besides the `n` firings of the host inputs'
/// source and `n` samplings of the reader 1 ps later, fired as timers. A tap on the net sees each change. The first
/// drive (low) is taken at the start, and the reader's first sampling takes its level with no reaction, so the reader
/// reacts to the `n - 1` changes after it (ports.md "Sampled inputs").
#[test]
fn prof1_6_pin_net_deliveries_count_each_settled_change() {
    let mut d = closed_core();
    let reader = d.part("reader", Reader::default());
    let host = HostPin::new();
    let net = PinNet::new("net");
    net.pull(Drive::Weak(Level::High));
    host.join(&net);
    reader.level().to(&net);
    d.add("host", host);
    let mut m = d.build().unwrap();
    let tap = m.add_pin_tap("net", PinRecorder::<Drive>::new()).unwrap();
    let before = m.profiler().counts();
    for i in 0..N {
        m.pin_set("host", Drive::from(i % 2 == 1)).unwrap();
        m.run_for(SimDuration::from_ns(PERIOD_NS).unwrap()).unwrap();
    }
    let n = u64::from(N);
    assert_eq!(
        grown(&mut m, &before),
        [(Counter::Deliveries, n), (Counter::Timers, 2 * n)]
    );
    let recorder: &PinRecorder<Drive> = m.pin_tap(tap).unwrap();
    let each: Vec<(Instant, Resolved)> = (0..N)
        .map(|i| {
            let level = DigitalLevel::Clean(Level::from(i % 2 == 1));
            let at = Instant::from_ps(u64::from(i) * PERIOD_NS * 1_000);
            (at, Resolved::new(level))
        })
        .collect();
    assert_eq!(
        recorder.edges(),
        each,
        "each change of the net, at its run's start"
    );
    assert_eq!(
        m.model(reader.handle(&m)).seen(),
        N - 1,
        "a reaction per change after the first sampling"
    );
}

/// Flash (the firmware) and SRAM of the firmware machines.
pub(crate) const FLASH: u32 = 0x0800_0000;
pub(crate) const SRAM: u32 = 0x2000_0000;
/// The window of the deferred writer.
const COPIER: u32 = 0x4000_2000;
/// The window of the second taker, behind [`Once`].
const ONCE: u32 = 0x4000_3000;
/// A third taker, behind [`Unvisited`].
const UNVISITED: u32 = 0x4000_3400;

/// Thumb encodings of the firmware.
const NOP: u16 = 0xBF00;
const LDR_R1_R0: u16 = 0x6801;
const STR_R1_R0: u16 = 0x6001;
/// `mrs r1, primask` (a helper call that does not end its block).
const MRS_R1_PRIMASK: [u16; 2] = [0xF3EF, 0x8110];
/// `b .+2`: a block end.
const B_NEXT: u16 = 0xE7FF;
/// `bx r3`.
const BX_R3: u16 = 0x4718;
const WFI: u16 = 0xBF30;

/// `movw rd, #lo` and `movt rd, #hi` of `value`.
pub(crate) fn mov32(rd: u16, value: u32) -> [u16; 4] {
    let half = |op: u16, imm: u32| {
        let imm = u16::try_from(imm & 0xFFFF).unwrap();
        [
            op | (imm >> 11 & 1) << 10 | imm >> 12,
            (imm >> 8 & 7) << 12 | rd << 8 | (imm & 0xFF),
        ]
    };
    let [a, b] = half(0xF240, value);
    let [c, d] = half(0xF2C0, value >> 16);
    [a, b, c, d]
}

/// The firmware: `r0 = addr`, then `n` times `body` (one block per pass: `adds r2, #1; cmp r2, #n; bne`), then `end`
/// (then `wfi` forever).
pub(crate) fn firmware(addr: u32, body: &[u16], n: u8, end: &[u16]) -> Vec<u8> {
    let mut code = Vec::from(mov32(0, addr));
    code.push(0x2200); // movs r2, #0
    let pass = code.len();
    code.extend(body);
    code.extend([0x3201, 0x2A00 | u16::from(n)]); // adds r2, #1; cmp r2, #n
    let back = i32::try_from(pass).unwrap() - i32::try_from(code.len() + 2).unwrap();
    code.push(0xD100 | u16::try_from(back & 0xFF).unwrap()); // bne pass
    code.extend(end);
    let wfi = FLASH + 0x40 + 2 * u32::try_from(code.len()).unwrap();
    code.extend([WFI, 0xE7FD]); // wfi; b wfi
    let vectors = [SRAM + 0x1000, FLASH + 0x41, 0, wfi + 1];
    let mut image: Vec<u8> = vectors.iter().flat_map(|w| w.to_le_bytes()).collect();
    image.resize(0x40, 0);
    image.extend(code.iter().flat_map(|h| h.to_le_bytes()));
    image
}

/// Acting middleware that passes everything on and counts each access in its cell: its step writes at every access,
/// so its answer holds for this access only (no learn of an access through it is kept).
#[sim_regs_macro::model]
pub mod once {
    use sim_periph::State;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddlewareMut;
    use sim_periph::model::Effects;

    /// The middleware's description.
    pub struct Once {}

    struct Model {
        passed: State<u64>,
    }

    impl MemoryAccessMiddlewareMut<Neutral> for Model {
        type Position = ();

        fn request(&mut self, _: &mut Effects<'_>, (): (), _: &Request<Neutral>) -> Route<Neutral> {
            *self.passed += 1;
            Route::pass()
        }
    }
}

/// Pure middleware whose answer holds for the life of the build but reads a cell without a place: no cell can list a
/// learned answer as its reader, so nothing learned through it is kept.
#[sim_regs_macro::model]
pub mod unvisited {
    use sim_periph::State;
    use sim_periph::access::{Neutral, Request, Route};
    use sim_periph::middleware::MemoryAccessMiddleware;

    /// The middleware's description.
    pub struct Unvisited {}

    struct Model {}

    impl MemoryAccessMiddleware<Neutral> for Model {
        type Position = ();

        /// Reads a cell of its own making, which no model holds, so it has no place (and no id).
        fn request(&self, (): (), req: &Request<Neutral>) -> Route<Neutral> {
            let blocked = State::new(false);
            if *blocked {
                Route::forward(req.with_addr(0))
            } else {
                Route::pass()
            }
        }
    }
}

/// The firmware's run time: it sleeps by then.
const RUN_NS: u64 = 20_000;

/// A machine with a clocked core and [`firmware`] of these arguments in flash, the [`Taker`], a second one behind
/// [`Once`] at [`ONCE`], a third behind [`Unvisited`] at [`UNVISITED`], and an idle deferred writer, in `mode`, built
/// counting.
fn built(mode: EngineConfig, (addr, body, n): (u32, &[u16], u8), end: &[u16]) -> Machine {
    let (mut d, _) = TestBoard::clocked(100_000_000);
    d.jit(mode);
    d.profiler(Recorder::counting());
    d.memory("flash", FLASH, 0x1000, Memory::flash);
    d.memory("sram", SRAM, 0x1_0000, Memory::ram);
    d.mapped("taker", Taker::default(), TAKER, 0x400);
    let copier = d.mapped("copier", copier::Copier::default(), COPIER, 0x400);
    d.bus.input(copier.port(()));
    let once = d.part("once_front", Once::default());
    d.behind(("once", Taker::default()), ONCE, 0x400, once.middleware());
    let unvisited = d.part("unvisited_front", Unvisited::default());
    let taker = ("unvisited", Taker::default());
    d.behind(taker, UNVISITED, 0x400, unvisited.middleware());
    let mut m = d.build().unwrap();
    assert!(m.write_memory(FLASH, &firmware(addr, body, n, end)));
    m
}

/// [`built`], run for [`RUN_NS`]: its counts.
fn ran(mode: EngineConfig, program: (u32, &[u16], u8), end: &[u16]) -> RunCounts {
    let mut m = built(mode, program, end);
    m.run_for(SimDuration::from_ns(RUN_NS).unwrap()).unwrap();
    m.profiler().counts()
}

/// The counters in which `b` differs from `a`, by how much.
fn differ(a: &RunCounts, b: &RunCounts) -> Vec<(Counter, i64)> {
    Counter::ALL
        .into_iter()
        .filter(|&c| a[c] != b[c])
        .map(|c| {
            (
                c,
                i64::try_from(b[c]).unwrap() - i64::try_from(a[c]).unwrap(),
            )
        })
        .collect()
}

/// Both tiers.
fn modes() -> [EngineConfig; 2] {
    [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
    ]
}

/// How many passes the firmware makes.
const PASSES: u8 = 5;

/// PROF1-6-each-hook (slow loads): `n` CPU loads from a model's window, instead of as many `nop`s: the first is a
/// slow load and an admitted access, and sets the word's load kind (one kind flip: `DATA` is a storage word); the
/// register image serves the others, which count in neither
/// `slow_loads` nor `mmio` (the counting rule of the slow counters). Nothing else changes, in either tier.
#[test]
fn prof1_6_only_the_first_load_of_a_storage_word_is_slow() {
    for mode in modes() {
        let base = ran(mode, (TAKER, &[NOP], PASSES), &[]);
        let loads = ran(mode, (TAKER, &[LDR_R1_R0], PASSES), &[]);
        assert_eq!(
            differ(&base, &loads),
            [
                (Counter::SlowLoads, 1),
                (Counter::Mmio, 1),
                (Counter::KindFlips, 1)
            ],
            "{mode:?}"
        );
    }
}

/// PROF1-6-each-hook (slow stores): `n` CPU stores to a model's window, instead of as many `nop`s, are `n` slow
/// stores and `n` admitted accesses. `DATA` has a write method, so its word gets no store kind and the register image
/// serves none of them (no kind flip).
#[test]
fn prof1_6_slow_stores_count_each_store() {
    let n = i64::from(PASSES);
    for mode in modes() {
        let base = ran(mode, (TAKER, &[NOP], PASSES), &[]);
        let stores = ran(mode, (TAKER, &[STR_R1_R0], PASSES), &[]);
        assert_eq!(
            differ(&base, &stores),
            [(Counter::SlowStores, n), (Counter::Mmio, n)],
            "{mode:?}"
        );
    }
}

/// PROF1-6-each-hook (slow loads that keep nothing): `n` loads through middleware whose answer holds for one access
/// only, or that reads a cell without a place, are each a slow load and set no load kind, where on a window without
/// it the first load sets the word's load kind (one kind flip) and the register image serves its other `n - 1` loads.
#[test]
fn prof1_6_loads_whose_answer_keeps_nothing_stay_slow() {
    let n = i64::from(PASSES);
    for mode in modes() {
        let kept = ran(mode, (TAKER, &[LDR_R1_R0], PASSES), &[]);
        for behind in [ONCE, UNVISITED] {
            let dropped = ran(mode, (behind, &[LDR_R1_R0], PASSES), &[]);
            assert_eq!(
                differ(&kept, &dropped),
                [
                    (Counter::SlowLoads, n - 1),
                    (Counter::Mmio, n - 1),
                    (Counter::KindFlips, -1)
                ],
                "{mode:?} {behind:#x}"
            );
        }
    }
}

/// PROF1-6-each-hook (helper calls): `n` helper calls that do not end their block, instead of as many pairs of
/// `nop`s, are `n` helper calls and nothing else, in either tier.
#[test]
fn prof1_6_helper_calls_count_each_call() {
    for mode in modes() {
        let base = ran(mode, (TAKER, &[NOP, NOP], PASSES), &[]);
        let calls = ran(mode, (TAKER, &MRS_R1_PRIMASK, PASSES), &[]);
        assert_eq!(
            differ(&base, &calls),
            [(Counter::HelperCalls, i64::from(PASSES))],
            "{mode:?}"
        );
    }
}

/// PROF1-6-each-hook (interpreted, blocks, chained): `n` more passes of the loop's block are `n` more blocks
/// entered: interpreted ones in the interpreter, chained ones in compiled code (the block links to itself).
#[test]
fn prof1_6_each_pass_of_a_block_counts_in_its_tier() {
    let n = i64::from(PASSES);
    for (mode, tier) in modes()
        .into_iter()
        .zip([Counter::Chained, Counter::Interpreted])
    {
        let fewer = ran(mode, (TAKER, &[NOP], PASSES), &[]);
        let more = ran(mode, (TAKER, &[NOP], 2 * PASSES), &[]);
        let mut grew = [(Counter::Blocks, n), (tier, n)];
        grew.sort_by_key(|&(c, _)| c.index());
        assert_eq!(differ(&fewer, &more), grew, "{mode:?}");
    }
}

/// PROF1-6-each-hook (translations): `n` new blocks, each run once, are `n` translations, besides the `n` blocks
/// entered (by the dispatcher: the first run of a block is no chained one).
#[test]
fn prof1_6_translations_count_each_new_block() {
    let n = 3;
    let base = ran(EngineConfig::compile_first(), (TAKER, &[NOP], PASSES), &[]);
    let blocks = ran(
        EngineConfig::compile_first(),
        (TAKER, &[NOP], PASSES),
        &[B_NEXT; 3],
    );
    assert_eq!(
        differ(&base, &blocks),
        [(Counter::Blocks, n), (Counter::Translations, n)]
    );
}

/// PROF1-6-each-hook (a translation ending in a fetch fault): a branch to an address nothing answers faults at the
/// fetch, and that translation counts 0: the counts are those of the same firmware branching to its `HardFault`
/// handler (the `wfi` loop) itself.
#[test]
fn prof1_6_a_translation_ending_in_a_fetch_fault_counts_nothing() {
    // The `wfi` loop follows the 9 halfwords of the setup and the loop, and the 5 of `end`.
    let wfi = FLASH + 0x40 + 2 * (9 + 5);
    let to = |target: u32| [mov32(3, target).as_slice(), &[BX_R3]].concat();
    for mode in modes() {
        let handler = ran(mode, (TAKER, &[NOP], PASSES), &to(wfi + 1));
        let fault = ran(mode, (TAKER, &[NOP], PASSES), &to(0x1000_0001));
        assert_eq!(differ(&handler, &fault), [], "{mode:?}");
    }
}

/// PROF1-6-each-hook (flush in a run): a CCR write that changes it, instead of one that writes its value back, flushes
/// the code cache once (the next run starts with the flush), and nothing else changes.
#[test]
fn prof1_6_a_flush_in_a_run_counts_once() {
    let ccr = |orr: &[u16]| {
        // ldr r1, [r3]; <orr>; str r1, [r3]
        [mov32(3, 0xE000_ED14).as_slice(), &[0x6819], orr, &[0x6019]].concat()
    };
    for mode in modes() {
        let same = ran(mode, (TAKER, &[NOP], PASSES), &ccr(&[NOP, NOP]));
        let changed = ran(mode, (TAKER, &[NOP], PASSES), &ccr(&[0xF041, 0x0110])); // orr r1, r1, #16
        assert_eq!(differ(&same, &changed), [(Counter::Flushes, 1)], "{mode:?}");
    }
}

/// PROF1-6-each-hook (flush by restore), PROF1-8-outside-slices: a restore flushes the code cache once and learns
/// the page view of its two memories again, one walk per direction of each: the flash's loads, the SRAM's loads and
/// its stores (`learn_plain_run`); each restore the same.
#[test]
fn prof1_6_a_restore_counts_its_flush_once() {
    let mut m = built(EngineConfig::compile_first(), (TAKER, &[NOP], PASSES), &[]);
    m.run_for(SimDuration::from_ns(RUN_NS).unwrap()).unwrap();
    let snapshot = m.snapshot().unwrap();
    for _ in 0..2 {
        let before = m.profiler().counts();
        m.restore(&snapshot).unwrap();
        assert_eq!(
            grown(&mut m, &before),
            [(Counter::Flushes, 1), (Counter::CachePageLearns, 3)]
        );
    }
}

/// PROF1-6-each-hook (cache slowed): `n` taps on one JIT page of SRAM make that page slow at once, for the accesses
/// they want (`System::watch_changed`): the first tap slows it (one page slowed), the others find it slow, and nothing
/// else counts: no page lists the Watch's cell, and the program (a loop of `nop`s) learned no place and no master a
/// per-master entry, so no tap flips anything.
#[test]
fn prof1_6_taps_on_one_page_of_memory_make_it_slow_once() {
    let mut m = built(EngineConfig::compile_first(), (TAKER, &[NOP], PASSES), &[]);
    m.run_for(SimDuration::from_ns(RUN_NS).unwrap()).unwrap();
    let before = m.profiler().counts();
    for i in 0..N {
        let at = SRAM + 0x4000 + 0x100 * i;
        m.add_tap(Tap {
            range: at..at + 4,
            interest: Interest::Accesses,
            master: None,
        });
    }
    assert_eq!(grown(&mut m, &before), [(Counter::CacheSlowed, 1)]);
}

/// PROF1-6-each-hook (cache flips): a tap added while the register image serves the CPU's loads flips the readers of
/// the Watch's cell once: it clears the word's load kind (one kind flip), so the next load is a slow load and an
/// admitted access again, and sets the kind again (one kind flip); no page lists the cell, so none goes slow, and
/// nothing else changes.
#[test]
fn prof1_6_a_flip_clears_what_read_the_cell() {
    let counts = |tap: bool| {
        let mut m = built(
            EngineConfig::compile_first(),
            (TAKER, &[LDR_R1_R0], 200),
            &[],
        );
        m.run_for(SimDuration::from_ns(2_000).unwrap()).unwrap();
        if tap {
            m.add_tap(Tap {
                range: COPIER + 0x100..COPIER + 0x104,
                interest: Interest::Accesses,
                master: None,
            });
        }
        m.run_for(SimDuration::from_ns(RUN_NS).unwrap()).unwrap();
        m.profiler().counts()
    };
    assert_eq!(
        differ(&counts(false), &counts(true)),
        [
            (Counter::SlowLoads, 1),
            (Counter::Mmio, 1),
            (Counter::CacheFlips, 1),
            (Counter::KindFlips, 2)
        ]
    );
}

/// PROF1-6-each-hook (cache flips, `n` events): `n` taps, each added while the register image serves the CPU's loads
/// and each followed by a run in which the loads set the load kind again, are `n` changes of the Watch's cell with a
/// reader: `n` flips, each clearing the word's load kind, so the next load is a slow load and an admitted access that
/// sets the kind again (two kind flips); nothing else changes.
/// The runs are the same with and without the taps, and the loop's 200 passes outlast the last one.
#[test]
fn prof1_6_each_flip_counts_once() {
    let counts = |tap: bool| {
        let mut m = built(
            EngineConfig::compile_first(),
            (TAKER, &[LDR_R1_R0], 200),
            &[],
        );
        m.run_for(SimDuration::from_ns(2_000).unwrap()).unwrap();
        for i in 0..N {
            if tap {
                let at = COPIER + 0x100 + 4 * i;
                m.add_tap(Tap {
                    range: at..at + 4,
                    interest: Interest::Accesses,
                    master: None,
                });
            }
            m.run_for(SimDuration::from_ns(500).unwrap()).unwrap();
        }
        m.run_for(SimDuration::from_ns(RUN_NS).unwrap()).unwrap();
        m.profiler().counts()
    };
    let n = i64::from(N);
    assert_eq!(
        differ(&counts(false), &counts(true)),
        [
            (Counter::SlowLoads, n),
            (Counter::Mmio, n),
            (Counter::CacheFlips, n),
            (Counter::KindFlips, 2 * n)
        ]
    );
}

/// PROF1-6-each-hook (cache slowed): a deferred writer started on one word, instead of with nothing to copy, changes
/// its grants: one flip of the readers of its grant cell, which makes every page of the two memories slow (the 4 KiB
/// of flash and the 64 KiB of SRAM, page by page); the beat is a timer, and the store that changed the grants ends its
/// block (`BusCx::set_page_bits`), so the rest is one more block, translated.
#[test]
fn prof1_6_a_grant_change_makes_the_pages_slow() {
    // The copier's SRC, DST and LEN = `len`.
    let start = |len: u16| {
        [
            mov32(3, COPIER).as_slice(),
            &mov32(1, SRAM + 0x100),
            &[0x6019], // str r1, [r3]
            &mov32(1, SRAM + 0x200),
            &[0x6059, 0x2100 | len, 0x6099], // str r1, [r3, #4]; movs r1, #len; str r1, [r3, #8]
        ]
        .concat()
    };
    let mode = EngineConfig::compile_first();
    let idle = ran(mode, (TAKER, &[NOP], PASSES), &start(0));
    let copying = ran(mode, (TAKER, &[NOP], PASSES), &start(1));
    assert_eq!(
        differ(&idle, &copying),
        [
            (Counter::Blocks, 1),
            (Counter::Translations, 1),
            (Counter::Timers, 1),
            (Counter::CacheFlips, 1),
            (
                Counter::CacheSlowed,
                (0x1000 + 0x1_0000) >> sim_engine::PAGE_BITS
            )
        ]
    );
}

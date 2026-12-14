//! The costs of the agenda in host instructions under callgrind (agenda-report.md): `agenda-costs SCENARIO N` runs N
//! operations of SCENARIO in `measured`, which callgrind's `--toggle-collect` counts alone. Built and run as the report
//! says. Scenarios: `set6`, `set64`, `nop6`, `nop64` (a callback that moves its model's slot, earlier and later, on a
//! chip of 6 or 64 models, and one that does nothing); `tree6`, `tree64`, `sentinel6`, `sentinel64`, `scan6`, `scan64`
//! (a slot set in a tournament tree of `Option`s, of sentinels, and in an array scanned for its head); `wake`, `nowake`
//! (a wake-up that rearms, and a `Bus::wake` with none due); `edges-at`, `edges-change`; `k4r`, `k4s`, `k5r`, `k5s`,
//! `k6r`, `k6s` (a change of the kernels' connections, its work in the reaction, R, or at the wake-up its reaction sets
//! the slot for, S); `ended`, `kept` (a store that ends the core's run, and one that ends none).
use core::hint::black_box;
use core::num::NonZeroU64;

use sim::memory::{
    Access, Bus, BusFault, CallbackRange, Chip, Connect, Connection, MemoryView, Model, Shape, Target, Transfer, View,
    Width,
};
use sim::signal::{Change, Edges, Input, Output, Pulses};
use sim::time::{Clock, Freq, Instant};

/// The instant of `ps` picoseconds.
const fn ps(ps: u64) -> Instant {
    Instant::from_ps(ps)
}

/// A window of one word, one callback range both ways, no bytes.
struct Word;

impl MemoryView for Word {
    const SIZE: u32 = 4;
    const BACKED: u32 = 0;
    const RANGES: &'static [CallbackRange] = &[CallbackRange { start: 0, end: 4, read: true, write: true }];
    fn read(&mut self, _: &mut View<'_>, _: usize, _: Access) -> Result<u32, BusFault> {
        Ok(0)
    }
    fn write(&mut self, _: &mut View<'_>, _: usize, _: Access, _: u32) -> Result<(), BusFault> {
        Ok(())
    }
}

/// A target of a word at `base` whose write moves its model's slot `value` ps later, or nothing for 0.
const fn arming(base: u32) -> Target<()> {
    Target {
        base,
        shape: Shape::of::<Word>(),
        read: |_, _, _| Ok(0),
        write: |_, view, access, value| {
            if value != 0 {
                view.wake_at(Some(ps(access.instant().as_ps() + u64::from(value))));
            }
            Ok(())
        },
    }
}

/// The chip of `N` models, each of a word at `0x100 × k`.
struct Many<const N: usize>;

impl<const N: usize> Many<N> {
    const TARGETS: [Target<()>; N] = {
        let mut targets = [arming(0); N];
        let mut k = 0;
        while k < N {
            targets[k] = arming(0x100 * (k as u32 + 1));
            k += 1;
        }
        targets
    };
    const MODELS: [Model<()>; N] = {
        let mut models = [Model { target: None, wake: |_, _, _| {} }; N];
        let mut k = 0;
        while k < N {
            models[k] = Model { target: Some(0x100 * (k as u32 + 1)), wake: |_, _, _| {} };
            k += 1;
        }
        models
    };
}

impl<const N: usize> Chip for Many<N> {
    type State = ();
    const TARGETS: &'static [Target<()>] = &Self::TARGETS;
    const MODELS: &'static [Model<()>] = &Self::MODELS;
}

/// `n` writes to the first model of `Many<N>`, each moving its slot to `far` or 1 000 ps after it in turn, or none for
/// `set` false, after every model's slot set far.
#[inline(never)]
fn sets<const N: usize>(n: u64, set: bool) {
    let mut bus = Bus::<Many<N>>::new(());
    let word = |k: usize| Transfer::new(0x100 * (k as u32 + 1), Width::W32).expect("aligned");
    for k in 0..N {
        let _ = bus.write(word(k), 1_000_000_000 + k as u32, || ps(0));
    }
    // The run's end before every slot, as `Core::wake` sets it: a set ends no run, and no access takes the cold path.
    bus.end_run_at(ps(1));
    measured(|| {
        for i in 0..n {
            let value = if !set { 0 } else if i % 2 == 0 { 1_000 } else { 900_000_000 };
            let _ = black_box(bus.write(word(0), value, || ps(10 * i)));
        }
    });
}

/// A tournament tree of `Option`s, of sentinels, or an array scanned: `n` sets of slot 0 in turn earlier and later.
#[inline(never)]
fn structures(scenario: &str, n: u64, models: usize) {
    let width = models.next_power_of_two();
    let mut tree: Vec<Option<u64>> = vec![Some(1_000_000); 2 * width];
    let mut sentinels: Vec<u64> = vec![1_000_000; 2 * width];
    let mut scanned: Vec<Option<u64>> = vec![Some(1_000_000); models];
    measured(|| {
        for i in 0..n {
            let at = if i % 2 == 0 { 10 + i } else { 2_000_000 + i };
            match scenario {
                "tree" => {
                    let mut node = width;
                    tree[node] = Some(at);
                    while node > 1 {
                        let left = node & !1;
                        let pair = match (tree[left], tree[left + 1]) {
                            (Some(a), Some(b)) => Some(a.min(b)),
                            (a, None) => a,
                            (None, b) => b,
                        };
                        node /= 2;
                        tree[node] = pair;
                    }
                    black_box(tree[1]);
                }
                "sentinel" => {
                    let mut node = width;
                    sentinels[node] = at;
                    while node > 1 {
                        let left = node & !1;
                        node /= 2;
                        sentinels[node] = sentinels[left].min(sentinels[left + 1]);
                    }
                    black_box(sentinels[1]);
                }
                _ => {
                    scanned[0] = Some(at);
                    black_box(scanned.iter().copied().flatten().min());
                }
            }
        }
    });
}

/// A model that rearms itself 100 ps after each wake-up.
struct Rearming;

impl Chip for Rearming {
    type State = ();
    const TARGETS: &'static [Target<()>] = &[arming(0x100)];
    const MODELS: &'static [Model<()>] = &[Model {
        target: Some(0x100),
        wake: |_, view, at| view.wake_at(Some(ps(at.as_ps() + 100))),
    }];
}

/// `n` wake-ups of [`Rearming`], or `n` calls of `Bus::wake` with none due.
#[inline(never)]
fn wakes(n: u64, due: bool) {
    let mut bus = Bus::<Rearming>::new(());
    let _ = bus.write(Transfer::new(0x100, Width::W32).expect("aligned"), 100, || ps(0));
    measured(|| {
        for i in 1..=n {
            let through = if due { 100 * i } else { 100 };
            bus.wake(ps(through));
        }
    });
}

/// `n` calls of `Edges::at` and of `Edges::change` at 48 MHz.
#[inline(never)]
fn edges(n: u64, change: bool) {
    let mhz = |hz| Clock::new(Freq::from_hz(hz).expect("a frequency"), ps(0));
    let (mhz48, mhz120) = (mhz(48_000_000), mhz(120_000_000));
    let mut edges = Edges::new(mhz48, ps(1_000));
    measured(|| {
        for i in 0..n {
            if change {
                let (before, after) = if i % 2 == 0 { (mhz48, mhz120) } else { (mhz120, mhz48) };
                edges.change(black_box(Change { at: ps(1_000 + 10 * i), before, after }));
            } else {
                black_box(edges.at(black_box(1_000 + i)));
            }
        }
    });
}

/// The period of the producers, 8 000 cycles at 160 MHz; a conversion's 3 721 cycles.
const PERIOD: u64 = 8_000 * 6_250;
const CONVERSION: u64 = 3_721 * 6_250;

/// The state of the kernels' toy chips: a producer whose update pulses, consumers with their pending work and their
/// counts, and the clocks of K6.
#[derive(Clone, Debug, PartialEq)]
struct Kernel {
    update: Output<Pulses>,
    pulses: Input<Pulses>,
    pending: Option<Instant>,
    codes: u32,
    line: Output<sim::signal::Level>,
    captured: Input<sim::signal::Level>,
    captures: u32,
    clock: Output<Clock>,
    timers: [Input<Clock>; 3],
    counts: [Option<Edges>; 2],
}

/// The producer: an update every period, a pulse each.
fn produce(k: &mut Kernel, view: &mut View<'_>, at: Instant) {
    k.update.pulse();
    view.wake_at(Some(ps(at.as_ps() + PERIOD)));
}

/// What a consumer does at a change, the kernel's work: K4 starts a conversion (its slot at its end), K5 starts the
/// timer whose output the capture takes (its match 30 48 MHz edges on), K6 switches the clock.
fn work(kernel: u8, k: &mut Kernel, view: &mut View<'_>, at: Instant) {
    match kernel {
        4 => view.wake_at(Some(ps(at.as_ps() + CONVERSION))),
        5 => {
            let edges = Edges::new(Clock::new(Freq::from_hz(48_000_000).expect("48 MHz"), ps(0)), at);
            k.counts[0] = Some(edges);
            view.wake_at(edges.at(30));
        }
        _ => {
            let hz = if k.clock.value() == Clock::new(Freq::from_hz(48_000_000).expect("48 MHz"), ps(0)) {
                120_000_000
            } else {
                48_000_000
            };
            k.clock.set(Clock::new(Freq::from_hz(hz).expect("a frequency"), ps(0)));
        }
    }
}

/// The consumer's wake-up: in S, the work pending at its instant; then a conversion's code, or the timer's match,
/// whose output the capture takes.
fn consume(kernel: u8, k: &mut Kernel, view: &mut View<'_>, at: Instant) {
    if k.pending.take().is_some() {
        work(kernel, k, view, at);
        return;
    }
    k.codes += 1;
    let _ = view.store(0, Width::W32, k.codes);
    if kernel == 5 {
        k.line.set(!k.line.value());
    }
}

/// The reaction of K6's timers to their clock: the count across the change, its next edge in the slot.
fn retime(k: &mut Kernel, view: &mut View<'_>, change: Change<Clock>, timer: usize) {
    if let Some(edges) = &mut k.counts[timer] {
        edges.change(change);
        view.wake_at(edges.every(NonZeroU64::new(100).expect("100"), change.at));
    }
}

/// A word of bytes for the consumers' registers.
struct Bytes;

impl MemoryView for Bytes {
    const SIZE: u32 = 4;
    const BACKED: u32 = 4;
    const RANGES: &'static [CallbackRange] = &[];
    fn read(&mut self, view: &mut View<'_>, _: usize, access: Access) -> Result<u32, BusFault> {
        view.load(access.offset(), access.width())
    }
    fn write(&mut self, view: &mut View<'_>, _: usize, access: Access, value: u32) -> Result<(), BusFault> {
        view.store(access.offset(), access.width(), value)
    }
}

/// A target of bytes at `base`.
const fn bytes(base: u32) -> Target<Kernel> {
    Target {
        base,
        shape: Shape::of::<Bytes>(),
        read: |_, view, access| sim::memory::read(&mut Bytes, view, access),
        write: |_, view, access, value| sim::memory::write(&mut Bytes, view, access, value),
    }
}

/// The kernels' toy chip `K` (4, 5, or 6), its work in the reaction if `R`, else at the wake-up.
struct Kernels<const K: u8, const R: bool>;

/// The producer's pulses into the consumer.
struct Updates;

impl<const K: u8, const R: bool> Connect<Kernels<K, R>> for Updates {
    type Value = Pulses;
    const FROM: Option<u32> = Some(0x100);
    const TO: Option<u32> = Some(0x200);
    const OUTPUT: fn(&Kernel) -> &Output<Pulses> = |k| &k.update;
    const INPUT: fn(&mut Kernel) -> &mut Input<Pulses> = |k| &mut k.pulses;
    const REACTION: fn(&mut Kernel, &mut View<'_>, Change<Pulses>) = |k, view, change| {
        if R {
            work(K, k, view, change.at);
        } else {
            k.pending = Some(change.at);
            view.wake_at(Some(change.at));
        }
    };
}

/// K5's timer output into the capture.
struct Captures;

impl<const K: u8, const R: bool> Connect<Kernels<K, R>> for Captures {
    type Value = sim::signal::Level;
    const FROM: Option<u32> = Some(0x200);
    const TO: Option<u32> = Some(0x300);
    const OUTPUT: fn(&Kernel) -> &Output<sim::signal::Level> = |k| &k.line;
    const INPUT: fn(&mut Kernel) -> &mut Input<sim::signal::Level> = |k| &mut k.captured;
    const REACTION: fn(&mut Kernel, &mut View<'_>, Change<sim::signal::Level>) = |k, view, _| {
        k.captures += 1;
        let _ = view.store(0, Width::W32, k.captures);
    };
}

/// K6's clock into its two timers and the core.
struct Clocks<const T: usize>;

impl<const K: u8, const R: bool, const T: usize> Connect<Kernels<K, R>> for Clocks<T> {
    type Value = Clock;
    const FROM: Option<u32> = Some(0x200);
    const TO: Option<u32> = match T {
        0 => Some(0x300),
        1 => Some(0x400),
        _ => None,
    };
    const OUTPUT: fn(&Kernel) -> &Output<Clock> = |k| &k.clock;
    const INPUT: fn(&mut Kernel) -> &mut Input<Clock> = |k| &mut k.timers[T];
    const REACTION: fn(&mut Kernel, &mut View<'_>, Change<Clock>) = |k, view, change| {
        if T < 2 {
            retime(k, view, change, T);
        }
    };
}

impl<const K: u8, const R: bool> Chip for Kernels<K, R> {
    type State = Kernel;
    const TARGETS: &'static [Target<Kernel>] = &[
        Target {
            write: |_, view, _, _| {
                view.wake_at(Some(ps(PERIOD)));
                Ok(())
            },
            ..bytes(0x100)
        },
        bytes(0x200),
        bytes(0x300),
        bytes(0x400),
    ];
    const CONNECTIONS: &'static [Connection<Self>] = match K {
        4 => &[Connection::of::<Updates>()],
        5 => &[Connection::of::<Updates>(), Connection::of::<Captures>()],
        _ => &[
            Connection::of::<Updates>(),
            Connection::of::<Clocks<0>>(),
            Connection::of::<Clocks<1>>(),
            Connection::of::<Clocks<2>>(),
        ],
    };
    const MODELS: &'static [Model<Kernel>] = &[
        Model { target: Some(0x100), wake: produce },
        Model { target: Some(0x200), wake: |k, view, at| consume(K, k, view, at) },
        Model { target: Some(0x300), wake: |_, _, _| {} },
        Model { target: Some(0x400), wake: |_, _, _| {} },
    ];
}

/// `n` periods of the kernel's chip `K`, its work in the reaction if `R`: the producer's updates and what follows.
#[inline(never)]
fn kernel<const K: u8, const R: bool>(n: u64) {
    let mhz48 = Clock::new(Freq::from_hz(48_000_000).expect("48 MHz"), ps(0));
    let state = Kernel {
        update: Output::new(Pulses::ZERO),
        pulses: Input::new(Pulses::ZERO),
        pending: None,
        codes: 0,
        line: Output::new(sim::signal::Level::Low),
        captured: Input::new(sim::signal::Level::Low),
        captures: 0,
        clock: Output::new(mhz48),
        timers: [Input::new(mhz48); 3],
        counts: [Some(Edges::new(mhz48, ps(0))), Some(Edges::new(mhz48, ps(0)))],
    };
    let mut bus = Bus::<Kernels<K, R>>::new(state);
    // The producer's first update at its period, its slot set by a write of its word.
    let _ = bus.write(Transfer::new(0x100, Width::W32).expect("aligned"), 0, || ps(0));
    measured(|| {
        for i in 1..=n {
            bus.wake(ps(PERIOD * i));
        }
    });
    black_box(bus.state().codes + bus.state().captures);
}

/// A Cortex-M33 chip of a flash, its code at 8, and the arming word at `0x4000_0000`.
#[derive(Clone, Debug, PartialEq)]
struct Board {
    flash: sim_model_bench::memory::Flash<32>,
    clock: Input<Clock>,
}

impl Chip for Board {
    type State = Self;
    const TARGETS: &'static [Target<Self>] = &[
        Target {
            base: 0,
            shape: Shape::of::<sim_model_bench::memory::Flash<32>>(),
            read: |b, view, access| sim::memory::read(&mut b.flash, view, access),
            write: |b, view, access, value| sim::memory::write(&mut b.flash, view, access, value),
        },
        Target {
            base: 0x4000_0000,
            shape: Shape::of::<Word>(),
            read: |_, _, _| Ok(0),
            write: |_, view, access, value| {
                if value != 0 {
                    view.wake_at(Some(ps(access.instant().as_ps() + u64::from(value))));
                }
                Ok(())
            },
        },
    ];
    const MODELS: &'static [Model<Self>] = &[Model { target: Some(0x4000_0000), wake: |_, _, _| {} }];
}

impl sim_model_cortex_m::CortexMChip for Board {
    const CLOCK: fn(&Self) -> &Input<Clock> = |b| &b.clock;
}

/// `n` loops of a store to the arming word and a branch back: each store moves the slot 1 ps after it, before the
/// run's end, which ends the run, where `ends`; else it stores 0, which ends none.
#[inline(never)]
fn runs(n: u64, ends: bool) {
    // The vector table, then at 8: ldr r2, [pc, #4]; movs r4, #V; str r4, [r2]; b back to the store; the word's address.
    let mut flash: Vec<u8> = [0x400_u32, 9].iter().flat_map(|w| w.to_le_bytes()).collect();
    let movs = 0x2400 | u16::from(ends);
    flash.extend([0x4A01_u16, movs, 0x6014, 0xE7FD].iter().flat_map(|h| h.to_le_bytes()));
    flash.extend(0x4000_0000_u32.to_le_bytes());
    flash.resize(32, 0);
    let clock = Input::new(Clock::new(Freq::from_hz(160_000_000).expect("160 MHz"), ps(0)));
    let mut bus = Bus::<Board>::new(Board { flash: sim_model_bench::memory::Flash, clock });
    bus.view_mut(0).expect("the flash").copy_from_slice(&flash);
    let config = sim_model_cortex_m::CortexMConfig { vtor: 0, halting_debug: true };
    let translator = sim_engine::Translator::new().expect("a translator");
    let mut core = sim_model_cortex_m::CortexM::new(config, bus, translator);
    // Warm: the block and the copy compiled; a loop is the store's 2 cycles and the branch's 2, 25 000 ps.
    core.run_until(ps(1_000_000));
    measured(|| {
        black_box(core.run_until(ps(1_000_000 + 25_000 * n)));
    });
}

/// What callgrind counts.
#[inline(never)]
fn measured(run: impl FnOnce()) {
    run();
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let n: u64 = args[2].parse().expect("N");
    match args[1].as_str() {
        "set6" => sets::<6>(n, true),
        "nop6" => sets::<6>(n, false),
        "set64" => sets::<64>(n, true),
        "nop64" => sets::<64>(n, false),
        "tree6" => structures("tree", n, 6),
        "tree64" => structures("tree", n, 64),
        "sentinel6" => structures("sentinel", n, 6),
        "sentinel64" => structures("sentinel", n, 64),
        "scan6" => structures("scan", n, 6),
        "scan64" => structures("scan", n, 64),
        "wake" => wakes(n, true),
        "nowake" => wakes(n, false),
        "edges-at" => edges(n, false),
        "edges-change" => edges(n, true),
        "k4r" => kernel::<4, true>(n),
        "k4s" => kernel::<4, false>(n),
        "k5r" => kernel::<5, true>(n),
        "k5s" => kernel::<5, false>(n),
        "k6r" => kernel::<6, true>(n),
        "k6s" => kernel::<6, false>(n),
        "ended" => runs(n, true),
        "kept" => runs(n, false),
        other => panic!("no scenario {other}"),
    }
}

//! GPDMA batched catch-ups (specs/architecture/dma-batch.md "Guarantees"; GPDMA-064-instant-timing; testing.md
//! "Equivalence tests"): over random single-channel software-request configurations and random catch-up points, a
//! GPDMA on the default build, whose catch-ups may batch, shows the same as one on the reference configuration
//! (`.per_beat()`), whose catch-ups make every slot one by one: every register read, every bus access (address, size,
//! value, instant), every output change (interrupt lines, acknowledges), the warnings, and the whole machine state
//! (the GPDMA's registers, FIFOs, arbiter, and next slot, in its snapshot) after every step.

use proptest::prelude::*;
use sim_iface::DmaRequest;
use sim_machine::{Harness, Memory};
use sim_periph::access::Request;
use sim_periph::{Freq, Instant, Level};
use sim_periph_stm32::gpdma::Gpdma;

/// One cycle of the 4 MHz GPDMA clock, in picoseconds.
const C: u64 = 250_000;
/// The source and destination of the channel under test; the destination of an overlapping one.
const SRC: u32 = 0x2000_0000;
const DST: u32 = 0x2004_0000;
const OVERLAPPING: u32 = SRC + 0x40;
/// The memories the GPDMA reaches, [start, end): the source (and an overlapping destination) of the channel under
/// test, its destination, each past its largest block (`BNDT < 0x1_0000`), and the waiting channel's
/// (`0x2010_0000 + 0x100·w`). Kept small, since every step's snapshot holds them.
const MEMORY: [(u32, u32); 3] = [
    (SRC, SRC + 0x1_0100),
    (DST, DST + 0x1_0000),
    (0x2010_0000, 0x2010_1000),
];
/// The request line of the channel that waits for its request (its `REQSEL`).
const LINE: usize = 61;
const REQSEL: u32 = 61;
/// The number of channels, each with its interrupt line.
const CHANNELS: usize = 16;

/// The register of channel `x` at `off` in the channel block.
const fn ch(x: u32, off: u32) -> u32 {
    0x50 + 0x80 * x + off
}

/// The channel under test and its neighbor that waits for a hardware request.
#[derive(Clone, Debug)]
struct Config {
    x: u32,
    /// `CxTR1`: source and destination widths, `PAM`, `SINC`, `DINC`.
    tr1: u32,
    bytes: u32,
    prio: u32,
    htie: bool,
    overlap: bool,
    /// Another channel, enabled, that waits for request line `LINE`.
    waiting: Option<u32>,
}

fn config() -> impl Strategy<Value = Config> {
    (
        (0_u32..16, 0_u32..3, 0_u32..3, 0_u32..2, 0_u32..4),
        (
            1_u32..0x1_0000,
            0_u32..4,
            any::<bool>(),
            prop::bool::weighted(0.15),
        ),
        prop::option::of(0_u32..16),
    )
        .prop_map(
            |((x, sdw, ddw, pam, inc), (bndt, prio, htie, overlap), waiting)| {
                let sw = 1 << sdw;
                Config {
                    x,
                    tr1: (inc >> 1) << 19 | ddw << 16 | pam << 11 | (inc & 1) << 3 | sdw,
                    bytes: (bndt / sw).max(1) * sw,
                    prio,
                    htie,
                    overlap,
                    waiting: waiting.filter(|&w| w != x),
                }
            },
        )
}

/// A step of the script.
#[derive(Clone, Debug)]
enum Op {
    /// Let this many cycles pass.
    Wait(u64),
    /// Read the channel's register at this offset (a catch-up).
    Read(u32),
    /// Read `MISR`.
    Misr,
    /// Drive the waiting channel's request line.
    Edge(bool),
}

fn op() -> impl Strategy<Value = Op> {
    prop_oneof![
        3 => (1_u64..400).prop_map(Op::Wait),
        2 => prop::sample::select(vec![0x10_u32, 0x48, 0x4C, 0x50]).prop_map(Op::Read),
        1 => Just(Op::Misr),
        1 => any::<bool>().prop_map(Op::Edge),
    ]
}

/// Writes `words` of a pattern from `addr` as the test core, in one instant (before the run; the same in every
/// harness).
fn fill(h: &mut Harness, addr: u32, words: u32) {
    let replies = h.same_instant(|s| {
        for i in 0..words {
            let value = 0x9E37_79B9_u32.wrapping_mul(i + 1);
            s.access(Request::write(addr + 4 * i, value));
        }
    });
    for reply in replies {
        reply.into_result().unwrap_or_else(|e| panic!("{e:?}"));
    }
}

/// Writes `value` to the register at `off`.
fn write(h: &mut Harness, off: u32, value: u32) {
    h.access(Request::write(off, value))
        .into_result()
        .unwrap_or_else(|e| panic!("{e:?}"));
}

/// Configures and enables the channels of `cfg`: the waiting one first, then the one under test.
fn configure(h: &mut Harness, cfg: &Config) {
    if let Some(w) = cfg.waiting {
        let src = 0x2010_0000 + 0x100 * w;
        for (off, value) in [(0x40, 0x0008_0008), (0x44, REQSEL), (0x48, 8), (0x4C, src)] {
            write(h, ch(w, off), value);
        }
        write(h, ch(w, 0x50), src + 0x80);
        write(h, ch(w, 0x14), 1);
    }
    let x = cfg.x;
    let dar = if cfg.overlap { OVERLAPPING } else { DST };
    let tr2 = 1 << 9;
    for (off, value) in [
        (0x40, cfg.tr1),
        (0x44, tr2),
        (0x48, cfg.bytes),
        (0x4C, SRC),
        (0x50, dar),
    ] {
        write(h, ch(x, off), value);
    }
    let cr = cfg.prio << 22 | u32::from(cfg.htie) << 9 | 1 << 8 | 1;
    write(h, ch(x, 0x14), cr);
}

/// What a run shows: a register read, the time, or an observation as text; the machine's state as its snapshot's
/// bytes (or why there is none).
#[derive(PartialEq, Eq)]
enum Shown {
    Text(String),
    State(Result<Vec<u8>, String>),
}

/// The engine configuration a harness is built in (testing.md "Equivalence tests").
#[derive(Clone, Copy)]
enum Build {
    /// The default: a catch-up may make its deferred slots in bulk.
    Batched,
    /// The reference configuration (`.per_beat()`): a catch-up makes its deferred slots one by one.
    PerBeat,
}

/// Runs `ops` on a GPDMA configured as `cfg`, built as `build`; what it shows after every step, then its bus
/// accesses, output histories and warnings.
fn run(cfg: &Config, ops: &[Op], build: Build) -> Vec<Shown> {
    let gpdma = Gpdma::default();
    let clock = gpdma.clock();
    let line = gpdma.req(LINE);
    let irq: Vec<_> = (0..CHANNELS).map(|x| gpdma.irq(x)).collect();
    let mut builder = Harness::default().at(0, gpdma);
    for (start, end) in MEMORY {
        builder = builder.at(start, Memory::new(end - start));
    }
    if let Build::PerBeat = build {
        builder = builder.per_beat();
    }
    let mut h = builder.build().unwrap_or_else(|e| panic!("{e:?}"));
    let line = h.partner(&line);
    let freq = Freq::hz(4_000_000).unwrap_or_else(|e| panic!("{e:?}"));
    h.clock(&clock, freq);
    fill(&mut h, SRC, 256);
    configure(&mut h, cfg);
    let x = cfg.x;
    let (mut cycle, mut seen) = (0, Vec::new());
    let text = |seen: &mut Vec<Shown>, s: String| seen.push(Shown::Text(s));
    for op in ops {
        match *op {
            Op::Wait(cycles) => {
                cycle += cycles;
                h.advance_to(Instant::from_ps(cycle * C));
            }
            Op::Read(off) => text(
                &mut seen,
                format!("{:?}", h.access(Request::read(ch(x, off)))),
            ),
            Op::Misr => text(&mut seen, format!("{:?}", h.access(Request::read(0x0C)))),
            Op::Edge(level) => h.drive(line.output(), DmaRequest::from(Level::from(level))),
        }
        text(&mut seen, format!("{:?}", h.now()));
        let state = h.snapshot().map(|s| s.to_bytes());
        seen.push(Shown::State(state.map_err(|e| e.to_string())));
    }
    text(&mut seen, format!("{:?}", h.accesses(0..u32::MAX)));
    text(&mut seen, format!("{:?}", h.history(line.input())));
    for irq in &irq {
        text(&mut seen, format!("{:?}", h.history(irq)));
    }
    text(&mut seen, format!("{:?}", h.warnings()));
    seen
}

proptest! {
    #[test]
    fn batched_catch_ups_show_what_single_slots_show(
        cfg in config(),
        ops in prop::collection::vec(op(), 1..24),
    ) {
        let single = run(&cfg, &ops, Build::PerBeat);
        let batched = run(&cfg, &ops, Build::Batched);
        prop_assert_eq!(single.len(), batched.len());
        for (i, (s, b)) in single.iter().zip(&batched).enumerate() {
            match (s, b) {
                (Shown::Text(s), Shown::Text(b)) => prop_assert_eq!(s, b, "item {}", i),
                _ => prop_assert!(s == b, "item {}: the machine state differs", i),
            }
        }
    }
}

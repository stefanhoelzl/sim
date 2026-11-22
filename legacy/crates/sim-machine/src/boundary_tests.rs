//! The core boundary in the run loop (core-machine.md "The core boundary", "Block end"): `on_event(Pending)` before a
//! run when a handler ran on the core since its last call, here an interrupt line delivered in the instant
//! inside an exception entry's cycles, where no stop of generated code is pending; and the block end after a helper
//! only if it may make work due (`CPSIE`, not `CPSID`).

use std::collections::BTreeMap;

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_periph::model::Description;
use sim_periph::{Env, Freq, HelperOf, Mmio, SimDuration, StandInHost};
use sim_periph_generic::FixedClock;
use sim_types::image::FormulaRecord;

use mover::Mover;
use pair::Pair;
use sink::Sink;
use ticker::Ticker;

use super::*;
use crate::builder::{MachineBuilder, Site};
use crate::cpu_clock::CpuClock;
use crate::grants::Grants;
use crate::host::{Agenda, Timing};
use crate::recorder::Counts;
use crate::system::{Book, Routes, Shared, State, Topology};
use crate::warnings::{DEFAULT_LIMIT, WarningLog};
use crate::{
    BuildOptions, BusMatrix, Compiler, Composite, Execution, Lockstep, Machine, Memory,
    MemoryBlock, Recorder, Warmup,
};
use sim_profile::{Counter, RunCounts};
use std::num::{NonZeroU16, NonZeroU32};

/// The production mode with threshold `threshold` and `workers` compile threads (0: the main thread compiles),
/// in lockstep with a virtual worker of `latency` guest cycles per job if given (needs workers).
fn warmup(threshold: u32, workers: u16, latency: Option<u32>) -> EngineConfig {
    let compiler = match NonZeroU16::new(workers) {
        None => Compiler::MainThread,
        Some(count) => Compiler::Workers {
            count,
            lockstep: latency.map(|latency| Lockstep { latency }),
        },
    };
    EngineConfig::production().with_execution(Execution::Compile {
        warmup: Some(Warmup {
            threshold: NonZeroU32::new(threshold).unwrap(),
            compiler,
        }),
    })
}

const FLASH: u32 = 0x0800_0000;
const SRAM: u32 = 0x2000_0000;
const PAIR: u32 = 0x4000_0000;

/// The test firmware, assembled for `FLASH` (arm-none-eabi-as `-mcpu=cortex-m33`):
///
/// ```text
/// vectors: .word 0x20001000, reset+1, 14 x spin+1, irq0+1, irq1+1
/// reset:   ldr r0, =0xE000E400 ; ldr r1, =0x4080 ; str r1, [r0]   @ IRQ0 priority 0x80, IRQ1 0x40
///          ldr r0, =0xE000E100 ; movs r1, #3 ; str r1, [r0]       @ both enabled
///          movs r4, #0 ; ldr r0, =PAIR ; str r1, [r0]              @ ARM: line 0 now, line 1 50 ns later
/// spin:    b spin
/// irq0:    adds r4, #1 ; str r4, [SRAM] ; str #1, [PAIR+4]          @ its sequence number, ACK line 0
///          ldr r1, [PAIR] ; str r1, [SRAM+8] ; bx lr               @ the lines after the ACK
/// irq1:    adds r4, #1 ; str r4, [SRAM+4] ; str #2, [PAIR+4] ; bx lr
/// ```
const IMAGE: &[u8] = &[
    0x00, 0x10, 0x00, 0x20, 0x49, 0x00, 0x00, 0x08, 0x5f, 0x00, 0x00, 0x08, 0x5f, 0x00, 0x00, 0x08,
    0x5f, 0x00, 0x00, 0x08, 0x5f, 0x00, 0x00, 0x08, 0x5f, 0x00, 0x00, 0x08, 0x5f, 0x00, 0x00, 0x08,
    0x5f, 0x00, 0x00, 0x08, 0x5f, 0x00, 0x00, 0x08, 0x5f, 0x00, 0x00, 0x08, 0x5f, 0x00, 0x00, 0x08,
    0x5f, 0x00, 0x00, 0x08, 0x5f, 0x00, 0x00, 0x08, 0x5f, 0x00, 0x00, 0x08, 0x5f, 0x00, 0x00, 0x08,
    0x61, 0x00, 0x00, 0x08, 0x7b, 0x00, 0x00, 0x08, 0x10, 0x48, 0x4f, 0xf4, 0x81, 0x41, 0x01, 0x60,
    0x0f, 0x48, 0x03, 0x21, 0x01, 0x60, 0x00, 0x24, 0x4f, 0xf0, 0x80, 0x40, 0x01, 0x60, 0xfe, 0xe7,
    0x01, 0x34, 0x4f, 0xf0, 0x00, 0x50, 0x04, 0x60, 0x4f, 0xf0, 0x80, 0x40, 0x01, 0x21, 0x41, 0x60,
    0x01, 0x68, 0x4f, 0xf0, 0x00, 0x50, 0x81, 0x60, 0x70, 0x47, 0x01, 0x34, 0x4f, 0xf0, 0x00, 0x50,
    0x44, 0x60, 0x4f, 0xf0, 0x80, 0x40, 0x02, 0x21, 0x41, 0x60, 0x70, 0x47, 0x00, 0xe4, 0x00, 0xe0,
    0x00, 0xe1, 0x00, 0xe0,
];

/// The register list of a [`Pair`]: `ARM` (0x0) a write arms the lines, a read gives them; `ACK` (0x4) a write
/// lowers lines.
macro_rules! pair_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            ARM @ 0x0 reset 0x0 { V @ 0:2 rw; }
            ACK @ 0x4 reset 0x0 { V @ 0:2 rw; }
        } }
    };
}

/// Two interrupt lines: a write to offset 0 raises `low` at once and `high` 50 ns later (inside the 12 cycles
/// of 10 ns of the exception entry `low` causes); a write to offset 4 lowers the lines of its set bits (bit 0
/// `low`, bit 1 `high`); a read gives the lines (bit 0 `low`, bit 1 `high`).
#[sim_regs_macro::model(regs = pair_regs)]
pub mod pair {
    use sim_periph::time::{Stamp, Step};
    use sim_periph::{FieldWrite, Level, SimDuration, State};

    /// The pair's description.
    pub struct Pair {}

    struct Model {
        low: State<bool>,
        high: State<bool>,
        late: Stamp,
    }

    impl Model {
        #[on(Step::events(&self.late))]
        fn late(&mut self) {
            *self.high = true;
        }

        #[read(ARM.V)]
        fn arm(&self) -> u32 {
            self.lines()
        }

        #[write(ARM.V)]
        fn armed(&mut self) {
            *self.low = true;
            self.late.record_after(SimDuration::from_ps(50_000));
        }

        #[write(ACK.V)]
        fn acked(&mut self, req: FieldWrite<PairAck, u32>) {
            let value = req.written();
            *self.low &= value & 1 == 0;
            *self.high &= value & 2 == 0;
        }

        /// Interrupt line 0.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn low(&self) -> Level {
            Level::from(*self.low)
        }

        /// Interrupt line 1.
        #[must_use]
        #[expect(
            unreachable_pub,
            reason = "a value output is a `pub` method of `Model` (ports.md), here of a model private to its test"
        )]
        pub fn high(&self) -> Level {
            Level::from(*self.high)
        }

        /// The lines: bit 0 `low`, bit 1 `high`.
        pub(crate) fn lines(&self) -> u32 {
            u32::from(*self.low) | u32::from(*self.high) << 1
        }
    }
}

/// A Cortex-M33 at 100 MHz with 4 KiB of flash at `FLASH` and 8 KiB of SRAM at `SRAM`, on a matrix that attaches
/// both of the core's ports.
#[derive(Composite)]
struct Chip {
    hclk: FixedClock,
    cpu: CortexM,
    matrix: BusMatrix,
    flash: MemoryBlock,
    sram: MemoryBlock,
}

impl Chip {
    fn new() -> Self {
        let hclk = FixedClock::builder()
            .freq(Freq::hz(100_000_000).unwrap())
            .build();
        let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
        let matrix = BusMatrix::new();
        matrix.input(cpu.port(CorePort::CAhb));
        matrix.input(cpu.port(CorePort::SAhb));
        let flash = MemoryBlock::new(Memory::flash(0x1000));
        let sram = MemoryBlock::new(Memory::ram(0x2000));
        hclk.clock().to(cpu.processor_clock());
        matrix.output(FLASH..FLASH + 0x1000).to(&flash);
        matrix.output(SRAM..SRAM + 0x2000).to(&sram);
        Self {
            hclk,
            cpu,
            matrix,
            flash,
            sram,
        }
    }
}

/// The chip with the [`Pair`] on its interrupt lines 0 and 1.
#[derive(Composite)]
struct WithPair {
    chip: Chip,
    pair: Pair,
}

/// The machine after [`IMAGE`] ran for 5 us in `mode`, built with `recorder`, and the sequence
/// numbers of the handlers of IRQ0 and IRQ1 and the lines IRQ0's handler read after its ACK.
fn handler_order(mode: EngineConfig, recorder: Recorder) -> (Machine, [u32; 3]) {
    handler_order_tapped(mode, recorder, &[])
}

/// [`handler_order`] with a tap on each of the address `ranges` (accesses completed, of every master).
fn handler_order_tapped(
    mode: EngineConfig,
    recorder: Recorder,
    ranges: &[std::ops::Range<u32>],
) -> (Machine, [u32; 3]) {
    handler_order_with(mode, recorder, ranges)
}

/// [`handler_order_tapped`] with the whole engine configuration.
fn handler_order_with(
    config: EngineConfig,
    recorder: Recorder,
    ranges: &[std::ops::Range<u32>],
) -> (Machine, [u32; 3]) {
    let mut m = pair_machine(config, recorder);
    for range in ranges {
        m.add_tap(crate::Tap {
            range: range.clone(),
            interest: crate::Interest::Accesses,
            master: None,
        });
    }
    let order = run_pair(&mut m);
    (m, order)
}

/// The machine of [`WithPair`] with the whole engine configuration `config`, built with `recorder`.
fn pair_machine(config: EngineConfig, recorder: Recorder) -> Machine {
    let chip = Chip::new();
    let pair = Pair::default();
    chip.matrix.output(PAIR..PAIR + 0x400).to(&pair);
    pair.low().to(chip.cpu.irq(0));
    pair.high().to(chip.cpu.irq(1));
    let mut options = BuildOptions::new();
    options.jit(config);
    options.profiler(recorder);
    Machine::build_with(&WithPair { chip, pair }, options).unwrap()
}

/// [`IMAGE`] run for 5 us on `m`: the sequence numbers of the handlers of IRQ0 and IRQ1 and the lines IRQ0's
/// handler read after its ACK.
fn run_pair(m: &mut Machine) -> [u32; 3] {
    let pair = m.find::<Pair>("pair").unwrap();
    assert!(m.write_memory(FLASH, IMAGE));
    m.run_for(SimDuration::from_ps(5_000_000)).unwrap();
    assert_eq!(m.model(pair).lines(), 0, "both acknowledged");
    let mut words = [0; 12];
    assert!(m.read_memory(SRAM, &mut words));
    let word = |i: usize| u32::from_le_bytes([0, 1, 2, 3].map(|b| words[i * 4 + b]));
    [word(0), word(1), word(2)]
}

/// A word load the image serves is no slow-path access of the machine. With the
/// view slot of `ARM` (the lines, a `&self` read method) given a load kind before the run, IRQ0's handler reads
/// the view word (0, what the model answers after both ACKs) without a model call: the work is the same, `mmio`
/// and `slow_loads` count one access less than the run without the kind (the interpreter's handler serves it
/// without `EngineProbe::At`, the JIT inline), and a counting and a full recorder count the same.
#[test]
fn an_image_served_read_is_no_slow_access_and_both_recorders_count_it_alike() {
    for mode in [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
    ] {
        let run = |recorder, served| {
            let mut m = pair_machine(mode, recorder);
            if served {
                let (id, slot) = m.image_at(PAIR).unwrap();
                m.set_word_kind(id, slot, sim_types::image::KIND_LOAD);
            }
            (run_pair(&mut m), m.profiler().counts())
        };
        let (called, before) = run(Recorder::counting(), false);
        let (counting, counts) = run(Recorder::counting(), true);
        let (full, full_counts) = run(Recorder::full(), true);
        assert_eq!([called, counting, full], [[2, 1, 0]; 3], "{mode:?}");
        assert_eq!(full_counts, counts, "{mode:?}");
        for counter in [Counter::Mmio, Counter::SlowLoads] {
            assert_eq!(counts[counter] + 1, before[counter], "{mode:?} {counter:?}");
        }
    }
}

/// A word of an image mapping written between runs through guest memory as the machine sees it (the engine) lands
/// in the model's registered image: the view slot of `ARM` holds it, and a slot of no word takes nothing.
#[test]
fn an_image_word_written_between_runs_lands_in_the_registered_image() {
    let mut m = pair_machine(EngineConfig::compile_first(), Recorder::off());
    let (id, slot) = m.image_at(PAIR).unwrap();
    m.set_image_word(id, slot, 0x55);
    m.set_image_word(id, u16::MAX, 0x66);
    let images = m.registered_images();
    let (_, pair) = images.iter().find(|(name, _)| *name == "pair").unwrap();
    let words: Vec<u32> = (0..1024).map(|w| pair[0][0].word(w)).collect();
    assert_eq!(words[usize::from(slot)], 0x55);
    assert_eq!(words.iter().filter(|&&w| w != 0).count(), 1);
}

const TICKER: u32 = 0x4000_1000;

/// The register list of a [`Ticker`]: `CNT` (0x0) reads a counter of the kernel clock; `PLAIN` (0x4) is a plain
/// register.
macro_rules! tick_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            CNT @ 0x0 reset 0x0 { V @ 0:32 ro; }
            PLAIN @ 0x4 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// A counter of its kernel clock at `CNT`, from 0, and a plain register.
#[sim_regs_macro::model(regs = tick_regs)]
pub mod ticker {
    use sim_periph::Polled;
    use sim_periph::time::{Anchored, Clock, Counter};

    /// The ticker's description.
    pub struct Ticker {}

    struct Model {
        pub kernel: Polled<Clock>,
    }

    impl Model {
        #[continuous]
        fn cnt(&self) -> Counter {
            Counter::on(*self.kernel)
        }

        #[read(CNT)]
        fn cnt_value(&self) -> Anchored<Counter> {
            self.cnt()
        }
    }
}

/// The chip with a [`Ticker`] at [`TICKER`], counting the chip's 100 MHz clock, the core's.
#[derive(Composite)]
struct WithTicker {
    chip: Chip,
    ticker: Ticker,
}

/// The test firmware of [`ticks`] (arm-none-eabi-as `-mcpu=cortex-m33`):
///
/// ```text
/// vectors: .word 0x20001000, reset+1
/// reset:   ldr r0, =TICKER ; ldr r1, [r0] ; ldr r2, [r0, #4]     @ CNT, PLAIN
///          mov.w r3, #SRAM ; str r1, [r3] ; str r2, [r3, #4]
/// spin:    b spin
/// ```
const TICKS: &[u8] = &[
    0x00, 0x10, 0x00, 0x20, 0x09, 0x00, 0x00, 0x08, 0x03, 0x48, 0x01, 0x68, 0x42, 0x68, 0x4f, 0xf0,
    0x00, 0x53, 0x19, 0x60, 0x5a, 0x60, 0xfe, 0xe7, 0x00, 0x10, 0x00, 0x40,
];

/// What [`TICKS`] read from `CNT` and `PLAIN` in a run of 1 us in `mode`, after `set` had the machine and the
/// image mapping and slot a word load of `CNT` reads (its view slot).
fn ticks(mode: EngineConfig, set: impl FnOnce(&mut Machine, MappingId, u16)) -> [u32; 2] {
    let chip = Chip::new();
    let ticker = Ticker::default();
    chip.matrix.output(TICKER..TICKER + 0x400).to(&ticker);
    chip.hclk.clock().to(ticker.kernel());
    let mut options = BuildOptions::new();
    options.jit(mode);
    let mut m = Machine::build_with(&WithTicker { chip, ticker }, options).unwrap();
    let (id, slot) = m.image_at(TICKER).unwrap();
    set(&mut m, id, slot);
    assert!(m.write_memory(FLASH, TICKS));
    m.run_for(SimDuration::from_ps(1_000_000)).unwrap();
    let mut words = [0; 8];
    assert!(m.read_memory(SRAM, &mut words));
    let word = |i: usize| u32::from_le_bytes([0, 1, 2, 3].map(|b| words[i * 4 + b]));
    [word(0), word(1)]
}

/// A stopped count of 0x5A5A: `first` at the end of time, so the count stays `kbase` = 0, below `s0`, and the value
/// is `v0`, at every instant of the run; the whole register.
fn held() -> FormulaRecord {
    FormulaRecord::new([u64::MAX, 1, 0, u64::MAX, 1, 0x5A5A, 0, 0, 0, 0xFFFF_FFFF, 0]).unwrap()
}

/// A formula record written between runs through guest memory as the machine sees it (the engine,
/// `GuestMem::set_formula`) for the view slot of `CNT` sets its `KIND_FORMULA` with it: the load reads the
/// record's value, 0x5A5A, not the model's count. A record for a slot without one (the stored words of `CNT` and of
/// `PLAIN`) changes neither register's value.
#[test]
fn a_formula_record_written_through_guest_memory_serves_its_counter() {
    for mode in [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
    ] {
        let served = ticks(mode, |m, id, slot| {
            m.set_formula(id, slot, &held());
            let other =
                FormulaRecord::new([0, 1, 0, 0, 1, 0x6666, 0, 0, 0, 0xFFFF_FFFF, 0]).unwrap();
            m.set_formula(id, 0, &other);
            m.set_formula(id, 1, &other);
        });
        assert_eq!(served, [0x5A5A, 0], "{mode:?}");
    }
}

/// Guest memory without image mappings: four bytes.
struct Bytes([u8; 4]);

impl GuestMem for Bytes {
    fn read(&self, _: u32, buf: &mut [u8]) -> bool {
        buf.copy_from_slice(&self.0[..buf.len()]);
        true
    }

    fn write(&mut self, _: u32, data: &[u8]) -> bool {
        self.0[..data.len()].copy_from_slice(data);
        true
    }
}

/// Memory without image mappings takes a formula record for the mapping of another memory and
/// changes none of its bytes.
#[test]
fn memory_without_image_mappings_takes_a_formula_record_and_keeps_its_bytes() {
    let mut bytes = Bytes([1, 2, 3, 4]);
    ticks(EngineConfig::interpret_only(), |_, id, slot| {
        GuestMem::set_formula(&mut bytes, id, slot, &held());
    });
    let mut read = [0; 4];
    assert!(bytes.read(0, &mut read));
    assert_eq!(read, [1, 2, 3, 4]);
}

/// `x` formats (`Debug`) with every one of `parts` in it.
fn shows(x: &impl std::fmt::Debug, parts: &[&str]) {
    let text = format!("{x:?}");
    for part in parts {
        assert!(text.contains(part), "{part:?} not in {text}");
    }
}

/// The builder and the handles show what they hold (`Debug`): the builder the names of its slots, a `#[model]` part's
/// handle its slot; the core's handle is the one of slot 0, where a description build places it. A window's site
/// shows its base.
#[test]
fn the_builder_and_the_handles_show_what_they_hold() {
    let site = Site { base: PAIR };
    shows(&site, &["Site { base: 1073741824 }"]);
    let mut b = MachineBuilder::new();
    shows(&b, &[r#"MachineBuilder { slots: [""], .. }"#]);
    let clock = FixedClock::builder()
        .freq(Freq::hz(100_000_000).unwrap())
        .build();
    b.model(
        ("hclk".to_owned(), std::any::type_name::<FixedClock>()),
        clock.create(),
        None,
    );
    shows(&b, &[r#"slots: ["", "hclk"]"#]);
    let m = Machine::build(&Chip::new()).unwrap();
    let hclk = m.find::<FixedClock>("hclk").unwrap();
    // A handle of a `#[model]` part holds its slot only (`Handle<D: Description>`).
    shows(&hclk, &["Handle { slot: SlotId("]);
    let cpu = m.find::<CortexM>("cpu").unwrap();
    shows(&cpu, &["Handle { slot: SlotId(0) }"]);
}

/// The build options show the JIT options, the number of probes, the warning limit, the recorder, and the kinds
/// the register image does not serve (`Debug`).
#[test]
fn the_build_options_show_what_they_hold() {
    let mut options = BuildOptions::new();
    options.probe(Probe0);
    options.warning_limit(7);
    options.image_off(crate::ImageKind::View);
    options.per_beat();
    shows(
        &options,
        &[
            "BuildOptions { jit: EngineConfig {",
            "probes: 1",
            "warning_limit: 7, recorder: Recorder(Off), image_off: ImageOff(2), per_beat: true }",
        ],
    );
}

/// A probe that does nothing.
struct Probe0;

impl sim_types::Probe for Probe0 {
    fn on_event(
        &mut self,
        _: sim_types::DebugEvent<'_>,
        _: &mut dyn sim_types::DebugAccess,
    ) -> sim_types::ProbeAction {
        sim_types::ProbeAction::Pass
    }
}

/// The machine and its profiler show what they hold (`Debug`); the machine is a description build of the chip with
/// the [`Pair`].
#[test]
fn the_machine_and_its_profiler_show_what_they_hold() {
    let mut m = pair_machine(EngineConfig::default(), Recorder::off());
    shows(
        &m,
        &[
            "Machine { end: ",
            r#"names: ["chip.cpu", "chip.hclk", "pair"]"#,
            "config: EngineConfig {",
        ],
    );
    shows(&m.profiler(), &["Profiler { machine: Machine {"]);
}

/// The window of the [`Sink`].
const SINK: u32 = 0x4000_0400;

/// The words the [`Mover`] writes into the [`Sink`] at each rising edge of its line.
const MOVED: [u32; 3] = [0x11, 0x22, 0x33];

/// A DMA-like master (its action takes the `bus` parameter that the transfer masters replace): at each rising edge of
/// `line` it writes [`MOVED`] to the [`Sink`]'s `DATA` through the bus (the generic path into a model's window);
/// `failed` counts the writes the bus refused.
#[sim_regs_macro::model]
pub mod mover {
    use sim_periph::model::Effects;
    use sim_periph::{Bus, Level, MasterAccess, Sampled, Size, State, access::NeutralAttrs};
    use sim_types::Addr;

    /// The mover's description.
    pub struct Mover {}

    impl sim_periph::middleware::MasterPorts for Model {
        type Port = ();
    }

    struct Model {
        pub line: Sampled<Level>,
        failed: State<u32>,
    }

    impl Model {
        #[on(line)]
        fn moved(&mut self, fx: &mut Effects, bus: &mut dyn Bus) {
            if *self.line != Level::High {
                return;
            }
            let now = fx.instant();
            for word in super::MOVED {
                let access = MasterAccess {
                    addr: Addr::new(super::SINK),
                    size: Size::Word,
                    now,
                    attrs: NeutralAttrs::PRIVILEGED,
                };
                *self.failed += u32::from(bus.on(()).write(access, word).is_err());
            }
        }

        /// The writes the bus refused.
        pub(crate) fn failed(&self) -> u32 {
            *self.failed
        }
    }
}

/// The register list of a [`Sink`]: `DATA` (0x0), a write appends the word to the sink's.
macro_rules! sink_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            DATA @ 0x0 reset 0x0 { V @ 0:32 rw; }
        } }
    };
}

/// Keeps the words written to its `DATA`, in order.
#[sim_regs_macro::model(regs = sink_regs)]
pub mod sink {
    use sim_periph::{FieldWrite, State};

    /// The sink's description.
    pub struct Sink {}

    struct Model {
        words: State<Vec<u32>>,
    }

    impl Model {
        #[write(DATA.V)]
        fn data(&mut self, req: FieldWrite<SinkData, u32>) {
            self.words.push(req.written());
        }

        /// The words written, in order.
        pub(crate) fn words(&self) -> Vec<u32> {
            self.words.clone()
        }
    }
}

/// The chip with the [`Pair`] on its interrupt lines 0 and 1, and the [`Mover`] on `low`, writing to the [`Sink`].
#[derive(Composite)]
struct WithMover {
    chip: Chip,
    pair: Pair,
    mover: Mover,
    sink: Sink,
}

/// What a run of [`IMAGE`] with the [`Mover`] shows of its work: its exit, the time, the CPU cycles, the handler order,
/// the registers, the SRAM, the tap hits on the sink's window, the words the sink got and the mover's refused writes.
type Work = (
    Exit,
    Instant,
    sim_types::Ticks,
    [u32; 3],
    sim_cortex_m::CortexMRegisters,
    [u8; 48],
    Vec<crate::TapHit>,
    Vec<u32>,
    u32,
);

/// [`IMAGE`] run for 5 us in `mode` with the [`Mover`], built with `recorder`, and a tap on the sink's window: its
/// [`Work`] and the counts.
fn moved(mode: EngineConfig, recorder: Recorder) -> (Work, RunCounts) {
    let chip = Chip::new();
    let (pair, mover, sink) = (Pair::default(), Mover::default(), Sink::default());
    chip.matrix.input(mover.port(()));
    chip.matrix.output(PAIR..PAIR + 0x400).to(&pair);
    chip.matrix.output(SINK..SINK + 0x400).to(&sink);
    pair.low().to(chip.cpu.irq(0));
    pair.low().to(mover.line());
    pair.high().to(chip.cpu.irq(1));
    let mut options = BuildOptions::new();
    options.jit(mode);
    options.profiler(recorder);
    let composite = WithMover {
        chip,
        pair,
        mover,
        sink,
    };
    let mut m = Machine::build_with(&composite, options).unwrap();
    let (mover, sink) = (
        m.find::<Mover>("mover").unwrap(),
        m.find::<Sink>("sink").unwrap(),
    );
    m.add_tap(crate::Tap {
        range: SINK..SINK + 0x400,
        interest: crate::Interest::Accesses,
        master: None,
    });
    assert!(m.write_memory(FLASH, IMAGE));
    let exit = m.run_for(SimDuration::from_ps(5_000_000)).unwrap();
    let mut sram = [0; 48];
    assert!(m.read_memory(SRAM, &mut sram));
    let at = |i: usize| u32::from_le_bytes([0, 1, 2, 3].map(|b| sram[i * 4 + b]));
    let order = [at(0), at(1), at(2)];
    let regs = *m.core::<CortexM>().unwrap().registers();
    let work = (
        exit,
        m.now(),
        m.cpu_cycles(),
        order,
        regs,
        sram,
        m.take_tap_hits(),
        m.model(sink).words(),
        m.model(mover).failed(),
    );
    (work, m.profiler().counts())
}

/// PROF1-4-boundary-identical-work: the three instantiations (profiling.md "Choosing the instantiation", "Guarantees"):
/// built off, counting or full, the run is the same (the exit, the time, the CPU cycles, the handler order, the
/// registers, SRAM, and the tap hits of a DMA-like master writing a model's window on the generic path); the counting
/// and the full recorder count the same, and one that is off counts nothing (PROF1-5).
#[test]
fn an_interrupt_arriving_in_an_exception_entry_preempts_before_the_handlers_first_instruction() {
    // Free-running compile workers (production): when a translation is ready is host timing, so the engine's counts
    // (chained, interpreted) may differ between runs; the machine's are guest work, as main compared them.
    let machine = [
        Counter::Deliveries,
        Counter::Mmio,
        Counter::Timers,
        Counter::Commits,
    ];
    for (mode, timed) in [
        (EngineConfig::compile_first(), false),
        (EngineConfig::interpret_only(), false),
        (EngineConfig::production(), true),
        (warmup(1, 0, None), false),
    ] {
        let [(off, off_counts), (counting, counts), (full, full_counts)] =
            [Recorder::off(), Recorder::counting(), Recorder::full()].map(|r| moved(mode, r));
        assert_eq!(
            off.3,
            [2, 1, 0],
            "{mode:?}: IRQ1's handler first, then IRQ0's (which reads both lines low)"
        );
        assert_eq!(
            (off.6.len(), &off.7, off.8),
            (MOVED.len(), &MOVED.to_vec(), 0),
            "{mode:?}: the mover wrote the sink once, each write a tap hit"
        );
        assert_eq!((&counting, &full), (&off, &off), "{mode:?}");
        if timed {
            assert_eq!(
                machine.map(|c| full_counts[c]),
                machine.map(|c| counts[c]),
                "{mode:?}"
            );
        } else {
            assert_eq!(full_counts, counts, "{mode:?}");
        }
        assert_eq!(off_counts, RunCounts::default(), "{mode:?}");
        assert!(
            counts[Counter::Mmio] > 0 && counts[Counter::Blocks] > 0,
            "{mode:?}"
        );
    }
}

/// The frames of a profiled run (profiling.md "Frames and the host clock"): the run's slices (JIT runs, instants, core
/// events) and the engine's work (translation, interpretation, the main thread's install) (the MMIO frames have their
/// own test), and the agenda's plan, each with calls; the models' frames have their own tests.
#[test]
fn a_profiled_run_records_the_frames_of_its_slices_and_of_the_engine() {
    let (mut m, _) = handler_order(warmup(1, 0, None), Recorder::full());
    let profile = m.profiler().collect();
    let mut components = std::collections::BTreeMap::new();
    for (stack, values) in profile.samples() {
        let [root, component] = &stack.frames[..] else {
            continue;
        };
        if root.name == "memory" {
            continue;
        }
        assert!(root.name.starts_with("guest:"));
        *components.entry(component.name.as_str()).or_insert(0) += values[1];
    }
    let names: Vec<_> = components.keys().copied().collect();
    assert_eq!(
        names,
        ["interp", "jit", "nvic", "reconcile", "timers", "translate"]
    );
    assert!(components.values().all(|&calls| calls > 0));
    // The instants of the time-driven work, whichever exception they ran in (the sample's label).
    let time_calls: i64 = profile
        .samples()
        .filter(|(s, _)| {
            matches!(&s.frames[..], [r, c] if r.name == "guest:(time)" && c.name == "reconcile")
        })
        .map(|(_, v)| v[1])
        .sum();
    assert!(time_calls > 0);
}

/// The exceptions of a profiled run (profiling.md "Roots"): the entry and the return of each handler are `nvic`
/// frames rooted at the handler's first instruction and labeled with the exception, in all tiers. IRQ1 preempts
/// IRQ0 before its first instruction, so neither is a tail-chain, and the frames the handlers' own work opens
/// carry the label of the exception they ran in. Each handler's acknowledging write lowers its line: the line is a
/// noted input of the core, which the core takes in its next `on_event`, so no line change is an
/// `nvic` delivery frame.
#[test]
fn a_profiled_run_records_the_entry_and_return_of_each_exception() {
    for mode in [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
        warmup(1, 0, None),
    ] {
        let (mut m, _) = handler_order(mode, Recorder::full());
        let profile = m.profiler().collect();
        let mut transitions = std::collections::BTreeMap::new();
        let mut labeled = 0;
        let deliveries = profile
            .samples()
            .filter(|(s, _)| {
                (s.frames.windows(2)).any(|w| w[0].name == "nvic" && w[1].name == "delivery")
            })
            .count();
        assert_eq!(deliveries, 0, "{mode:?}: no line change is a delivery");
        for (stack, values) in profile.samples() {
            let exception = stack
                .labels
                .iter()
                .find_map(|l| match (&l.key[..], &l.value) {
                    ("exception", sim_profile::LabelValue::Num(n)) => Some(*n),
                    _ => None,
                });
            labeled += i64::from(exception.is_some()) * values[1];
            if let ([root, nvic, kind], Some(n)) = (&stack.frames[..], exception)
                && nvic.name == "nvic"
            {
                transitions.insert((n, kind.name.clone()), (root.address, values[1]));
            }
        }
        let transitions: Vec<_> = transitions.into_iter().collect();
        assert_eq!(
            transitions,
            [
                ((16, "entry".to_owned()), (Some(0x0800_0060), 1)),
                ((16, "return".to_owned()), (Some(0x0800_0060), 1)),
                ((17, "entry".to_owned()), (Some(0x0800_007a), 1)),
                ((17, "return".to_owned()), (Some(0x0800_007a), 1)),
            ],
            "{mode:?}"
        );
        assert!(
            labeled > 4,
            "{mode:?}: the handlers' frames carry the label"
        );
    }
}

/// The engine's counts in the profile of a run in all tiers (profiling.md "Code hooks"): the
/// entries of compiled blocks are the calls of the `jit` keys, the interpreted runs those of the `interp` keys,
/// together every block the engine ran (`blocks`, exact); the fast loads and stores are the calls of `access` keys, the
/// same in every tier; and the frames of a slow access are rooted at its instruction, not at the start of the run that
/// made it.
#[test]
fn a_profiled_run_counts_blocks_and_fast_accesses_and_roots_mmio_frames_at_their_instruction() {
    let expected_roots = [
        ("reg:chip.cpu.#99 w", 0x0800_004e),
        ("reg:chip.cpu.#19 w", 0x0800_0054),
        ("reg:pair.ARM w", 0x0800_005c),
        ("reg:pair.ACK w", 0x0800_006e),
        ("reg:pair.ARM r", 0x0800_0070),
        ("reg:pair.ACK w", 0x0800_0088),
    ];
    let mut fast = Vec::new();
    for execution in [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
        warmup(2, 0, None),
    ] {
        let config = execution;
        let (mut m, _) = handler_order_with(config, Recorder::full(), &[]);
        let profile = m.profiler().collect();
        let (mut calls, mut access, mut roots) =
            (std::collections::BTreeMap::new(), [0; 2], Vec::new());
        for (stack, values) in profile.samples() {
            let names: Vec<_> = stack.frames.iter().map(|f| f.name.as_str()).collect();
            match names[..] {
                [_, component] => *calls.entry(component.to_owned()).or_insert(0) += values[1],
                ["framework", "engine", counter] => {
                    calls.insert(counter.to_owned(), values[1]);
                }
                [_, "access", "load fast"] => access[0] += values[1],
                [_, "access", "store fast"] => access[1] += values[1],
                [_, "mmio", reg] => roots.push((reg.to_owned(), stack.frames[0].address.unwrap())),
                _ => {}
            }
        }
        let calls = |name: &str| calls.get(name).copied().unwrap_or(0);
        let block_runs = calls("jit") + calls("interp");
        assert_eq!(
            block_runs,
            calls("blocks"),
            "{execution:?}: every block run"
        );
        assert_eq!(calls("interp"), calls("interpreted"), "{execution:?}");
        let roots: Vec<_> = roots.iter().map(|(r, a)| (r.as_str(), *a)).collect();
        assert_eq!(roots, expected_roots, "{execution:?}");
        fast.push(access);
    }
    assert!(fast[0][1] > 0, "the run stores to SRAM: {fast:?}");
    assert!(
        fast.iter().all(|f| *f == fast[0]),
        "the same in every tier: {fast:?}"
    );
}

/// The MMIO frames of a profiled run (profiling.md "MMIO and slow-path reasons"): the generic way is one plain `mmio`
/// frame with its register, counted by the admitted accesses; every access of this run takes it, as no key comes a
/// fourth time, when the place index would serve it (the routed frames:
/// `an_index_hit_records_the_model_frame_below_its_mmio_frame`). Together they are all of the `mmio` counter.
#[test]
fn a_profiled_run_records_generic_mmio_frames_with_registers_and_admitted_counts() {
    let (mut m, _) = handler_order(EngineConfig::interpret_only(), Recorder::full());
    let profile = m.profiler().collect();
    let (mut routed, mut generic) = (Vec::new(), Vec::new());
    for (stack, values) in profile.samples() {
        let names: Vec<_> = stack.frames.iter().map(|f| f.name.as_str()).collect();
        match names[..] {
            [_, "mmio"] => generic.push(("-".to_owned(), values[1])),
            [_, "mmio", reg] => generic.push((reg.to_owned(), values[1])),
            [_, "mmio", reg, model] => routed.push((reg.to_owned(), model.to_owned(), values[1])),
            _ => {}
        }
    }
    let generic: Vec<_> = generic
        .iter()
        .map(|(reg, calls)| (reg.as_str(), *calls))
        .collect();
    assert_eq!(
        generic,
        [
            ("reg:chip.cpu.#99 w", 1),
            ("reg:chip.cpu.#19 w", 1),
            ("reg:pair.ARM w", 1),
            ("reg:pair.ACK w", 1),
            ("reg:pair.ARM r", 1),
            ("reg:pair.ACK w", 1),
        ],
        "the register of each, calls only where the generic way served it"
    );
    assert_eq!(routed, [], "no access the place index serves");
    let all = routed.iter().map(|r| r.2).sum::<i64>() + generic.iter().map(|g| g.1).sum::<i64>();
    let mmio = m.profiler().counts()[Counter::Mmio];
    assert_eq!(all, i64::try_from(mmio).unwrap());
    assert_eq!(
        mmio, 6,
        "two writes to the core's NVIC, ARM written, ACK twice, ARM read"
    );
}

/// The generic way of a tapped window and of tapped memory (profiling.md "MMIO and slow-path reasons"): the same plain
/// `mmio` frame, with the register where the access resolves to one (a window) and without where it does not (memory),
/// counted by the admitted accesses.
#[test]
fn a_tapped_access_is_one_plain_mmio_frame_with_its_register_if_it_has_one() {
    let (mut m, _) = handler_order_tapped(
        EngineConfig::interpret_only(),
        Recorder::full(),
        &[PAIR..PAIR + 0x400, SRAM..SRAM + 16],
    );
    let profile = m.profiler().collect();
    let mut mmio = std::collections::BTreeMap::new();
    for (stack, values) in profile.samples() {
        let names: Vec<_> = stack.frames.iter().map(|f| f.name.as_str()).collect();
        if let [_, "mmio", rest @ ..] = &names[..] {
            assert!(rest.len() <= 1, "no model or layer frame: {names:?}");
            *mmio
                .entry(rest.first().copied().unwrap_or("-"))
                .or_insert(0) += values[1];
        }
    }
    let registers: Vec<_> = mmio
        .iter()
        .filter(|(k, _)| k.starts_with("reg:pair."))
        .collect();
    assert_eq!(
        registers,
        [
            (&"reg:pair.ACK w", &2),
            (&"reg:pair.ARM r", &1),
            (&"reg:pair.ARM w", &1)
        ]
    );
    assert_eq!(
        mmio["-"], 0,
        "memory is not MMIO: the frame has time and no admitted access"
    );
    let admitted: i64 = mmio.values().sum();
    let mmio = m.profiler().counts()[Counter::Mmio];
    assert_eq!(admitted, i64::try_from(mmio).unwrap());
}

/// The second test firmware, assembled for `FLASH` like [`IMAGE`]:
///
/// ```text
/// vectors: .word 0x20001000, reset+1, 14 x spin+1, irq0+1
/// reset:   8 x cpsid i                                   @ CPS_AT
///          ldr r0, =ISER0 ; movs r1, #1 ; str r1, [r0]   @ IRQ0 enabled
///          ldr r0, =ISPR0 ; str r1, [r0]                 @ and pended, masked by PRIMASK
///          cpsie i                                       @ CPSIE_AT
/// after:   nop
/// spin:    b spin
/// irq0:    ldr r0, [sp, #24] ; str r0, [SRAM] ; bx lr    @ the stacked return address
/// ```
const CPS_IMAGE: &[u8] = &[
    0x00, 0x10, 0x00, 0x20, 0x45, 0x00, 0x00, 0x08, 0x63, 0x00, 0x00, 0x08, 0x63, 0x00, 0x00, 0x08,
    0x63, 0x00, 0x00, 0x08, 0x63, 0x00, 0x00, 0x08, 0x63, 0x00, 0x00, 0x08, 0x63, 0x00, 0x00, 0x08,
    0x63, 0x00, 0x00, 0x08, 0x63, 0x00, 0x00, 0x08, 0x63, 0x00, 0x00, 0x08, 0x63, 0x00, 0x00, 0x08,
    0x63, 0x00, 0x00, 0x08, 0x63, 0x00, 0x00, 0x08, 0x63, 0x00, 0x00, 0x08, 0x63, 0x00, 0x00, 0x08,
    0x65, 0x00, 0x00, 0x08, 0x72, 0xb6, 0x72, 0xb6, 0x72, 0xb6, 0x72, 0xb6, 0x72, 0xb6, 0x72, 0xb6,
    0x72, 0xb6, 0x72, 0xb6, 0x06, 0x48, 0x01, 0x21, 0x01, 0x60, 0x06, 0x48, 0x01, 0x60, 0x62, 0xb6,
    0x00, 0xbf, 0xfe, 0xe7, 0x06, 0x98, 0x4f, 0xf0, 0x00, 0x51, 0x08, 0x60, 0x70, 0x47, 0x00, 0x00,
    0x00, 0xe1, 0x00, 0xe0, 0x00, 0xe2, 0x00, 0xe0,
];

/// Offset of the eight `CPSID i` in [`CPS_IMAGE`], and of its `CPSIE i`.
const CPS_AT: usize = 0x44;
const CPSIE_AT: usize = 0x5E;

/// Runs `image` for 2 us at 100 MHz in `mode`: the return address IRQ0 stacked.
fn stacked_return(image: &[u8], mode: EngineConfig) -> u32 {
    let config = mode;
    run_cps(image, config).0
}

/// Runs `image` for 2 us at 100 MHz with `config`: the return address IRQ0 stacked and the run counters.
fn run_cps(image: &[u8], config: EngineConfig) -> (u32, RunCounts) {
    let (word, mut m) = run_cps_machine(image, config);
    (word, m.profiler().counts())
}

/// [`run_cps`] with the machine after the run (built counting), for the JIT's gauges as well.
fn run_cps_machine(image: &[u8], config: EngineConfig) -> (u32, Machine) {
    let mut options = BuildOptions::new();
    options.jit(config);
    options.profiler(Recorder::counting());
    let mut m = Machine::build_with(&Chip::new(), options).unwrap();
    assert!(m.write_memory(FLASH, image));
    m.run_for(SimDuration::from_ps(2_000_000)).unwrap();
    let mut word = [0; 4];
    assert!(m.read_memory(SRAM, &mut word));
    (u32::from_le_bytes(word), m)
}

/// A helper call out of guest code (`CPSID`) is a frame of its own, `helper#<id>`, below the guest root
/// (profiling.md "Concepts").
#[test]
fn a_profiled_run_records_a_frame_per_helper_call() {
    let mut options = BuildOptions::new();
    options.profiler(Recorder::full());
    let mut m = Machine::build_with(&Chip::new(), options).unwrap();
    assert!(m.write_memory(FLASH, LOOP_IMAGE));
    m.run_for(SimDuration::from_ps(2_000_000)).unwrap();
    let profile = m.profiler().collect();
    let helpers: i64 = profile
        .samples()
        .filter(|(stack, _)| matches!(&stack.frames[..], [_, helper] if helper.name.starts_with("helper#")))
        .map(|(_, values)| values[1])
        .sum();
    assert_eq!(helpers, 32, "eight CPSID in each of four rounds");
}

/// The machine reports the code cache of its JIT: every translated block, with host code.
#[test]
fn jit_cache_size_counts_the_translated_blocks() {
    let (_, mut m) = run_cps_machine(LOOP_IMAGE, EngineConfig::default());
    let size = m.jit_cache_size();
    assert_eq!(
        u64::try_from(size.blocks).unwrap(),
        m.profiler().counts()[Counter::Translations]
    );
    assert!(size.code_bytes > 0);
}

/// The machine reports where the code of its live compiled blocks is: one range per block, of the cache's bytes.
#[test]
fn jit_code_ranges_are_the_compiled_blocks_of_the_cache() {
    let (_, m) = run_cps_machine(LOOP_IMAGE, EngineConfig::compile_first());
    let ranges = m.jit_code_ranges();
    assert_eq!(ranges.len(), m.jit_cache_size().blocks);
    assert_eq!(
        ranges.iter().map(|r| r.bytes).sum::<usize>(),
        m.jit_cache_size().code_bytes
    );
}

/// The machine reports the compile jobs of its background compiler: none when the engine compiles first, one per hot
/// block when a lockstep worker compiles in the background.
#[test]
fn jit_compile_jobs_counts_the_background_compilations() {
    let compile_first = EngineConfig::compile_first();
    let (_, first) = run_cps_machine(LOOP_IMAGE, compile_first);
    assert_eq!(first.jit_compile_jobs(), 0);
    let lockstep = warmup(1, 1, Some(1));
    let (_, background) = run_cps_machine(LOOP_IMAGE, lockstep);
    assert!(background.jit_compile_jobs() > 0);
}

/// The machine reports the lockstep worker's backlog in core cycles from its CPU position: none without lockstep
/// or with no latency, and with a latency longer than the run the jobs scheduled are still on the virtual worker.
#[test]
fn jit_lockstep_backlog_is_the_virtual_workers_remaining_time() {
    let (_, first) = run_cps_machine(LOOP_IMAGE, EngineConfig::compile_first());
    assert_eq!(first.jit_lockstep_backlog(), 0);
    let (_, short) = run_cps_machine(LOOP_IMAGE, warmup(1, 1, Some(0)));
    assert_eq!(short.jit_lockstep_backlog(), 0);
    let (_, long) = run_cps_machine(LOOP_IMAGE, warmup(1, 1, Some(u32::MAX)));
    assert!(long.jit_lockstep_backlog() > u64::from(u32::MAX));
}

/// A loop of eight `CPSID i` (each ends its translated block), four times (hand-encoded for `FLASH`):
///
/// ```text
/// vectors: .word 0x20001000, reset+1
/// reset:   movs r2, #4
/// loop:    8 x cpsid i            @ LOOP_CPS_AT
///          subs r2, #1 ; bne loop
///          b .
/// ```
const LOOP_IMAGE: &[u8] = &[
    0x00, 0x10, 0x00, 0x20, 0x09, 0x00, 0x00, 0x08, 0x04, 0x22, 0x72, 0xb6, 0x72, 0xb6, 0x72, 0xb6,
    0x72, 0xb6, 0x72, 0xb6, 0x72, 0xb6, 0x72, 0xb6, 0x72, 0xb6, 0x01, 0x3a, 0xf5, 0xd1, 0xfe, 0xe7,
];

/// Offset of the eight `CPSID i` in [`LOOP_IMAGE`].
const LOOP_CPS_AT: usize = 0x0A;

/// `CPSID` cannot make work due, so the run goes on after it: once the loop's blocks are translated, each
/// `CPSID` block chains to the next one; after each `CPSIE` the block ends and the next one is entered
/// through the dispatcher (core-machine.md "Block end").
#[test]
fn cpsid_keeps_the_run_open_and_cpsie_ends_it() {
    let exact = EngineConfig::compile_first();
    let mut unmasking = LOOP_IMAGE.to_vec();
    for i in (LOOP_CPS_AT..LOOP_CPS_AT + 16).step_by(2) {
        unmasking[i] = CPS_IMAGE[CPSIE_AT];
    }
    let (_, masking) = run_cps(LOOP_IMAGE, exact);
    let (_, unmasked) = run_cps(&unmasking, exact);
    assert_eq!(
        (masking[Counter::Blocks], masking[Counter::HelperCalls]),
        (unmasked[Counter::Blocks], unmasked[Counter::HelperCalls]),
        "the same blocks ran"
    );
    assert_eq!(
        unmasked[Counter::Chained],
        masking[Counter::Chained] - 24,
        "the 8 CPSID blocks chain in passes 2-4 (in the first their successors are untranslated), no CPSIE \
         block does: {masking:?} vs {unmasked:?}"
    );
}

/// `CPSIE` with an interrupt pending ends the block, and the interrupt is taken before the next instruction;
/// `CPSID` holds it off.
#[test]
fn cpsid_holds_a_pended_interrupt_off_and_cpsie_takes_it_after_that_instruction() {
    let after = FLASH + u32::try_from(CPSIE_AT).unwrap() + 2;
    let mut unmasking = CPS_IMAGE.to_vec();
    for i in (CPS_AT..CPS_AT + 16).step_by(2) {
        unmasking[i] = CPS_IMAGE[CPSIE_AT];
    }
    for mode in [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
        EngineConfig::production(),
    ] {
        assert_eq!(
            stacked_return(CPS_IMAGE, mode),
            after,
            "{mode:?}: masked by the CPSIDs, taken right after the CPSIE"
        );
        assert_eq!(
            stacked_return(&unmasking, mode),
            after - 2,
            "{mode:?}: CPSIEs instead: taken right after the ISPR write"
        );
    }
}

/// The model of the Cortex-M core.
type CpuModel = <CortexM as Description>::Model;

/// The core of a `EngineExecutor` in slot 0 of a system of its own (no peripherals): its processor clock at 100 MHz
/// from 0 ps, its reference clock stopped, guest RAM at 0 holding the vector table.
fn lent_core() -> (EngineExecutor<CpuModel>, System) {
    let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
    let core = CoreInstance::of_model(sim_types::track::Row::FIRST, cpu.create());
    let mut exec = EngineExecutor::new(
        core,
        EngineConfig::default(),
        sim_engine::testing::no_hooks(),
    );
    exec.add_region(0, 0x1000, RegionKind::Ram).unwrap();
    let vectors = [0x2000_0100_u32, 0x41].map(u32::to_le_bytes).concat();
    assert!(exec.jit.write_memory(0, &vectors));
    let clock = crate::test_clocks::from_zero(Freq::hz(100_000_000).ok());
    let mut lent = StandInHost::default();
    let env = &mut Env {
        now: Instant::ZERO,
        host: &mut lent,
    };
    let input = cpu.processor_clock().end();
    let core = exec.core.instance_mut::<StandInHost>();
    core.start(env);
    core.join_input(input, clock, env);
    // The commit of clocks of the first instant: the core's anchors commit and its triggers are scheduled.
    core.commit_clocks(&mut |_, _| {}, &mut *env.host);
    core.end_instant(&mut *env.host);
    // The flat port of the processor clock among the core's inputs.
    let before = CpuModel::PORTS.inputs.iter().take(usize::from(input.input));
    let flat = before.map(|def| def.count).sum::<usize>() + input.index;
    let mut timing = Timing {
        now: Instant::ZERO,
        order: 0,
        cpu: CpuClock::new((0, flat)),
    };
    timing.cpu.deliver(clock);
    // The core's port rule puts every address on port 0, which no interconnect attaches here.
    let topo = Topology::new(|_| 0);
    let sh = Shared {
        state: State {
            timing,
            book: Book::new(Agenda::new(3), 1),
            counts: Counts::off(),
            grants: Grants::default(),
            watch: crate::watch::Watch::default(),
            scratch: crate::system::Scratch::new(),
            rows: crate::cells::Rows::default(),
        },
        slots: Vec::new(),
        warnings: WarningLog::new(DEFAULT_LIMIT),
        pins: crate::pins::Pins::default(),
    };
    (
        exec,
        System::new(topo, sh, (no_routes(), Vec::new()), Kind::Off),
    )
}

/// The routes of a machine of the core alone: its outputs drive no net.
fn no_routes() -> Routes {
    Routes {
        drivers: vec![Vec::new()],
        models: vec![Vec::new()],
        drives: vec![Vec::new()],
        ..Routes::default()
    }
}

/// A word write of privileged software to the core's register at `offset` in its window, as its register
/// function takes it, its warnings to `fx`.
fn write_register(
    core: &mut CpuModel,
    fx: &mut sim_periph::model::Effects<'_>,
    offset: u32,
    value: u32,
    t: Instant,
) {
    let table = CpuModel::REGISTERS.unwrap();
    let at = (table.locate)(offset, Size::Word).unwrap().unwrap();
    let access = Mmio::new(offset, Size::Word, t).with(Attrs::PRIVILEGED);
    (table.write)(core, at, access, value, fx).unwrap();
}

/// mmio.md "Guarantees": `core_call` books the core through the lent host like every handler (`touch`, then `after`
/// with its effects: `outputs`, `touched`, and the agenda entries, which the commit of the instant schedules), and
/// never sets `Book::changed`: the machine's own call does not wake the core for another `on_event`.
#[test]
fn a_core_call_books_the_core_and_leaves_changed_unset() {
    let (mut exec, mut sys) = lent_core();
    let t = Instant::from_ps(1_000);
    let EngineExecutor { core, jit, .. } = &mut exec;
    core_call(core, &mut sys, jit, t, |core, fx, regs, bus| {
        core.on_event(fx, regs, CoreEvent::Pending, bus);
        write_register(core, fx, 0xE014, 99, t); // SYST_RVR
        write_register(core, fx, 0xE010, 0b111, t); // SYST_CSR: ENABLE, TICKINT, processor clock
    });
    let book = &mut sys.sh.state.book;
    assert!(book.touched.contains(0), "touched");
    assert_eq!(book.handled_at, Some(t));
    assert!(!book.changed, "the machine's own call");
    assert_eq!(
        book.agenda.next(),
        None,
        "SysTick's trigger is scheduled at the instant's commit"
    );
    // The core takes part in the commit of clocks, as the builder records for a model with `#[continuous]` methods.
    book.in_clock_commit.insert(0);
    let mut cx = Cx {
        core: Some(core.instance_mut()),
        debug: None,
        mem: jit,
    };
    sys.instant(&mut cx, t);
    assert_eq!(
        sys.sh.state.book.agenda.next(),
        Some((Instant::from_ps(10_000), 0)),
        "booked at the commit: the counter's step out of 0 at the first processor clock edge (10 ns at 100 MHz)"
    );
    sys.sh.state.book.outputs = false;
    let r = core_call(core, &mut sys, jit, t, |core, fx, regs, bus| {
        Cpu::helper(core, fx, regs, sev(), bus)
    });
    assert_eq!(r, Ok(0));
    assert!(sys.sh.state.book.outputs, "the TXEV pulse booked");
    assert!(!sys.sh.state.book.changed);
    let core = exec.core.instance::<MachineHosts>();
    assert_eq!(core.changes().len(), 1, "TXEV's item");
}

/// laziness.md "Touched slots": an instant is skipped (the time advances, the touched slots end) if nothing is due and
/// every touched slot is clean. An item of a stream output nothing consumes leaves no value to deliver, but makes the
/// slot unclean until the instant's end releases it ("Consumed outputs").
#[test]
fn a_touched_slot_is_clean_until_it_has_work_for_the_instants_end() {
    let (mut exec, mut sys) = lent_core();
    exec.core
        .instance_mut::<MachineHosts>()
        .consume(&mut |_| false);
    let t = Instant::from_ps(1_000);
    let EngineExecutor { core, jit, .. } = &mut exec;
    core_call(core, &mut sys, jit, t, |core, fx, _, _| {
        write_register(core, fx, 0xE400, 0x40, t); // NVIC_IPR0: nothing to deliver or stamp
    });
    assert!(sys.sh.state.book.touched.contains(0), "touched");
    let mut cx = Cx {
        core: Some(core.instance_mut()),
        debug: None,
        mem: jit,
    };
    assert!(sys.is_quiet(&mut cx), "clean");
    let r = core_call(core, &mut sys, jit, t, |core, fx, regs, bus| {
        Cpu::helper(core, fx, regs, sev(), bus)
    });
    assert_eq!(r, Ok(0));
    assert!(
        !sys.sh.state.book.outputs,
        "TXEV is unconsumed: no value to deliver"
    );
    let mut cx = Cx {
        core: Some(core.instance_mut()),
        debug: None,
        mem: jit,
    };
    assert!(
        !sys.is_quiet(&mut cx),
        "but its item waits for its release at the end"
    );
    sys.instant(&mut cx, t);
    assert!(sys.sh.state.book.touched.is_empty(), "the instant ended");
    assert!(sys.is_quiet(&mut cx), "the item released");
}

/// laziness.md "Touched slots": a warning makes a touched slot unclean until the instant's end takes it.
#[test]
fn a_warning_makes_a_touched_slot_unclean_until_the_instants_end() {
    let (mut exec, mut sys) = lent_core();
    let t = Instant::from_ps(1_000);
    let EngineExecutor { core, jit, .. } = &mut exec;
    core_call(core, &mut sys, jit, t, |core, fx, _, _| {
        write_register(core, fx, 0xED94, 1, t); // MPU_CTRL.ENABLE: warns `MpuNotEnforced`
    });
    let mut cx = Cx {
        core: Some(core.instance_mut()),
        debug: None,
        mem: jit,
    };
    assert!(!sys.is_quiet(&mut cx), "a warning, taken at the end");
    let later = Instant::from_ps(2_000);
    sys.instant(&mut cx, later);
    assert!(sys.sh.state.book.touched.is_empty(), "the instant ended");
    assert_eq!(sys.now(), later);
    assert!(sys.is_quiet(&mut cx));
}

/// `System::is_quiet`: no touched slot, or (with skipping on) all clean and none of those in the quiet point with
/// clock work (the `SYST_RVR` write leaves the core's `#[continuous]` counter to commit; once committed, it has none).
#[test]
fn an_instant_is_quiet_without_touched_slots_or_if_they_are_clean() {
    let (mut exec, mut sys) = lent_core();
    let t = Instant::from_ps(1_000);
    let EngineExecutor { core, jit, .. } = &mut exec;
    core_call(core, &mut sys, jit, t, |core, fx, _, _| {
        write_register(core, fx, 0xE014, 99, t);
    });
    let mut cx = Cx {
        core: Some(core.instance_mut()),
        debug: None,
        mem: jit,
    };
    assert!(sys.is_quiet(&mut cx), "touched, clean");
    sys.sh.state.book.in_clock_commit.insert(0);
    assert!(
        !sys.is_quiet(&mut cx),
        "a touched slot with an anchor to commit"
    );
    if let Some(core) = cx.core.as_mut() {
        core.commit_clocks(&mut |_, _| {}, &mut StandInHost::default());
    }
    assert!(sys.is_quiet(&mut cx), "committed: no clock work left");
    sys.sh.state.book.in_clock_commit.clear();
    sys.sh.state.book.touched.clear();
    assert!(sys.is_quiet(&mut cx), "quiet without touched slots");
}

/// PROF1-20-restore-keeps-counts: the JIT's profile counts across a restore (profiling.md "Code hooks"): the restore
/// flushes the code cache, and the cells of the counts belong to the recorder, so the profile shows what ran before the
/// restore as without it.
#[test]
fn a_restore_flush_keeps_the_counts_of_the_open_window() {
    let config = EngineConfig::compile_first();
    let run = |restore: bool| {
        let mut options = BuildOptions::new();
        options.jit(config);
        options.profiler(Recorder::full());
        let mut m = Machine::build_with(&Chip::new(), options).unwrap();
        assert!(m.write_memory(FLASH, LOOP_IMAGE));
        let snapshot = m.snapshot().unwrap();
        m.run_for(SimDuration::from_ps(1_000_000)).unwrap();
        if restore {
            m.restore(&snapshot).unwrap();
        }
        let entries: i64 = m
            .profiler()
            .collect()
            .samples()
            .filter(|(s, _)| matches!(&s.frames[..], [_, c] if c.name == "jit"))
            .map(|(_, v)| v[1])
            .sum();
        entries
    };
    let control = run(false);
    assert!(control > 0);
    assert_eq!(
        run(true),
        control,
        "the counts before the restore stay in the window"
    );
}

/// The measured time of the run frames is split across the blocks that ran (profiling.md "The estimate for
/// generated code"): every `jit` sample is rooted at a block with entries, and its `host_ns` is all estimated.
#[test]
fn the_jit_time_of_a_profiled_run_is_estimated_per_block() {
    let mut options = BuildOptions::new();
    options.jit(EngineConfig::compile_first());
    options.profiler(Recorder::full());
    let mut m = Machine::build_with(&Chip::new(), options).unwrap();
    assert!(m.write_memory(FLASH, LOOP_IMAGE));
    m.run_for(SimDuration::from_ps(1_000_000)).unwrap();
    let profile = m.profiler().collect();
    let jit: Vec<_> = (profile.samples())
        .filter(|(s, _)| matches!(&s.frames[..], [_, c] if c.name == "jit"))
        .collect();
    assert_ne!(jit.len(), 0);
    for (stack, v) in &jit {
        // host_ns, calls, estimated_host_ns
        assert_eq!(
            v[0], v[2],
            "{stack:?}: no measured part is left in a split block"
        );
        assert!(v[1] > 0, "{stack:?}: a share belongs to a block that ran");
    }
    assert!(jit.iter().map(|(_, v)| v[0]).sum::<i64>() > 0);
}

/// Four rounds of one load from SRAM (hand-encoded for `FLASH`):
///
/// ```text
/// vectors: .word 0x20001000, reset+1
/// reset:   movs r2, #4 ; movs r1, #0x20 ; lsls r1, r1, #24
/// loop:    ldr r0, [r1] ; subs r2, #1 ; bne loop
///          b .
/// ```
const LOAD_IMAGE: &[u8] = &[
    0x00, 0x10, 0x00, 0x20, 0x09, 0x00, 0x00, 0x08, 0x04, 0x22, 0x20, 0x21, 0x09, 0x06, 0x08, 0x68,
    0x01, 0x3a, 0xfc, 0xd1, 0xfe, 0xe7,
];

/// The fast loads are counted, and the same in the interpreted, the compiled and the tiered run (profiling.md "Code
/// hooks": fast counts equal across the three test tiers).
#[test]
fn a_profiled_run_counts_the_same_fast_loads_in_every_tier() {
    let loads: Vec<i64> = [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
        warmup(2, 0, None),
    ]
    .into_iter()
    .map(fast_loads)
    .collect();
    assert!(loads[0] > 0, "the loop loads from SRAM: {loads:?}");
    assert!(
        loads.iter().all(|l| *l == loads[0]),
        "the same in every tier: {loads:?}"
    );
}

/// The fast loads a profiled run of [`LOAD_IMAGE`] books: the calls of the `access` keys of `load fast`.
fn fast_loads(config: EngineConfig) -> i64 {
    let mut options = BuildOptions::new();
    options.jit(config);
    options.profiler(Recorder::full());
    let mut m = Machine::build_with(&Chip::new(), options).unwrap();
    assert!(m.write_memory(FLASH, LOAD_IMAGE));
    m.run_for(SimDuration::from_ps(2_000_000)).unwrap();
    m.profiler()
        .collect()
        .samples()
        .filter(|(s, _)| matches!(&s.frames[..], [_, a, l] if a.name == "access" && l.name == "load fast"))
        .map(|(_, v)| v[1])
        .sum()
}

/// The tiers of the profiling tests: compiled first, interpreted only, and the deterministic hybrid.
fn tiers() -> [EngineConfig; 3] {
    [
        EngineConfig::compile_first(),
        EngineConfig::interpret_only(),
        warmup(2, 0, None),
    ]
}

/// What a profile of the machine `m` counts for the accesses that left the fast path: the calls of the `access` keys
/// by `(kind, reason)`, and the engine's `slow_loads` and `slow_stores`.
fn slow_reasons(m: &mut Machine) -> (BTreeMap<String, i64>, [i64; 2]) {
    let profile = m.profiler().collect();
    let mut reasons = BTreeMap::new();
    let mut engine = [0; 2];
    for (stack, values) in profile.samples() {
        match &stack.frames[..] {
            [_, a, r] if a.name == "access" && !r.name.ends_with(" fast") => {
                *reasons.entry(r.name.clone()).or_insert(0) += values[1];
            }
            [f, e, c] if f.name == "framework" && e.name == "engine" => match c.name.as_str() {
                "slow_loads" => engine[0] = values[1],
                "slow_stores" => engine[1] = values[1],
                _ => {}
            },
            _ => {}
        }
    }
    (reasons, engine)
}

/// Every access that left the fast path is booked once with one reason (profiling.md "MMIO and slow-path reasons"), so
/// the reasons add up to the engine's `slow_loads` and `slow_stores`, and they are the same in every tier. [`IMAGE`]
/// with a tap on its stores' target in SRAM: its device accesses are `mmio`, its stores to the tapped bytes `tap`.
#[test]
fn slow_accesses_are_booked_by_reason_and_sum_to_the_engine_counts_in_every_tier() {
    let tapped = SRAM..SRAM + 0x10;
    let runs = tiers().map(|mode| {
        let (mut m, _) =
            handler_order_tapped(mode, Recorder::full(), std::slice::from_ref(&tapped));
        slow_reasons(&mut m)
    });
    let (reasons, [loads, stores]) = &runs[0];
    let sum = |kind: &str| -> i64 {
        reasons
            .iter()
            .filter(|(k, _)| k.starts_with(kind))
            .map(|(_, n)| n)
            .sum()
    };
    assert_eq!(
        [sum("load "), sum("store ")],
        [*loads, *stores],
        "{reasons:?}"
    );
    for reason in ["load mmio", "store mmio", "store tap"] {
        assert!(
            reasons.get(reason).is_some_and(|n| *n > 0),
            "{reason}: {reasons:?}"
        );
    }
    assert!(
        reasons
            .keys()
            .all(|k| k.contains("mmio") || k.contains("tap")),
        "nothing else left the fast path: {reasons:?}"
    );
    for (mode, run) in tiers().iter().zip(&runs) {
        assert_eq!(run, &runs[0], "{mode:?}");
    }
}

/// The helper call of `SEV`.
fn sev() -> sim_periph::HelperCall<'static, HelperOf<CpuModel>> {
    sim_periph::HelperCall {
        id: <HelperOf<CpuModel>>::SendEvent,
        args: &[],
    }
}

/// `DHCSR.S_RETIRE_ST` of a privileged read of `DHCSR` at `t`, through the core's register function
/// [DDI0553 rB.z §D1.2.39 p.1532].
fn retire_st(exec: &mut EngineExecutor<CpuModel>, sys: &mut System, t: Instant) -> bool {
    let EngineExecutor { core, jit, .. } = exec;
    let dhcsr = core_call(core, sys, jit, t, |core, fx, _, _| {
        let table = CpuModel::REGISTERS.unwrap();
        let at = (table.locate)(0xEDF0, Size::Word).unwrap().unwrap();
        let access = Mmio::new(0xEDF0, Size::Word, t).with(Attrs::PRIVILEGED);
        (table.read)(core, at, access, &mut sim_periph::ReadMemos::off(), fx)
    });
    dhcsr.unwrap() & 1 << 24 != 0
}

/// A run whose stop is a translate error ran the blocks before the invalid one: the executor reads the stop before
/// the run hook, so the core retires their cycles and, with no `on_event` to follow, resumes its instructions at the
/// run's end ([`RunEnd::Retry`]); the error returns. A read inside the run that tries again sees that run's cycles,
/// and a read after its end sees no more than both runs retired (core-machine.md "The core boundary").
#[test]
fn a_run_that_ends_in_a_translate_error_retires_its_cycles_and_the_retry_resumes_at_its_end() {
    let ns = |n: u64| Instant::from_ps(n * 1_000);
    // The core runs (its reset sequence still pending); nothing retired, none seen.
    let (mut exec, mut sys) = lent_core();
    assert!(
        !retire_st(&mut exec, &mut sys, Instant::ZERO),
        "nothing ran"
    );
    let invalid = sim_isa::TranslateError::Invalid(sim_ir::VerifyError::NoEntryInstrStart);
    let run = RunResult {
        exit: EngineExit::Fault(Fault::from(invalid)),
        pc: 0x40,
        cycles: 5,
        stop_cycles: 0,
    };
    let ended = exec.after_run::<NoopHooks>(&mut sys, run);
    assert!(
        matches!(ended, Err(MachineError::Translate { pc: 0x40, .. })),
        "{ended:?}"
    );
    assert!(
        retire_st(&mut exec, &mut sys, ns(50)),
        "the 5 cycles retired, at the run's end"
    );
    assert!(
        retire_st(&mut exec, &mut sys, ns(80)),
        "a read inside the run that tries again, 3 cycles into it"
    );
    let EngineExecutor { core, jit, .. } = &mut exec;
    run_ended(core, &mut sys, jit, (ns(80), 3, RunEnd::Stopped));
    assert!(
        !retire_st(&mut exec, &mut sys, ns(80)),
        "every retired cycle seen, none counted twice"
    );
}

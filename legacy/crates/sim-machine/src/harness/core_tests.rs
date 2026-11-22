//! The test core's executor ([`TestExecutor`]): a run with nothing due ends at its end, a probe's exit ends it, a
//! debugger access transfers no register, guest memory and the register image map as on a board, and its snapshot
//! part reads back only into the same regions.

use sim_engine::NoHooks;
use sim_types::{Addr, DebugAccess, DebugEvent, ProbeAction};

use super::*;
use crate::BuildOptions;
use crate::builder::Memory;
use crate::description::{Component, Flatten, MemoryBlock, Register, TestCorePart, TestPort};
use crate::harness::{
    ClockSource, HarnessCore, StreamSource, TestAccess, TestExecutor, ValueSource,
};
use crate::interconnect::BusMatrix;
use sim_periph::access::Request;

macro_rules! dial_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            POS @ 0x0 reset 0x0 { V @ 0:8 rw; }
        } }
    };
}

/// A dial: a register to place.
#[sim_regs_macro::model(regs = dial_regs)]
pub mod dial {
    /// The dial's description.
    pub struct Dial {}

    struct Model {}
}

/// Where the tests place memory and the dial.
const SRAM: u32 = 0x2000_0000;
const DIAL: u32 = 0x4000_0000;

/// The test core, its interconnect, a memory and a dial.
struct Rig {
    core: TestCorePart,
    matrix: BusMatrix,
    sram: MemoryBlock,
    dial: dial::Dial,
}

impl Component for Rig {}

impl Register for Rig {
    fn register(&self, at: &mut Flatten) {
        at.field("core", &self.core);
        at.field("matrix", &self.matrix);
        at.field("sram", &self.sram);
        at.field("dial", &self.dial);
    }
}

/// The rig's machine with `options`: the memory and the dial on the interconnect of the test core's port `P0`.
fn machine(options: BuildOptions) -> Machine {
    let core = TestCorePart::new(Vec::new());
    let matrix = BusMatrix::new();
    matrix.input(core.port(TestPort::P0));
    let (sram, dial) = (MemoryBlock::new(Memory::new(0x1000)), dial::Dial::default());
    matrix.output(SRAM..SRAM + 0x1000).to(&sram);
    let extent = dial.extent().expect("the dial has registers");
    matrix.output(DIAL..DIAL + extent).to(&dial);
    let rig = Rig {
        core,
        matrix,
        sram,
        dial,
    };
    Machine::build_with(&rig, options).expect("the rig builds")
}

/// Reads guest memory through the debugger on attach, then asks the run to end.
#[derive(Debug, Default)]
struct Peek {
    read: Option<u32>,
}

impl Probe for Peek {
    fn on_event(&mut self, ev: DebugEvent<'_>, t: &mut dyn DebugAccess) -> ProbeAction {
        if ev != DebugEvent::Attached {
            return ProbeAction::Pass;
        }
        let mut b = [0; 4];
        let read = t.read(Addr::new(SRAM), &mut b);
        self.read = read.ok().map(|()| u32::from_le_bytes(b));
        ProbeAction::Exit(3)
    }
}

#[test]
fn a_run_with_nothing_due_ends_at_its_end_in_one_step() {
    let mut m = machine(BuildOptions::new());
    let end = Instant::from_ps(1_000);
    let step = m.exec.slice(&mut m.sys, end).ok().flatten();
    assert_eq!(step, Some(Exit::TimeReached));
    let run = m.run_for(SimDuration::from_ps(1_000)).ok();
    assert_eq!(run, Some(Exit::TimeReached));
    assert!(
        m.core::<sim_cortex_m::CortexM>().is_none(),
        "no core of an instruction set"
    );
}

#[test]
fn a_probe_reads_memory_without_a_register_transfer_and_ends_the_run() {
    let mut options = BuildOptions::new();
    let probe = options.probe(Peek::default());
    let mut m = machine(options);
    assert_eq!(m.probe::<Peek>(probe).and_then(|p| p.read), Some(0));
    let run = m.run_for(SimDuration::from_ps(10)).ok();
    assert_eq!(run, Some(Exit::ProbeExit(3)));
}

#[test]
fn guest_memory_and_the_register_image_map_as_on_a_board() {
    let mut m = machine(BuildOptions::new());
    assert!(m.write_memory(SRAM, &[1, 2, 3, 4]));
    let mut b = [0; 4];
    assert!(m.read_memory(SRAM, &mut b));
    assert_eq!(b, [1, 2, 3, 4]);
    let regions = m.exec.regions();
    assert_eq!(regions, [(SRAM, 0x1000, sim_engine::RegionKind::Ram)]);
    let (mapping, slot) = m.image_at(DIAL).expect("the dial's image");
    m.set_word_kind(mapping, slot, 0);
    m.set_image_word(mapping, slot, 0);
    let words = [u64::MAX, 1, 0, u64::MAX, 1, 0, 0, 0, 0, 0xFFFF_FFFF, 0];
    let formula = sim_types::image::FormulaRecord::new(words).expect("a formula record");
    m.set_formula(mapping, slot, &formula);
    assert_eq!(m.jit_cache_size(), CacheSize::default());
    assert_eq!(m.jit_code_ranges(), []);
    assert_eq!((m.jit_compile_jobs(), m.jit_lockstep_backlog()), (0, 0));
    assert_eq!(m.exec.worker_busy(), 0);
    let _ = m.exec.memory_use();
    assert_eq!(m.exec.core().model_name(), "TestCore");
}

/// A tool's peek reads through the read views of a register window; guest memory has no register, and nothing is
/// placed between the memory and the dial.
#[test]
fn a_peek_reads_a_register_and_nothing_in_guest_memory_or_where_nothing_is_placed() {
    let m = machine(BuildOptions::new());
    let word = sim_periph::Size::Word;
    assert_eq!(m.peek(DIAL, word), Some(0), "the dial's register");
    assert_eq!(m.peek(SRAM, word), None, "guest memory");
    assert_eq!(m.peek(0x3000_0000, word), None, "nothing placed");
}

#[test]
fn the_snapshot_part_reads_back_only_into_the_same_regions() {
    let hooks = || Arc::new(NoHooks) as Arc<dyn sim_engine::CodeHooks>;
    let ram = sim_engine::RegionKind::Ram;
    let mut small = TestExecutor::new(HarnessCore::new(), EngineConfig::default(), hooks());
    small.add_region(SRAM, 0x1000, ram).expect("a region");
    let mut large = TestExecutor::new(HarnessCore::new(), EngineConfig::default(), hooks());
    large.add_region(SRAM, 0x2000, ram).expect("a region");
    let bytes = small.save();
    let error = large.decode(&bytes).map(|_| ()).expect_err("other regions");
    assert_eq!(error.what, "guest memory");
    let part = small.decode(&bytes).expect("its own part");
    small.restore(part, Instant::ZERO);
    assert!(small.memory().read(SRAM, &mut [0; 4]));
}

#[test]
fn a_snapshot_part_that_is_no_part_does_not_read_back() {
    let hooks = Arc::new(NoHooks) as Arc<dyn sim_engine::CodeHooks>;
    let mut exec = TestExecutor::new(HarnessCore::new(), EngineConfig::default(), hooks);
    assert!(exec.decode(&[0xFF; 3]).is_err());
}

/// A snapshot part whose guest memory reads back but whose test core part does not is refused.
#[test]
fn a_snapshot_part_whose_test_core_does_not_read_back_is_refused() {
    let hooks = Arc::new(NoHooks) as Arc<dyn sim_engine::CodeHooks>;
    let mut exec = TestExecutor::new(HarnessCore::new(), EngineConfig::default(), hooks);
    // The part's form: no guest memory region, and a test core part of one byte that is no test core's.
    let bytes = sim_periph::state::encode(&(Vec::<Vec<u8>>::new(), vec![0xFF_u8]));
    assert!(exec.decode(&bytes).is_err());
}

/// A knob: a polled level, a clock and a stream input whose values its registers show.
macro_rules! knob_regs {
    (@model { $($args:tt)* } { $($module:tt)* }) => {
        ::sim_regs_macro::__model! { { $($args)* } { $($module)* } {
            LEVEL @ 0x0 reset 0x0 { V @ 0:8 ro; }
            SEEN @ 0x4 reset 0x0 { N @ 0:8 ro; }
            RUNS @ 0x8 reset 0x0 { ON @ 0 ro; }
        } }
    };
}

#[sim_regs_macro::model(regs = knob_regs)]
pub mod knob {
    use sim_periph::{Clock, Polled, Sampled, State, Stream};

    /// The knob's description.
    pub struct Knob {}

    struct Model {
        pub level: Polled<u8>,
        pub clk: Polled<Clock>,
        pub rx: Sampled<Stream<u8>>,
        seen: State<u8>,
    }

    impl Model {
        #[read(LEVEL.V)]
        fn level(&self) -> u8 {
            *self.level
        }

        #[read(SEEN.N)]
        fn seen(&self) -> u8 {
            *self.seen
        }

        #[read(RUNS.ON)]
        fn runs(&self) -> bool {
            self.clk.freq().is_some()
        }

        #[on(rx)]
        fn got(&mut self, items: &[u8]) {
            *self.seen += u8::try_from(items.len()).unwrap_or(u8::MAX);
        }
    }
}

/// The test core and a knob at `DIAL`, which the test core's port `P0` reaches through its interconnect.
struct KnobRig {
    core: TestCorePart,
    matrix: BusMatrix,
    knob: knob::Knob,
}

impl Component for KnobRig {}

impl Register for KnobRig {
    fn register(&self, at: &mut Flatten) {
        at.field("core", &self.core);
        at.field("matrix", &self.matrix);
        at.field("knob", &self.knob);
    }
}

/// A knob rig's machine and the knob's slot; `stimuli` hands it the sources of the knob's inputs.
fn knob(stimuli: impl FnOnce(&mut Machine, &knob::Knob)) -> Machine {
    let core = TestCorePart::new(Vec::new());
    let knob = knob::Knob::default();
    let matrix = BusMatrix::new();
    matrix.input(core.port(TestPort::P0));
    let extent = knob.extent().expect("the knob has registers");
    matrix.output(DIAL..DIAL + extent).to(&knob);
    let rig = KnobRig { core, matrix, knob };
    let mut m = Machine::build_with(&rig, BuildOptions::new()).expect("the rig builds");
    stimuli(&mut m, &rig.knob);
    m
}

/// The knob's registers through the test core's master port (each answers at once).
fn shown(m: &mut Machine) -> [Option<Result<u32, sim_periph::BusError>>; 3] {
    [0, 4, 8].map(|offset| {
        let read = Request::read(DIAL + offset).issued_by(MasterPort::from_parts(0, 0));
        let access = TestAccess::of(&read);
        m.test_access(access).ok()
    })
}

#[test]
fn a_replay_makes_the_harness_s_sources_and_accesses_again() {
    let mut recorded = knob(|m, k| {
        m.stimulate(Box::new(ValueSource {
            slot: 1,
            end: k.level().end(),
            value: 6,
        }));
        m.stimulate(Box::new(ClockSource {
            slot: 1,
            end: k.clk().end(),
            freq: sim_periph::Freq::hz(1_000_000).ok(),
        }));
        m.stimulate(Box::new(StreamSource {
            slot: 1,
            end: k.rx().end(),
            seen: 0,
            item: 4,
        }));
        m.settle();
        let _ = m.run_for(SimDuration::from_ps(10));
    });
    let seen = shown(&mut recorded);
    assert_eq!(seen, [Some(Ok(6)), Some(Ok(1)), Some(Ok(1))]);
    let log = recorded.input_log().clone();
    let shown_log = format!("{log:?}");
    for source in [
        "ValueSource",
        "ClockSource",
        "StreamSource",
        "TestAccess",
        "Settle",
    ] {
        assert!(shown_log.contains(source), "{source} in {shown_log}");
    }
    let mut replayed = knob(|_, _| {});
    replayed.replay(&log).expect("the replay");
    assert_eq!(shown(&mut replayed), seen);
}

/// A harness memory is test memory that records the accesses it serves (`HarnessBuilder::at`): a window on the
/// harness's interconnect, so the test core's accesses reach it through their chain, and the machine's guest memory
/// has no region for it.
#[test]
fn a_harness_memory_is_a_window_on_the_interconnect_not_guest_memory() {
    let mut h = crate::Harness::default()
        .at(SRAM, Memory::new(0x100))
        .build()
        .unwrap();
    assert_eq!(
        h.access(Request::write(SRAM + 4, 7)),
        sim_periph::model::Reply::ok(0)
    );
    assert_eq!(
        h.access(Request::read(SRAM + 4)),
        sim_periph::model::Reply::ok(7)
    );
    assert_eq!(h.machine().exec.regions(), []);
}

//! `Machine::profiler()`: the counts and the profile of the machine's recorder (profiling.md "Command line and
//! library").
//!
//! The recorder is chosen at build and records from then on: the run counters ([`RunCounts`]), and with a full
//! recorder the frames the probes of the runs timed (`profiling.rs`) and the counts of each translation
//! (`recorder.rs`). A profile is the one [`Aggregate`] of the whole run: the frames, the translations' entries and
//! fast accesses as keys, every run counter as its key, the estimate's split, the emulated time, the wall-clock time
//! for the real-time factor and the estimated cost of the probes.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, BufWriter};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use sim_host::{cpu_name, host_ticks};
use sim_periph::PortList;
use sim_profile::{
    AccessClass, Aggregate, Calibration, Component, Frames, Mapping, MemoryUse, Names, PairCost,
    Profile, Root, RunCounts, StackKey, Stopwatch, Symbols, Values, run_mark, unix_nanos,
};
use sim_types::Symbol;

use super::Machine;
use crate::profiling::key;
use crate::recorder::{Counted, Translations};
use crate::{Compiler, EngineConfig, Execution};

/// What the profiler of a machine reports besides the recorder's counts and frames: the clocks since build, the cost
/// of a probe pair, the counts of the translations (a full recorder), the firmware and the embedder's context.
pub(super) struct Recording {
    watch: Stopwatch,
    unix_nanos: i64,
    /// The mark of this machine's run ([`sim_profile::run_mark`]), made at build.
    run: String,
    /// The host clock of the probes at build (a full recorder; the others time no frame, so they never start that
    /// clock, whose first read calibrates it against wall time: no host-dependent work in their build).
    ticks: Option<u64>,
    /// What one probe pair costs (calibrated at build for a full recorder; `None`: nothing probes).
    cost: Option<PairCost>,
    /// A full recorder's translations (`None` for the other recorders).
    translations: Option<Arc<Translations>>,
    firmware: Mapping,
    /// The firmware's functions, which fold the guest PCs of a collected profile.
    symbols: Symbols,
    /// Context lines of the embedder ([`Profiler::add_context`]).
    extra: Vec<(String, String)>,
}

impl Recording {
    /// What the profiler reports of a machine whose full recorder has `translations` (none: another recorder); the
    /// clocks start now.
    pub(super) fn new(translations: Option<Arc<Translations>>) -> Self {
        let probed = translations.is_some();
        let cost = probed.then(|| Frames::calibrate(&host_ticks));
        let unix_nanos = unix_nanos();
        Self {
            watch: Stopwatch::start(),
            run: run_mark(unix_nanos),
            unix_nanos,
            ticks: probed.then(host_ticks),
            cost,
            translations,
            firmware: Mapping::default(),
            symbols: Symbols::default(),
            extra: Vec::new(),
        }
    }

    /// The keys of what the translations counted (profiling.md "Code hooks"): the entries of the blocks as the calls of
    /// the key of the run frame rooted at their start PC (the JIT frame, which closes counting none), the fast accesses
    /// as the calls of their `access` keys.
    fn translated(&self, into: &mut Aggregate) {
        for (pc, c) in self.counted() {
            let at = |component, extra| StackKey {
                extra,
                ..key(Root::Pc(pc), component)
            };
            let fast = |store| {
                at(
                    Component::Access,
                    StackKey::access_extra(store, AccessClass::Fast),
                )
            };
            let keys = [
                (at(Component::Jit, 0), c.entries),
                (fast(false), c.fast_loads),
                (fast(true), c.fast_stores),
            ];
            for (key, calls) in keys.into_iter().filter(|&(_, calls)| calls > 0) {
                let values = Values {
                    calls,
                    ..Values::default()
                };
                into.add(key, values);
            }
        }
    }

    /// The estimate's weights by start PC ([`Profiler::jit_weights`]).
    fn weights(&self) -> BTreeMap<u32, u64> {
        (self.counted().into_iter())
            .map(|(pc, c)| (pc, c.weight))
            .collect()
    }

    /// What each translation of a full recorder counted, by start PC (none for the other recorders).
    fn counted(&self) -> BTreeMap<u32, Counted> {
        (self.translations.as_ref())
            .map(|t| t.counted())
            .unwrap_or_default()
    }
}

/// The names of the machine's models and their registers (profiling.md "The pprof file"), copied once at build: the
/// slot names, the type each slot's part lists as, and, per slot, [`sim_periph::RegDesc::name`] by storage index.
#[derive(Debug)]
pub(crate) struct MachineNames {
    slots: Vec<String>,
    kinds: Vec<&'static str>,
    registers: Vec<Vec<&'static str>>,
    outputs: Vec<PortList>,
}

impl MachineNames {
    /// The names of the slots (slot 0 is the core) with the type each lists as ([`crate::PartInfo::model`]), and
    /// the names of each slot's registers and output ports.
    pub(crate) fn new(
        (slots, kinds): (Vec<String>, Vec<&'static str>),
        registers: Vec<Vec<&'static str>>,
        outputs: &[PortList],
    ) -> Self {
        Self {
            slots,
            kinds,
            registers,
            outputs: outputs.to_vec(),
        }
    }

    /// The slot names, by slot index.
    pub(crate) fn slots(&self) -> &[String] {
        &self.slots
    }

    /// The type each slot's part lists as, by slot index.
    pub(crate) fn kinds(&self) -> &[&'static str] {
        &self.kinds
    }
}

impl Names for MachineNames {
    /// The slot's name; `#<slot>` for a slot the machine does not have.
    fn slot(&self, slot: u16) -> String {
        (self.slots.get(usize::from(slot))).map_or_else(|| format!("#{slot}"), Clone::clone)
    }

    fn register(&self, slot: u16, index: u16) -> String {
        self.registers
            .get(usize::from(slot))
            .and_then(|names| names.get(usize::from(index)))
            .map_or_else(String::new, |name| (*name).to_owned())
    }

    /// The port's name, with the element's index if the port is an array.
    fn output(&self, slot: u16, port: u16) -> String {
        let located = self
            .outputs
            .get(usize::from(slot))
            .and_then(|list| list.locate(usize::from(port)));
        match located {
            Some((info, _)) if info.count() == 1 => info.name().to_owned(),
            Some((info, element)) => format!("{}[{element}]", info.name()),
            None => String::new(),
        }
    }
}

/// The profiler of a [`Machine`] ([`Machine::profiler`]): the counts and the profile of the recorder it was built with
/// ([`BuildOptions::profiler`](crate::BuildOptions::profiler)), of the whole run from build on.
#[derive(Debug)]
pub struct Profiler<'m> {
    machine: &'m mut Machine,
}

impl Machine {
    /// The machine's profiler.
    pub fn profiler(&mut self) -> Profiler<'_> {
        Profiler { machine: self }
    }
}

impl Profiler<'_> {
    /// The run counters since build ([`RunCounts`], by [`sim_profile::Counter`]); all 0 for a machine built with
    /// [`Recorder::off`](crate::Recorder::off). `blocks` counts the blocks entered by chaining too.
    #[must_use]
    pub fn counts(&self) -> RunCounts {
        self.machine.sys.sh.state.counts.run_counts()
    }

    /// The estimate's weight of each translation by start PC, what [`Profiler::collect`] splits the time of the
    /// generated code by (profiling.md "The estimate for generated code"); empty but for a full recorder.
    #[doc(hidden)]
    #[must_use]
    pub fn jit_weights(&self) -> BTreeMap<u32, u64> {
        self.machine.recording.weights()
    }

    /// Adds the context line `key=value` to every profile, for what only the embedder knows (for example, the
    /// commit the binary was built from).
    pub fn add_context(&mut self, key: &str, value: &str) {
        let extra = &mut self.machine.recording.extra;
        extra.push((key.to_owned(), value.to_owned()));
    }

    /// Names the firmware the guest PCs belong to: its file name, build id and the address range of its loaded
    /// segments, which is the mapping of the guest frames (profiling.md "The pprof file"), and its function `symbols`:
    /// a collected profile names a guest root by the function that contains its PC (profiling.md "Function symbols").
    pub fn set_firmware(
        &mut self,
        name: &str,
        build_id: &str,
        loaded: Range<u64>,
        symbols: &[Symbol],
    ) {
        let recording = &mut self.machine.recording;
        recording.firmware = Mapping {
            file: name.to_owned(),
            build_id: build_id.to_owned(),
            start: loaded.start,
            limit: loaded.end,
        };
        recording.symbols = Symbols::new(symbols);
    }

    /// The profile of the whole run so far, with the run's context: the frames (a full recorder), the counts of the
    /// translations with the estimate's split, and every run counter as `framework ◄ engine ◄ <name>`.
    #[must_use]
    pub fn collect(&self) -> Profile {
        let m = &*self.machine;
        let rec = &m.recording;
        let frames = m.sys.frames.as_deref();
        let mut all = frames.map(|f| f.aggregate().clone()).unwrap_or_default();
        rec.translated(&mut all);
        let weights = rec.weights();
        all.add_counts(&self.counts());
        let wall_ns = rec.watch.elapsed_nanos();
        let rate = (rec.ticks).map_or(Calibration::NANOSECONDS, |at| {
            Calibration::measured(host_ticks().saturating_sub(at), wall_ns)
        });
        let mut split = all.split_jit(&weights);
        memory(&mut split, m);
        let mut profile = split.to_profile(rate, &m.names);
        profile.fold_symbols(&rec.symbols);
        profile.mapping = rec.firmware.clone();
        profile.run.clone_from(&rec.run);
        profile.time_nanos = rec.unix_nanos;
        profile.duration_nanos = i64::try_from(wall_ns).unwrap_or(i64::MAX);
        context(&mut profile, m, m.now().as_ps() / 1000);
        let probes = frames.map_or(0, Frames::probes);
        let overhead = rec.cost.map_or(0, |cost| cost.ticks(probes));
        profile.set_context("overhead-ns", rate.nanos(overhead));
        profile.set_context("worker-busy-ns", rate.nanos(m.exec.worker_busy()));
        for (key, value) in &rec.extra {
            profile.set_context(key, value);
        }
        profile
    }

    /// Writes [`Profiler::collect`] to the gzipped pprof file `path`.
    ///
    /// # Errors
    /// The file could not be created or written.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        self.collect().write(BufWriter::new(File::create(path)?))
    }
}

/// The host memory of the machine at this moment (profiling.md "Memory figures") as [`MemoryUse`] keys of `into`: the
/// engine's by use and, per model, its state (`size_of` the model, shallow). A gauge, so it is added once to the
/// aggregate of a collected profile, never kept.
fn memory(into: &mut Aggregate, m: &Machine) {
    let e = m.exec.memory_use();
    let engine = [
        (MemoryUse::GuestRam, e.guest_ram),
        (MemoryUse::GuestFlash, e.guest_rom),
        (MemoryUse::PageTables, e.page_tables),
        (MemoryUse::TranslatedCode, e.code),
        (MemoryUse::InterpreterPrograms, e.programs),
        (MemoryUse::InvalidatedCode, e.garbage),
        (MemoryUse::BlockCache, e.block_cache),
    ];
    let bytes = |n: usize| Values {
        bytes: u64::try_from(n).unwrap_or(u64::MAX),
        ..Values::default()
    };
    for (of, n) in engine {
        into.add(of.key(0), bytes(n));
    }
    for index in 0..m.names.slots().len() {
        let slot = crate::slot_id(index);
        let key = MemoryUse::ModelState.key(crate::profiling::slot_key(index));
        into.add(key, bytes(m.slot(slot).state_bytes()));
    }
}

/// The context of the run (profiling.md "The pprof file") that the machine knows: simulator version, engine, host, the
/// emulated time and the models. The board adds the commit it was built from.
fn context(profile: &mut Profile, m: &Machine, emulated_ns: u64) {
    profile.set_context("sim-version", env!("CARGO_PKG_VERSION"));
    profile.set_context("engine", engine(&m.config));
    profile.set_context("host-cpu", cpu_name());
    let cores = std::thread::available_parallelism().map_or(1, usize::from);
    profile.set_context("cores", cores);
    profile.set_context("emulated-ns", emulated_ns);
    let models: Vec<_> = m
        .names
        .slots()
        .iter()
        .enumerate()
        .map(|(i, n)| format!("{i}:{n}"))
        .collect();
    profile.set_context("models", models.join(","));
}

/// The execution mode of the engine by its preset name, or described.
fn engine(config: &EngineConfig) -> String {
    let presets = [
        (EngineConfig::production(), "production"),
        (EngineConfig::compile_first(), "compile-first"),
        (EngineConfig::interpret_only(), "interpret-only"),
    ];
    let execution = config.execution();
    match presets.iter().find(|(p, _)| p.execution() == execution) {
        Some((_, name)) => (*name).to_owned(),
        None => describe(execution),
    }
}

/// `execution` in words: "interpret", "compile first", or "warm up K, then <compiler>".
fn describe(execution: Execution) -> String {
    match execution {
        Execution::Interpret => "interpret".to_owned(),
        Execution::Compile { warmup: None } => "compile first".to_owned(),
        Execution::Compile { warmup: Some(w) } => {
            let compiler = match w.compiler {
                Compiler::MainThread => "main thread".to_owned(),
                Compiler::Workers {
                    count,
                    lockstep: None,
                } => format!("{count} workers"),
                Compiler::Workers {
                    count,
                    lockstep: Some(l),
                } => format!("{count} workers in lockstep (latency {})", l.latency),
            };
            format!("warm up {}, then {compiler}", w.threshold)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Lockstep, Warmup};
    use sim_periph::SlotId;
    use std::num::{NonZeroU16, NonZeroU32};

    #[test]
    fn the_engine_is_named_by_its_preset_or_described() {
        assert_eq!(engine(&EngineConfig::production()), "production");
        assert_eq!(engine(&EngineConfig::compile_first()), "compile-first");
        assert_eq!(engine(&EngineConfig::interpret_only()), "interpret-only");
        // Only the execution mode names the preset, not the other options.
        let regions = EngineConfig::production().with_regions(true);
        assert_eq!(engine(&regions), "production");
        let warmup = |compiler| Execution::Compile {
            warmup: Some(Warmup {
                threshold: NonZeroU32::new(3).unwrap(),
                compiler,
            }),
        };
        let count = NonZeroU16::new(2).unwrap();
        let custom = |execution| engine(&EngineConfig::production().with_execution(execution));
        assert_eq!(
            custom(warmup(Compiler::MainThread)),
            "warm up 3, then main thread"
        );
        assert_eq!(
            custom(warmup(Compiler::Workers {
                count,
                lockstep: None
            })),
            "warm up 3, then 2 workers"
        );
        assert_eq!(
            custom(warmup(Compiler::Workers {
                count,
                lockstep: Some(Lockstep { latency: 9 })
            })),
            "warm up 3, then 2 workers in lockstep (latency 9)"
        );
    }

    #[test]
    fn the_modes_without_a_preset_are_described() {
        assert_eq!(describe(Execution::Interpret), "interpret");
        assert_eq!(
            describe(Execution::Compile { warmup: None }),
            "compile first"
        );
    }

    fn run(m: &mut Machine) -> u64 {
        m.run_for(sim_periph::SimDuration::from_ps(1_000_000))
            .unwrap();
        m.now().as_ps()
    }

    /// The calls of the engine counter `name` in `profile`.
    fn engine_calls(profile: &Profile, name: &str) -> Option<i64> {
        let stack = sim_profile::Stack {
            frames: ["framework", "engine", name]
                .map(sim_profile::Frame::named)
                .into(),
            labels: Vec::new(),
        };
        profile.values(&stack).map(|v| v[1])
    }

    /// A profile covers the whole run from build: its engine counters are the recorder's counts, every counter
    /// has its stack (also with 0 calls, PROF1-16), and the emulated time is the machine's since build.
    #[test]
    fn a_profile_covers_the_whole_run_from_build() {
        let mut m = super::super::tests::recorded(crate::Recorder::full());
        let t = run(&mut m);
        let profile = m.profiler().collect();
        let counts = m.profiler().counts();
        for counter in sim_profile::Counter::ALL {
            let calls = i64::try_from(counts[counter]).unwrap();
            assert_eq!(
                engine_calls(&profile, counter.name()),
                Some(calls),
                "{counter:?}"
            );
        }
        assert!(counts[sim_profile::Counter::Blocks] > 0 && t > 0);
        assert_eq!(
            profile.context("emulated-ns"),
            Some((t / 1000).to_string().as_str())
        );
        assert!(profile.duration_nanos > 0 && profile.time_nanos > 0);
        let off = super::super::tests::machine().profiler().collect();
        assert_eq!(engine_calls(&off, "blocks"), Some(0), "off counts nothing");
    }

    /// The calls of every frame of the probes in `profile` (not the engine counters).
    fn frame_calls(profile: &Profile) -> i64 {
        profile
            .samples()
            .filter(|(s, _)| s.frames[0].name != "framework")
            .map(|(_, v)| v[1])
            .sum()
    }

    /// Only a full recorder records frames, and its profile estimates the probes' cost; the others record none.
    #[test]
    fn only_a_full_recorder_records_frames_and_the_probes_cost_is_estimated() {
        for recorder in [crate::Recorder::off(), crate::Recorder::counting()] {
            let mut m = super::super::tests::recorded(recorder);
            run(&mut m);
            let p = m.profiler().collect();
            assert_eq!((frame_calls(&p), p.context("overhead-ns")), (0, Some("0")));
        }
        // The core of this machine locks up in its first microsecond (no firmware).
        let mut m = super::super::tests::recorded(crate::Recorder::full());
        run(&mut m);
        let p = m.profiler().collect();
        assert!(frame_calls(&p) > 0);
        let overhead: u64 = p.context("overhead-ns").unwrap().parse().unwrap();
        assert!(overhead > 0);
    }

    #[test]
    fn collected_roots_are_named_by_the_function_that_contains_their_pc() {
        use crate::profiling::{ProfileHooks, RecordingHooks, key};
        use sim_profile::{Component, Root};
        let mut m = super::super::tests::recorded(crate::Recorder::full());
        let function = Symbol {
            name: "uart_send".into(),
            addr: 0x0800_0101,
            size: 0x20,
        };
        m.profiler()
            .set_firmware("fw.elf", "3f9c", 0x0800_0000..0x0800_1000, &[function]);
        for pc in [0x0800_0104, 0x0800_0110, 0x0800_0800] {
            RecordingHooks::open(&mut m.sys.frames, key(Root::Pc(pc), Component::Reconcile));
            RecordingHooks::close(&mut m.sys.frames);
        }
        let profile = m.profiler().collect();
        let mut roots: Vec<_> = profile
            .samples()
            .filter_map(|(s, _)| Some((s.frames[0].name.as_str(), s.frames[0].address?)))
            .collect();
        roots.sort_unstable();
        assert_eq!(
            roots,
            [
                ("guest:0x08000800", 0x0800_0800),
                ("guest:uart_send", 0x0800_0104),
                ("guest:uart_send", 0x0800_0110),
            ]
        );
    }

    /// A probe of the recording instantiation on a machine without frames (not full) records nothing.
    #[test]
    fn a_probe_without_frames_records_nothing() {
        use crate::profiling::{ProfileHooks, RecordingHooks, key};
        let mut m = super::super::tests::machine();
        let reconcile = key(sim_profile::Root::Time, sim_profile::Component::Reconcile);
        RecordingHooks::open(&mut m.sys.frames, reconcile);
        RecordingHooks::close(&mut m.sys.frames);
        assert_eq!(frame_calls(&m.profiler().collect()), 0);
    }

    /// The binaries install the counting allocator; so does this test binary, to see the tally through a window.
    #[global_allocator]
    static COUNTING: sim_engine::CountingAlloc = sim_engine::CountingAlloc;

    #[test]
    fn allocations_inside_a_window_belong_to_the_frame_that_made_them() {
        use crate::profiling::{ProfileHooks, RecordingHooks, key};
        use sim_profile::{Component, Root};
        let (outer, inner) = (
            key(Root::Time, Component::Reconcile),
            key(Root::Time, Component::Timers),
        );
        // Allocations before the build and outside any frame are nobody's.
        drop(std::hint::black_box(Vec::<u8>::with_capacity(100)));
        let mut machine = super::super::tests::recorded(crate::Recorder::full());
        drop(std::hint::black_box(Vec::<u8>::with_capacity(200)));
        RecordingHooks::open(&mut machine.sys.frames, outer);
        let outer_buf = std::hint::black_box(Vec::<u8>::with_capacity(4096));
        RecordingHooks::open(&mut machine.sys.frames, inner);
        let inner_buf = std::hint::black_box(Vec::<u8>::with_capacity(1024));
        RecordingHooks::close(&mut machine.sys.frames);
        drop((outer_buf, inner_buf));
        RecordingHooks::close(&mut machine.sys.frames);
        let profile = machine.profiler().collect();
        let allocs = |frame: sim_profile::StackKey| {
            let values = profile.values(&frame.stack(&machine.names)).unwrap();
            (values[4], values[5])
        };
        assert_eq!(allocs(inner), (1, 1024));
        assert_eq!(allocs(outer), (1, 4096), "self only, not the inner frame's");
        // Dropped: the tally is off again (what `collect` and the drop allocated before that is theirs).
        drop(machine);
        sim_engine::discard_allocs();
        drop(std::hint::black_box(Vec::<u8>::with_capacity(8)));
        assert_eq!(sim_engine::take_allocs(), sim_engine::Allocs::default());
    }

    #[test]
    fn the_profiles_of_one_machine_are_one_run_and_machines_differ() {
        let mut machine = super::super::tests::machine();
        let first = machine.profiler().collect();
        let second = machine.profiler().collect();
        assert_ne!(first.run, "", "marked at build");
        assert_eq!(first.run, second.run);
        first.clone().merge(&second).unwrap();
        let mut other = super::super::tests::machine();
        let theirs = other.profiler().collect();
        assert_ne!(first.run, theirs.run);
        assert!(first.clone().merge(&theirs).is_err());
    }

    #[test]
    fn a_register_without_a_name_is_empty() {
        let names = MachineNames::new(
            (vec![String::new(), "uart".into()], vec!["", "Uart"]),
            vec![vec![], vec!["CR"]],
            &[],
        );
        assert_eq!(names.slot(1), "uart");
        assert_eq!(names.register(1, 0), "CR");
        assert_eq!(names.register(1, 1), "", "past the list");
        assert_eq!(names.register(7, 0), "", "a slot without a table");
    }

    /// An output is named by its port, an array's element by its index; a port past the list or of a slot without
    /// ports has no name.
    #[test]
    fn an_output_is_named_by_its_port_and_element() {
        use sim_periph::PortInfo;
        static PORTS: [PortInfo; 2] = [PortInfo::wired("irq", 1), PortInfo::wired("lines", 2)];
        let names = MachineNames::new(
            (vec![String::new(), "gpio".into()], vec!["", "Gpio"]),
            vec![vec![], vec![]],
            &[PortList::new(&[]), PortList::new(&PORTS)],
        );
        assert_eq!(names.output(1, 0), "irq");
        assert_eq!(names.output(1, 2), "lines[1]");
        assert_eq!(names.output(1, 3), "", "past the list");
        assert_eq!(names.output(0, 0), "", "a slot without ports");
        assert_eq!(names.output(9, 0), "", "a slot without a list");
    }

    #[test]
    fn a_collected_profile_has_the_memory_of_the_engine_and_of_every_model() {
        let mut m = super::super::tests::machine();
        let bytes = |p: &Profile, frames: &[&str]| {
            let stack = sim_profile::Stack {
                frames: frames
                    .iter()
                    .map(|f| sim_profile::Frame::named(*f))
                    .collect(),
                labels: Vec::new(),
            };
            p.values(&stack).map(|v| usize::try_from(v[3]).unwrap())
        };
        let p = m.profiler().collect();
        let e = m.exec.memory_use();
        assert_eq!(bytes(&p, &["memory", "page tables"]), Some(e.page_tables));
        assert_eq!(bytes(&p, &["memory", "translated code"]), Some(e.code));
        let slots = m.names.slots().to_vec();
        assert!(slots.len() > 1);
        for (i, name) in slots.iter().enumerate() {
            let slot = SlotId::new(u32::try_from(i).unwrap());
            let want = m.slot(slot).state_bytes();
            assert!(want > 0);
            let model = format!("model:{name}");
            assert_eq!(bytes(&p, &["memory", "model state", &model]), Some(want));
        }
        // A gauge: collecting twice does not add up.
        assert_eq!(
            m.profiler().collect().samples().count(),
            p.samples().count()
        );
        assert_eq!(
            bytes(&m.profiler().collect(), &["memory", "page tables"]),
            Some(e.page_tables)
        );
    }

    #[test]
    fn a_slot_is_named_by_its_part_and_a_slot_the_machine_lacks_by_its_number() {
        let names = MachineNames::new(
            (vec!["core".into(), "gpio".into()], vec!["Core", "Gpio"]),
            vec![],
            &[],
        );
        assert_eq!(names.slot(1), "gpio");
        assert_eq!(names.slot(2), "#2");
        assert_eq!(names.slot(u16::MAX), "#65535");
    }

    #[test]
    fn the_context_names_the_machine_its_engine_and_its_models() {
        let mut m = super::super::tests::machine();
        let p = m.profiler().collect();
        assert_eq!(p.context("sim-version"), Some(env!("CARGO_PKG_VERSION")));
        assert_eq!(p.context("engine"), Some("compile-first"));
        assert!(p.context("models").is_some_and(|s| s.contains(":hclk")));
        assert!(
            p.context("cores")
                .is_some_and(|s| s.parse::<usize>().is_ok())
        );
        assert_eq!(p.context("host-cpu"), Some(cpu_name().as_str()));
        assert_eq!(p.context("commit"), None);
        m.profiler().add_context("commit", "a6a812c");
        assert_eq!(m.profiler().collect().context("commit"), Some("a6a812c"));
    }

    #[test]
    fn the_firmware_is_the_mapping_of_its_loaded_range_and_a_profile_is_written_to_a_file() {
        let mut m = super::super::tests::machine();
        assert_eq!(m.profiler().collect().mapping.limit, 0);
        m.profiler()
            .set_firmware("fw.elf", "3f9c", 0x0800_0000..0x0800_0120, &[]);
        let mapping = m.profiler().collect().mapping;
        let expected = Mapping {
            file: "fw.elf".into(),
            build_id: "3f9c".into(),
            start: 0x0800_0000,
            limit: 0x0800_0120,
        };
        assert_eq!(mapping, expected);
        let name = format!("sim-machine-{}.pb.gz", std::process::id());
        let path = std::env::temp_dir().join(name);
        m.profiler().write(&path).unwrap();
        let read = Profile::read(&std::fs::read(&path).unwrap()).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(read.mapping, expected);
        assert!(m.profiler().write(&path.join("no/such/dir.pb.gz")).is_err());
    }
}

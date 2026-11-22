//! The core bench (hidden): a machine around one `#[model(core)]` core for the core's own tests, which call the
//! core, drive its inputs, and read its outputs and the memory its bus reaches.
//!
//! ```text
//!  CoreBench::new(desc) ── Machine::build_bench ──► slot 0: the core, in an idle executor (it runs no code)
//!                                                   slot 1: the bench memory below the core's window
//!                                                   slot 2: the bench memory above the core's window
//!                                                   slot 3: the test core of the recorders (outputs of the core)
//!  event / with_core ──► a lend of slot 0 at the bench's instant (the core's bus: the machine's, so the bench memory)
//!  read / write / access ──► the CPU's places at the bench's instant (the core's window, the bench memory)
//!  drive / drive_clock ──► a source of the input log into the core's input, delivered in an instant of its own
//!  advance_to ──► the machine's run: timers and instants up to the end, never the core
//! ```
//!
//! The bench memory is the routed test memory of a harness (`harness::memory`) in its sparse store: its words and the
//! log of its accesses are the test's, beside the machine. Each operation of the bench ends the open instant first,
//! runs at the bench's instant, and ends with the instant of its effects (the entries due before the instant fire
//! there: the core's work at an instant comes before the hardware's, instants.md "The order of actions in one
//! instant"); its warnings go to the bench's list.

use std::ops::Range;
use std::rc::Rc;

use sim_periph::__private::{History, Recorded, TestCore, history};
use sim_periph::describe::{InputHandle, OutputHandle};
use sim_periph::model::{Description, Effects, InputValue, ModelDef, Stream, StreamItem};
use sim_periph::state::{self, StateError};
use sim_periph::{
    Attrs, BusError, CheckedCore, Clock, CoreInstance, CoreSnapshot, CoreType, Cpu, DebugTransfer,
    Freq, Instance, Instant, Power, Request, Reset, RunEnd, SimDuration, Size, Warning,
};
use sim_types::image::PAGE_WORDS;
use sim_types::{AccessKind, CoreBus, CoreEvent, CoreModel, RunMode};

use crate::description::{Component, Flatten, Register, TestCorePart, Wired};
use crate::error::{BuildError, SnapshotError};
use crate::harness::{
    ClockSource, HostPin, IdleCore, IdleExecutor, Log, Sparse, StreamSource, TestMemory,
    ValueSource, with_parts,
};
use crate::host::{CoreAccesses, MachineEnv, MachineHost, MachineHosts};
use crate::interconnect::BusMatrix;
use crate::machine::{Machine, Snapshot};
use crate::profiling::NoopHooks;
use crate::system::{Cx, Fires, System};

/// The core `M` in slot 0 of a core bench's machine, in its instance with its guest registers.
pub(crate) struct BenchCore<M: ModelDef + CoreModel>(CoreInstance<M>);

impl<M: ModelDef + Cpu + Send> BenchCore<M> {
    /// `core`, as the build made it.
    pub(crate) const fn new(core: CoreInstance<M>) -> Self {
        Self(core)
    }
}

/// Its part of a snapshot is the core's ([`CoreInstance`]'s serde form, read back as a [`CoreSnapshot`] and checked
/// as a [`CheckedCore`]).
impl<M: ModelDef + Cpu + Send> IdleCore for BenchCore<M> {
    type Decoded = CheckedCore<M>;

    fn parts(
        &mut self,
    ) -> (
        &mut dyn Instance<MachineHosts>,
        &mut dyn DebugTransfer<MachineHosts>,
    ) {
        let (core, registers) = self.0.lend();
        (core, registers)
    }

    fn core(&self) -> &dyn Instance<MachineHosts> {
        self.0.instance()
    }

    fn core_instance(&self) -> &dyn std::any::Any {
        &self.0
    }

    fn save(&self) -> Vec<u8> {
        state::encode(&self.0)
    }

    fn decode(&mut self, bytes: &[u8]) -> Result<Self::Decoded, StateError> {
        state::decode(bytes).and_then(|snapshot| self.0.check(&snapshot))
    }

    fn restore(&mut self, part: Self::Decoded, now: Instant) {
        self.0.restore_state(part, now);
    }
}

/// The executor of a core bench of core `M`.
type BenchExecutor<M> = IdleExecutor<BenchCore<M>>;

// ---------------------------------------------------------------- the bench memory

/// One access the bench memory served: why it was made, its address, the written value (`None` for a read), and
/// whether it was privileged.
pub type Logged = (AccessKind, u32, Option<u32>, bool);

/// The memory of a core bench: every address outside the core's window, in two parts of the routed test memory
/// (`harness::memory`), below and above the window, which share their words and their log.
///
/// The core's bus during its calls and the guest's accesses reach it. Its words, its fault ranges, and its log are
/// the test's state, not the machine's: a restore keeps them.
#[derive(Debug, Default)]
pub struct BenchMemory(Log);

impl BenchMemory {
    /// Writes `words` from `addr` on, one per 4 bytes, without an access.
    pub fn preload(&self, addr: u32, words: &[u32]) {
        let at = (0..).map(|i: u32| addr.wrapping_add(4 * i));
        self.0.lock().words.extend(at.zip(words.iter().copied()));
    }

    /// Every access to `range` from now on answers a bus error (the access is still logged).
    pub fn fault(&self, range: Range<u32>) {
        self.0.lock().faults.push(range);
    }

    /// The word at `addr` (a multiple of 4), without an access: 0 where none was written.
    #[must_use]
    pub fn word(&self, addr: u32) -> u32 {
        self.0.lock().words.get(&addr).copied().unwrap_or(0)
    }

    /// The accesses served so far, in order.
    #[must_use]
    pub fn log(&self) -> Vec<Logged> {
        let shared = self.0.lock();
        let logged = shared.records.iter();
        logged
            .map(|s| (s.kind, s.accessed.addr, s.accessed.value, s.privileged))
            .collect()
    }

    /// Forgets the accesses served so far.
    pub fn clear_log(&self) {
        self.0.lock().records.clear();
    }
}

// ---------------------------------------------------------------- the bench

/// The description a bench builds: the core, the interconnect every master port of it is an input of, the two parts
/// of the bench memory at its outputs, and the test core of the recorders.
struct Described<D> {
    cpu: D,
    bus: BusMatrix,
    memory: [TestMemory<Sparse>; 2],
    recorders: TestCorePart,
}

impl<D: Description> Component for Described<D> where D::Model: Send {}

impl<D: Description> Register for Described<D>
where
    D::Model: Send,
{
    fn register(&self, at: &mut Flatten) {
        at.field("cpu", &self.cpu);
        at.field("bus", &self.bus);
        at.field("memory", &self.memory[0]);
        at.field("memory2", &self.memory[1]);
        at.field("test_core", &self.recorders);
    }
}

/// A machine around the `#[model(core)]` core `D` in slot 0, for the core's own tests (hidden: a test tool of the core
/// crates).
///
/// The core runs no code: the bench calls it ([`CoreBench::event`], [`CoreBench::with_core`]) and its window
/// ([`CoreBench::read`], [`CoreBench::write`]) at the bench's instant, drives its inputs ([`CoreBench::drive`]), and
/// moves the time ([`CoreBench::advance_to`]); every other address is the bench memory ([`CoreBench::memory`]).
/// Every output of the core a handle was taken of before [`CoreBench::new`] has a recorder
/// ([`CoreBench::history`]).
#[doc(hidden)]
pub struct CoreBench<D: Description> {
    machine: Machine,
    cpu: D,
    memory: BenchMemory,
    wired: Wired,
    warnings: Vec<Warning>,
    booked: u32,
}

impl<D: Description> std::fmt::Debug for CoreBench<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreBench")
            .field("machine", &self.machine)
            .finish_non_exhaustive()
    }
}

/// The model of the core of description `D`.
type ModelOf<D> = <D as Description>::Model;

impl<D> CoreBench<D>
where
    D: CoreType + 'static,
    ModelOf<D>: Send,
{
    /// The machine of the core `cpu` after power-on, its first instant run (its reset sequence still pending).
    ///
    /// # Errors
    /// The build's ([`BuildError`]): a placed core description, for one.
    pub fn new(cpu: D) -> Result<Self, BuildError> {
        let (base, size) = <ModelOf<D> as Cpu>::WINDOW;
        let memory = BenchMemory::default();
        let end = base.wrapping_add(size);
        // An output ends at the last byte of the address space, exclusive, so no output covers that byte.
        let windows = [(0, base), (end, u32::MAX - end)];
        let parts = windows.map(|(at, size)| TestMemory::<Sparse>::new(at, size, &memory.0));
        let bus = BusMatrix::new();
        for index in 0..<ModelOf<D> as ModelDef>::master_ports().len() {
            bus.input_port::<D>(cpu.part(), index);
        }
        for (part, (at, size)) in parts.iter().zip(windows) {
            bus.output(at..at + size).to(part);
        }
        let recorders = TestCorePart::beside(vec![(Rc::clone(cpu.part()), HostPin::of::<D>())]);
        let described = Described {
            cpu,
            bus,
            memory: parts,
            recorders,
        };
        let machine = Machine::build_bench(&described)?;
        let Described { cpu, recorders, .. } = described;
        let mut bench = Self {
            machine,
            cpu,
            memory,
            wired: recorders.take_wired(),
            warnings: Vec::new(),
            booked: 0,
        };
        bench.install();
        bench.run(SimDuration::ZERO);
        Ok(bench)
    }

    /// Installs the recorders' empty histories into the test core.
    fn install(&mut self) {
        let histories: Vec<(usize, History)> = std::mem::take(&mut self.wired.histories);
        let core = TestCore::of(self.machine.peripheral_mut(self.wired.slot));
        for (recorder, history) in histories {
            core.install(recorder, history);
        }
    }

    /// The executor and the system.
    fn parts(&mut self) -> (&mut BenchExecutor<ModelOf<D>>, &mut System) {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: idle-executor (the bench builds its machine with the idle executor \
                      of its core)"
        )]
        let parts = self.machine.executor_mut().expect("the bench's executor");
        parts
    }

    /// The executor.
    fn executor(&self) -> &BenchExecutor<ModelOf<D>> {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: idle-executor (as `parts`)"
        )]
        let executor = self.machine.executor().expect("the bench's executor");
        executor
    }

    /// One operation of the bench at its instant: the open instant ends, `f` runs on the executor and the system,
    /// then the instant of its effects; whether it booked slot 0 counts ([`CoreBench::booked`]).
    fn operate<R>(
        &mut self,
        f: impl FnOnce(&mut BenchExecutor<ModelOf<D>>, &mut System, Instant) -> R,
    ) -> R {
        let (exec, sys) = self.parts();
        let now = sys.now();
        with_parts(exec, sys, System::end_open);
        sys.sh.state.book.changed = false;
        let r = f(exec, sys, now);
        let booked = std::mem::take(&mut sys.sh.state.book.changed);
        with_parts(exec, sys, |sys, cx| {
            sys.open_instant::<NoopHooks>(cx, now, Fires::BeforeNow);
            sys.end_open(cx);
        });
        self.booked += u32::from(booked);
        self.take_warnings();
        r
    }

    /// `f` on the core lent at the bench's instant as one call of the machine (a handler of slot 0): its effects,
    /// its guest registers, and the machine's bus as its bus (the core's master: the bench memory, or its own window).
    pub fn lend<R>(
        &mut self,
        f: impl FnOnce(
            &mut ModelOf<D>,
            &mut Effects<'_>,
            &mut <ModelOf<D> as CoreModel>::Registers,
            &mut dyn CoreBus,
        ) -> R,
    ) -> R {
        self.operate(|exec, sys, now| {
            out_of_slot(exec, sys, now, |core, env| lent(core, env, now, f))
        })
    }

    // ---------------------------------------------------------------- the core

    /// `on_event` with `ev` at the bench's instant, its bus the bench memory; the run mode after it.
    pub fn event(&mut self, ev: CoreEvent<<ModelOf<D> as CoreModel>::Trap>) -> RunMode {
        self.lend(|core, fx, regs, bus| {
            core.on_event(fx, regs, ev, bus);
            core.run_mode()
        })
    }

    /// `on_event` with `ev` at the bench's instant; the exception processing cycles it reports.
    pub fn event_cycles(&mut self, ev: CoreEvent<<ModelOf<D> as CoreModel>::Trap>) -> u64 {
        self.lend(|core, fx, regs, bus| core.on_event(fx, regs, ev, bus).get())
    }

    /// `f` on the core, its effects, and its guest registers at the bench's instant, as one call of the machine (a
    /// lend of slot 0: its writes are tracked, its effects booked).
    pub fn with_core<R>(
        &mut self,
        f: impl FnOnce(
            &mut ModelOf<D>,
            &mut Effects<'_>,
            &mut <ModelOf<D> as CoreModel>::Registers,
        ) -> R,
    ) -> R {
        self.lend(|core, fx, regs, _| f(core, fx, regs))
    }

    /// The run ended after `cycles` cycles, as `end` says (`Cpu::run_ended`, the machine's call after a JIT run), at
    /// the bench's instant, with the bus host of slot 0.
    pub fn run_ended(&mut self, cycles: u64, end: RunEnd) {
        self.operate(|exec, sys, now| {
            out_of_slot(exec, sys, now, |core, env| core.run_ended(cycles, end, env));
        });
    }

    /// The core.
    #[must_use]
    pub fn core(&self) -> &ModelOf<D> {
        self.executor().core.0.model()
    }

    /// The core's guest registers.
    #[must_use]
    pub fn regs(&self) -> &<ModelOf<D> as CoreModel>::Registers {
        self.executor().core.0.registers()
    }

    /// The core in its instance with its guest registers (its serde form is the core's snapshot).
    #[must_use]
    pub fn instance(&self) -> &CoreInstance<ModelOf<D>> {
        &self.executor().core.0
    }

    /// The core's snapshot: its part and its guest registers.
    ///
    /// # Errors
    /// [`StateError`] if the core's serde form does not read back.
    pub fn core_snapshot(&self) -> Result<CoreSnapshot<ModelOf<D>>, StateError> {
        state::decode(&state::encode(self.instance()))
    }

    /// Restores the core alone from `snapshot` in place at the bench's instant, as a machine's restore restores its
    /// core (`CoreInstance::restore_state`): its image keeps its pages, and the agenda takes its next trigger, as a
    /// machine's restore reschedules every slot. A snapshot that doesn't read back changes nothing.
    ///
    /// # Errors
    /// [`StateError`] if `snapshot`'s core part doesn't read back as the core's state.
    pub fn restore_core(&mut self, snapshot: &CoreSnapshot<ModelOf<D>>) -> Result<(), StateError> {
        let checked = self.parts().0.core.0.check(snapshot)?;
        self.operate(|exec, sys, now| {
            let core = &mut exec.core.0;
            core.restore_state(checked, now);
            let key = core.instance_mut::<MachineHosts>().next_timer();
            sys.sh.state.book.agenda.set(0, key);
        });
        Ok(())
    }

    /// The description of the core, for its port handles.
    #[must_use]
    pub const fn description(&self) -> &D {
        &self.cpu
    }

    /// The bench memory.
    #[must_use]
    pub const fn memory(&self) -> &BenchMemory {
        &self.memory
    }

    /// The machine.
    #[must_use]
    pub const fn machine(&self) -> &Machine {
        &self.machine
    }

    /// How many of the bench's operations ran a handler that can change the core, which the machine books
    /// (`Book::changed`) so that the core gets its next `on_event`; an operation counts once at most.
    #[must_use]
    pub const fn booked(&self) -> u32 {
        self.booked
    }

    /// The warnings the machine kept since the build, in order.
    #[must_use]
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    // ---------------------------------------------------------------- the bus

    /// An access of `size` at `addr` (a write of `value`, if any) with `attrs` through the CPU's chains at the bench's
    /// instant: the core's window or the bench memory. A debugger's access (`attrs.debug`) completes the register
    /// transfers it requested after it, if the core is halted.
    ///
    /// # Errors
    /// The access's bus error.
    pub fn access(
        &mut self,
        addr: u32,
        size: Size,
        value: Option<u32>,
        attrs: Attrs,
    ) -> Result<u32, BusError> {
        let (r, booked) = self.operate(|exec, sys, now| {
            let req = Request::new(addr, size, value, now, attrs);
            let r = with_parts(exec, sys, |sys, cx| sys.access(cx, &req));
            // The transfer is a handler of its own, booked apart from the access's.
            let booked = attrs.debug && std::mem::take(&mut sys.sh.state.book.changed);
            if attrs.debug {
                transfer(exec, sys, now);
            }
            (r, booked)
        });
        self.booked += u32::from(booked);
        r
    }

    /// A word read by privileged software at `addr`.
    ///
    /// # Errors
    /// As [`CoreBench::access`].
    pub fn read(&mut self, addr: u32) -> Result<u32, BusError> {
        self.access(addr, Size::Word, None, Attrs::PRIVILEGED)
    }

    /// A word write by privileged software at `addr`.
    ///
    /// # Errors
    /// As [`CoreBench::access`].
    pub fn write(&mut self, addr: u32, value: u32) -> Result<(), BusError> {
        self.write_sized(addr, Size::Word, value)
    }

    /// A write of `size` by privileged software at `addr`.
    ///
    /// # Errors
    /// As [`CoreBench::access`].
    pub fn write_sized(&mut self, addr: u32, size: Size, value: u32) -> Result<(), BusError> {
        self.access(addr, size, Some(value), Attrs::PRIVILEGED)
            .map(|_| ())
    }

    /// A word read by the debugger at `addr`, with the transfer after it.
    ///
    /// # Errors
    /// As [`CoreBench::access`].
    pub fn debug_read(&mut self, addr: u32) -> Result<u32, BusError> {
        self.access(addr, Size::Word, None, Attrs::DEBUG)
    }

    /// A word write by the debugger at `addr`, with the transfer after it.
    ///
    /// # Errors
    /// As [`CoreBench::access`].
    pub fn debug_write(&mut self, addr: u32, value: u32) -> Result<(), BusError> {
        self.access(addr, Size::Word, Some(value), Attrs::DEBUG)
            .map(|_| ())
    }

    /// The halted core's register transfers alone, through the trait of an owner that drives the core's instance apart
    /// from its registers (`CoreInstance::lend`, [`DebugTransfer`]): whether they ran.
    pub fn transfer_lent(&mut self) -> bool {
        self.operate(transfer)
    }

    /// A word at `addr` through the read views of the register there only, as a debugger peeks: `None` where a read
    /// changes the model or no register is.
    #[must_use]
    pub fn peek(&self, addr: u32) -> Option<u32> {
        self.machine.peek(addr, Size::Word)
    }

    /// The word of the core's register image that a word load at `addr` of its window reads, whatever its kind (an
    /// inspection seam, as `Harness::image_word`); `None` where no register of the core's window is.
    #[must_use]
    pub fn image_word(&self, addr: u32) -> Option<u32> {
        let (base, _) = <ModelOf<D> as Cpu>::WINDOW;
        let word = u16::try_from(addr.wrapping_sub(base) / 4).ok();
        let image = self.instance().instance::<MachineHosts>().window_image();
        image.zip(word).and_then(|((pages, layout), word)| {
            let slot = layout.load_slot(word).map(usize::from);
            slot.and_then(|slot| pages.get(slot / PAGE_WORDS).map(|page| page.word(slot)))
        })
    }

    // ---------------------------------------------------------------- inputs and outputs

    /// The core's input `port` takes `value` at the bench's instant, delivered in an instant of its own.
    pub fn drive<V: InputValue>(&mut self, port: &InputHandle<D, V>, value: V) {
        let end = port.end();
        self.machine.stimulate(Box::new(ValueSource {
            slot: 0,
            end,
            value,
        }));
        self.run(SimDuration::ZERO);
    }

    /// The core's polled clock input `port` runs at `freq` from the bench's instant on (`None`: stopped), its edges
    /// continuing from the clock it holds, delivered in an instant of its own.
    pub fn drive_clock(&mut self, port: &InputHandle<D, Clock>, freq: Option<Freq>) {
        let end = port.end();
        self.machine
            .stimulate(Box::new(ClockSource { slot: 0, end, freq }));
        self.run(SimDuration::ZERO);
    }

    /// The stream source of the core's stream input `port` pushes `item` at the bench's instant, delivered in an
    /// instant of its own; a sampled stream input takes it at its sampling (1 ps later for the root clock's `k = 1`,
    /// [`CoreBench::advance`]).
    ///
    /// # Panics
    /// If the bench's test core is not in its slot (`slot-handle-model`).
    pub fn push<T: StreamItem>(&mut self, port: &InputHandle<D, Stream<T>>, item: T) {
        let end = port.end();
        let seen = TestCore::of(self.machine.peripheral_mut(self.wired.slot)).push((0, end.input));
        self.machine.stimulate(Box::new(StreamSource {
            slot: 0,
            end,
            seen,
            item,
        }));
        self.run(SimDuration::ZERO);
    }

    /// A system reset through the reset input `reset`: asserted at the bench's instant, then, once the core sampled
    /// it (1 ps later, its first edge of the root clock), released, then the release sampled; each step an instant of
    /// its own, since an assertion and a release in one instant net to no change of a sampled input.
    pub fn system_reset(&mut self, reset: &InputHandle<D, Reset>) {
        self.step(reset, Reset::Asserted);
        self.step(reset, Reset::Released);
    }

    /// Power off and on again (a Cold reset) with the reset line `reset` held meanwhile: the reset asserted, the
    /// power `power` off and on, the reset released, each sampled 1 ps after it, in that order.
    pub fn power_cycle(&mut self, reset: &InputHandle<D, Reset>, power: &InputHandle<D, Power>) {
        self.step(reset, Reset::Asserted);
        self.step(power, Power::Off);
        self.step(power, Power::On);
        self.step(reset, Reset::Released);
    }

    /// `port` takes `value`, then the time moves to its sampling 1 ps later.
    fn step<V: InputValue>(&mut self, port: &InputHandle<D, V>, value: V) {
        self.drive(port, value);
        self.advance(SimDuration::from_ps(1));
    }

    /// Every change of the core's output `port` since the build, with its instant: each changed value of a value
    /// output, each item of a stream output. A restore puts back what the recorder had recorded then.
    ///
    /// # Panics
    /// If `port` is a handle taken after [`CoreBench::new`] (`harness-handle`).
    #[must_use]
    pub fn history<V: Recorded>(&self, port: &OutputHandle<D, V>) -> Vec<(Instant, V::Item)> {
        let flat = V::recorded_port::<ModelOf<D>>(&port.end());
        let mut recorders = self.wired.recorders.iter();
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: harness-handle (the bench records each output of its core a typed \
                      handle was taken of before its build)"
        )]
        let (_, _, recorder) = recorders
            .find(|(_, at, _)| *at == flat)
            .expect("a recorder of the output");
        let slot = self.machine.slot(crate::slot_id(self.wired.slot));
        history::<_, V::Item>(slot, *recorder).to_vec()
    }

    // ---------------------------------------------------------------- time and snapshots

    /// Runs the machine for `d`: the timers and instants due up to its end; the core runs no code.
    fn run(&mut self, d: SimDuration) {
        let (_, sys) = self.parts();
        sys.sh.state.book.changed = false;
        // The bench runs no probe and hands out no stop handle: the run reaches its end.
        self.machine.run_idle::<BenchCore<ModelOf<D>>>(d);
        let (_, sys) = self.parts();
        self.booked += u32::from(std::mem::take(&mut sys.sh.state.book.changed));
        self.take_warnings();
    }

    /// Fires the core's timers and the instants of every part due up to `t` (not before now), each at its instant,
    /// and moves the time to `t`; the core runs no instruction and gets no `on_event`.
    pub fn advance_to(&mut self, t: Instant) {
        self.run(t.checked_since(self.now()).unwrap_or(SimDuration::ZERO));
    }

    /// [`CoreBench::advance_to`] `d` after now.
    pub fn advance(&mut self, d: SimDuration) {
        self.advance_to(self.now().checked_add(d).unwrap_or(Instant::MAX));
    }

    /// Moves the time to `t` (not before now) without firing what is due up to it, as the machine does when the
    /// core's work comes first at an instant: the next call into the core is the first of the instant.
    pub fn jump_to(&mut self, t: Instant) {
        self.machine.jump_to(t);
    }

    /// The instant of the next scheduled action of the core and the bench's models (a timer of the core, for
    /// one), as the machine's run sees it; the bench runs no probe and sets no host pin.
    #[must_use]
    pub fn next_event(&self) -> Option<Instant> {
        self.machine.next_due()
    }

    /// The bench's instant.
    #[must_use]
    pub const fn now(&self) -> Instant {
        self.machine.now()
    }

    /// The machine's snapshot ([`Machine::snapshot`]): the core, its recorders, and the time; the bench memory is
    /// the test's.
    ///
    /// # Errors
    /// As [`Machine::snapshot`].
    pub fn snapshot(&self) -> Result<Snapshot, SnapshotError> {
        self.machine.snapshot()
    }

    /// Restores `snapshot` in place ([`Machine::restore`]).
    ///
    /// # Errors
    /// As [`Machine::restore`].
    pub fn restore(&mut self, snapshot: &Snapshot) -> Result<(), SnapshotError> {
        self.machine.restore(snapshot)
    }

    /// Moves the machine's new warnings to the bench's list.
    fn take_warnings(&mut self) {
        let taken = self.machine.take_warnings();
        self.warnings
            .extend(taken.kept.into_iter().map(|w| w.warning));
    }
}

/// `f` on the core of `exec` and the bus host of slot 0 at `now`, the core out of the slot table for a call of its own
/// (an access into its window is refused meanwhile), as the machine calls it.
fn out_of_slot<M: ModelDef + Cpu + Send, R>(
    exec: &mut BenchExecutor<M>,
    sys: &mut System,
    now: Instant,
    f: impl FnOnce(&mut CoreInstance<M>, &mut MachineEnv<'_, '_>) -> R,
) -> R {
    let IdleExecutor { core, memory } = exec;
    let mut cx = Cx {
        core: None,
        debug: None,
        mem: memory,
    };
    sys.host(&mut cx)
        .with_env((0, now), |env| f(&mut core.0, env))
}

/// `f` on `core` lent through `env` at `now` ([`CoreInstance::with_core`]), the bus of `env` as the core's bus.
fn lent<M: ModelDef + Cpu + Send, R>(
    core: &mut CoreInstance<M>,
    env: &mut MachineEnv<'_, '_>,
    now: Instant,
    f: impl FnOnce(&mut M, &mut Effects<'_>, &mut M::Registers, &mut dyn CoreBus) -> R,
) -> R {
    core.with_core(env, |c, fx, regs, bus| {
        f(c, fx, regs, &mut CoreAccesses { bus, now })
    })
}

/// The halted core's register transfers at `now`, as a handler of slot 0: whether they ran.
fn transfer<M: ModelDef + Cpu + Send>(
    exec: &mut BenchExecutor<M>,
    sys: &mut System,
    now: Instant,
) -> bool {
    use crate::executor::Executor;
    let (core, debug, mem) = exec.parts();
    let mut cx = Cx {
        core: Some(core),
        debug: None,
        mem,
    };
    let mut ran = false;
    let host: &mut MachineHost<'_> = &mut sys.host(&mut cx);
    host.run((0, now), &mut |core, env| {
        ran = debug.after_debug_access(core, env);
        ran
    });
    ran
}

#[cfg(test)]
#[path = "core_bench_tests.rs"]
mod tests;

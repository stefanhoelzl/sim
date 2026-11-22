//! The test descriptions: a Cortex-M33 whose three ports are on a bus matrix, `#[model]` descriptions named as given
//! and the other build options ([`TestBoard`]), its core clocked by the `#[model]` [`FixedClock`].

use std::ops::Deref;
use std::rc::Rc;

use sim_cortex_m::{CorePort, CortexM, CortexMSpec};
use sim_machine::__private::{Flatten, Register};
use sim_machine::{
    BuildError, BuildOptions, BusMatrix, BusTarget, Component, EngineConfig, Handle, ImageKind,
    Machine, Memory, MemoryBlock, ProbeId, Recorder,
};
use sim_periph::access::Neutral;
use sim_periph::middleware::MemoryAccessMiddlewareMut;
use sim_periph::model::Description;
use sim_periph::{Freq, MiddlewareHandle};
use sim_periph_generic::FixedClock;
use sim_types::Probe;

/// A shared part of a test description: a memory or a `#[model]` description.
struct Shared<R: Register>(Rc<R>);

impl<R: Register> Component for Shared<R> {}

impl<R: Register> Register for Shared<R> {
    fn register(&self, at: &mut Flatten) {
        self.0.register(at);
    }
}

/// A `#[model]` description of a [`TestBoard`]: shared, so the test keeps it for wiring (its port handles through
/// `Deref`) while the board holds it; its handle is looked up by name once the machine is built.
pub(crate) struct Held<D> {
    description: Rc<D>,
    name: String,
}

impl<D> Deref for Held<D> {
    type Target = D;

    fn deref(&self) -> &D {
        &self.description
    }
}

impl<D: Description> Held<D> {
    /// Its handle in `m`.
    pub(crate) fn handle(&self, m: &Machine) -> Handle<D> {
        m.find(&self.name).unwrap()
    }
}

/// A test board of `#[model]` descriptions: a Cortex-M33 `cpu` whose C-AHB and S-AHB ports are on the bus matrix
/// `bus`, the parts added, memories, probes and the other build options. The parts are named as given (the names
/// are the whole path).
pub(crate) struct TestBoard {
    pub(crate) cpu: CortexM,
    pub(crate) bus: BusMatrix,
    parts: Vec<(String, Box<dyn Component>)>,
    options: BuildOptions,
}

impl Component for TestBoard {}

impl Register for TestBoard {
    fn register(&self, at: &mut Flatten) {
        at.field("cpu", &self.cpu);
        at.field("bus", &self.bus);
        for (name, part) in &self.parts {
            at.field(name, part.as_ref());
        }
    }
}

impl TestBoard {
    /// A core without a clock, its ports on the bus matrix, nothing else.
    pub(crate) fn new() -> Self {
        let cpu = CortexM::builder().spec(CortexMSpec::CORTEX_M33).build();
        let bus = BusMatrix::new();
        bus.input(cpu.port(CorePort::CAhb));
        bus.input(cpu.port(CorePort::SAhb));
        bus.input(cpu.port(CorePort::Eppb));
        Self {
            cpu,
            bus,
            parts: Vec::new(),
            options: BuildOptions::new(),
        }
    }

    /// A core whose processor clock is a fixed clock of `hz`, the part `hclk`.
    pub(crate) fn clocked(hz: u64) -> (Self, Held<FixedClock>) {
        let mut d = Self::new();
        let hclk = d.clock("hclk", hz);
        hclk.clock().to(d.cpu.processor_clock());
        (d, hclk)
    }

    /// A fixed clock of `hz` as the part `name`, wired to nothing.
    pub(crate) fn clock(&mut self, name: &str, hz: u64) -> Held<FixedClock> {
        let freq = Freq::hz(hz).unwrap();
        self.part(name, FixedClock::builder().freq(freq).build())
    }

    /// Any component (a second core, a composite) as the part `name`.
    pub(crate) fn add(&mut self, name: &str, component: impl Component + 'static) {
        self.parts.push((name.to_owned(), Box::new(component)));
    }

    /// The description `d` as the part `name`, not placed.
    pub(crate) fn part<D: Register + 'static>(&mut self, name: &str, d: D) -> Held<D> {
        let description = Rc::new(d);
        self.parts
            .push((name.to_owned(), Box::new(Shared(Rc::clone(&description)))));
        Held {
            description,
            name: name.to_owned(),
        }
    }

    /// A description with registers, its window of `size` bytes at `base`: an output of the bus matrix.
    pub(crate) fn mapped<D: BusTarget + Register + 'static>(
        &mut self,
        name: &str,
        d: D,
        base: u32,
        size: u32,
    ) -> Held<D> {
        let part = self.part(name, d);
        self.bus.output(base..base + size).to(&*part);
        part
    }

    /// A description with registers, its window of `size` bytes at `base`: an output of the bus matrix with the
    /// middleware `front` in front of it.
    pub(crate) fn behind<D, W>(
        &mut self,
        (name, d): (&str, D),
        base: u32,
        size: u32,
        front: MiddlewareHandle<W, Neutral>,
    ) -> Held<D>
    where
        D: BusTarget + Register + 'static,
        W: Description,
        W::Model: MemoryAccessMiddlewareMut<Neutral>,
    {
        let part = self.part(name, d);
        (self.bus.output(base..base + size)).with(front).to(&*part);
        part
    }

    /// A memory of `size` bytes of `kind` (`Memory::ram`, `Memory::flash`) at `base`: an output of the bus matrix.
    pub(crate) fn memory(&mut self, name: &str, base: u32, size: u32, kind: fn(u32) -> Memory) {
        let block = MemoryBlock::new(kind(size));
        self.bus.output(base..base + size).to(&block);
        self.parts.push((name.to_owned(), Box::new(block)));
    }

    /// Plugs in `probe`; its id.
    pub(crate) fn probe(&mut self, probe: impl Probe) -> ProbeId {
        self.options.probe(probe)
    }

    /// The JIT's options.
    pub(crate) fn jit(&mut self, config: EngineConfig) {
        self.options.jit(config);
    }

    /// What the machine records.
    pub(crate) fn profiler(&mut self, recorder: Recorder) {
        self.options.profiler(recorder);
    }

    /// Turns the register image off for `kind`.
    pub(crate) fn image_off(&mut self, kind: ImageKind) {
        self.options.image_off(kind);
    }

    /// How many warnings the machine keeps.
    pub(crate) fn warning_limit(&mut self, limit: usize) {
        self.options.warning_limit(limit);
    }

    /// Builds the machine; the board is used up.
    pub(crate) fn build(mut self) -> Result<Machine, BuildError> {
        let options = std::mem::take(&mut self.options);
        Machine::build_with(&self, options)
    }
}

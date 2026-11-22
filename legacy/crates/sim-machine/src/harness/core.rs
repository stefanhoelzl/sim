//! The executors whose core runs no code (testing.md "The harness machine"): a harness's test core, and the core of
//! a core bench (`crate::core_bench`), which the bench calls itself. The core in slot 0 is an [`IdleCore`]: the test
//! core of `sim-periph` (`__private::TestCore`: no ports, no window, the recorders' histories) or the bench's core in
//! its instance. The run loop jumps from one event to the next (the plan of a core that is off,
//! [`System::plan_idle`]), and guest memory is a JIT's memory that never compiles, so a model's register image maps as
//! on a board (a harness's `Memory` is a test memory part, not guest memory: `harness::memory`). Its part of a
//! snapshot holds guest memory and the core's part: the test core's histories and positions, so a restore puts back
//! what the recorders observed, or the bench's core with its registers.

use std::any::Any;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use sim_engine::{
    CacheSize, CodeHooks, CodeRange, Engine, EngineConfig, EngineMemory, MapError, MappingId,
    RegionKind,
};
use sim_periph::__private::{TestCore, TestCoreState};
use sim_periph::state::{self, StateError};
use sim_periph::{DebugTransfer, Env, Instance, Instant};
use sim_types::LayoutOf;
use sim_types::image::{ImagePage, MappedLayout};

use crate::error::{Exit, MachineError};
use crate::executor::Executor;
use crate::fault::Fault;
use crate::host::{GuestMem, MachineHosts};
use crate::profiling::NoopHooks;
use crate::system::{Cx, Fires, Idle, System};

/// The register block of the JIT that holds guest memory: it runs no code, so it has no register.
static LAYOUT: &LayoutOf<u32> = sim_types::state_layout!(&[], u32);

/// The core in slot 0 of an [`IdleExecutor`]: the instance the machine drives, the debugger's register transfers,
/// and its part of a snapshot.
pub(crate) trait IdleCore: Any + Send {
    /// Its part of a snapshot, read back.
    type Decoded: Send + 'static;

    /// The core in its slot and its guest registers for a debugger's register transfers.
    fn parts(
        &mut self,
    ) -> (
        &mut dyn Instance<MachineHosts>,
        &mut dyn DebugTransfer<MachineHosts>,
    );

    /// The core in its slot.
    fn core(&self) -> &dyn Instance<MachineHosts>;

    /// The core for the typed view of the machine's owner (`Machine::core`).
    fn core_instance(&self) -> &dyn Any;

    /// Its part of a snapshot.
    fn save(&self) -> Vec<u8>;

    /// The part `bytes` hold ([`IdleCore::save`]); decoding changes nothing.
    ///
    /// # Errors
    /// [`StateError`] if the bytes do not read back as such a part.
    fn decode(&mut self, bytes: &[u8]) -> Result<Self::Decoded, StateError>;

    /// Takes `part` ([`IdleCore::decode`]) at `now`.
    fn restore(&mut self, part: Self::Decoded, now: Instant);
}

/// An executor whose core `K` runs no code: the core in slot 0, and the JIT that holds guest memory and never runs.
pub(crate) struct IdleExecutor<K> {
    pub(crate) core: K,
    pub(crate) memory: Engine<Fault, (), (), u32>,
}

/// The executor of a harness's test core.
pub(crate) type TestExecutor = IdleExecutor<HarnessCore>;

impl<K: IdleCore> IdleExecutor<K> {
    /// `core` with a JIT of options `config` and the recorder's code `hooks` for its guest memory, which has no region
    /// yet.
    pub(crate) fn new(core: K, config: EngineConfig, hooks: Arc<dyn CodeHooks>) -> Self {
        Self {
            core,
            memory: Engine::new(LAYOUT.clone(), config, hooks),
        }
    }

    /// One step of the run loop up to `end` ([`idle_step`]).
    fn step(&mut self, sys: &mut System, end: Instant) -> Option<Exit> {
        idle_step(self, sys, end)
    }

    /// Steps until one ends the run before `end` or reaches it ([`Executor::slices`]): the core runs no code, so the
    /// run never fails.
    pub(crate) fn run_to(&mut self, sys: &mut System, end: Instant) -> Exit {
        loop {
            if let Some(exit) = self.step(sys, end) {
                return exit;
            }
        }
    }
}

/// Runs `f` on the system with the core and guest memory of `exec`.
pub(crate) fn with_parts<R>(
    exec: &mut dyn Executor,
    sys: &mut System,
    f: impl FnOnce(&mut System, &mut Cx<'_>) -> R,
) -> R {
    let (core, debug, mem) = exec.parts();
    f(
        sys,
        &mut Cx {
            core: Some(core),
            debug: Some(debug),
            mem,
        },
    )
}

/// One step up to `end` of the run loop of an executor whose core runs no code; `Some` ends the run. Every step ends
/// the open instant first, as on a board, where only the core's `on_event` joins one and such a core has none
/// (core-machine.md "The run loop": one instant end per timestamp). So the end of a run ends its last instant too,
/// and its warnings reach the machine's log before the run returns.
fn idle_step(exec: &mut dyn Executor, sys: &mut System, end: Instant) -> Option<Exit> {
    let idle = with_parts(exec, sys, |sys, cx| sys.plan_idle(end, cx));
    with_parts(exec, sys, System::end_open);
    match idle {
        Idle::Instant(t) => with_parts(exec, sys, |sys, cx| {
            sys.open_instant::<NoopHooks>(cx, t, Fires::UpToNow);
        }),
        Idle::HostInput => with_parts(exec, sys, System::host_input),
        Idle::Done(exit) => return Some(exit),
    }
    None
}

/// A harness's test core in slot 0: no registers a debugger transfers.
pub(crate) struct HarnessCore {
    core: TestCore,
    debug: NoTransfer,
}

impl HarnessCore {
    /// A test core whose recorders recorded nothing yet.
    pub(crate) fn new() -> Self {
        Self {
            core: TestCore::new(),
            debug: NoTransfer,
        }
    }
}

/// Its part of a snapshot is the test core's histories and positions ([`TestCore::save`]).
impl IdleCore for HarnessCore {
    type Decoded = TestCoreState;

    fn parts(
        &mut self,
    ) -> (
        &mut dyn Instance<MachineHosts>,
        &mut dyn DebugTransfer<MachineHosts>,
    ) {
        (&mut self.core, &mut self.debug)
    }

    fn core(&self) -> &dyn Instance<MachineHosts> {
        &self.core
    }

    fn core_instance(&self) -> &dyn Any {
        &self.core
    }

    fn save(&self) -> Vec<u8> {
        self.core.save()
    }

    fn decode(&mut self, bytes: &[u8]) -> Result<TestCoreState, StateError> {
        self.core.decode(bytes)
    }

    fn restore(&mut self, part: TestCoreState, _: Instant) {
        self.core.restore(part);
    }
}

/// The idle executor's part of a machine snapshot: the bytes of every guest memory region, in the order they were
/// added, and the core's part ([`IdleCore::save`]).
#[derive(Serialize, Deserialize)]
struct CorePart {
    memory: Vec<Vec<u8>>,
    core: Vec<u8>,
}

/// A [`CorePart`] read back: the core's part decoded ([`IdleCore::decode`]).
struct Decoded<D> {
    memory: Vec<Vec<u8>>,
    core: D,
}

impl<K: IdleCore> Executor for IdleExecutor<K> {
    fn slices(&mut self, sys: &mut System, end: Instant) -> Result<Exit, MachineError> {
        Ok(self.run_to(sys, end))
    }

    #[cfg(test)]
    fn slice(&mut self, sys: &mut System, end: Instant) -> Result<Option<Exit>, MachineError> {
        Ok(self.step(sys, end))
    }

    fn parts(
        &mut self,
    ) -> (
        &mut dyn Instance<MachineHosts>,
        &mut dyn DebugTransfer<MachineHosts>,
        &mut dyn GuestMem,
    ) {
        let (core, debug) = self.core.parts();
        (core, debug, &mut self.memory)
    }

    fn core(&self) -> &dyn Instance<MachineHosts> {
        self.core.core()
    }

    fn core_instance(&self) -> &dyn Any {
        self.core.core_instance()
    }

    fn memory(&self) -> &dyn GuestMem {
        &self.memory
    }

    fn add_region(&mut self, base: u32, size: u32, kind: RegionKind) -> Result<(), MapError> {
        self.memory.add_region(base, size, kind)
    }

    fn add_image(&mut self, base: u32, image: Arc<[ImagePage]>, layout: MappedLayout) -> MappingId {
        self.memory.add_image(base, image, layout)
    }

    fn image_at(&self, addr: u32) -> Option<(MappingId, u16)> {
        self.memory.memory().image_at(addr)
    }

    #[cfg(test)]
    fn set_word_kind(&mut self, mapping: MappingId, slot: u16, kind: u8) {
        self.memory.set_word_kind(mapping, slot, kind);
    }

    #[cfg(test)]
    fn set_image_word(&mut self, mapping: MappingId, slot: u16, value: u32) {
        GuestMem::set_image_word(&mut self.memory, mapping, slot, value);
    }

    #[cfg(test)]
    fn set_formula(
        &mut self,
        mapping: MappingId,
        slot: u16,
        record: &sim_types::image::FormulaRecord,
    ) {
        GuestMem::set_formula(&mut self.memory, mapping, slot, record);
    }

    fn cache_size(&self) -> CacheSize {
        self.memory.cache_size()
    }

    fn memory_use(&self) -> EngineMemory {
        self.memory.memory_use()
    }

    fn code_ranges(&self) -> Vec<CodeRange> {
        self.memory.code_ranges()
    }

    fn compile_jobs(&self) -> u64 {
        self.memory.compile_jobs()
    }

    fn lockstep_idle_at(&self) -> u64 {
        self.memory.lockstep_idle_at()
    }

    fn regions(&self) -> Vec<(u32, u32, RegionKind)> {
        self.memory.memory().regions().collect()
    }

    fn save(&self) -> Vec<u8> {
        let memory = self.memory.memory().host_regions().map(|r| r.bytes());
        state::encode(&CorePart {
            memory: memory.collect(),
            core: self.core.save(),
        })
    }

    fn decode(&mut self, bytes: &[u8]) -> Result<Box<dyn Any + Send>, StateError> {
        let part: CorePart = state::decode(bytes)?;
        let sizes: Vec<usize> = self
            .memory
            .memory()
            .regions()
            .map(|r| r.1 as usize)
            .collect();
        let saved: Vec<usize> = part.memory.iter().map(Vec::len).collect();
        if saved != sizes {
            return Err(StateError {
                what: "guest memory",
                reason: format!("regions of {saved:?} bytes, the machine's have {sizes:?}"),
            });
        }
        Ok(Box::new(Decoded {
            core: self.core.decode(&part.core)?,
            memory: part.memory,
        }))
    }

    fn restore(&mut self, part: Box<dyn Any + Send>, now: Instant) {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: snapshot-part-own (the machine restores the part this executor decoded)"
        )]
        let part = part
            .downcast::<Decoded<K::Decoded>>()
            .expect("a part of this executor");
        self.memory.restore_regions(part.memory);
        self.core.restore(part.core, now);
    }

    fn worker_busy(&self) -> u64 {
        self.memory.worker_busy()
    }
}

/// The test core has no registers a debugger transfers.
struct NoTransfer;

impl DebugTransfer<MachineHosts> for NoTransfer {
    fn after_debug_access(
        &mut self,
        _: &mut dyn Instance<MachineHosts>,
        _: &mut Env<'_, <MachineHosts as sim_periph::Host>::Bus<'_>>,
    ) -> bool {
        false
    }
}

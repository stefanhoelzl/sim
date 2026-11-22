//! The execution engine: translation, code cache, block chaining and the dispatcher loop (crates/sim-engine/README.md "Translation cache",
//! crates/sim-engine/README.md "Block chaining"), with blocks compiled or interpreted by execution mode
//! (specs/architecture/execution.md).
#![forbid(unsafe_code)]

use std::collections::BTreeSet;
use std::fmt;
use std::hash::Hash;
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::Arc;

use sim_ir::{Block, BlockStart, Op, Terminator, Translation, TrapId, WaitKind};
use sim_types::image::{FormulaRecord, ImagePage, MappedLayout, RunTimes};
use sim_types::{LayoutOf, StateLayout};

use crate::cache::{Body, Cache, CacheSize, CodeRange, EngineMemory, Key, Length, NewBlock, Span};
use crate::env::{BusCx, EngineFrame, EngineProbe, Env};
use crate::exit::word::{self, Reason};
use crate::exit::{Exit, JitError, RunResult};
use crate::handler::Handler;
use crate::hooks::{CodeHooks, Pinned, Unit};
use crate::hybrid::{self, Background, CompileFn, Job, LoopRegionStats, Upgrade};
use crate::interp::{self, Exec, Kept, Program, Values};
use crate::lower::{Chain, LowerCx, Member, lower_into};
use crate::plan::{self, Plan, PlanCx, Planned, PlannedBlock, plan};
use crate::runtime::{
    CodeHandle, GuestMemory, MapError, MappingId, PageBits, RegionKind, Runtime, TableKey,
};

/// Bytes of the longest guest instruction of the supported instruction sets (Thumb-2, RISC-V): a block whose
/// fall-through instruction is not fully host memory may have been cut by a fetch failure.
const MAX_INSTR_BYTES: u32 = 4;

/// Lockstep (execution.md "Lockstep"): background compilation made repeatable.
///
/// A job is compiled on demand, when its
/// block is dispatched at or after the guest time at which one virtual serial worker would have finished it; the
/// main thread waits for the real worker then. Which dispatch installs a block depends only on the guest program
/// and the latency.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Lockstep {
    /// Guest cycles (the core's, sleep included: [`Engine::set_guest_time`] at a run's start plus the cycles the
    /// run has spent, read at the dispatcher, so chained blocks count too) the virtual worker needs per job.
    pub latency: u32,
}

/// How blocks run (specs/architecture/execution.md "Concepts").
///
/// Every mode gives the same guest behavior; only the
/// tier-dependent counts of the engine's probes ([`EngineProbe`](crate::EngineProbe)) differ. Only meaningful combinations can be written: there is no
/// interpreter-less mode that never compiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Execution {
    /// Every block is interpreted (no generated code).
    Interpret,
    /// Generated code runs the blocks. With `warmup`, blocks are interpreted first and compiled later; without it,
    /// every whole block and every step is compiled before its first execution (no interpreter, no threads).
    Compile {
        /// Interpret first, then compile; `None`: compile before the first execution.
        warmup: Option<Warmup>,
    },
}

/// Interpret first, compile later (execution.md "Concepts").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Warmup {
    /// The execution count (K) at which an interpreted block is queued for compilation.
    pub threshold: NonZeroU32,
    /// Who compiles the queued blocks.
    pub compiler: Compiler,
}

/// Who compiles the blocks that have warmed up (execution.md "Concepts").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Compiler {
    /// The main thread compiles, at the block's next dispatch after the threshold.
    MainThread,
    /// `count` background compile threads.
    Workers {
        /// The number of threads.
        count: NonZeroU16,
        /// The background compilation as a virtual serial worker would do it (tests and the perf gate).
        lockstep: Option<Lockstep>,
    },
}

/// What [`Engine::inspect`] shows of a lowered block (the lowering tests' seam, read-only).
#[doc(hidden)]
pub struct Inspection<'a> {
    /// The Cranelift function, as the engine would compile it.
    pub func: cranelift_codegen::ir::Function,
    /// Whether it calls the int-only slow-path adapters (it must then hold no float or vector value).
    pub int_only: bool,
    /// The ISA it is compiled for.
    pub isa: &'a dyn cranelift_codegen::isa::TargetIsa,
}

impl fmt::Debug for Inspection<'_> {
    /// The function and the adapter choice (the ISA has no `Debug`).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Inspection")
            .field("func", &self.func)
            .field("int_only", &self.int_only)
            .finish_non_exhaustive()
    }
}

/// Engine options: an [`Execution`] mode and the free switches below.
///
/// The fields are private: start from a named
/// default ([`EngineConfig::production`], [`EngineConfig::compile_first`], [`EngineConfig::interpret_only`]) and
/// change options with the `with_*` methods; read them with the getters of the same names.
///
/// ```
/// use std::num::{NonZeroU16, NonZeroU32};
/// use sim_engine::{Compiler, EngineConfig, Execution, Warmup};
///
/// // Background compilation on two threads from the first execution on; the other options are the defaults.
/// let config = EngineConfig::compile_first().with_execution(Execution::Compile {
///     warmup: Some(Warmup {
///         threshold: NonZeroU32::MIN,
///         compiler: Compiler::Workers { count: NonZeroU16::new(2).unwrap(), lockstep: None },
///     }),
/// });
/// assert_ne!(config, EngineConfig::production());
/// assert!(config.chain());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EngineConfig {
    /// How blocks run.
    execution: Execution,
    /// Constant-address specialization (jit-memory.md "Constant addresses"); disabling it must not change behavior.
    specialize: bool,
    /// Maximum guest instructions per block (block cap, bounds IRQ latency).
    max_block_instrs: u16,
    /// Invalidated code (bytes) above which the whole code cache is flushed (execution.md "Freeing code memory").
    garbage_limit: usize,
    /// Block chaining (crates/sim-engine/README.md "Block chaining"): whole blocks at the default entry state enter their
    /// successors directly instead of returning to the dispatcher; disabling it must not change behavior.
    chain: bool,
    /// Loop regions (execution.md "Loop regions"; background compilation only): a region the former forms is compiled
    /// as one function and installed at its entry; on in every named default; off, the former
    /// only counts ([`EngineProbe::Formed`](crate::EngineProbe::Formed)). Disabling it must not change
    /// behavior.
    regions: bool,
}

impl EngineConfig {
    /// Blocks are interpreted; whole blocks are compiled on one background thread from their first execution on,
    /// and their code is installed when the block is dispatched again after it is ready
    /// (specs/architecture/execution.md "Background compilation"). The other options are the defaults.
    #[must_use]
    pub const fn production() -> Self {
        Self::compile_first().with_execution(Execution::Compile {
            warmup: Some(Warmup {
                threshold: NonZeroU32::MIN,
                compiler: Compiler::Workers {
                    count: NonZeroU16::MIN,
                    lockstep: None,
                },
            }),
        })
    }

    /// Every whole block is compiled (Cranelift, `opt_level` none) before its first execution; shortened
    /// variants (exact budget) are interpreted, as in every mode; steps are compiled. The other options are the
    /// defaults.
    #[must_use]
    pub const fn compile_first() -> Self {
        Self {
            execution: Execution::Compile { warmup: None },
            specialize: true,
            max_block_instrs: 32,
            garbage_limit: 1 << 20,
            chain: true,
            regions: true,
        }
    }

    /// Every block is interpreted (no generated code). The other options are the defaults.
    #[must_use]
    pub const fn interpret_only() -> Self {
        Self::compile_first().with_execution(Execution::Interpret)
    }

    /// This configuration with `execution`.
    #[must_use]
    pub const fn with_execution(self, execution: Execution) -> Self {
        Self { execution, ..self }
    }

    /// This configuration with constant-address specialization on or off.
    #[must_use]
    pub const fn with_specialize(self, specialize: bool) -> Self {
        Self { specialize, ..self }
    }

    /// This configuration with blocks of at most `max_block_instrs` guest instructions.
    #[must_use]
    pub const fn with_max_block_instrs(self, max_block_instrs: u16) -> Self {
        Self {
            max_block_instrs,
            ..self
        }
    }

    /// This configuration with a code-cache flush above `garbage_limit` bytes of invalidated code.
    #[must_use]
    pub const fn with_garbage_limit(self, garbage_limit: usize) -> Self {
        Self {
            garbage_limit,
            ..self
        }
    }

    /// This configuration with block chaining on or off.
    #[must_use]
    pub const fn with_chain(self, chain: bool) -> Self {
        Self { chain, ..self }
    }

    /// This configuration with loop regions on or off.
    #[must_use]
    pub const fn with_regions(self, regions: bool) -> Self {
        Self { regions, ..self }
    }

    /// How blocks run.
    #[must_use]
    pub const fn execution(&self) -> Execution {
        self.execution
    }

    /// Whether constant-address specialization is on.
    #[must_use]
    pub const fn specialize(&self) -> bool {
        self.specialize
    }

    /// The block cap in guest instructions.
    #[must_use]
    pub const fn max_block_instrs(&self) -> u16 {
        self.max_block_instrs
    }

    /// The invalidated code (bytes) above which the code cache is flushed.
    #[must_use]
    pub const fn garbage_limit(&self) -> usize {
        self.garbage_limit
    }

    /// Whether block chaining is on.
    #[must_use]
    pub const fn chain(&self) -> bool {
        self.chain
    }

    /// Whether loop regions are on.
    #[must_use]
    pub const fn regions(&self) -> bool {
        self.regions
    }

    /// Whole blocks and steps are compiled before their first execution.
    pub(crate) const fn compiles_first(&self) -> bool {
        matches!(self.execution, Execution::Compile { warmup: None })
    }

    /// The warm-up of background compilation; `None` if the engine compiles nothing later (interpret only, or
    /// compile first).
    pub(crate) const fn warmup(&self) -> Option<Warmup> {
        match self.execution {
            Execution::Compile { warmup } => warmup,
            Execution::Interpret => None,
        }
    }

    /// The background compilation of this configuration, compiling with functions from `factory` and timing its
    /// worker jobs with `clock` (`None`: see [`EngineConfig::warmup`]).
    fn background(
        &self,
        factory: impl FnMut() -> CompileFn,
        clock: Option<fn() -> u64>,
    ) -> Option<Background> {
        self.warmup().map(|warmup| {
            let (workers, latency) = match warmup.compiler {
                Compiler::MainThread => (0, None),
                Compiler::Workers { count, lockstep } => {
                    (count.get(), lockstep.map(|lockstep| lockstep.latency))
                }
            };
            let background = Background::start(warmup.threshold, workers, latency, factory);
            background.set_worker_clock(clock);
            background
        })
    }
}

impl Default for EngineConfig {
    /// [`EngineConfig::compile_first`].
    fn default() -> Self {
        Self::compile_first()
    }
}

/// What happened after one dispatch (the dispatched block and the blocks it chained to). An explicit tag, no
/// niche in `Exit`'s: the dispatch loop then matches the tag with one jump table instead of decoding the niche
/// after a stack round trip (callgrind `dispatch/unchained_flash`: -10 Ir per dispatch, A-tailless-stop e1 check).
#[repr(u8)]
pub(crate) enum Step<F> {
    /// Continue at this PC.
    Continue(u32),
    /// `block`, the block at `pc`, did not run: the budget ends before its last instruction (or is used up).
    Budget { block: u32, pc: u32 },
    /// The run ends.
    Done(Exit<F>, u32),
}

/// One run: the environment and what holds for all its blocks.
struct RunCx<'a, V: Env> {
    env: &'a mut V,
    /// The translation configuration (constant during a run, [`Env::config`]).
    config: V::Config,
    /// Budget at the start of the run.
    initial: i64,
    /// [`Engine::step`]: one block of one instruction.
    single: bool,
    /// The fault of the last `Fault` status of a slow path (the handler stores it, the dispatch takes it only for a
    /// `Fault` exit: no copy of it per dispatch).
    fault: Option<V::Fault>,
    /// The cycles of the instruction the run stopped at, set by the decoder of a `Trap`, `Fault` or
    /// `IndirectBranch` exit ([`RunResult::stop_cycles`]).
    stop_cycles: u64,
}

/// How the dispatcher arrives at the next block.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Arrival {
    /// A block as the front-end forms it (a whole block of a run, a step's instruction); none starts at a
    /// breakpoint: reaching one ends the run before it (debug.md "Breakpoints").
    Block,
    /// A shortened variant of the block with this many instructions: at the end of the budget, after the whole
    /// block did not run (exact budget), or the instruction at a breakpoint the run resumes at
    /// ([`Env::resumed_from_debug`]).
    Prefix(NonZeroU16),
}

/// Where the dispatcher is. Kept apart from [`RunCx`], which escapes into the slow-path callbacks, so that
/// the inlined dispatch loop keeps it in registers (measured on a 128-block ring before chaining: 17.5 ns per
/// block with these fields in `RunCx`, 10.5 ns here). The shortened variant travels in `arrival`, which the
/// dispatcher sets for every block anyway (measured: a separate loop-carried length cost 3 to 4 more host
/// instructions per block in the dispatch benches).
#[derive(Clone, Copy)]
struct Position {
    pc: u32,
    arrival: Arrival,
}

impl<V: Env> RunCx<'_, V> {
    /// The cache key of the block at `start` arrived at as `arrival`.
    const fn key(&self, start: BlockStart<V::Entry>, arrival: Arrival) -> Key<V::Entry> {
        let len = match arrival {
            Arrival::Prefix(n) => Length::prefix(n),
            Arrival::Block if self.single => Length::STEP,
            Arrival::Block => Length::WHOLE,
        };
        Key { start, len }
    }

    /// Whether the block arrived at as `arrival` is a whole block of a run (not a step's instruction, not a
    /// shortened variant). Blocks it chained to are whole blocks too.
    const fn whole(&self, arrival: Arrival) -> bool {
        !self.single && !matches!(arrival, Arrival::Prefix(_))
    }
}

/// The JIT engine for one core: guest memory, code cache and dispatcher. `F` is the environment's fault
/// type, `C` its translation configuration, `E` its entry state (core-machine.md "Translation inputs").
pub struct Engine<F, C, E, S> {
    /// The register type, which holds the layout by its type ([`LayoutOf`]).
    state: std::marker::PhantomData<fn() -> S>,
    rt: Runtime,
    cache: Cache<F, E>,
    /// The translation configuration the cached blocks were translated under; `None` before the first run.
    translation: Option<C>,
    layout: StateLayout,
    config: EngineConfig,
    /// Whether an indirect branch to a PC leaves the JIT ([`Engine::with_exit_targets`]); fixed for the engine's
    /// lifetime by construction (chaining contract).
    exit_targets: fn(u32) -> bool,
    breakpoints: BTreeSet<u32>,
    /// Dispatcher entries since the engine was made: the clock of background compilation (lockstep, install on
    /// demand, loop regions); the runs report theirs ([`EngineProbe::Ran`]).
    dispatches: u64,
    /// The code hooks (profiling.md "Code hooks"), shared with the compile workers.
    hooks: Arc<dyn CodeHooks>,
    /// Translations made so far: the identity of the next one is this plus one ([`Unit::id`]).
    units: u64,
    /// The cell blocks the actions of installed code update, kept as long as the engine.
    pinned: Pinned,
    /// Background compilation (`None` unless blocks are interpreted first and compiled later).
    background: Option<Background>,
    /// The PC inside a block at which the last run stopped at its budget (a shortened variant ran), and so where a
    /// run that starts there begins with a slice-stop suffix (execution.md "Slice-stop suffixes").
    cut: Option<u32>,
    /// The interpreter's value slots.
    vals: Values,
    /// The interpreter's helper arguments (room for 255).
    args: Vec<u64>,
}

impl<F, C, E, S> fmt::Debug for Engine<F, C, E, S> {
    /// The options, the counters and the breakpoints; the memory, the code cache and the dispatcher state are
    /// large and have no `Debug`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Engine")
            .field("config", &self.config)
            .field("dispatches", &self.dispatches)
            .field("breakpoints", &self.breakpoints)
            .finish_non_exhaustive()
    }
}

impl<F: Clone, C: Copy + Eq, E: Copy + Eq + Hash + Default, S> Engine<F, C, E, S> {
    /// A JIT for register blocks with `layout` and the code `hooks`, without exit targets.
    #[must_use]
    pub fn new(layout: LayoutOf<S>, config: EngineConfig, hooks: Arc<dyn CodeHooks>) -> Self {
        Self::with_exit_targets(layout, config, hooks, |_| false)
    }

    /// A JIT for register blocks with `layout` and the code `hooks` (what the sites of its code add, profiling.md "Code
    /// hooks"; the compile workers time their jobs with their clock) whose indirect branches to a PC for which `exit_targets` holds
    /// leave it (e.g. Arm `EXC_RETURN` values), reported as [`Exit::IndirectBranch`]. A function, not an
    /// environment method: the answer for a PC is fixed for the engine's lifetime (chaining contract: blocks at
    /// exit targets are never entered by chaining, decided when they are translated).
    ///
    /// The register type `S` of the engine's runs holds `layout` by its type ([`LayoutOf`]).
    #[must_use]
    pub fn with_exit_targets(
        layout: LayoutOf<S>,
        config: EngineConfig,
        hooks: Arc<dyn CodeHooks>,
        exit_targets: fn(u32) -> bool,
    ) -> Self {
        let rt = Runtime::new();
        let generation = rt.code_generation();
        let background =
            config.background(|| compile_fn(&rt, Arc::clone(&hooks)), hooks.worker_clock());
        Self {
            state: std::marker::PhantomData,
            background,
            rt,
            cache: Cache::new(generation),
            translation: None,
            layout: layout.into(),
            config,
            exit_targets,
            breakpoints: BTreeSet::new(),
            cut: None,
            dispatches: 0,
            hooks,
            units: 0,
            pinned: Pinned::default(),
            vals: Values::new(),
            args: Vec::with_capacity(usize::from(u8::MAX)),
        }
    }

    /// Adds a RAM or flash region (flash PCs get a direct lookup array for blocks at the default entry
    /// state).
    ///
    /// # Errors
    /// [`MapError`]: unaligned or empty, wrapping, or overlapping regions.
    pub fn add_region(&mut self, base: u32, size: u32, kind: RegionKind) -> Result<(), MapError> {
        self.rt.memory_mut().add_region(base, size, kind)?;
        if kind == RegionKind::Rom {
            self.cache.add_direct(base, size);
        }
        Ok(())
    }

    /// Guest memory (instruction fetch, inspection).
    #[must_use]
    pub const fn memory(&self) -> &GuestMemory {
        self.rt.memory()
    }

    /// Writes host-backed guest memory from outside a run (loader, DMA, GDB, flash programming) and
    /// invalidates translated code in the range; `false` if any byte has no host memory. (During a run, slow
    /// paths write through [`BusCx::write_memory`](crate::BusCx::write_memory).)
    pub fn write_memory(&mut self, addr: u32, data: &[u8]) -> bool {
        let mem = self.rt.memory_mut();
        self.cache.blocks_mut().write(mem, addr, data, None).0
    }

    /// The direct memory path's store from outside a run, as [`BusCx::fast_store`](crate::BusCx::fast_store)
    /// during one: `false` (nothing written) where the page test of generated code sends the store to the slow
    /// path.
    pub fn fast_store(&mut self, addr: u32, size: sim_types::Size, value: u32) -> bool {
        self.rt.memory_mut().fast_store(addr, size, value)
    }

    /// Invalidates translated code overlapping `addr .. addr + len`.
    pub fn invalidate(&mut self, addr: u32, len: u32) {
        let mem = self.rt.memory_mut();
        self.cache.blocks_mut().invalidate(mem, addr, len, None);
    }

    /// Restores the bytes of the regions, in insertion order ([`GuestMemory::host_regions`]), from `contents` (as many
    /// bytes of each as both have) and frees all translated code ([`Engine::flush`]): a snapshot's memory.
    pub fn restore_regions<B: AsRef<[u8]>>(&mut self, contents: impl IntoIterator<Item = B>) {
        self.rt.memory_mut().fill_regions(contents);
        self.flush();
    }

    /// Frees all translated code (blocks are retranslated on demand). A flush during a run is reported to the
    /// environment ([`EngineProbe::Flushed`]); one between runs is the caller's to count.
    pub fn flush(&mut self) {
        // The cache follows at the next block lookup (`dispatch` compares the code generation); the runtime
        // clears the entry cells itself.
        self.rt.reset_code();
    }

    /// [`Engine::flush`] during a run on `env`, which learns it.
    #[cold]
    #[inline(never)]
    fn flush_in_run<V: Env>(&mut self, env: &mut V) {
        self.flush();
        env.probe(EngineProbe::Flushed);
    }

    /// Sets or clears a breakpoint at the instruction at `pc`, a translate-time hook (debug.md "Breakpoints"):
    /// blocks end before breakpoints, no block starts at one, and reaching one ends the run before its
    /// instruction ([`Exit::Breakpoint`]; at a used-up budget [`Exit::Budget`] first), unless the run resumes
    /// there ([`Env::resumed_from_debug`]). A change invalidates, through the code-write path, the blocks
    /// covering `pc` and those ending at it (cut before it), so they are formed again for the new set.
    pub fn set_breakpoint(&mut self, pc: u32, on: bool) {
        let changed = if on {
            self.breakpoints.insert(pc)
        } else {
            self.breakpoints.remove(&pc)
        };
        if changed {
            // The halfword before `pc` is the last one of a block that ends at it.
            let from = pc.saturating_sub(2);
            self.invalidate(from, pc - from + 2);
        }
    }

    /// Sets the machine bits of the page holding `addr` in the view of the current table key
    /// (machine-description.md "JIT view"): the accesses of the
    /// page's host memory that go to the environment's bus ([`Env::read`], [`Env::write`]; instruction fetches
    /// are the front-end's, which sees the bits through [`GuestMemory::machine_sees`]). A page that gets
    /// [`PageBits::SlowAccess`] invalidates exactly the blocks of the current key with loads baked to host
    /// addresses on it (including loads crossing in from the previous page) and stays on the flag-checking path
    /// from then on; no cache flush. During a run, slow paths set them through
    /// [`BusCx::set_page_bits`](crate::BusCx::set_page_bits).
    pub fn set_page_bits(&mut self, addr: u32, bits: PageBits) {
        let mem = self.rt.memory_mut();
        self.cache.blocks_mut().set_page_bits(mem, addr, bits, None);
    }

    /// Makes the view of table key `key` the current one (memory-access.md "Places and `within`"): its page table,
    /// its blocks, and the entry cells they chain through. The switch swaps the views by pointer and rewrites no
    /// page-table entry, so a key seen before finds its page bits and its blocks as it left them. A key without a
    /// view gets a fresh one: the page table of the current view with every page of host memory slow
    /// ([`PageBits::SlowAccess`]) until the machine sets its bits, and no block. An engine starts with the view of
    /// [`TableKey::UNSELECTED`]. During a run, slow paths switch through
    /// [`BusCx::switch_table`](crate::BusCx::switch_table), which takes effect when the run ends.
    pub fn switch_table(&mut self, key: TableKey) {
        if let Some(swap) = self.rt.switch_table(key) {
            self.cache.switch(swap);
        }
    }

    /// The view of table key `key` goes (a port of the CPU lost a key the view's tuple of port keys holds): its
    /// blocks are invalidated, its slot is free for the next new key, and a later switch to `key` gets a fresh view.
    /// The view of the current key starts over in place, as a fresh one. During a run, slow paths evict through
    /// [`BusCx::evict_table`](crate::BusCx::evict_table), which takes effect when the run ends.
    pub fn evict_table(&mut self, key: TableKey) {
        let mem = self.rt.memory_mut();
        self.cache.blocks_mut().evict(mem, key);
    }

    /// Maps the register image `image` of a register block laid out as `layout` at the window at guest address
    /// `base` (at build, before code is translated on its pages): an image mapping, add-only like a region, on the
    /// pages of the window's words that have no host memory. Its kinds start clear, so every access to it takes
    /// the call path until [`Engine::set_word_kind`] gives a slot a kind.
    pub fn add_image(
        &mut self,
        base: u32,
        image: Arc<[ImagePage]>,
        layout: MappedLayout,
    ) -> MappingId {
        self.rt.memory_mut().add_image(base, image, layout)
    }

    /// Sets the kind byte of slot `slot` of image mapping `mapping` to `kind` (`sim_types::image::KIND_*`) between
    /// runs ([`BusCx::set_word_kind`] during a slow path); no block is invalidated. A load kind takes only on the
    /// slot a word load reads, the store kind only on the stored word, and `KIND_FORMULA` and `KIND_PLACED` stay
    /// where the byte has them but are never set: [`Engine::set_formula`] sets them with their record, and
    /// `KIND_PLACED` goes with `KIND_FORMULA`.
    ///
    /// # Panics
    /// If `mapping` is no mapping of this engine.
    pub fn set_word_kind(&mut self, mapping: MappingId, slot: u16, kind: u8) {
        self.rt.memory_mut().set_word_kind(mapping, slot, kind);
    }

    /// Sets the word of slot `slot` of image mapping `mapping` to `value` between runs ([`BusCx::set_image_word`]
    /// during a slow path): a view slot gets its register's view before its kind is set. A slot no mapped word
    /// reaches changes nothing.
    ///
    /// # Panics
    /// If `mapping` is no mapping of this engine.
    pub fn set_image_word(&mut self, mapping: MappingId, slot: u16, value: u32) {
        self.rt.memory_mut().set_image_word(mapping, slot, value);
    }

    /// Sets the counter formula record of the register whose view slot is `slot` in image mapping `mapping` to
    /// `record` (`sim_types::image::formula_value`), then its kind byte to `KIND_FORMULA`, in one call, between runs
    /// ([`BusCx::set_formula`] during a slow path). A slot without a record changes nothing.
    ///
    /// # Panics
    /// If `mapping` is no mapping of this engine.
    pub fn set_formula(&mut self, mapping: MappingId, slot: u16, record: &FormulaRecord) {
        self.rt.memory_mut().set_formula(mapping, slot, record);
    }

    /// Sets the run times of the next run (`RunTimes`: the run's first cycle plus its budget, then the processor
    /// clock's cycle times, as `sim_types::image::run_time` reads them), from which generated code and the slow path
    /// compute the instant of a load of a slot with `KIND_FORMULA`; `None` (a step, a run without a run clock)
    /// computes no formula: such a load takes the call path.
    #[inline]
    pub fn set_run_times(&mut self, times: Option<RunTimes>) {
        self.rt.memory_mut().set_run_times(times);
    }

    /// Sets only the per-run words of the run times of the next run, for a run whose processor clock's cycle times
    /// are those the last [`Engine::set_run_times`] wrote, which stay: `Some(n0)`, the run's first cycle plus its
    /// budget, computes formulas; `None` (a step, a run without a run clock) computes none, as `set_run_times(None)`.
    /// After `set_run_times(None)` (or before any run times) it changes nothing: no formula is computed.
    #[inline]
    pub fn set_run_start(&mut self, n0: Option<u64>) {
        self.rt.memory_mut().set_run_start(n0);
    }

    /// Test hook for background compilation: workers (or the main thread) doing what `factory` gives instead of
    /// the engine's own compilation; none if the execution mode compiles nothing in the background.
    #[cfg(test)]
    pub(crate) fn set_compile_fn(&mut self, factory: impl FnMut() -> CompileFn) {
        self.background = self.config.background(factory, self.hooks.worker_clock());
    }

    /// Test hook: the code generation of the runtime (a flush starts a new one).
    #[cfg(test)]
    pub(crate) const fn code_generation(&self) -> u64 {
        self.rt.code_generation()
    }

    /// Test hook for the code identity tests: the CLIF of every function compiled so far, workers included.
    #[cfg(test)]
    pub(crate) fn clif_log(&self) -> std::sync::Arc<std::sync::Mutex<Vec<String>>> {
        self.rt.clif_log()
    }

    /// Test hook for background compilation: whether the compilation of interpreted block `idx` finished and waits for
    /// the block's next dispatch.
    #[cfg(test)]
    pub(crate) fn compile_waits(&self, idx: u32) -> bool {
        self.cache.compile_ready(idx)
    }

    /// Test hook for loop regions: `(pc, pc of its region's header)` of every live block in a region.
    #[cfg(test)]
    pub(crate) fn region_members(&self) -> Vec<(u32, u32)> {
        self.cache.region_members()
    }

    /// Test hook for loop regions: the PCs of the blocks of every live region entry with a region job or code
    /// (the entry first), and whether the region's code is installed.
    #[cfg(test)]
    pub(crate) fn regions(&self) -> Vec<(Vec<u32>, bool)> {
        self.cache.regions()
    }

    /// Test hook for code-write detection: a slow path's store of `data` at `addr` while the whole block at
    /// `running` (default entry state) runs; whether the running block was invalidated.
    #[cfg(test)]
    pub(crate) fn store_while_running(&mut self, running: u32, addr: u32, data: &[u8]) -> bool {
        let start = BlockStart {
            pc: running,
            entry: E::default(),
        };
        let idx = self.cache.lookup(Key {
            start,
            len: Length::WHOLE,
        });
        let mem = self.rt.memory_mut();
        self.cache.blocks_mut().write(mem, addr, data, idx).1
    }

    /// Test hook for background compilation: the engine's own compile function (for a worker that wraps it).
    #[cfg(test)]
    pub(crate) fn own_compile_fn(&self) -> CompileFn {
        compile_fn(&self.rt, Arc::clone(&self.hooks))
    }

    /// Test hook for background compilation: whether block `idx` runs generated code.
    #[cfg(test)]
    pub(crate) fn is_compiled(&self, idx: u32) -> bool {
        self.cache.code(idx).is_some()
    }

    /// What the code cache holds now (a gauge of the current code generation, not a counter).
    #[must_use]
    pub fn cache_size(&self) -> CacheSize {
        self.cache.size()
    }

    /// The host memory the engine holds by use, now (a gauge, like [`Engine::cache_size`]).
    #[must_use]
    pub fn memory_use(&self) -> EngineMemory {
        let mem = self.memory();
        let of = |wanted| {
            mem.regions()
                .filter(|&(_, _, kind)| kind == wanted)
                .map(|(_, size, _)| size as usize)
                .sum()
        };
        EngineMemory {
            guest_ram: of(RegionKind::Ram),
            guest_rom: of(RegionKind::Rom),
            page_tables: mem.page_table_bytes(),
            ..self.cache.memory()
        }
    }

    /// Where the generated code of the live blocks is, for the calibration of the profiler's estimate (the product
    /// never calls it).
    #[doc(hidden)]
    #[must_use]
    pub fn code_ranges(&self) -> Vec<CodeRange> {
        self.cache.code_ranges()
    }

    /// Compile jobs the background compiler has begun (a counter: queued on the pool, released in lockstep, or
    /// compiled on the main thread; 0 without background compilation). The work of the compile worker, which
    /// [`EngineProbe::Translated`] does not show: a job installs or is dropped without a new block.
    #[must_use]
    pub fn compile_jobs(&self) -> u64 {
        self.background.as_ref().map_or(0, Background::started)
    }

    /// Between runs: guest time is `cycles` now, the clock of lockstep (execution.md "Lockstep"). The owner's
    /// count of the core's cycles, sleep included (the machine's CPU position), replaces the engine's own (the
    /// cycles of its runs), so time the core spends outside the engine's runs moves the virtual worker on too.
    /// Without lockstep nothing reads it.
    pub fn set_guest_time(&mut self, cycles: u64) {
        if let Some(background) = &self.background {
            background.set_time(&self.rt, cycles);
        }
    }

    /// Lockstep: the guest time (as [`Engine::set_guest_time`] counts it) from which the virtual compile worker is
    /// idle, when it finishes the last job scheduled on it; 0 before the first job and without lockstep. A job it
    /// has finished is off it, whether or not its block has been dispatched since to install it.
    #[must_use]
    pub fn lockstep_idle_at(&self) -> u64 {
        self.background.as_ref().map_or(0, Background::idle_at)
    }

    /// The host ticks the compile workers spent on their jobs, all workers together, read with the clock of the code
    /// hooks ([`CodeHooks::worker_clock`]); 0 without workers or clock.
    #[must_use]
    pub fn worker_busy(&self) -> u64 {
        self.background.as_ref().map_or(0, Background::busy)
    }

    /// Runs from `pc` on the environment's register block until the budget is used up or an exit occurs.
    /// A translation configuration other than the previous run's flushes the code cache first.
    ///
    /// Exact budget (engine.md): a run that uses up its budget ends at the first instruction boundary at or
    /// after `budget` cycles (the instruction straddling the budget end completes), running a shortened
    /// variant of the block the budget ends in (cached by its length). `RunResult::cycles` is the cycles
    /// consumed; a budget `<= 0` executes nothing and returns [`Exit::Budget`].
    ///
    /// # Errors
    /// A block the JIT cannot compile. (The register type holds the layout by its type, [`LayoutOf`].)
    pub fn run<V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &mut self,
        pc: u32,
        env: &mut V,
        budget: i64,
    ) -> Result<RunResult<F>, JitError> {
        let run = self.start(env, budget, false);
        self.drive(pc, budget, run)
    }

    /// At a run's end: the views slow paths asked to switch and evict, whose exit request ended the run, whatever exit
    /// it reports. Not generic over the environment, so every copy of `drive` has its coverage here.
    #[inline]
    fn run_ended(&mut self) {
        if self.cache.blocks_mut().requested() {
            self.views_requested();
        }
    }

    /// The switch, then the evictions, of views that slow paths asked for ([`BusCx::switch_table`],
    /// [`BusCx::evict_table`]), once their exit request ends the run. A rare path, kept out of the run's end.
    #[cold]
    #[inline(never)]
    fn views_requested(&mut self) {
        if let Some(key) = self.cache.blocks_mut().take_switch() {
            self.switch_table(key);
        }
        // In place, so the list keeps its capacity: a run that evicts allocates nothing once one did.
        let mut i = 0;
        while let Some(key) = self.cache.blocks_mut().evict_request(i) {
            self.evict_table(key);
            i += 1;
        }
        self.cache.blocks_mut().clear_evict_requests();
    }

    /// Executes exactly one instruction from `pc` (a single-instruction block, cached apart from the blocks
    /// of [`Engine::run`], so stepping needs no flush), ignoring the budget.
    ///
    /// # Errors
    /// As [`Engine::run`].
    pub fn step<V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &mut self,
        pc: u32,
        env: &mut V,
    ) -> Result<RunResult<F>, JitError> {
        let run = self.start(env, i64::MAX, true);
        self.drive(pc, i64::MAX, run)
    }

    /// The context of a run; flushes the code cache if the translation configuration changed.
    fn start<'a, V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &mut self,
        env: &'a mut V,
        initial: i64,
        single: bool,
    ) -> RunCx<'a, V> {
        let config = env.config();
        // A change flushes.
        if self
            .translation
            .replace(config)
            .is_some_and(|before| before != config)
        {
            self.flush_in_run(env);
        }
        // Loop regions: the first block of a run has no predecessor.
        if let Some(background) = &self.background {
            background.observer.forget();
        }
        RunCx {
            env,
            config,
            initial,
            single,
            stop_cycles: 0,
            fault: None,
        }
    }

    fn drive<V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &mut self,
        pc: u32,
        budget: i64,
        mut run: RunCx<'_, V>,
    ) -> Result<RunResult<F>, JitError> {
        // Lockstep: the previous run, also a failed one, moves guest time on by the cycles it ran.
        if let Some(background) = &self.background {
            background.begin(&self.rt, budget);
        }
        self.rt.set_budget(budget);
        // A run resuming from Debug state at a breakpoint runs that instruction (debug.md "Breakpoints": no
        // re-hit), as the one-instruction prefix of the block there.
        let arrival = if run.env.resumed_from_debug() && self.breakpoints.contains(&pc) {
            Arrival::Prefix(NonZeroU16::MIN)
        } else {
            Arrival::Block
        };
        let mut at = Position { pc, arrival };
        // Slice-stop suffix (execution.md): the previous run stopped at its budget inside a block and this one
        // starts where it stopped, so its first block is the rest of that block's execution, which counted when
        // the budget cut it ([`hybrid::interpret`]). It does no background work: the run's first dispatch is the
        // next one by number ([`Background::set_suffix`], tested only where an interpreted block has work).
        let cut = self.take_cut(pc, arrival);
        let mut stopped_inside = false;
        let first = self.dispatches;
        let exit = loop {
            let step = match self.dispatch(&mut at, &mut run) {
                Ok(step) => step,
                Err(e) => break Err(e),
            };
            match step {
                Step::Continue(pc) => (at.pc, at.arrival) = (pc, Arrival::Block),
                // Exact budget (engine.md): a whole block the budget ends in before its last instruction did
                // not run (the dispatched block or one it chained to); the shortest prefix whose cost reaches
                // the remaining budget runs instead (cached by length). The next block's budget check ends
                // the run, inside the block.
                Step::Budget { block, pc } if run.whole(at.arrival) && self.rt.budget() > 0 => {
                    let n = self.cache.prefix(block, self.rt.budget().cast_unsigned());
                    (at.pc, at.arrival) = (pc, Arrival::Prefix(n));
                    stopped_inside = true;
                }
                // A run without budget runs nothing: one that starts where the previous one stopped inside a
                // block stops there too.
                Step::Budget { pc, .. } => {
                    at.pc = pc;
                    self.cut =
                        Some(pc).filter(|&pc| stopped_inside || (budget <= 0 && cut == Some(pc)));
                    break Ok(Exit::Budget);
                }
                Step::Done(exit, pc) => {
                    at.pc = pc;
                    break Ok(exit);
                }
            }
            if run.single {
                break Ok(Exit::Stepped);
            }
        };
        self.run_ended();
        // Also a run that fails reports the blocks it dispatched.
        let dispatched = self.dispatches - first;
        run.env.probe(EngineProbe::Ran { dispatched });
        let exit = exit?;
        let cycles = (budget - self.rt.budget()).cast_unsigned();
        Ok(RunResult {
            exit,
            pc: at.pc,
            cycles,
            stop_cycles: run.stop_cycles,
        })
    }

    /// A run starts at `pc`, arrived at as `arrival`: takes the PC at which the previous run stopped inside a block
    /// and tells background compilation whether the run's first dispatch is a slice-stop suffix (it starts there as
    /// a whole block). Not generic over the environment, so the coverage of every `drive` copy is its own.
    fn take_cut(&mut self, pc: u32, arrival: Arrival) -> Option<u32> {
        let cut = self.cut.take();
        if let Some(background) = &self.background {
            let first = self.dispatches + 1;
            background.set_suffix((cut == Some(pc) && arrival == Arrival::Block).then_some(first));
        }
        cut
    }

    /// Finds (or translates) and runs the block at `at.pc` for the environment's entry state. A breakpoint
    /// there, a fetch fault at the block or an exit requested while it was translated (a fetch through the
    /// machine) ends the run before it, unless the budget is used up ([`budget_or`]). Breakpoints cost the
    /// cache hit nothing: no block the dispatcher arrives at as [`Arrival::Block`] starts at one
    /// ([`Engine::translate`]), so reaching one is a cache miss.
    #[inline]
    fn dispatch<V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &mut self,
        at: &mut Position,
        run: &mut RunCx<'_, V>,
    ) -> Result<Step<F>, JitError> {
        if self.cache.garbage() > self.config.garbage_limit() {
            self.flush_in_run(run.env);
        }
        self.sync_generation();
        let start = BlockStart {
            pc: at.pc,
            entry: run.env.entry(),
        };
        let key = run.key(start, at.arrival);
        let idx = match self.cache.lookup(key) {
            Some(idx) => idx,
            None => match self.translate(key, at.arrival, run)? {
                Ok(idx) => idx,
                Err(exit) => {
                    let exit = budget_or(self.rt.budget(), exit);
                    return Ok(Step::Done(exit, at.pc));
                }
            },
        };
        self.execute(idx, run)
    }

    /// Background compilation: installs the compilation of block `idx` that is ready ([`hybrid::install`]): a
    /// worker's finished result, or the one the main thread makes now (no workers). Kept out of the inlined
    /// dispatch loop. A missed loop header is reported to `env` ([`EngineProbe::Formed`]).
    #[cold]
    #[inline(never)]
    fn install_ready<V: Env>(&mut self, idx: u32, env: &mut V) -> Result<(), JitError> {
        let ready = self.background.as_mut().map_or(Ok(None), |background| {
            self.cache.take_compiled(idx, background)
        })?;
        ready.map_or(Ok(()), |(job, result)| {
            // Loop regions: a header whose code comes before its region threshold never forms its region.
            let clock = self.dispatches;
            let missed = (self.background.as_ref())
                .zip(self.cache.upgrade(idx))
                .is_some_and(|(background, upgrade)| upgrade.missed(&background.observer, clock));
            if missed {
                let missed = LoopRegionStats {
                    missed_headers: 1,
                    ..LoopRegionStats::default()
                };
                env.probe(EngineProbe::Formed(&missed));
            }
            let (rt, parts) = (&mut self.rt, &mut self.cache.parts());
            let hooks = (rt, &*self.hooks, &mut self.pinned);
            hybrid::install((&job, result), hooks, parts)
        })
    }

    /// After an interpreted dispatch with cold work ([`hybrid::interpret`]): reports a dead compile worker (no
    /// silent fallback to interpreting), or else forms the region of the block that ran, which reached its region
    /// threshold: the observation's last block (measured: keeping the dispatched index live for this call cost
    /// 3 instructions per dispatch of `dispatch/unchained_flash`). The attempt's counts go to `env`
    /// ([`EngineProbe::Formed`]).
    ///
    /// # Errors
    /// A compile worker died.
    #[cold]
    #[inline(never)]
    fn after_interpret<V: Env>(&mut self, env: &mut V) -> Result<(), JitError> {
        let Self {
            cache,
            config,
            breakpoints,
            background,
            rt,
            ..
        } = self;
        background.as_ref().map_or(Ok(()), |background| {
            if let Some(e) = background.error() {
                return Err(e);
            }
            let trigger = background.observer.last_block();
            let mut attempt = LoopRegionStats::default();
            let region = Self::form_region(cache, &mut attempt, breakpoints, trigger);
            env.probe(EngineProbe::Formed(&attempt));
            if let Some(region) = region.filter(|_| config.regions()) {
                Self::adopt(cache, region, (background, background.now(rt)));
            }
            Ok(())
        })
    }

    /// Loop regions (crate docs "Loop regions"): block `trigger` reached its region threshold with the back-edge
    /// bit, so the former walks the translated blocks from it ([`hybrid::form`]) and counts the attempt into
    /// `attempt`; its owned members join it under its entry, which may differ from the trigger (each
    /// block is an owned member of at most one region). With [`EngineConfig::regions`] the region is compiled
    /// ([`Engine::adopt`]). No region forms while a breakpoint is set (the engine's only debugger state: internal
    /// edges would bypass the cells that breakpoints unlink).
    fn form_region(
        cache: &mut Cache<F, E>,
        attempt: &mut LoopRegionStats,
        breakpoints: &BTreeSet<u32>,
        trigger: u32,
    ) -> Option<hybrid::Region<Arc<hybrid::Unit>>> {
        attempt.attempts += 1;
        if !breakpoints.is_empty() {
            return None;
        }
        // The trigger is an interpreted whole block (it just ran as one), so it has a node.
        let region = (cache.node(trigger)).and_then(|b| hybrid::form(b, cache, attempt));
        if let Some(region) = &region {
            for upgrade in region.members().filter_map(|m| cache.upgrade(m)) {
                upgrade.join(region.entry.idx);
            }
        }
        region
    }

    /// Loop regions (crate docs "Loop regions"): the job of the formed `region` (the blocks' own
    /// compilation inputs, which the walk found, and the edges between them) replaces the entry's job and is
    /// queued on `background` at guest time `clock`; its code is installed at the entry's dispatch as the entry's
    /// code. The other members keep their singles (an entry from outside the region runs one, which chains to the
    /// entry's cell).
    fn adopt(
        cache: &mut Cache<F, E>,
        region: hybrid::Region<Arc<hybrid::Unit>>,
        (background, clock): (&Background, u64),
    ) {
        let blocks = region.blocks().collect();
        let rest = region.rest.into_iter().map(|(b, _)| b.unit).collect();
        let job = Job::region(region.entry.unit, rest, region.edges.into());
        cache.adopt(blocks, Arc::new(job), (background, clock));
    }

    /// After a reset of the code module (flush, failed install) the cache forgets every block.
    #[inline]
    fn sync_generation(&mut self) {
        let generation = self.rt.code_generation();
        if self.cache.generation() != generation {
            self.cache.clear(self.rt.memory_mut(), generation);
            if let Some(background) = &self.background {
                background.clear();
            }
        }
    }

    /// Translates and caches the block of `key`, arrived at as `arrival`, and links it if chained blocks may
    /// enter it; the exit that ends the run before it instead: [`Exit::Breakpoint`] for a block that would
    /// start at a breakpoint (none is translated), a fetch fault, or [`Exit::ExitRequested`] if the translation
    /// requested an exit (a fetch through the machine that changed page bits, `BusCx::set_page_bits`, or called
    /// `BusCx::request_exit`; the block stays cached). A cache miss, kept out of the inlined dispatch loop
    /// (callgrind on the dispatch benches: 133 instead of 151 host instructions per block when inlined).
    #[cold]
    #[inline(never)]
    fn translate<V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &mut self,
        key: Key<E>,
        arrival: Arrival,
        run: &mut RunCx<'_, V>,
    ) -> Result<Result<u32, Exit<F>>, JitError> {
        if arrival == Arrival::Block && self.breakpoints.contains(&key.start.pc) {
            return Ok(Err(Exit::Breakpoint));
        }
        let frame = EngineFrame::Translate { pc: key.start.pc };
        run.env.probe(EngineProbe::Open(frame));
        let r = self.translate_block(key, run);
        run.env.probe(EngineProbe::Close(frame));
        r.map(|r| match r {
            Ok((idx, false)) => Ok(idx),
            Ok((_, true)) => Err(Exit::ExitRequested),
            Err(fault) => Err(Exit::Fault(fault)),
        })
    }

    /// What a plan is made from besides the block.
    fn plan_cx<'a, V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &'a self,
        env: &'a V,
    ) -> PlanCx<'a, V> {
        PlanCx {
            layout: &self.layout,
            mem: self.rt.memory(),
            sticky: self.cache.sticky(),
            env,
            specialize: self.config.specialize(),
            images: self.hooks.plans_image(),
        }
    }

    /// [`Engine::translate`] without its profiling frame and the breakpoint at the block's start: the block's
    /// index and whether the translation requested an exit, or the fetch fault.
    #[inline]
    fn translate_block<V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &mut self,
        key: Key<E>,
        run: &mut RunCx<'_, V>,
    ) -> Result<Result<(u32, bool), F>, JitError> {
        let mut max = match key.len.span() {
            Span::Whole => u32::from(self.config.max_block_instrs()),
            Span::Prefix(n) => n.get(),
            Span::Step => 1,
        };
        // Instruction fetch reaches the machine for pages it must see: guest memory is lent as to a slow
        // path, at the block's start (no block runs).
        let at = (run.initial - self.rt.budget()).cast_unsigned();
        let mem = self.rt.memory_mut();
        let mut cx = BusCx::new(at, mem, self.cache.blocks_mut(), None);
        // Breakpoints are translate-time hooks (debug.md "Breakpoints"): a block ends before the first breakpoint
        // after its start, translated again with the instructions before it as its cap (a prefix,
        // `Env::translate`). Its fall-through chains as a cap cut's does (`chain_targets`): to the breakpoint's
        // cell, which keeps the unlinked stub.
        let t = loop {
            let t = match run.env.translate(&mut cx, key.start, run.config, max) {
                Ok(t) => t,
                Err(f) => return Ok(Err(f)),
            };
            match before_breakpoint(&self.breakpoints, &t.block) {
                Some(n) if n < max => max = n,
                _ => break t,
            }
        };
        let exit = cx.exit_requested();
        let idx = self.build(key, t, &*run.env)?;
        run.env.probe(EngineProbe::Translated);
        Ok(Ok((idx, exit)))
    }

    /// Optimizes and plans the well-formed block `t` of `key` and makes its body for the execution mode; registers
    /// it in the cache under its final index and links it if chained blocks may enter it.
    fn build<V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &mut self,
        key: Key<E>,
        mut t: Translation,
        env: &V,
    ) -> Result<u32, JitError> {
        let pc = key.start.pc;
        // Dead flags and overwritten register writes (crates/sim-ir/README.md "Decisions"), literal loads folded into constants
        // ([`plan::optimize`]); keeps the block well-formed (a block is well-formed by construction, crates/sim-engine/README.md
        // "Trust boundary": the JIT does not re-check it).
        let folded = plan::optimize(&mut t.block, &self.plan_cx(env));
        // Chaining (crates/sim-engine/README.md "Block chaining"): whole blocks at the default entry state chain to their
        // successors if they leave it (`chain_targets`) and are entered by chaining, unless at an odd PC or an exit target (never entered
        // without the dispatcher). None starts at a breakpoint: its PC's cell stays unlinked, so a chained
        // block reaching it returns to the dispatcher.
        let whole = key.len == Length::WHOLE;
        let chains = self.config.chain() && whole && key.start.entry == E::default();
        let linkable = chains && pc & 1 == 0 && !(self.exit_targets)(pc);
        let len = t.len;
        let indirect = matches!(t.block.exit(), Terminator::Indirect(_));
        let targets = chains.then(|| self.chain_targets(&t)).flatten();
        let planned = plan(t.block, &self.plan_cx(env));
        // One error path for validation and Cranelift errors (the latter cannot be provoked from valid IR).
        let (faults, ends, baked, (body, kept, size)) = planned.and_then(
            |Planned {
                 mut plan,
                 faults,
                 block,
             }| {
                plan.bake(&folded.pages());
                self.units += 1;
                plan.unit = Unit {
                    id: self.units,
                    start: pc,
                };
                let (ends, baked) = (plan.ends(), plan.baked.clone());
                let step = key.len == Length::STEP;
                let shape = Shape {
                    whole,
                    step,
                    targets,
                };
                let body = self.body(block, plan, shape);
                body.map(|body| (faults, ends, baked, body))
            },
        )?;
        let block = NewBlock {
            body,
            kept,
            len,
            size,
            faults,
            ends,
            linkable,
            baked,
            reads: folded.reads.into(),
            indirect,
        };
        let idx = self.cache.insert(self.rt.memory_mut(), key, block);
        if let Some(code) = self.cache.code(idx)
            && linkable
        {
            self.rt.link(pc, code);
        }
        Ok(idx)
    }

    /// The body of the planned `block` for the execution mode, as the next block of the cache, the program it keeps
    /// ([`NewBlock::kept`]) and its size in host bytes.
    fn body(&mut self, block: PlannedBlock, plan: Plan, shape: Shape) -> Result<Made, JitError> {
        let index = self.cache.next_index();
        let interpreted = |upgrade: Option<Box<Upgrade>>, program: Program| {
            let size = program.size();
            (Body::Interpreted(Box::new(program), upgrade), None, size)
        };
        if self.config.compiles_first() && (shape.whole || shape.step) {
            let chain = shape
                .targets
                .map(|targets| chain_cells(&mut self.rt, targets));
            let compiled = self.compile(&block, &plan, chain, index);
            return compiled.map(|(code, size, kept)| (Body::Compiled(code), kept, size));
        }
        // Only whole blocks are compiled (engine.md "Exact budget"):
        // a shortened variant is reused rarely, and compiling it costs ~1000 times its interpreter
        // program. Steps (debugging, the differential tests of the lowering) stay compiled.
        let program = Program::new(&block, &plan, index, &*self.hooks);
        let upgrade = (self.background.is_some() && shape.whole).then(|| {
            let chain = shape
                .targets
                .map(|targets| chain_cells(&mut self.rt, targets));
            let job = Job::new(index, block, plan, chain);
            Box::new(Upgrade::new(Arc::new(job)))
        });
        Ok(interpreted(upgrade, program))
    }

    /// The constant exit targets of the whole block of `t` that it chains to ([`chain_cells`] creates their entry
    /// cells; an odd one has none, so the block does not chain to it), if it chains. A block that ends inside a
    /// construct that spans instructions (Thumb: an IT block, cut there by the cap, before a breakpoint or by a
    /// fetch failure) leaves an entry state other than the default ([`Translation::leaves_default`]): none of its
    /// exits chains, they return to the dispatcher, which asks the entry state. A block cut by a fetch failure (a
    /// jump to the next instruction, which is not fully fetchable host memory; orchestrator decision 2026-10-21)
    /// does not chain its fall-through either. Every other cut chains like any jump: a cap cut to the next block,
    /// a breakpoint cut to the breakpoint's cell, which keeps the unlinked stub.
    fn chain_targets(&self, t: &Translation) -> Option<Targets> {
        let block = &t.block;
        let end = block.entry_pc().wrapping_add(t.len);
        let unfetchable = !self.rt.memory().is_host_backed(end, MAX_INSTR_BYTES, false);
        let cut = block.exit() == Terminator::Jump(end) && unfetchable;
        let targets = match block.exit() {
            Terminator::Jump(_) if cut => [None, None],
            Terminator::Jump(t) => [Some(t), None],
            Terminator::Branch {
                taken, not_taken, ..
            } => [Some(taken), Some(not_taken)],
            Terminator::Indirect(_) | Terminator::Trap(_) | Terminator::Wait(_) => [None, None],
        };
        t.leaves_default.then_some(targets)
    }

    /// Lowers block `block` with its `plan` as the block with identity `index` and installs it; its code
    /// handle, its size and what it keeps for its `Resume` exits (tail-less Stop: a block with one keeps its
    /// interpreter program, built now, and the exits for the rest of the instruction).
    fn compile(
        &mut self,
        block: &PlannedBlock,
        plan: &Plan,
        chain: Option<Chain>,
        index: u32,
    ) -> Result<(CodeHandle, usize, Option<Box<Kept>>), JitError> {
        let hooks = &*self.hooks;
        let cx = Self::lower_cx((&self.rt, hooks), plan, chain, index);
        let member = Member { block, cx: &cx };
        let ((resumes, _, pinned), compiled) = self
            .rt
            .compile_with(|func, fctx| lower_into(func, fctx, member, &[], &[]));
        self.pinned.merge(pinned);
        let installed = compiled
            .and_then(|code| {
                // The hooks learn the hot code of the translation.
                let hot = u32::try_from(code.hot_instructions()).unwrap_or(u32::MAX);
                hooks.installed(plan.unit, hot, plan.costs.iter().sum());
                self.rt.install_compiled(code)
            })
            .map_err(JitError::from);
        installed.map(|(code, size)| {
            let program = || Box::new(Program::new(block, plan, index, hooks));
            (code, size, Kept::of(resumes, program))
        })
    }

    /// The inspection seam of the lowering tests (crates/sim-engine/README.md "Trust boundary"; the product never calls it):
    /// the Cranelift function the engine lowers the well-formed block of `t` to as a whole block at the default
    /// entry state (planned against the current memory map and `env`'s constant resolution, its constant exits
    /// chained if chaining is on), whether it calls the int-only slow-path adapters, and the ISA it is compiled
    /// for. Nothing is installed or run (chaining creates the targets' entry cells, as a translation does). The
    /// tests run Cranelift's verifier on it and check its fast accesses and its adapter choice.
    ///
    /// # Errors
    /// A block the planner rejects (as [`Engine::run`] would report it).
    #[doc(hidden)]
    pub fn inspect<V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &mut self,
        t: &Translation,
        env: &V,
    ) -> Result<Inspection<'_>, JitError> {
        let Planned {
            plan: planned,
            block,
            ..
        } = plan(t.block.clone(), &self.plan_cx(env))?;
        let targets = self.config.chain().then(|| self.chain_targets(t)).flatten();
        let chain = targets.map(|targets| chain_cells(&mut self.rt, targets));
        let index = self.cache.next_index();
        let cx = Self::lower_cx((&self.rt, &*self.hooks), &planned, chain, index);
        let (func, int_only) = crate::lower::inspect(&block, &cx);
        Ok(Inspection {
            func,
            int_only,
            isa: self.rt.isa(),
        })
    }

    /// The main thread's lowering inputs of the block with identity `index`, its `plan` and its `chain` cells.
    fn lower_cx<'a>(
        (rt, hooks): (&Runtime, &'a dyn CodeHooks),
        plan: &'a Plan,
        chain: Option<Chain>,
        index: u32,
    ) -> LowerCx<'a> {
        LowerCx {
            plan,
            signature: rt.signature(),
            ptr: rt.isa().pointer_type(),
            frontend: rt.isa().frontend_config(),
            index,
            chain,
            hooks,
        }
    }

    /// Runs block `idx` on the environment's register block (and the blocks it chains to) and interprets the
    /// exit word of the last one.
    fn execute<V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &mut self,
        idx: u32,
        run: &mut RunCx<'_, V>,
    ) -> Result<Step<F>, JitError> {
        self.dispatches += 1;
        // Background compilation, install on demand: an interpreted block whose compilation finished (or, without
        // workers, is due; in lockstep, whose virtual worker finished it by this dispatch's guest time) gets its
        // code before it runs (with no other block running); it then runs as compiled. A compiled block pays
        // nothing.
        let (w, cold, exit_requested) = loop {
            let (body, blocks) = self.cache.body(idx);
            let mut h = Handler {
                env: &mut *run.env,
                blocks,
                clock: self.dispatches,
                initial: run.initial,
                fault: &mut run.fault,
                exit_requested: false,
            };
            let (w, cold) = match body {
                Body::Compiled(code) => (self.rt.enter(*code, &mut h), false),
                // Profiling frames (`Env::probe`): their arguments have no side effects, so they compile away for
                // an environment whose probe is empty. A slice-stop suffix installs nothing (execution.md).
                Body::Interpreted(_, Some(upgrade))
                    if (self.background.as_ref())
                        .is_some_and(|b| upgrade.due(b.now(&self.rt)) && !b.is_suffix(h.clock)) =>
                {
                    let frame = EngineFrame::Install {
                        pc: self.cache.pc(idx),
                    };
                    run.env.probe(EngineProbe::Open(frame));
                    let installed = self.install_ready(idx, &mut *run.env);
                    run.env.probe(EngineProbe::Close(frame));
                    installed?;
                    continue;
                }
                Body::Interpreted(program, upgrade) => {
                    let frame = EngineFrame::Interpret {
                        pc: h.blocks.pc(idx),
                    };
                    h.env.probe(EngineProbe::Open(frame));
                    let x = Exec {
                        rt: &mut self.rt,
                        h: &mut h,
                        vals: &mut self.vals,
                        args: &mut self.args,
                    };
                    let r = hybrid::interpret(
                        (&**program, upgrade.as_deref()),
                        self.background.as_ref(),
                        x,
                    );
                    h.env.probe(EngineProbe::Close(frame));
                    r
                }
            };
            break (w, cold, h.exit_requested);
        };
        // Background compilation: a dead compile worker is reported, a due loop region formed.
        if cold {
            self.after_interpret(&mut *run.env)?;
        }
        self.decode(w, exit_requested, run)
    }

    /// Tail-less Stop: a slow path of block `block` (its identity) asked to stop and the block returned `Resume`
    /// with the index of its exit `exit`; the values the rest of the instruction uses that the interpreter cannot
    /// re-read are in the runtime's spill area. Runs that rest in the block's program and decodes its exit word
    /// (never `Resume`). Of the slow paths' results of the dispatch so far only `exit_requested` carries over:
    /// a slow path that faults ends its block with `Fault`, so a dispatch that returns `Resume` has no fault
    /// (and the dispatch loop does not load it for this path). A block whose code has a `Resume` exit keeps its
    /// program and exits (`body`, `hybrid::install`); a `Resume` word of another block, or of an exit it does not
    /// keep, is [`JitError::UnknownResume`] (a JIT bug, as an unknown reason is).
    #[cold]
    #[inline(never)]
    fn resume<V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &mut self,
        (block, exit): (u32, u64),
        exit_requested: bool,
        run: &mut RunCx<'_, V>,
    ) -> Result<Step<F>, JitError> {
        let (kept, blocks) = self.cache.kept(block);
        // The lookup's error passes through without a branch here (`map_or_else(Err, ..)`, as in `decode`): the
        // lookup and its error are in the non-generic `kept_exit`.
        let resumed = kept_exit(kept, block, exit).map(|(program, exit)| {
            let mut h = Handler {
                env: &mut *run.env,
                blocks,
                clock: self.dispatches,
                initial: run.initial,
                fault: &mut run.fault,
                exit_requested,
            };
            let x = Exec {
                rt: &mut self.rt,
                h: &mut h,
                vals: &mut self.vals,
                args: &mut self.args,
            };
            let w = interp::resume(program, exit, x);
            (w, h.exit_requested)
        });
        resumed.map_or_else(Err, |(w, exit_requested)| {
            self.decode(w, exit_requested, run)
        })
    }

    /// Test hook: decodes exit word `w` of a block run on `env` whose slow paths reported nothing.
    #[cfg(test)]
    pub(crate) fn decode_word<V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &mut self,
        w: u64,
        env: &mut V,
    ) -> Result<Step<F>, JitError> {
        let mut run = self.start(env, 0, false);
        self.decode(w, false, &mut run)
    }

    /// Interprets exit word `w` of the block that returned (the dispatched one, or the last one chained to).
    /// A `Resume` word runs the rest of its instruction first ([`Engine::resume`]) and decodes the interpreter's
    /// word.
    #[expect(clippy::cast_possible_truncation, reason = "16-bit exit payloads")]
    #[expect(
        clippy::inline_always,
        reason = "two call sites (the dispatch loop, the cold `resume`); callgrind `dispatch/unchained_flash`: \
                  +20 Ir per dispatch where LLVM keeps it out of line"
    )]
    #[inline(always)]
    fn decode<V: Env<Fault = F, Config = C, Entry = E, State = S>>(
        &mut self,
        w: u64,
        exit_requested: bool,
        run: &mut RunCx<'_, V>,
    ) -> Result<Step<F>, JitError> {
        // `pc` is the block's identity for `Budget`, `ConstFault` and `Resume` (exit word layout).
        let (code, pc, payload) = word::unpack(w);
        let reason = match Reason::of(code, pc) {
            Ok(reason) => reason,
            // Tail-less Stop: met in the branch of the codes that are no reason, so the dispatch loop pays
            // nothing for it. Any other code is unknown (a JIT bug) and stays the error.
            Err(e) => {
                return word::only_resume(code, e)
                    .map_or_else(Err, |()| self.resume((pc, payload), exit_requested, run));
            }
        };
        let exit = match reason {
            Reason::Jump | Reason::Stop => return Ok(next(pc, exit_requested)),
            Reason::Indirect if !(self.exit_targets)(pc) => {
                return Ok(next(pc, exit_requested));
            }
            Reason::Indirect => {
                run.stop_cycles = word::split_stop(payload).1;
                Exit::IndirectBranch
            }
            Reason::Trap => {
                let (id, cost) = word::split_stop(payload);
                run.stop_cycles = cost;
                Exit::Trap(TrapId(id as u16))
            }
            Reason::Wait => Exit::Wait(WaitKind(payload as u16)),
            Reason::Budget => {
                let block = pc;
                let pc = self.cache.block(block).pc;
                return Ok(Step::Budget { block, pc });
            }
            Reason::Fault => {
                run.stop_cycles = word::split_stop(payload).1;
                Exit::Fault(fault(run.fault.take()))
            }
            Reason::ConstFault => {
                let (index, cost) = word::split_stop(payload);
                run.stop_cycles = cost;
                let (pc, f) = self.cache.fault(pc, index as usize);
                return Ok(Step::Done(Exit::Fault(f.clone()), *pc));
            }
        };
        Ok(Step::Done(exit, pc))
    }
}

/// The exit before a block (a breakpoint, a fetch fault): `exit`, or `Budget` if the `budget` left is used up
/// (the run ends at that instruction boundary; the next run meets `exit`). The block's own budget check covers
/// every other block. A rare path, kept out of the inlined dispatch loop: deciding there changed the loop's
/// register allocation (callgrind on the dispatch benches: 121 instead of 114 host instructions per block in
/// `drive`; 115 with this call).
#[cold]
#[inline(never)]
fn budget_or<F>(budget: i64, exit: Exit<F>) -> Exit<F> {
    if budget > 0 { exit } else { Exit::Budget }
}

/// How many instructions `block` has before its first instruction at one of the `breakpoints` after its start,
/// if one is (a breakpoint inside an instruction is not reached: an FPB match on a 32-bit instruction's second
/// halfword is CONSTRAINED UNPREDICTABLE, crates/sim-cortex-m/spec/ref/debug.md §4).
fn before_breakpoint(breakpoints: &BTreeSet<u32>, block: &Block) -> Option<u32> {
    if breakpoints.is_empty() {
        return None;
    }
    let n = block
        .ops()
        .iter()
        .filter_map(|op| match op {
            Op::InstrStart { pc, .. } => Some(*pc),
            _ => None,
        })
        .skip(1)
        .position(|pc| breakpoints.contains(&pc))?;
    u32::try_from(n + 1).ok()
}

/// Continue at `pc`, unless a slow path requested an exit.
const fn next<F>(pc: u32, exit_requested: bool) -> Step<F> {
    if exit_requested {
        Step::Done(Exit::ExitRequested, pc)
    } else {
        Step::Continue(pc)
    }
}

fn fault<F>(f: Option<F>) -> F {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: jit-fault-stored generated code reports FAULT only after the handler \
                  stored a fault"
    )]
    let fault = f.expect("fault exit without a fault");
    fault
}

/// The program and the `Resume` exit `exit` that block `block` keeps (`kept`), else [`JitError::UnknownResume`].
/// Not generic, so one copy serves every engine: the lookup and its error are the same for all of them.
#[expect(clippy::cast_possible_truncation, reason = "24-bit exit payload")]
fn kept_exit(
    kept: Option<&Kept>,
    block: u32,
    exit: u64,
) -> Result<(&Program, &interp::Resume), JitError> {
    kept.and_then(|k| k.exits.get(exit as usize).map(|e| (&*k.program, e)))
        .ok_or(JitError::UnknownResume { block, exit })
}

/// What [`Engine::body`] makes of a block: its body, what it keeps for its `Resume` exits and its
/// size in host bytes.
type Made = (Body, Option<Box<Kept>>, usize);

/// How a block was cut: whether it is a whole block, and the exit targets it chains to (if it chains).
#[derive(Clone, Copy)]
struct Shape {
    whole: bool,
    /// A step's single instruction.
    step: bool,
    targets: Option<Targets>,
}

/// The constant exit targets a block chains to: the taken and not-taken targets of a branch, or the one of a
/// jump.
type Targets = [Option<u32>; 2];

/// The chaining inputs of a block whose constant exit `targets` are chained to: the entry table and the entry
/// cells of the targets (created now, so their addresses are constants of the code). An odd target has no cell
/// (instructions are halfword aligned), so the block does not chain to it.
pub(crate) fn chain_cells(rt: &mut Runtime, targets: Targets) -> Chain {
    let cells = targets
        .into_iter()
        .flatten()
        .filter_map(|t| Some((t, rt.entry_cell(t)?)))
        .collect();
    Chain {
        table: rt.entry_table(),
        unlinked: rt.unlinked_slot(),
        cells,
    }
}

/// The compile worker's job for the engine of runtime `rt`: lowering (the planned blocks of the jobs, with the lowering options
/// of `config`) and compiling with a compiler of the runtime's ISA; position-independent code, installed by the
/// main thread. A loop region's blocks are lowered into one function (`lower_region`), each with its own inputs.
fn compile_fn(rt: &Runtime, hooks: Arc<dyn CodeHooks>) -> CompileFn {
    let mut compiler = rt.compiler();
    let signature = rt.signature();
    let ptr = rt.isa().pointer_type();
    let frontend = rt.isa().frontend_config();
    Box::new(move |job: &Job| {
        let entry = LowerCx {
            plan: &job.unit.plan,
            signature: signature.clone(),
            ptr,
            frontend,
            index: job.unit.index,
            chain: job.unit.chain.clone(),
            hooks: &*hooks,
        };
        let cxs: Vec<_> = (job.rest.iter())
            .map(|unit| LowerCx {
                plan: &unit.plan,
                signature: signature.clone(),
                index: unit.index,
                chain: unit.chain.clone(),
                ..entry
            })
            .collect();
        let rest: Vec<_> = (job.rest.iter().zip(&cxs))
            .map(|(unit, cx)| Member {
                block: &unit.block,
                cx,
            })
            .collect();
        let member = Member {
            block: &job.unit.block,
            cx: &entry,
        };
        let ((resumes, rest, pinned), code) =
            compiler.compile_with(|func, fctx| lower_into(func, fctx, member, &rest, &job.edges));
        code.map(|code| hybrid::Built {
            code,
            resumes,
            rest,
            pinned,
        })
    })
}

#[cfg(test)]
mod counting_tests;
#[cfg(test)]
mod profiling_tests;

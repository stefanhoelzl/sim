//! The JIT's port to the machine: the register block, the translation configuration and entry state, the
//! front-end, bus slow paths, helpers and translation-time address resolution (specs/architecture/jit-memory.md "Constant addresses", "Code-write detection",
//! core-machine.md "The run loop", "Translation inputs").
#![forbid(unsafe_code)]

use std::fmt;
use std::hash::Hash;

use sim_ir::{BlockStart, HelperId, Translation};
use sim_types::image::FormulaRecord;
use sim_types::{AccessKind, Addr, Size};

use crate::cache::Blocks;
use crate::hooks::SlowCall;
use crate::hybrid::LoopRegionStats;
use crate::runtime::{GuestMemory, MappingId, MemoryMut, PageBits, TableKey};

/// One guest memory access that left the fast path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    /// Guest address.
    pub addr: Addr,
    /// Access size.
    pub size: Size,
    /// Access kind.
    pub kind: AccessKind,
    /// Made with unprivileged rights whatever the core's privilege (`sim_ir::Op::Load`).
    pub unprivileged: bool,
}

/// Context of a slow-path call or of a translation: the exact time of the access (of the block start), the
/// exit request, and guest memory lent to the call (engine.md "Details and edge cases").
pub struct BusCx<'a> {
    at: u64,
    exit: bool,
    mem: MemoryMut<'a>,
    blocks: &'a mut Blocks,
    /// The block that runs (`None` during a translation).
    running: Option<u32>,
}

impl fmt::Debug for BusCx<'_> {
    /// The lent guest memory and block registry are large and have no `Debug`; the time, the exit request and the
    /// running block show.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BusCx")
            .field("at", &self.at)
            .field("exit", &self.exit)
            .field("running", &self.running)
            .finish_non_exhaustive()
    }
}

impl<'a> BusCx<'a> {
    /// A context at `at` cycles without an exit request, lending `mem` during a call from block `running`
    /// (`None`: a translation).
    pub(crate) const fn new(
        at: u64,
        mem: MemoryMut<'a>,
        blocks: &'a mut Blocks,
        running: Option<u32>,
    ) -> Self {
        Self {
            at,
            exit: false,
            mem,
            blocks,
            running,
        }
    }

    /// Cycles from the start of the current [`Engine::run`](crate::Engine::run) to the start of the accessing
    /// instruction (block start + offset, specs/architecture/time-model.md); of the block for a translation.
    #[must_use]
    pub const fn at(&self) -> u64 {
        self.at
    }

    /// Ends the block after the current instruction and returns
    /// [`Exit::ExitRequested`](crate::Exit::ExitRequested) from the run (engine.md "Exits and the block
    /// end"); requested during a translation (a fetch through the machine), the run ends before the block.
    pub const fn request_exit(&mut self) {
        self.exit = true;
    }

    /// Whether an exit was requested.
    #[must_use]
    pub const fn exit_requested(&self) -> bool {
        self.exit
    }

    /// Guest RAM and flash (reads by bus masters, e.g. DMA, during the call).
    #[must_use]
    pub fn memory(&self) -> &GuestMemory {
        &self.mem
    }

    /// Writes host-backed guest memory during the call (bus masters, e.g. DMA) and invalidates translated
    /// code in the range; `false` (and nothing written) if any byte has no host memory. If the running block
    /// is invalidated, an exit is requested: the block ends after the current instruction, which completes
    /// with the old code (like an instruction prefetch).
    pub fn write_memory(&mut self, addr: u32, data: &[u8]) -> bool {
        let (ok, hit) = self
            .blocks
            .write(self.mem.reborrow(), addr, data, self.running);
        self.exit |= hit;
        ok
    }

    /// The direct memory path's store during the call (machine-description.md "Access path"): the low
    /// `size` bytes of `value` at `addr` if the page test of generated code lets a store through
    /// ([`GuestMemory::fast_load`] for loads); `false` (nothing written) otherwise, a page with translated code
    /// included, so such a write takes [`BusCx::write_memory`] and its code-write detection.
    pub fn fast_store(&mut self, addr: u32, size: Size, value: u32) -> bool {
        self.mem.fast_store(addr, size, value)
    }

    /// Sets the machine bits of the page holding `addr` during the call, as
    /// [`Engine::set_page_bits`](crate::Engine::set_page_bits) does between runs (blocks with loads baked on a page
    /// that gets [`PageBits::SlowAccess`] are invalidated), and requests an exit: a change of what the machine
    /// must see ends the running block (machine-description.md "Deferred writers", "Taps"), so none of its later accesses uses
    /// the old bits.
    pub fn set_page_bits(&mut self, addr: u32, bits: PageBits) {
        self.blocks
            .set_page_bits(self.mem.reborrow(), addr, bits, self.running);
        self.exit = true;
    }

    /// Evicts the view of table key `key` as [`Engine::evict_table`](crate::Engine::evict_table) does, when the run
    /// ends, after the switch the run asked for ([`BusCx::switch_table`]), and requests an exit: the running block
    /// ends after the current instruction, which completes under its view. A view the run switches away from is no
    /// longer current when it goes, so its slot is free for the next new key.
    pub fn evict_table(&mut self, key: TableKey) {
        self.blocks.request_evict(key);
        self.exit = true;
    }

    /// Switches to the view of table key `key` as [`Engine::switch_table`](crate::Engine::switch_table) does, when
    /// the run ends, before the evictions the run asked for, and requests an exit: the running block ends after the
    /// current instruction, which completes under the old view, and the run ends, so the next one runs under the new
    /// view. A later request of the same run replaces an earlier one.
    pub fn switch_table(&mut self, key: TableKey) {
        self.blocks.request_switch(key);
        self.exit = true;
    }

    /// Sets the kind byte of slot `slot` of image mapping `mapping` to `kind` (`sim_types::image::KIND_*`) during
    /// the call, as [`Engine::set_word_kind`](crate::Engine::set_word_kind) does between runs (which kinds take,
    /// and that it never sets `KIND_FORMULA`): generated code tests the byte at each access, so the next access,
    /// also in the running block, takes the new kind, and no block ends.
    ///
    /// # Panics
    /// If `mapping` is no mapping of this engine.
    pub fn set_word_kind(&mut self, mapping: MappingId, slot: u16, kind: u8) {
        self.mem.set_word_kind(mapping, slot, kind);
    }

    /// Sets the word of slot `slot` of image mapping `mapping` to `value` during the call, as
    /// [`Engine::set_image_word`](crate::Engine::set_image_word) does between runs.
    ///
    /// # Panics
    /// If `mapping` is no mapping of this engine.
    pub fn set_image_word(&mut self, mapping: MappingId, slot: u16, value: u32) {
        self.mem.set_image_word(mapping, slot, value);
    }

    /// Sets the counter formula record of the register whose view slot is `slot` in image mapping `mapping` to
    /// `record` (`sim_types::image::formula_value`), then its kind byte to `KIND_FORMULA`, during the call, as
    /// [`Engine::set_formula`](crate::Engine::set_formula) does between runs.
    ///
    /// # Panics
    /// If `mapping` is no mapping of this engine.
    pub fn set_formula(&mut self, mapping: MappingId, slot: u16, record: &FormulaRecord) {
        self.mem.set_formula(mapping, slot, record);
    }
}

/// What served an access from a register image ([`EngineProbe::ImageServed`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ImageKind {
    /// A load of a register's stored word.
    Load,
    /// A load of a register's view slot (the green value of its read method).
    View,
    /// A load of a counter register, computed from its formula.
    Formula,
    /// A store into a register's stored word.
    Store,
}

/// How a load/store at a constant address is compiled (decided at translation time, jit-memory.md "Constant addresses").
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConstTarget<F> {
    /// No specialization: the generic page-table path.
    Bus,
    /// RAM or flash: the JIT bakes the host address of the guest page (when the page has host memory).
    Memory,
    /// A peripheral register: a direct slow-path call (no page-table lookup). Later, per register access
    /// model (register-dsl.md): plain registers as direct loads/stores of the register word, cached views
    /// as an inline cache check, `Linear` computed inline from the time, hooked registers as a direct
    /// handler call with a constant offset.
    Mmio,
    /// Nothing is mapped: the access faults with this fault, without a bus call.
    Unmapped(F),
}

/// A frame of the engine's work that a profiling environment times ([`Env::probe`], profiling.md "Choosing the instantiation").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineFrame {
    /// The interpreter runs the block that starts at `pc`.
    Interpret {
        /// The block's first instruction.
        pc: u32,
    },
    /// The block that starts at `pc` is translated: decoded, planned and made for the execution mode (compiled first or
    /// an interpreter program).
    Translate {
        /// The block's first instruction.
        pc: u32,
    },
    /// The finished compilation of the block that starts at `pc` is installed; without workers the main thread
    /// compiles it here (background compilation).
    Install {
        /// The block's first instruction.
        pc: u32,
    },
}

/// What the engine reports to its environment ([`Env::probe`], profiling.md "Choosing the instantiation"): frames that
/// open and close nested, and the events the run counters count.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineProbe<'a> {
    /// The frame starts.
    Open(EngineFrame),
    /// The frame ends (the last one opened).
    Close(EngineFrame),
    /// A slow path call follows (profiling.md "Roots"): sent before every slow load, store and helper call, outside of
    /// any frame the engine opened. The instruction's PC is where the code hooks put it (their `SlowCall` site).
    At {
        /// Which slow path.
        call: SlowCall,
    },
    /// The slow path served the access itself, in host memory: no call to the machine follows (profiling.md "MMIO and slow-path
    /// reasons"). It is slow because it crosses a page into one that needs the slow path or into another region
    /// (`code` false), or because a store hits a page holding translated code (`code` true). Sent after
    /// [`EngineProbe::At`].
    Served {
        /// A store (else a load).
        store: bool,
        /// A store into a page holding translated code.
        code: bool,
    },
    /// The slow path served a word access from a register image, without a call to the machine and without an
    /// [`EngineProbe::At`] (profiling.md "MMIO and slow-path reasons"). Generated code that serves an access
    /// from the image inline sends none.
    ImageServed {
        /// The image mapping.
        mapping: MappingId,
        /// The mapping's slot.
        slot: u16,
        /// What served it.
        kind: ImageKind,
    },
    /// A block was translated (to generated code or to an interpreter program); a translation that ends in a fetch
    /// fault is none.
    Translated,
    /// The whole code cache was freed during a run (the translation configuration changed, or the invalidated code
    /// exceeded the garbage limit).
    Flushed,
    /// A run ([`Engine::run`](crate::Engine::run) or [`Engine::step`](crate::Engine::step)) ended, also with an error:
    /// the blocks the dispatcher entered during it (the blocks entered by chaining are the code hooks' `Chained`
    /// site).
    Ran {
        /// Dispatcher entries of the run.
        dispatched: u64,
    },
    /// The loop-region former made one attempt (or a header missed its region): what it counted.
    Formed(&'a LoopRegionStats),
}

/// Everything the JIT needs from the machine and the ISA front-end. The environment owns or borrows the
/// whole system, including the core and its register block.
///
/// Slow-path methods run while generated code is suspended; they must not panic (a panic cannot unwind
/// through generated code and aborts the process).
pub trait Env {
    /// A guest fault (bus fault, fetch fault, helper-raised exception); reported by [`Exit::Fault`].
    ///
    /// [`Exit::Fault`]: crate::Exit::Fault
    type Fault: Clone;

    /// The core's JIT-visible register block (`CoreModel::Registers`), laid out as the JIT's `StateLayout`
    /// says.
    type State: bytemuck::Pod;

    /// The rarely changing state translation depends on (`InstructionSet::Config`): the JIT flushes its code
    /// cache when it changes.
    type Config: Copy + Eq;

    /// The state at block entry beyond the PC that translation depends on (`InstructionSet::Entry`): blocks
    /// are cached per `(pc, entry)`; `Entry::default()` is the common state with the fastest lookup.
    type Entry: Copy + Eq + Hash + Default;

    /// A probe of the engine's work (profiling.md "Choosing the instantiation", "Frames and the host clock"); it must not panic (it may run during a slow path).
    /// Does nothing by default, and the engine computes its argument without side effects, so the probes of an
    /// environment that does not profile compile away. The engine calls it without a branch: a branch on a
    /// constant of the environment would leave a region per call site that no instantiation covers (coverage
    /// merges the instantiations of a function by their highest count).
    #[inline]
    fn probe(&mut self, probe: EngineProbe<'_>) {
        let _ = probe;
    }

    /// Where the register block is now. Generated code works on it in place; the JIT asks again after
    /// every call into the environment (which may replace or move the block) and holds no reference across
    /// calls.
    fn registers(&mut self) -> &mut Self::State;

    /// The current translation configuration; asked at the start of every [`Engine::run`](crate::Engine::run) and
    /// [`Engine::step`](crate::Engine::step), a change flushes the code cache. It must not change during a run
    /// without ending it: a slow path that changes it requests an exit ([`BusCx::request_exit`]).
    fn config(&self) -> Self::Config;

    /// The state the next block is entered in (from the register block); asked before every block the
    /// dispatcher enters.
    ///
    /// Chaining contract (crates/sim-engine/README.md "Block chaining"): the `Jump`, `Branch` and `Indirect` exits of a whole
    /// block (one translated with the JIT's block cap, not a shorter prefix) whose translation says it leaves the
    /// default entry state ([`Translation::leaves_default`]) leave it, because whole blocks at the default entry
    /// state enter their successors directly, without asking (Thumb: a block leaves another state only when the
    /// cap, a breakpoint or a fetch failure cuts it inside an IT block). Checked by the chain on/off differential
    /// tests (crates/sim-engine/README.md "Block chaining").
    fn entry(&self) -> Self::Entry;

    /// Whether the core left Debug state and the instruction it resumes at has not run yet (core-machine.md
    /// §6): the first instruction of the [`Engine::run`](crate::Engine::run) or
    /// [`Engine::step`](crate::Engine::step) then runs even at a breakpoint, every later one is checked. Asked
    /// once at the start of each. `false` by default (an environment without a debugger).
    fn resumed_from_debug(&self) -> bool {
        false
    }

    /// Decodes at most `max_instrs` instructions from `start.pc`, entered in state `start.entry`, under
    /// `config` into a well-formed block. Instruction fetch reads host-backed memory (`cx.memory()`), except
    /// on pages whose machine bits say that the machine must see every access
    /// ([`GuestMemory::machine_sees`]): such a fetch goes through the environment's bus, with the memory
    /// lent in `cx` (machine-description.md "Deferred writers"). An `Err` is reported as a fault at `start.pc`. A smaller
    /// `max_instrs` gives a prefix of the block a larger one gives (same memory, start and configuration):
    /// the dispatcher ends runs exactly at the budget with such prefixes (and steps with one-instruction
    /// prefixes).
    ///
    /// # Errors
    /// A fetch fault.
    fn translate(
        &mut self,
        cx: &mut BusCx<'_>,
        start: BlockStart<Self::Entry>,
        config: Self::Config,
        max_instrs: u32,
    ) -> Result<Translation, Self::Fault>;

    /// A load from memory without host backing (MMIO, unmapped, page-crossing into MMIO), or from a page whose
    /// machine bits say that the machine must see it ([`Engine::set_page_bits`](crate::Engine::set_page_bits)).
    ///
    /// # Errors
    /// The bus fault that stops the block.
    fn read(&mut self, access: Access, cx: &mut BusCx<'_>) -> Result<u32, Self::Fault>;

    /// A store to memory without writable host backing (MMIO, flash, unmapped), or to a page whose machine
    /// bits say that the machine must see it. `value` holds the low 32 bits of the stored IR value; only the
    /// low `access.size` bits are stored. Writes to host memory go through [`BusCx::write_memory`] (code
    /// invalidation).
    ///
    /// # Errors
    /// The bus fault that stops the block.
    fn write(&mut self, access: Access, value: u32, cx: &mut BusCx<'_>) -> Result<(), Self::Fault>;

    /// A front-end helper call; may read and write any guest state (the registers through
    /// [`Env::registers`]).
    ///
    /// # Errors
    /// The fault that stops the block.
    fn helper(
        &mut self,
        id: HelperId,
        args: &[u64],
        cx: &mut BusCx<'_>,
    ) -> Result<u64, Self::Fault>;

    /// Translation-time resolution of a constant address (only used with specialization enabled).
    fn resolve(&self, access: Access, store: bool) -> ConstTarget<Self::Fault> {
        let _ = (access, store);
        ConstTarget::Bus
    }
}

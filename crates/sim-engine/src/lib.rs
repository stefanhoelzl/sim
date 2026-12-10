//! The translator (specs/planned/handler-tier/translator.md): an ISA's blocks compiled into x86-64 at their first
//! execution, kept in a fixed arena of executable memory, chained, and run against a core's state and memory
//! in place. It knows no instruction: the ISA writes each block's code through [`sim::Translate`].
//!
//! ```text
//!  run ──► key of the state ──► block cache ──miss──► Translate::translate ──► arena
//!   ▲                              │ hit
//!   │                              ▼
//!   └── exit reason ◄── entry stub ──► block ──► chained blocks ──► exit stub
//! ```
//!
//! A run enters the generated code from Rust and returns at a stop, a raise, a fault, or an exit only Rust can take:
//! a direct exit at its first use, which Rust patches to its target, an indirect exit the table misses, which
//! Rust fills, or a block whose most expensive exit doesn't fit the budget, which Rust stops at the instruction
//! boundary where the deadline falls by a jump to the stop routine over the code there
//! (specs/planned/vectors-and-speed/early-exits.md). A full arena flushes the cache. The code reaches memory only
//! through the engine's access, which the core's alignment and its bus lead (specs/planned/memory-access/helper.md).
//!
//! The [`Core`] is the bus's one master (specs/planned/memory-access/bus.md): it keeps the code tracking, per target of
//! its chip the range of the bytes a translator fetched through it, and the key of its code. The bus answers each write
//! of the core with what it changed of a target's bytes; a change in the target's range takes a fresh key, whether or
//! not the bytes' values changed (specs/planned/memory-access/views.md, "Code tracking"). The cache holds the code of one
//! key: every return to Rust compares the core's key with it and flushes the cache where they differ, a new core, a
//! clone, a change through [`Core::bus_mut`], or a store into translated code, which leaves the block at the next
//! instruction (specs/planned/memory-access/code-in-ram.md).
//!
//! ```
//! use core::num::NonZeroUsize;
//!
//! use sim::memory::{Bus, Chip, Shape, Target};
//! use sim_model_bench::memory::Flash;
//! use sim::time::{Clock, CycleAt, Cycles1, Freq};
//! use sim::{CycleBudget, RunEnd};
//! use sim_engine::{Core, Translator};
//! use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};
//!
//! let priority_bits = PriorityBits::Four;
//! let isa = Armv8m::new(Armv8mConfig { priority_bits, dsp: true }, |_| Cycles1::ONE)?;
//! // MOVS r0, #42; ADDS r0, #1; B .
//! let code: Vec<u8> = [0x202A_u16, 0x3001, 0xE7FE].iter().flat_map(|h| h.to_le_bytes()).collect();
//! // A chip of one flash at 0 that holds the code.
//! struct OneFlash;
//! impl Chip for OneFlash {
//!     type State = Flash<8>;
//!     const TARGETS: &'static [Target<Flash<8>>] = &[Target {
//!         base: 0,
//!         shape: Shape::of::<Flash<8>>(),
//!         read: sim::memory::read,
//!         write: sim::memory::write,
//!     }];
//! }
//! let mut bus = Bus::<OneFlash>::new(Flash);
//! bus.view_mut(0).expect("the flash has a view")[..code.len()].copy_from_slice(&code);
//! let clock = Clock::new(Freq::from_hz(160_000_000)?)?;
//! let state = Armv8mState { t: 1, ..Armv8mState::default() };
//! let budget = CycleBudget::new(CycleAt::new(2));
//! let mut core = Core::new(isa, state, clock, budget, bus);
//! let mut translator = Translator::new()?;
//! assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
//! assert_eq!((core.state.pc, core.state.r[0]), (4, 43));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

// The unit tests' watchdog: 300 ms of CPU and 30 s of wall time per test (sim-test-support).
#[cfg(test)]
use sim_test_support as _;

mod arena;
mod boundaries;
mod cache;
mod code;
mod map;
mod native;
mod routine;
mod stubs;

use core::marker::PhantomData;
use core::num::NonZeroUsize;
use std::io;

use sim::Fault;
use sim::memory::{Bus, Chip, Code as BusCode};
use sim::time::{Clock, CycleCount};
use sim::{
    BlockKey, BlockOut, Boundary, CycleBudget, ExitReason, HostFlags, Layout, RoutineSlots, RunEnd,
    Translate,
};

use __private::Stats;
use arena::Arena;
use boundaries::{Boundaries, Inside};
use cache::{Span, TranslationCache};
use code::{Code, CodeKey, Fetching};
use map::Map;
use native::{Chipset, CodeStack, Entry};
use stubs::Stubs;

/// The bytes of the default arena.
const ARENA: usize = 64 << 20;

/// The bytes of the arena per block a stop compiles that the table of those kept has room for: 1 024 for the default
/// arena, with half of its slots free, where the gate's 20 benchmarks keep at most 109 in a run, at a stop every 100 or
/// 1 000 cycles (specs/planned/lean-code/spikes/stop-blocks/). A block that the full table doesn't keep is taken back
/// after its run.
const KEPT: usize = 64 << 10;

/// A core: its ISA, state, clock, cycle budget, the bus `B` it runs on, a [`Bus`] of a chip type, and its code
/// tracking: per target the range of the bytes its translators fetched, and the key of its code.
///
/// The bus is private: it changes only through [`Core::bus_mut`], which forgets what was translated, or through the
/// core's own writes, whose answers it tests against the ranges. It is the last field, so that a core coerces to one of `dyn`
/// [`Code`](sim::memory::Code), as the engine runs it.
#[derive(Debug)]
pub struct Core<I: Translate, B: ?Sized> {
    /// The instruction set and the cost of its classes.
    pub isa: I,
    /// The state: the pc and the registers.
    pub state: I::State,
    /// The core clock: the edge of each cycle.
    pub clock: Clock,
    /// The core's now and the deadline of its run.
    pub budget: CycleBudget,
    /// The translated range of each target, and the key of the code.
    code: Code,
    /// The bus it runs on: its memory and its peripherals.
    bus: B,
}

impl<I: Translate, C: Chip> Core<I, Bus<C>> {
    /// The core on `bus`, every range empty, a fresh key.
    #[must_use]
    pub fn new(isa: I, state: I::State, clock: Clock, budget: CycleBudget, bus: Bus<C>) -> Self {
        Self {
            isa,
            state,
            clock,
            budget,
            code: Code::new::<C>(),
            bus,
        }
    }
}

impl<I: Translate, B: ?Sized> Core<I, B> {
    /// The bus the core runs on.
    #[must_use]
    pub const fn bus(&self) -> &B {
        &self.bus
    }

    /// The bus, to change it outside a run. The core forgets what it translated: a fresh key and every range empty, so
    /// the next run of any translator flushes its cache, since a change through it is seen by no write.
    pub fn bus_mut(&mut self) -> &mut B {
        self.code.changed();
        &mut self.bus
    }
}

/// A clone with a bus of its own, a fresh key, and every range empty: no translation is kept for it yet.
impl<I: Translate + Clone, C: Chip> Clone for Core<I, Bus<C>> {
    fn clone(&self) -> Self {
        Self::new(
            self.isa.clone(),
            self.state,
            self.clock,
            self.budget,
            self.bus.clone(),
        )
    }
}

/// What only the engine's tests and the translator's profile use (translator.md, "Public API";
/// specs/planned/vectors-and-speed/overhead-profile.md).
#[doc(hidden)]
pub mod __private {
    use core::ops::Range;
    use std::io;

    use sim::Translate;
    use sim::memory::{Bus, BusFault, Chip, Transfer};
    use sim::time::Instant;

    use crate::{Core, Translator, code};

    /// Whether the byte at `addr` lies inside a translated range of `core`'s code: the read-only seam of the code
    /// tracking.
    #[must_use]
    pub fn marked<I: Translate, B: ?Sized>(core: &Core<I, B>, addr: u32) -> bool {
        core.code.marked(addr)
    }

    /// The core's write of `value` in `transfer` from Rust, the function the helpers call.
    ///
    /// The bus's write, then the test of the target's range, at the edge of the core's now. An accepted write into
    /// translated code takes a fresh key, which the next run sees.
    ///
    /// # Errors
    /// The [`BusFault`] of the bus's write.
    pub fn write<I: Translate, C: Chip>(
        core: &mut Core<I, Bus<C>>,
        transfer: Transfer,
        value: u32,
    ) -> Result<(), BusFault> {
        let at = core.clock.edge(core.budget.now()).unwrap_or(Instant::MAX);
        let mut changed = 0;
        code::write(
            (&mut core.code, &mut core.bus),
            (transfer, value),
            || at,
            &mut changed,
        )
    }

    /// What the translator did: the read-only inspection seam of its tests.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Stats {
        /// Blocks compiled.
        pub blocks: u64,
        /// Entries from Rust into generated code.
        pub entries: u64,
        /// Direct exits patched to their targets.
        pub patches: u64,
        /// Indirect exits that missed the table.
        pub misses: u64,
        /// Flushes of the cache: a full arena, or another key of the code.
        pub flushes: u64,
    }

    /// A translator whose arena holds `bytes`, at least 256 KiB and less than 2 GiB: the test seam of a full arena.
    ///
    /// # Errors
    /// [`io::ErrorKind::InvalidInput`] for an arena outside those bounds; as [`Translator::new`].
    pub fn with_arena<I: Translate, C: Chip>(bytes: usize) -> io::Result<Translator<I, C>> {
        Translator::with_arena(bytes)
    }

    /// A translator as [`with_arena`]'s whose table of the blocks stops compile keeps `kept` of them: the test seam of
    /// a full table.
    ///
    /// # Errors
    /// As [`with_arena`].
    pub fn with_kept<I: Translate, C: Chip>(
        bytes: usize,
        kept: usize,
    ) -> io::Result<Translator<I, C>> {
        Translator::with_tables(bytes, kept)
    }

    /// A translator as [`Translator::new`]'s whose code calls the helper for every access: the fast path off, the
    /// oracle of the fast path's tests (specs/planned/memory-access/fast-path.md, Decision 12).
    ///
    /// # Errors
    /// As [`Translator::new`].
    pub fn without_fast_path<I: Translate, C: Chip>() -> io::Result<Translator<I, C>> {
        Translator::with_chipset(crate::ARENA, crate::ARENA / crate::KEPT, false)
    }

    /// Flushes `translator`: it forgets every block, so that a test may run other code at the same addresses on it.
    pub fn flush<I: Translate, C: Chip>(translator: &mut Translator<I, C>) {
        translator.engine.flush();
    }

    /// What `translator` did so far.
    #[must_use]
    pub const fn stats<I: Translate, C: Chip>(translator: &Translator<I, C>) -> Stats {
        translator.engine.stats
    }

    /// The host addresses of the arena's code: the test seam of its protection.
    #[must_use]
    pub fn code_range<I: Translate, C: Chip>(translator: &Translator<I, C>) -> Range<usize> {
        translator.engine.arena.base()..translator.engine.arena.next()
    }

    /// The host addresses of the translation cache's slots, a mapping: the test seam of the pages it costs.
    #[must_use]
    pub fn cache_range<I: Translate, C: Chip>(translator: &Translator<I, C>) -> Range<usize> {
        translator.engine.cache.host_range()
    }

    /// The host addresses of the code's stack, from its guard's first byte to the context above it: the test seam of
    /// its mapping.
    #[must_use]
    pub fn code_stack<I: Translate, C: Chip>(translator: &Translator<I, C>) -> Range<usize> {
        translator.engine.stack.range()
    }

    /// A block of the arena, cached or kept for a stop: its code's host addresses, its guest pc, and a copy of its code
    /// bytes.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct BlockInfo {
        /// The host addresses from the block's start to the next block's, the last block's to the end of the code.
        pub range: Range<usize>,
        /// The guest address of the block's first instruction.
        pub pc: u32,
        /// The bytes at `range`.
        pub code: Vec<u8>,
    }

    /// Each block `translator` holds, sorted by address: the profile's block map.
    #[must_use]
    pub fn blocks<I: Translate, C: Chip>(translator: &Translator<I, C>) -> Vec<BlockInfo> {
        let (base, code) = (
            translator.engine.arena.base(),
            translator.engine.arena.code(),
        );
        let kept = translator
            .engine
            .kept
            .iter()
            .map(|(span, at)| (span.key, at));
        let mut starts: Vec<(usize, u32)> = translator
            .engine
            .cache
            .iter()
            .chain(kept)
            .map(|(key, at)| (at, key.pc))
            .collect();
        starts.sort_unstable();
        let ends = starts
            .iter()
            .skip(1)
            .map(|&(at, _)| at)
            .chain([base + code.len()]);
        starts
            .iter()
            .zip(ends)
            .map(|(&(start, pc), end)| BlockInfo {
                range: start..end,
                pc,
                code: code[start - base..end - base].to_vec(),
            })
            .collect()
    }

    /// The check [`Translator::new`] makes of the host, which has BMI2 if `bmi2`: the generated code uses its
    /// shifts and `mulx`.
    ///
    /// # Errors
    /// [`io::ErrorKind::Unsupported`] without BMI2.
    pub fn require_bmi2(bmi2: bool) -> io::Result<()> {
        if bmi2 {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "the translator needs an x86-64 host with BMI2",
            ))
        }
    }
}

/// The translator of the ISA `I` for the chip type `C`: its engine, whose code calls the access of `C`.
///
/// One translator runs the cores of one ISA value and one chip type: its blocks are compiled for the `Translate` value
/// of the core it first runs (its costs, its block cap, its resolutions of the UNPREDICTABLE cases), and it runs
/// another core's code with them. A core of another ISA value needs a translator of its own; nothing checks it. A core
/// of another chip type doesn't compile. It runs cores of any code: a core that holds another key of its code than its
/// blocks' flushes them.
pub struct Translator<I: Translate, C: Chip> {
    engine: Engine<I>,
    /// The chip type, invariant: no coercion makes a translator of one chip type one of another.
    chip: PhantomData<fn(C) -> C>,
}

impl<I: Translate, C: Chip> Translator<I, C> {
    /// A translator with an empty arena of the default size, 64 MiB.
    ///
    /// # Errors
    /// [`io::ErrorKind::Unsupported`] on a host without BMI2; the error of the mapping of the arena, of the translation
    /// cache's tables, or of the code's stack.
    pub fn new() -> io::Result<Self> {
        // invariant-not-enforced: space-is-the-core (bus.md): the engine's code calls the access of `I` and `C` alone.
        Self::with_arena(ARENA)
    }

    /// A translator whose arena holds `bytes`, its table of the blocks stops compile in proportion.
    fn with_arena(bytes: usize) -> io::Result<Self> {
        Self::with_tables(bytes, bytes / KEPT)
    }

    /// A translator whose arena holds `bytes` and whose table of the blocks stops compile keeps `kept` of them.
    fn with_tables(bytes: usize, kept: usize) -> io::Result<Self> {
        Self::with_chipset(bytes, kept, true)
    }

    /// A translator as [`Translator::with_tables`]'s, its map the chip's where `map` is true, else empty: the fast path
    /// off.
    fn with_chipset(bytes: usize, kept: usize, map: bool) -> io::Result<Self> {
        // invariant-not-enforced: space-is-the-core (bus.md): the engine gets the helpers of `I` and `C`, and only this
        // translator, whose cores are `Core<I, Bus<C>>`, runs it.
        native::chipset::<I, C>(map)
            .and_then(|chipset| Engine::with_tables(bytes, kept, chipset))
            .map(|engine| Self {
                engine,
                chip: PhantomData,
            })
    }

    /// Runs `core` from its pc until its budget is spent, at the first instruction boundary at or after its deadline, a
    /// raise, a breakpoint, or a fault. A core that holds another key of its code than the cache flushes the
    /// cache first.
    pub fn run(&mut self, core: &mut Core<I, Bus<C>>) -> RunEnd {
        // invariant-not-enforced: space-is-the-core (bus.md): the core is a `Core<I, Bus<C>>`, the core of the
        // helpers the engine's code calls.
        self.engine.run(core)
    }
}

/// The engine.
impl<I: Translate + core::fmt::Debug, C: Chip> core::fmt::Debug for Translator<I, C> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Translator")
            .field("engine", &self.engine)
            .finish_non_exhaustive()
    }
}

/// The translator of the ISA `I` without the chip's type: its arena, its blocks, the code's stack with its context, and
/// the access its code calls, of one chip type. One instance per ISA: the chip's type stops at [`Translator`].
#[derive(Debug)]
struct Engine<I: Translate> {
    arena: Arena,
    stack: CodeStack,
    /// The key of the code the cache holds, from the first run on.
    code: Option<CodeKey>,
    stubs: Option<Stubs>,
    /// The offset in the arena of the stop routine, where a patched jump leads.
    stop: usize,
    /// The offset in the arena of the resume stub, where a run enters a block at a boundary.
    resume: usize,
    /// The instructions that the run goes on with as a block for one stop, if it stopped before its deadline.
    span: Option<NonZeroUsize>,
    /// The block every block is written into, outside a run; boxed, so that no run moves it.
    out: Option<Box<BlockOut>>,
    cache: TranslationCache,
    /// The blocks stops compiled, kept for the next stop at the same boundary.
    kept: TranslationCache<Span>,
    boundaries: Boundaries,
    stats: Stats,
    /// The access of each form the code calls, the helpers of the translator's chip type, and its map.
    chipset: Chipset,
    /// The key of the core's code and the core at the last refresh of the map's words: a core whose bus changed has a
    /// fresh key.
    refreshed: Option<(CodeKey, usize)>,
    /// The offset in the arena of the routines' table, once the stubs and the routines are written.
    table: usize,
    /// The write limits the translator's code holds, and where they lie in the routines.
    limits: Limits,
    isa: PhantomData<fn() -> I>,
}

impl<I: Translate> Engine<I> {
    /// An engine whose arena holds `bytes`, whose table of the blocks stops compile keeps `kept` of them, and whose code
    /// calls `access`.
    fn with_tables(bytes: usize, kept: usize, chipset: Chipset) -> io::Result<Self> {
        __private::require_bmi2(std::arch::is_x86_feature_detected!("bmi2"))
            .and_then(|()| Arena::new(bytes))
            .and_then(|arena| CodeStack::new(miss(&arena)).map(|stack| (arena, stack)))
            .and_then(|made| tables(bytes, kept).map(|tables| (made, tables)))
            .map(|((arena, stack), (cache, kept))| Self {
                limits: Limits::new(chipset.map.len()),
                stack,
                code: None,
                arena,
                stubs: None,
                stop: 0,
                resume: 0,
                span: None,
                out: None,
                cache,
                kept,
                boundaries: Boundaries::with_capacity(bytes),
                stats: Stats::default(),
                chipset,
                refreshed: None,
                table: 0,
                isa: PhantomData,
            })
    }

    /// The stubs, written for `isa`'s map at the arena's start on the first run.
    fn stubs(&mut self, isa: &I) -> Stubs {
        if let Some(stubs) = self.stubs {
            return stubs;
        }
        let mut asm = sim::Assembler::new(self.arena.base());
        let stubs = stubs::write(&mut asm, isa.save_map(), isa.load_map());
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: stub-labels-resolve (the stubs' one label is defined by the stubs)"
        )]
        let code = asm.finalize().expect("the stubs' labels resolve");
        self.arena.place(code.into_iter());
        let context = self.stack.context_mut();
        (context.code_run, context.code_write) =
            (self.arena.base(), self.arena.memory().write_base());
        if let Some(routines) = &self.chipset.routines {
            let at = self.arena.place(routines.code.iter().copied());
            let base = self.arena.base() + at;
            self.stack.context_mut().routines = routines.entries.map(|entry| (base + entry) as u64);
            self.table = at + routines.table;
            self.limits.routines = Some(at);
            self.rewrite_routines();
        }
        self.arena.fix();
        self.stop = stubs.stop;
        self.resume = stubs.resume;
        self.stubs = Some(stubs);
        stubs
    }

    /// The layout of the context for `isa`: its offsets, the stubs, and the access.
    fn layout_of(&self, isa: &I, stubs: Stubs) -> Layout {
        Layout {
            pc: native::PC,
            reason: native::REASON,
            patch: native::PATCH,
            table: native::TABLE_AT,
            table_mask: native::TABLE_MASK,
            exit: self.arena.base() + stubs.exit,
            access: self.chipset.access.clone(),
            changed_exit: native::EXIT,
            reads_change: self.chipset.reads_change,
            word: native::WORD,
            saved: isa
                .save_map()
                .iter()
                .copied()
                .filter(|r| !r.host().callee_saved())
                .collect(),
            map: self.chipset.map.ranges(),
            routines: self.chipset.routines.as_ref().map(|_| RoutineSlots {
                read: core::array::from_fn(native::routine_at),
                write: core::array::from_fn(|w| native::routine_at(3 + w)),
            }),
        }
    }

    /// Forgets every block: the arena after the stubs, the cache, the kept blocks, and the indirect table.
    fn flush(&mut self) {
        self.arena.reset();
        self.cache.clear();
        self.kept.clear();
        self.boundaries.clear();
        let miss = miss(&self.arena);
        self.stack.context_mut().empty_table(miss);
        self.stats.flushes += 1;
    }

    /// The key check, at every return to Rust: the cache takes the key of `core`'s code, at the first run
    /// without a flush, else after a flush where it held another; with the key it takes the core's write limits and
    /// patches the routines' immediates ([`Engine::relimit`]), a site of `write-below-code`
    /// (specs/planned/memory-access/site-layout.md, "Invariants").
    fn check(&mut self, core: &Core<I, dyn BusCode>) {
        let key = core.code.key();
        match self.code {
            Some(held) if held == key => return,
            Some(_) => self.flush(),
            None => {}
        }
        self.code = Some(key);
        self.relimit(&core.code);
    }

    /// Takes the write limits of `code`, the core's, at a key the cache takes: another translator's lowering, or
    /// another core, may have moved them (`write-below-code`). Where they changed, the block's are set before the next
    /// translation and the routines' patched.
    fn relimit(&mut self, code: &Code) {
        if self.limits.take(&self.chipset.map, code) {
            self.rewrite_routines();
        }
    }

    /// Writes the routines' write limits, the immediates of their stores' leaves, from the limits the code holds.
    fn rewrite_routines(&mut self) {
        let (Some(at), Some(routines)) = (self.limits.routines, &self.chipset.routines) else {
            return;
        };
        let memories = self.chipset.map.memories.len();
        for imm in &routines.imms {
            let limit = self.limits.held[memories + imm.range][imm.width];
            self.arena
                .memory()
                .write(at + imm.at, limit.to_le_bytes().into_iter());
        }
    }

    /// Writes the block at `key` into `out`, or its first `count` instructions, with the write limits the code holds,
    /// then folds its fetches into the core's hulls. Where a hull grew and a limit falls, it lowers it: a fresh code
    /// key, whose check flushes the cache, counted, and takes the new limits; then it writes the block again, whose
    /// fetches grow no hull (site-layout.md, "Lowering").
    fn translate(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        out: &mut BlockOut,
        key: BlockKey,
        count: Option<NonZeroUsize>,
    ) -> Result<(), Fault> {
        self.limits.set(out, self.chipset.map.memories.len());
        Self::write(core, out, key, count)?;
        if !core.code.fold() || !self.limits.falls(&self.chipset.map, &core.code) {
            return Ok(());
        }
        core.code.lowered();
        self.check(core);
        self.limits.set(out, self.chipset.map.memories.len());
        Self::write(core, out, key, count)
    }

    /// The block every block is written into, made at the first run.
    fn out(&mut self, isa: &I, stubs: Stubs) -> Box<BlockOut> {
        self.out
            .take()
            .unwrap_or_else(|| Box::new(BlockOut::new(self.layout_of(isa, stubs))))
    }

    /// The code of the block at `key`, written into `out` at its first execution: code that runs at any address.
    fn block(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        out: &mut BlockOut,
        key: BlockKey,
    ) -> Result<usize, Fault> {
        if let Some(at) = self.cache.get(key) {
            return Ok(at);
        }
        self.translate(core, out, key, None)?;
        let start = self.place(out, out.boundaries().len());
        self.boundaries.push(start, out);
        let at = self.arena.base() + start;
        self.cache.insert(key, at);
        Ok(at)
    }

    /// Writes the block at `key` into `out`, or its first `count` instructions; the core widens its ranges over what they
    /// were fetched from.
    fn write(
        core: &mut Core<I, dyn BusCode>,
        out: &mut BlockOut,
        key: BlockKey,
        count: Option<NonZeroUsize>,
    ) -> Result<(), Fault> {
        out.clear();
        let mut fetch = Fetching {
            code: &mut core.code,
            bus: &core.bus,
        };
        let isa = &core.isa;
        match count {
            None => isa.translate(&mut fetch, key, out),
            Some(count) => isa.translate_first(&mut fetch, key, count, out),
        }
    }

    /// Places the block written into `out`, after a flush if it or the `boundaries` it keeps don't fit; its offset in the
    /// arena.
    fn place(&mut self, out: &mut BlockOut, boundaries: usize) -> usize {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: block-labels-resolve (every label a block's code jumps to is defined in \
                      it, by the ISA's emitter or by the block's exits)"
        )]
        let bytes = out.finish().expect("the block's labels resolve");
        if !self.arena.fits(bytes.len()) || !self.boundaries.fits(boundaries) {
            self.flush();
        }
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: block-fits-arena (the smallest arena holds any block of the cap past \
                      the stubs)"
        )]
        self.arena
            .fits(bytes.len())
            .then_some(())
            .expect("the block fits the emptied arena");
        self.stats.blocks += 1;
        self.arena.place(bytes)
    }

    /// Runs the first `count` instructions of the block of the state as a block of their own, entered past its check:
    /// compiled at the first stop that needs it and kept for the next ones, its exits neither chained nor kept in the
    /// indirect table, so that the run goes on from the state.
    fn once(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        out: &mut BlockOut,
        entry: *const u8,
        count: NonZeroUsize,
    ) -> Result<Option<RunEnd>, Fault> {
        let span = Span {
            key: core.isa.key(&core.state),
            count,
        };
        let base = self.arena.base();
        let kept = self.kept.get(span).map(|at| {
            let (past, max) = self.boundaries.entered(at - base);
            (At::new(entry, base + past, max), None)
        });
        let placed = match kept {
            Some(kept) => Ok(kept),
            None => self.compile(core, out, span, entry),
        };
        placed.map(|(at, taken)| {
            let reason = self.execute(core, at, None);
            if let Some(Placed { start, end }) = taken {
                self.arena.take_back(start, end);
            }
            ended(reason, self.stack.context().pc, self.stack.context().fault)
        })
    }

    /// Compiles `span` and keeps it: where a run enters it through the stub at `entry`, past its check; and where the table
    /// is full, where it was placed, for the arena to take it back after its run.
    fn compile(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        out: &mut BlockOut,
        span: Span,
        entry: *const u8,
    ) -> Result<(At, Option<Placed>), Fault> {
        self.translate(core, out, span.key, Some(span.count))
            .map(|()| {
                let end = self.arena.end();
                let start = self.place(out, 0);
                let kept =
                    !self.kept.is_full() && self.kept.insert(span, self.arena.base() + start);
                if kept {
                    self.boundaries.push_entered(start, out);
                }
                let past = self.arena.base() + start + out.entry() as usize;
                let at = At::new(entry, past, out.max().get());
                (at, (!kept).then_some(Placed { start, end }))
            })
    }

    /// Runs `core` with the code written into `out`, entered through the stub at `entry`: the key check first, at the
    /// run's entry and at each return to Rust.
    fn run_with(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        out: &mut BlockOut,
        entry: *const u8,
    ) -> RunEnd {
        self.check(core);
        if core.budget.has_time()
            && !self.cache.is_empty()
            && self.cache.get(core.isa.key(&core.state)).is_none()
            && let Some(end) = self.resumed(core, out, entry)
        {
            return end;
        }
        loop {
            self.check(core);
            if !core.budget.has_time() {
                return RunEnd::BudgetSpent;
            }
            let key = core.isa.key(&core.state);
            let end = match self.span.take() {
                None => self
                    .block(core, out, key)
                    .map(|block| self.enter(core, out, entry, block)),
                Some(count) => self.once(core, out, entry, count),
            };
            match end {
                Ok(None) => {}
                Ok(Some(end)) => return end,
                Err(fault) => return RunEnd::Fault { pc: key.pc, fault },
            }
        }
    }

    /// Runs the code at `block` from Rust until it returns; the end of the run, or `None` to go on.
    fn enter(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        out: &mut BlockOut,
        entry: *const u8,
        block: usize,
    ) -> Option<RunEnd> {
        let at = At {
            stub: entry,
            code: block,
            charged: 0,
        };
        let reason = self.execute(core, at, None);
        self.left(core, out, entry, reason)
    }

    /// What the run does after an exit for `reason`.
    fn left(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        out: &mut BlockOut,
        entry: *const u8,
        reason: ExitReason,
    ) -> Option<RunEnd> {
        if reason == ExitReason::Partial {
            return self.partial(core, out, entry);
        }
        self.exited(core, out, reason)
    }

    /// Runs the code `at` from Rust until it returns; why it returned. A stop at the boundary `stop`, where the engine
    /// diverted the code, leaves the state as it is there, the second part of `stop` the run's cycles before it; an exit
    /// after a store that changed translated code leaves it as at the boundary of the word in the context, every flag in
    /// its word.
    fn execute(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        at: At,
        stop: Option<(Boundary, u32)>,
    ) -> ExitReason {
        let start = i64::try_from(left(core) - 1).unwrap_or(i64::MAX);
        let key = core.code.key();
        let context = self.stack.context_mut();
        context.budget = start - i64::from(at.charged);
        // The cycle at which the budget is 0: an access's cycle is it less the budget less the access word
        // (specs/planned/memory-access/instant.md, "Why the cycle is right").
        context.end = core.budget.now() + CycleCount::new(start.unsigned_abs());
        context.clock = core.clock;
        context.state = (&raw mut core.state).cast();
        // invariant-not-enforced: space-is-the-core (bus.md): the address of the core's bus, of a `Core<I, Bus<C>>` of
        // the ISA and the chip type of the engine's access, without its type.
        context.space = native::bus_of(&raw mut *core);
        let seen = (key, context.space.addr());
        if self.refreshed != Some(seen) {
            let table = (self.arena.memory(), self.table);
            self.chipset.refresh(&mut self.stack, table);
            self.refreshed = Some(seen);
        }
        native::enter(self.arena.memory(), at.stub, &mut self.stack, at.code);
        self.stats.entries += 1;
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: exit-reason-word (the exits and the stubs write only ExitReason words)"
        )]
        let reason = ExitReason::try_from(self.stack.context().reason)
            .expect("the exit wrote an exit reason");
        if let Some((boundary, cycles)) = stop.filter(|_| reason == ExitReason::Stop) {
            self.stack.context_mut().budget = start - i64::from(cycles);
            self.stack.context_mut().pc = boundary.pc;
            let flags = HostFlags::new(self.stack.context().flags);
            I::stopped(&mut core.state, boundary.word, flags);
        }
        if reason == ExitReason::CodeChanged {
            I::stopped(
                &mut core.state,
                self.stack.context().word,
                HostFlags::default(),
            );
        }
        core.budget
            .charge(CycleCount::new(start.abs_diff(self.stack.context().budget)));
        I::set_pc(&mut core.state, self.stack.context().pc);
        reason
    }

    /// Goes on from a block whose max doesn't fit the budget, at its start, and from the blocks after it, while there is
    /// time.
    #[cold]
    #[inline(never)]
    fn partial(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        out: &mut BlockOut,
        entry: *const u8,
    ) -> Option<RunEnd> {
        while core.budget.has_time() {
            let start = self.stack.context().patch - self.arena.base();
            let inside = self.boundaries.inside(start, 0, left(core));
            match self.run_inside(core, entry, inside)? {
                ExitReason::Partial => {}
                reason => return self.exited(core, out, reason),
            }
        }
        Some(RunEnd::BudgetSpent)
    }

    /// The cached block that holds the pc of the state of `core` at one of its boundaries, where it can go on from the
    /// state: its offset in the arena, the boundary's number, the state it goes on from, and the host flags.
    fn holding(&self, core: &Core<I, dyn BusCode>) -> Option<(usize, usize, I::State, HostFlags)> {
        let (base, pc) = (self.arena.base(), core.isa.key(&core.state).pc);
        core.isa.earlier_keys(&core.state).find_map(|key| {
            let start = self.cache.get(key)? - base;
            let (from, word) = self.boundaries.find(start, pc)?;
            let mut state = core.state;
            I::resumed(&mut state, word).map(|flags| (start, from, state, flags))
        })
    }

    /// Enters a cached block that holds the pc of the state at one of its boundaries, at the start of a run whose key
    /// starts none; `None` to go on, also if there is no such block.
    #[cold]
    #[inline(never)]
    fn resumed(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        out: &mut BlockOut,
        entry: *const u8,
    ) -> Option<RunEnd> {
        let (start, from, state, flags) = self.holding(core)?;
        let inside = self.boundaries.inside(start, from, left(core));
        if inside.boundary.is_some() || inside.span.is_none() {
            core.state = state;
        }
        self.stack.context_mut().flags = flags.bits();
        let reason = self.run_inside(core, self.arena.at(self.resume), inside)?;
        self.left(core, out, entry, reason)
    }

    /// Goes on inside a block, past its check: stops at the boundary where the deadline falls, by a jump to the stop
    /// routine over the code there, or runs on where the block's last instruction reaches it; why the code returned,
    /// `None` after a stop. Where the code doesn't hold the flags at that boundary, the run stops at the last one before
    /// it where it does, and goes on with the instructions between them.
    fn run_inside(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        stub: *const u8,
        inside: Inside,
    ) -> Option<ExitReason> {
        if inside.boundary.is_none() && inside.span.is_some() {
            self.span = inside.span;
            return None;
        }
        let diverted = inside
            .boundary
            .map(|(at, _)| (at, self.arena.divert(at, self.stop)));
        let stop = inside
            .boundary
            .map(|(_, b)| (b, b.cycles.get() - inside.before));
        let at = At {
            stub,
            code: self.arena.base() + inside.code,
            charged: inside.charge,
        };
        let reason = self.execute(core, at, stop);
        if let Some((at, bytes)) = diverted {
            self.arena.restore(at, bytes);
        }
        if reason == ExitReason::Stop {
            self.span = inside.span;
            return None;
        }
        Some(reason)
    }

    /// What the run does after an exit for `reason`: one only Rust can take goes on to its target while there is time.
    fn exited(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        out: &mut BlockOut,
        reason: ExitReason,
    ) -> Option<RunEnd> {
        let pc = self.stack.context().pc;
        match reason {
            ExitReason::Unchained | ExitReason::Miss if !core.budget.has_time() => {
                Some(RunEnd::BudgetSpent)
            }
            ExitReason::Unchained => self.chain(core, out, pc),
            ExitReason::Miss => self.fill(core, out, pc),
            reason => ended(reason, pc, self.stack.context().fault),
        }
    }

    /// Patches the unchained exit the context names to the block of the state, unless finding it flushed the arena.
    fn chain(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        out: &mut BlockOut,
        pc: u32,
    ) -> Option<RunEnd> {
        // The exit leaves the address past its patch site, whose start the jump is written at.
        let (site, flushes) = (self.stack.context().patch - arena::JUMP, self.stats.flushes);
        let key = core.isa.key(&core.state);
        match self.block(core, out, key) {
            Ok(target) if self.stats.flushes == flushes => {
                self.arena.patch(site, target);
                self.stats.patches += 1;
                None
            }
            Ok(_) => None,
            Err(fault) => Some(RunEnd::Fault { pc, fault }),
        }
    }

    /// Fills the table's entry of `pc` with the block of the state.
    fn fill(
        &mut self,
        core: &mut Core<I, dyn BusCode>,
        out: &mut BlockOut,
        pc: u32,
    ) -> Option<RunEnd> {
        self.stats.misses += 1;
        let key = core.isa.key(&core.state);
        match self.block(core, out, key) {
            Ok(target) => {
                let slot = (pc >> 1) as usize & (native::TABLE - 1);
                self.stack.context_mut().table[slot] = Entry::new(pc, target);
                None
            }
            Err(fault) => Some(RunEnd::Fault { pc, fault }),
        }
    }
}

/// The translation cache of an arena of `bytes`, and the table that keeps `kept` of the blocks stops compile.
fn tables(bytes: usize, kept: usize) -> io::Result<(TranslationCache, TranslationCache<Span>)> {
    TranslationCache::with_capacity(bytes / arena::ALIGN)
        .and_then(|cache| TranslationCache::with_capacity(kept).map(|kept| (cache, kept)))
}

/// The host address of the miss stub of the stubs at the start of `arena`, where an empty entry of the indirect table
/// leads.
fn miss(arena: &Arena) -> usize {
    arena.base() + stubs::MISS
}

/// Where a run enters the generated code.
#[derive(Clone, Copy, Debug)]
struct At {
    /// The stub it enters through.
    stub: *const u8,
    /// The host address of the code.
    code: usize,
    /// The cycles of the code already taken off its budget.
    charged: u32,
}

impl At {
    /// The code at the host address `code`, entered through the stub `stub` with `charged` cycles taken off the budget.
    const fn new(stub: *const u8, code: usize, charged: u32) -> Self {
        Self {
            stub,
            code,
            charged,
        }
    }
}

/// The write limits the translator's code holds (`write-below-code`, site-layout.md): per range of the map, the
/// memories then the small ranges, per width; whether the block's are older; and the offset of the routines in the
/// arena, once written. Every vector holds room for every range from the start, so that taking limits allocates
/// nothing.
#[derive(Debug)]
struct Limits {
    held: Vec<[u32; 3]>,
    /// The limits of the core's code as last computed, compared with `held`.
    next: Vec<[u32; 3]>,
    /// Whether the block's write limits are older than `held`.
    stale: bool,
    routines: Option<usize>,
}

impl Limits {
    /// No write limit, 0 for each of `ranges` ranges, which the code is written with before the first key check.
    fn new(ranges: usize) -> Self {
        Self {
            held: vec![[0; 3]; ranges],
            next: Vec::with_capacity(ranges),
            stale: false,
            routines: None,
        }
    }

    /// Takes the limits of `code` in `map`; whether they changed.
    fn take(&mut self, map: &Map, code: &Code) -> bool {
        map.write_limits(code, &mut self.next);
        let changed = self.next != self.held;
        if changed {
            core::mem::swap(&mut self.held, &mut self.next);
            self.stale = true;
        }
        changed
    }

    /// Whether a limit of `code` in `map` lies below the one held: the core's code grew below it.
    fn falls(&mut self, map: &Map, code: &Code) -> bool {
        map.write_limits(code, &mut self.next);
        self.next
            .iter()
            .flatten()
            .zip(self.held.iter().flatten())
            .any(|(next, held)| next < held)
    }

    /// Sets the memories' limits, the first `memories`, into the block `out` where they are newer than its own.
    fn set(&mut self, out: &mut BlockOut, memories: usize) {
        if self.stale {
            out.set_write_limits(&self.held[..memories]);
            self.stale = false;
        }
    }
}

/// Where a block was placed in the arena: its offset, and the end of the code before it.
#[derive(Clone, Copy, Debug)]
struct Placed {
    /// The offset of the block.
    start: usize,
    /// The end of the code before it, before its alignment.
    end: usize,
}

/// The cycles before the deadline of `core`, which isn't reached.
fn left<I: Translate>(core: &Core<I, dyn BusCode>) -> u64 {
    core.budget.deadline().get() - core.budget.now().get()
}

/// How the run ends after an exit for `reason` at `pc` that needs no block, `fault` the context's; `None` for a
/// lookup, for a stop, and for a change of translated code, after which the run goes on, to the key check, while there
/// is time. One function for every ISA, not one per `Engine<I>`.
fn ended(reason: ExitReason, pc: u32, fault: Fault) -> Option<RunEnd> {
    match reason {
        ExitReason::Raise => Some(RunEnd::Sync),
        ExitReason::Breakpoint => Some(RunEnd::Breakpoint { pc }),
        ExitReason::Fault => Some(RunEnd::Fault { pc, fault }),
        ExitReason::Lookup
        | ExitReason::Unchained
        | ExitReason::Miss
        | ExitReason::Partial
        | ExitReason::Stop
        | ExitReason::CodeChanged => None,
    }
}

impl<I: Translate> Engine<I> {
    /// Runs `core` as [`Translator::run`] does, its bus that of the engine's access.
    fn run(&mut self, core: &mut Core<I, dyn BusCode>) -> RunEnd {
        self.arena.memory().arm();
        let stubs = self.stubs(&core.isa);
        let mut out = self.out(&core.isa, stubs);
        let entry = self.arena.at(stubs.entry);
        let end = self.run_with(core, &mut out, entry);
        self.out = Some(out);
        end
    }
}

/// The `written` flag through a run's steps (specs/planned/vectors-and-speed/two-maps.md, "Tests that decide done"), and
/// the indirect table after a start and a flush.
#[cfg(test)]
mod tests {
    use sim::memory::{Shape, Target};
    use sim::time::{CycleAt, Cycles1, Freq};
    use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};
    use sim_model_bench::memory::Flash;

    use super::*;

    /// The table of the blocks stops compile of `Translator::new` keeps 1 024 of them: it is full at the 1 024th, not
    /// before. The tests of a full table use a smaller one (`__private::with_kept`).
    #[test]
    fn the_default_table_of_kept_blocks_keeps_1024() {
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        let span = |pc: u32| Span {
            key: BlockKey { pc, word: 1 << 8 },
            count: NonZeroUsize::MIN,
        };
        for k in 0..1024 {
            assert!(!translator.engine.kept.is_full(), "{k}");
            assert!(translator.engine.kept.insert(span(2 * k), 1), "{k}");
        }
        assert!(translator.engine.kept.is_full());
    }

    /// The chip of the codes the tests run, one halfword or two: a flash at 0, its window 4 bytes.
    const CHIP: &[Target<Flash<4>>] = &[Target {
        base: 0,
        shape: Shape::of::<Flash<4>>(),
        read: sim::memory::read,
        write: sim::memory::write,
    }];

    /// The test chip's type.
    struct FlashChip;

    impl Chip for FlashChip {
        type State = Flash<4>;
        const TARGETS: &'static [Target<Flash<4>>] = CHIP;
    }

    /// The target's shape is that of the model its functions reach (`shape-is-the-model-s`): the flash's.
    #[test]
    fn the_target_s_shape_is_its_model_s() {
        assert_eq!(CHIP[0].shape, Shape::of::<Flash<4>>());
    }

    /// Sorted and apart, checked at compile time, of the test chip: one window, its base and size
    /// multiples of 4, and the flash of each code of an even length.
    #[test]
    fn the_test_chip_s_window_and_flashes_have_even_ends() {
        assert_eq!(CHIP.len(), 1);
        assert_eq!((CHIP[0].base % 4, CHIP[0].shape.size() % 4), (0, 0));
        for code in [&[0x4770][..], &[0x3001, 0xE7FD]] {
            let core = core(code, 1);
            assert_eq!(
                core.bus().view(0).expect("the flash has a view").len() % 2,
                0
            );
        }
    }

    // The route of each access around the windows' ends and the 16 MB boundaries (slow-path.md, "The route tests").
    sim_test_support::test_routes!(each_access_takes_its_window_s_route = CHIP);

    /// A core at the start of `code` with `cycles` to run, each instruction a cycle.
    fn core(code: &[u16], cycles: u64) -> Core<Armv8m, Bus<FlashChip>> {
        let priority_bits = PriorityBits::Four;
        let config = Armv8mConfig {
            priority_bits,
            dsp: true,
        };
        let isa = Armv8m::new(config, |_| Cycles1::ONE).expect("the Armv8m configuration is valid");
        let bytes: Vec<u8> = code.iter().flat_map(|h| h.to_le_bytes()).collect();
        let mut bus = Bus::new(Flash);
        bus.view_mut(0).expect("the flash has a view")[..bytes.len()].copy_from_slice(&bytes);
        Core::new(
            isa,
            Armv8mState {
                t: 1,
                ..Armv8mState::default()
            },
            Clock::new(Freq::from_hz(160_000_000).expect("160 MHz is a frequency"))
                .expect("a clock of 160 MHz"),
            CycleBudget::new(CycleAt::new(cycles)),
            bus,
        )
    }

    #[test]
    fn the_stubs_and_a_patch_set_the_written_flag_and_an_entry_clears_it() {
        // ADDS r0, #1 (T2, §C2.4.5) and B back to it (T2, §C2.4.19), 1 and 2 cycles: 334 loops.
        let mut core = core(&[0x3001, 0xE7FD], 1002);
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        let stubs = translator.engine.stubs(&core.isa);
        assert!(translator.engine.arena.written());
        let mut out = translator.engine.out(&core.isa, stubs);
        let key = core.isa.key(&core.state);
        let block = translator
            .engine
            .block(&mut core, &mut out, key)
            .expect("the block at the entry translates");
        let entry = translator.engine.arena.at(stubs.entry);
        let unchained = translator.engine.arena.code().to_vec();
        // The block's back edge leaves at its first use: its patch writes after the entry.
        let end = translator.engine.enter(&mut core, &mut out, entry, block);
        assert_eq!((end, translator.engine.stats.patches), (None, 1));
        assert!(translator.engine.arena.written());
        // The back edge's site, the 5 bytes before the address its exit left, was a NOP and is a jump to the block.
        let after = translator.engine.stack.context().patch - translator.engine.arena.base();
        let site = after - 5;
        assert_eq!(unchained[site..after], [0x0F, 0x1F, 0x44, 0x00, 0x00]);
        let chained = translator.engine.arena.code();
        let rel = i32::from_le_bytes(chained[site + 1..after].try_into().expect("four bytes"));
        assert_eq!(chained[site], 0xE9);
        assert_eq!(
            translator.engine.arena.base()
                + after
                    .checked_add_signed(rel as isize)
                    .expect("the block lies in the arena"),
            block
        );
        // The chained loop runs to its stop at a block's end, and nothing writes.
        let end = translator.engine.enter(&mut core, &mut out, entry, block);
        assert_eq!(end, Some(RunEnd::BudgetSpent));
        assert!(!translator.engine.arena.written());
    }

    #[test]
    fn a_stop_inside_a_block_leaves_the_written_flag_set() {
        // ADDS r0, #1, a cycle; B back to it, 2: the deadline falls between them, where the bytes are written back.
        let mut core = core(&[0x3001, 0xE7FD], 1000);
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
        assert_eq!((core.budget.now().get(), core.state.pc), (1000, 2));
        assert!(translator.engine.arena.written());
    }

    #[test]
    fn a_miss_of_a_cached_block_leaves_the_written_flag_clear() {
        // BX lr (§C2.4.29) to itself.
        let mut core = core(&[0x4770], 1000);
        core.state.lr = 1;
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        let stubs = translator.engine.stubs(&core.isa);
        let mut out = translator.engine.out(&core.isa, stubs);
        let key = core.isa.key(&core.state);
        let block = translator
            .engine
            .block(&mut core, &mut out, key)
            .expect("the block of BX lr translates");
        let entry = translator.engine.arena.at(stubs.entry);
        let end = translator.engine.enter(&mut core, &mut out, entry, block);
        assert_eq!((end, translator.engine.stats.misses), (None, 1));
        assert!(!translator.engine.arena.written());
        // The next entry of the run follows no write, and the filled table leads it to the stop.
        let end = translator.engine.enter(&mut core, &mut out, entry, block);
        assert_eq!(end, Some(RunEnd::BudgetSpent));
        assert!(!translator.engine.arena.written());
    }

    #[test]
    fn a_run_s_start_arms_the_flag_and_its_first_entry_clears_it() {
        // ADDS r0, #1; B back to it, 3 cycles: 334 loops, the stop at a block's end.
        let mut core = core(&[0x3001, 0xE7FD], 1002);
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
        assert!(!translator.engine.arena.written());
        // A run whose budget is spent enters nothing: the flag stays as its start left it.
        let warm = translator.engine.stats;
        assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
        assert_eq!(translator.engine.stats, warm);
        assert!(translator.engine.arena.written());
        // A run over the warm cache to the end of loop 3334 writes nothing: its first entry clears the flag, and the
        // second runs the last loop, whose 3 cycles are all that is left.
        core.budget.set_deadline(CycleAt::new(10_002));
        assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
        let entries = warm.entries + 2;
        assert_eq!(translator.engine.stats, Stats { entries, ..warm });
        assert!(!translator.engine.arena.written());
    }

    /// Within one run: a run's start arms the flag.
    #[test]
    fn the_steady_state_leaves_the_written_flag_clear() {
        // ADDS r0, #1; B back to it, 3 cycles: 334 loops, the stop at a block's end.
        let mut core = core(&[0x3001, 0xE7FD], 1002);
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
        let stats = translator.engine.stats;
        // Every step of a run before an entry, over a warm cache, but its arming: none writes.
        let stubs = translator.engine.stubs(&core.isa);
        let mut out = translator.engine.out(&core.isa, stubs);
        let key = core.isa.key(&core.state);
        translator
            .engine
            .block(&mut core, &mut out, key)
            .expect("the block at the entry translates");
        assert!(!translator.engine.arena.written());
        assert_eq!(translator.engine.stats, stats);
    }

    /// Whether every entry of `translator`'s table is the empty one.
    fn table_is_empty(translator: &Translator<Armv8m, FlashChip>) -> bool {
        let empty = translator.engine.arena.base() as u64;
        translator
            .engine
            .stack
            .context()
            .table
            .iter()
            .all(|e| (e.pc, e.code) == (0, empty))
    }

    /// `BX lr` (§C2.4.29) at 0 to itself, its core with `cycles` to run: an indirect exit to pc 0, the pc of an empty
    /// entry.
    fn branch_to_0(cycles: u64) -> Core<Armv8m, Bus<FlashChip>> {
        let mut core = core(&[0x4770], cycles);
        core.state.lr = 1;
        core
    }

    #[test]
    fn a_new_table_is_empty_before_and_after_the_stubs_and_a_branch_to_0_misses_it() {
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        assert!(table_is_empty(&translator));
        let mut core = branch_to_0(10);
        translator.engine.stubs(&core.isa);
        assert!(table_is_empty(&translator));
        assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
        assert_eq!(translator.engine.stats.misses, 1);
        assert!(!table_is_empty(&translator));
    }

    #[test]
    fn a_flush_empties_the_table_and_a_branch_to_0_misses_it_again() {
        let mut translator = Translator::<Armv8m, FlashChip>::new().expect("the translator builds");
        assert_eq!(translator.run(&mut branch_to_0(10)), RunEnd::BudgetSpent);
        assert!(!table_is_empty(&translator));
        translator.engine.flush();
        assert!(table_is_empty(&translator));
        assert_eq!(translator.run(&mut branch_to_0(10)), RunEnd::BudgetSpent);
        assert_eq!(translator.engine.stats.misses, 2);
    }
}

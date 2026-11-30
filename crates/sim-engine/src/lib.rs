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
//! a direct exit at its first use, which Rust patches to its target, or an indirect exit the table misses, which
//! Rust fills. A full arena, or a core with another region layout, flushes the cache.
//!
//! ```
//! use core::num::NonZeroUsize;
//!
//! use sim::memory::{Access, AddressSpaceBuilder};
//! use sim::time::{CycleAt, Cycles1};
//! use sim::{Core, CycleBudget, RunEnd};
//! use sim_engine::Translator;
//! use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};
//!
//! let priority_bits = PriorityBits::Four;
//! let isa = Armv8m::new(Armv8mConfig { priority_bits, dsp: true }, |_| Cycles1::ONE)?;
//! // MOVS r0, #42; ADDS r0, #1; B .
//! let code = [0x202A_u16, 0x3001, 0xE7FE].iter().flat_map(|h| h.to_le_bytes()).collect();
//! let mut builder = AddressSpaceBuilder::new();
//! builder.region(0, Access::ReadOnly, code)?;
//! let state = Armv8mState { t: 1, ..Armv8mState::default() };
//! let budget = CycleBudget::new(CycleAt::new(1));
//! let mut core = Core { isa, state, address_space: builder.build(), budget };
//! let mut translator = Translator::new()?;
//! assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
//! assert_eq!((core.state.pc, core.state.r[0]), (4, 43));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

mod arena;
mod cache;
mod native;
mod stubs;

use core::marker::PhantomData;
use std::io;

use sim::memory::{AddressSpace, Fault};
use sim::time::CycleCount;
use sim::{BlockKey, BlockOut, Core, ExitReason, Layout, RegionLayout, RunEnd, Translate};

use __private::Stats;
use arena::Arena;
use cache::TranslationCache;
use native::{Context, Entry};
use stubs::Stubs;

/// The bytes of the default arena.
const ARENA: usize = 64 << 20;

/// The fewest bytes a block takes in the arena, aligned to 16: its exit alone, a raise (57 bytes) or a direct exit. The
/// translation cache reserves room for an arena of such blocks, so a block's entry never grows it.
const SMALLEST_BLOCK: usize = 64;

/// What only the engine's tests and the translator's profile use (translator.md, "Public API";
/// specs/planned/vectors-and-speed/overhead-profile.md).
#[doc(hidden)]
pub mod __private {
    use core::ops::Range;
    use std::io;

    use sim::Translate;

    use crate::Translator;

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
        /// Flushes of the cache: a full arena or another region layout.
        pub flushes: u64,
    }

    /// A translator whose arena holds `bytes`, at least 1 MiB and less than 2 GiB: the test seam of a full arena.
    ///
    /// # Errors
    /// [`io::ErrorKind::InvalidInput`] for an arena outside those bounds; as [`Translator::new`].
    pub fn with_arena<I: Translate>(bytes: usize) -> io::Result<Translator<I>> {
        Translator::with_arena(bytes)
    }

    /// What `translator` did so far.
    #[must_use]
    pub const fn stats<I: Translate>(translator: &Translator<I>) -> Stats {
        translator.stats
    }

    /// The host addresses of the arena's code: the test seam of its protection.
    #[must_use]
    pub fn code_range<I: Translate>(translator: &Translator<I>) -> Range<usize> {
        translator.arena.base()..translator.arena.next()
    }

    /// A cached block: its code's host addresses, its guest pc, and a copy of its code bytes.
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
    pub fn blocks<I: Translate>(translator: &Translator<I>) -> Vec<BlockInfo> {
        let (base, code) = (translator.arena.base(), translator.arena.code());
        let mut starts: Vec<(usize, u32)> = translator
            .cache
            .iter()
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

/// The translator of the ISA `I`: its arena, its blocks, and its context.
///
/// One translator runs the cores of one ISA value: its blocks are compiled for the `Translate` value of the core it
/// first runs (its costs, its block cap, its resolutions of the UNPREDICTABLE cases), and it runs another core's code
/// with them. A core of another ISA value needs a translator of its own; nothing checks it.
#[derive(Debug)]
pub struct Translator<I: Translate> {
    arena: Arena,
    context: Box<Context>,
    stubs: Option<Stubs>,
    /// The host address of the miss stub, where an empty entry of the indirect table leads.
    miss: usize,
    /// The block every block is written into, with the layout the cached blocks were compiled for, outside a run.
    out: Option<BlockOut>,
    cache: TranslationCache,
    stats: Stats,
    isa: PhantomData<fn() -> I>,
}

impl<I: Translate> Translator<I> {
    /// A translator with an empty arena of the default size, 64 MiB.
    ///
    /// # Errors
    /// [`io::ErrorKind::Unsupported`] on a host without BMI2; the error of the mapping of the arena.
    pub fn new() -> io::Result<Self> {
        Self::with_arena(ARENA)
    }

    /// A translator whose arena holds `bytes`.
    fn with_arena(bytes: usize) -> io::Result<Self> {
        __private::require_bmi2(std::arch::is_x86_feature_detected!("bmi2"))
            .and_then(|()| Arena::new(bytes))
            .map(|arena| Self {
                arena,
                context: Context::new(),
                stubs: None,
                miss: 0,
                out: None,
                cache: TranslationCache::with_capacity(bytes / SMALLEST_BLOCK),
                stats: Stats::default(),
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
        self.arena.fix();
        self.miss = self.arena.base() + stubs.miss;
        self.context.table.fill(Entry::new(0, self.miss));
        self.stubs = Some(stubs);
        stubs
    }

    /// The layout of `space` for `isa`: the context's offsets, the stubs, and the regions the context can hold.
    fn layout_of(&self, isa: &I, stubs: Stubs, space: &mut AddressSpace) -> Layout {
        let base = self.arena.base();
        Layout {
            budget: native::BUDGET,
            pc: native::PC,
            reason: native::REASON,
            patch: native::PATCH,
            table: native::TABLE_AT,
            table_mask: native::TABLE_MASK,
            exit: base + stubs.exit,
            slow_load: native::slow_load_address(),
            slow_store: native::slow_store_address(),
            saved: isa
                .save_map()
                .iter()
                .copied()
                .filter(|r| !r.host().callee_saved())
                .collect(),
            regions: space
                .host_regions()
                .take(native::REGIONS)
                .enumerate()
                .map(|(i, r)| RegionLayout {
                    base: r.base,
                    len: u32::try_from(r.len).unwrap_or(u32::MAX),
                    access: r.access,
                    host: native::region(i),
                })
                .collect(),
        }
    }

    /// Whether `out` was written for the regions of `space`; compared without allocating.
    fn compiled_for(out: &BlockOut, space: &mut AddressSpace) -> bool {
        let mut regions = space.host_regions().take(native::REGIONS);
        let same = out.regions().iter().all(|r| {
            regions.next().is_some_and(|h| {
                (h.base, h.access, u32::try_from(h.len).unwrap_or(u32::MAX))
                    == (r.base, r.access, r.len)
            })
        });
        same && regions.next().is_none()
    }

    /// Forgets every block: the arena after the stubs, the cache, and the indirect table.
    fn flush(&mut self) {
        self.arena.reset();
        self.cache.clear();
        self.context.table.fill(Entry::new(0, self.miss));
        self.stats.flushes += 1;
    }

    /// The block the core's blocks are written into: the one the cached blocks were written with, else, after a
    /// flush, a new one with the layout of the core's regions.
    fn out(&mut self, core: &mut Core<I>, stubs: Stubs) -> BlockOut {
        match self.out.take() {
            Some(out) if Self::compiled_for(&out, &mut core.address_space) => out,
            old => {
                if old.is_some() {
                    self.flush();
                }
                BlockOut::new(self.layout_of(&core.isa, stubs, &mut core.address_space))
            }
        }
    }

    /// The code of the block at `key`, written into `out` at its first execution: code that runs at any address.
    fn block(&mut self, core: &Core<I>, out: &mut BlockOut, key: BlockKey) -> Result<usize, Fault> {
        if let Some(at) = self.cache.get(key) {
            return Ok(at);
        }
        out.clear();
        Translate::translate(&core.isa, &core.address_space, key, out)?;
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: block-labels-resolve (every label a block's code jumps to is defined in \
                      it, by the ISA's emitter or by the block's exits)"
        )]
        let bytes = out.finish().expect("the block's labels resolve");
        if !self.arena.fits(bytes.len()) {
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
        let at = self.arena.base() + self.arena.place(bytes);
        self.stats.blocks += 1;
        self.cache.insert(key, at);
        Ok(at)
    }

    /// Runs `core` with the code written into `out`, entered through the stub at `entry`.
    fn run_with(&mut self, core: &mut Core<I>, out: &mut BlockOut, entry: *const u8) -> RunEnd {
        loop {
            if !core.budget.has_time() {
                return RunEnd::BudgetSpent;
            }
            let key = core.isa.key(&core.state);
            let block = match self.block(core, out, key) {
                Ok(block) => block,
                Err(fault) => return RunEnd::Fault { pc: key.pc, fault },
            };
            if let Some(end) = self.enter(core, out, entry, block) {
                return end;
            }
        }
    }

    /// Runs the code at `block` from Rust until it returns; the end of the run, or `None` to go on.
    fn enter(
        &mut self,
        core: &mut Core<I>,
        out: &mut BlockOut,
        entry: *const u8,
        block: usize,
    ) -> Option<RunEnd> {
        let left = core.budget.deadline().get() - core.budget.now().get();
        let start = i64::try_from(left - 1).unwrap_or(i64::MAX);
        let context = &mut *self.context;
        context.budget = start;
        // The regions' host addresses first, through the reference; then the raw pointers the code runs with, which
        // no later use of the reference invalidates.
        for (host, region) in context
            .regions
            .iter_mut()
            .zip(core.address_space.host_regions())
        {
            *host = region.addr as u64;
        }
        context.state = (&raw mut core.state).cast();
        context.space = &raw mut core.address_space;
        native::enter(self.arena.memory(), entry, context, block);
        self.stats.entries += 1;
        core.budget
            .charge(CycleCount::new(start.abs_diff(self.context.budget)));
        I::set_pc(&mut core.state, self.context.pc);
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: exit-reason-word (the exits and the stubs write only ExitReason words)"
        )]
        let reason =
            ExitReason::try_from(self.context.reason).expect("the exit wrote an exit reason");
        self.exited(core, out, reason)
    }

    /// What the run does after an exit for `reason`.
    fn exited(&mut self, core: &Core<I>, out: &mut BlockOut, reason: ExitReason) -> Option<RunEnd> {
        let pc = self.context.pc;
        match reason {
            ExitReason::Unchained => self.chain(core, out, pc),
            ExitReason::Miss => self.fill(core, out, pc),
            reason => ended(reason, pc, self.context.fault),
        }
    }

    /// Patches the unchained exit the context names to the block of the state, unless finding it flushed the arena.
    fn chain(&mut self, core: &Core<I>, out: &mut BlockOut, pc: u32) -> Option<RunEnd> {
        // The exit leaves the address past its jump; the displacement is the jump's last 4 bytes.
        let (field, flushes) = (self.context.patch - 4, self.stats.flushes);
        match self.block(core, out, core.isa.key(&core.state)) {
            Ok(target) if self.stats.flushes == flushes => {
                self.arena.patch(field, target);
                self.stats.patches += 1;
                None
            }
            Ok(_) => None,
            Err(fault) => Some(RunEnd::Fault { pc, fault }),
        }
    }

    /// Fills the table's entry of `pc` with the block of the state.
    fn fill(&mut self, core: &Core<I>, out: &mut BlockOut, pc: u32) -> Option<RunEnd> {
        self.stats.misses += 1;
        match self.block(core, out, core.isa.key(&core.state)) {
            Ok(target) => {
                let slot = (pc >> 1) as usize & (native::TABLE - 1);
                self.context.table[slot] = Entry::new(pc, target);
                None
            }
            Err(fault) => Some(RunEnd::Fault { pc, fault }),
        }
    }
}

/// How the run ends after an exit for `reason` at `pc` that needs no block, `fault` the context's; `None` for a
/// lookup, after which the run goes on. One function for every ISA, not one per `Translator<I>`.
fn ended(reason: ExitReason, pc: u32, fault: Fault) -> Option<RunEnd> {
    match reason {
        ExitReason::Stop => Some(RunEnd::BudgetSpent),
        ExitReason::Raise => Some(RunEnd::Sync),
        ExitReason::Breakpoint => Some(RunEnd::Breakpoint { pc }),
        ExitReason::Fault => Some(RunEnd::Fault { pc, fault }),
        ExitReason::Lookup | ExitReason::Unchained | ExitReason::Miss => None,
    }
}

impl<I: Translate> Translator<I> {
    /// Runs `core` from its pc until its budget is spent at a block boundary, a raise, a breakpoint, or a fault.
    pub fn run(&mut self, core: &mut Core<I>) -> RunEnd {
        self.arena.memory().arm();
        let stubs = self.stubs(&core.isa);
        let mut out = self.out(core, stubs);
        let entry = self.arena.at(stubs.entry);
        let end = self.run_with(core, &mut out, entry);
        self.out = Some(out);
        end
    }
}

/// The `written` flag through a run's steps (specs/planned/vectors-and-speed/two-maps.md, "Tests that decide done").
#[cfg(test)]
mod tests {
    use sim::CycleBudget;
    use sim::memory::{Access, AddressSpaceBuilder};
    use sim::time::{CycleAt, Cycles1};
    use sim_isa_armv8m::{Armv8m, Armv8mConfig, Armv8mState, PriorityBits};

    use super::*;

    /// A core at the start of `code` with `cycles` to run, each instruction a cycle.
    fn core(code: &[u16], cycles: u64) -> Core<Armv8m> {
        let priority_bits = PriorityBits::Four;
        let config = Armv8mConfig {
            priority_bits,
            dsp: true,
        };
        let isa = Armv8m::new(config, |_| Cycles1::ONE).unwrap();
        let bytes = code.iter().flat_map(|h| h.to_le_bytes()).collect();
        let mut builder = AddressSpaceBuilder::new();
        builder.region(0, Access::ReadOnly, bytes).unwrap();
        Core {
            isa,
            state: Armv8mState {
                t: 1,
                ..Armv8mState::default()
            },
            address_space: builder.build(),
            budget: CycleBudget::new(CycleAt::new(cycles)),
        }
    }

    #[test]
    fn the_stubs_and_a_patch_set_the_written_flag_and_an_entry_clears_it() {
        // ADDS r0, #1 (T2, §C2.4.5) and B back to it (T2, §C2.4.19).
        let mut core = core(&[0x3001, 0xE7FD], 1000);
        let mut translator = Translator::new().unwrap();
        let stubs = translator.stubs(&core.isa);
        assert!(translator.arena.written());
        let mut out = translator.out(&mut core, stubs);
        let key = core.isa.key(&core.state);
        let block = translator.block(&core, &mut out, key).unwrap();
        let entry = translator.arena.at(stubs.entry);
        // The block's back edge leaves at its first use: its patch writes after the entry.
        let end = translator.enter(&mut core, &mut out, entry, block);
        assert_eq!((end, translator.stats.patches), (None, 1));
        assert!(translator.arena.written());
        // The chained loop runs to its stop, and nothing writes.
        let end = translator.enter(&mut core, &mut out, entry, block);
        assert_eq!(end, Some(RunEnd::BudgetSpent));
        assert!(!translator.arena.written());
    }

    #[test]
    fn a_miss_of_a_cached_block_leaves_the_written_flag_clear() {
        // BX lr (§C2.4.29) to itself.
        let mut core = core(&[0x4770], 1000);
        core.state.lr = 1;
        let mut translator = Translator::new().unwrap();
        let stubs = translator.stubs(&core.isa);
        let mut out = translator.out(&mut core, stubs);
        let key = core.isa.key(&core.state);
        let block = translator.block(&core, &mut out, key).unwrap();
        let entry = translator.arena.at(stubs.entry);
        let end = translator.enter(&mut core, &mut out, entry, block);
        assert_eq!((end, translator.stats.misses), (None, 1));
        assert!(!translator.arena.written());
        // The next entry of the run follows no write, and the filled table leads it to the stop.
        let end = translator.enter(&mut core, &mut out, entry, block);
        assert_eq!(end, Some(RunEnd::BudgetSpent));
        assert!(!translator.arena.written());
    }

    #[test]
    fn a_run_s_start_arms_the_flag_and_its_first_entry_clears_it() {
        // ADDS r0, #1; B back to it.
        let mut core = core(&[0x3001, 0xE7FD], 1000);
        let mut translator = Translator::new().unwrap();
        assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
        assert!(!translator.arena.written());
        // A run whose budget is spent enters nothing: the flag stays as its start left it.
        let warm = translator.stats;
        assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
        assert_eq!(translator.stats, warm);
        assert!(translator.arena.written());
        // A run over the warm cache writes nothing: its one entry clears the flag.
        core.budget.set_deadline(CycleAt::new(10_000));
        assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
        let entries = warm.entries + 1;
        assert_eq!(translator.stats, Stats { entries, ..warm });
        assert!(!translator.arena.written());
    }

    /// Within one run: a run's start arms the flag.
    #[test]
    fn the_steady_state_leaves_the_written_flag_clear() {
        // ADDS r0, #1; B back to it.
        let mut core = core(&[0x3001, 0xE7FD], 1000);
        let mut translator = Translator::new().unwrap();
        assert_eq!(translator.run(&mut core), RunEnd::BudgetSpent);
        let stats = translator.stats;
        // Every step of a run before an entry, over a warm cache, but its arming: none writes.
        let stubs = translator.stubs(&core.isa);
        let mut out = translator.out(&mut core, stubs);
        let key = core.isa.key(&core.state);
        translator.block(&core, &mut out, key).unwrap();
        assert!(!translator.arena.written());
        assert_eq!(translator.stats, stats);
    }
}

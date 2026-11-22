//! The recorder (profiling.md "Choosing the instantiation", "Code hooks"): what a machine records, chosen at build and
//! never switched. A counting recorder counts the run counters ([`Counter`]); a full one also times frames and counts
//! the entries and fast accesses of every translation. The counts are words of one cell block that generated code
//! adds to through its code hooks and the machine through [`Counts`].

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use sim_engine::{Action, Actions, CellBlock, CodeHooks, NoHooks, Site, Unit};
use sim_host::host_ticks;
use sim_profile::{Counter, RunCounts};

/// What a machine records, for its whole life from build on.
///
/// Given by [`BuildOptions::profiler`](crate::BuildOptions::profiler): nothing ([`Recorder::off`], the default), the
/// run counters ([`Recorder::counting`]), or the counters and the profile ([`Recorder::full`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Recorder(Kind);

/// The variants of a recorder; which instantiation of the run code a slice runs (`EngineExecutor::slice`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Kind {
    /// Nothing recorded: the production code.
    #[default]
    Off,
    /// The run counters.
    Counting,
    /// The run counters, the frames and the counts of each translation.
    Full,
}

impl Recorder {
    /// Records nothing: the production code, the counts stay 0.
    #[must_use]
    pub const fn off() -> Self {
        Self(Kind::Off)
    }

    /// Counts the run counters ([`Profiler::counts`](crate::Profiler::counts)), blocks entered by chaining included.
    #[must_use]
    pub const fn counting() -> Self {
        Self(Kind::Counting)
    }

    /// Counts and profiles: the run counters, the frames of host time and the counts of each translation
    /// ([`Profiler::collect`](crate::Profiler::collect)).
    #[must_use]
    pub const fn full() -> Self {
        Self(Kind::Full)
    }

    /// The variant.
    pub(crate) const fn kind(self) -> Kind {
        self.0
    }

    /// What the recorder starts with at build: the counts, the code hooks of the engine and, for a full recorder,
    /// the counts of each translation (the same as the hooks').
    pub(crate) fn start(self) -> (Counts, Arc<dyn CodeHooks>, Option<Arc<Translations>>) {
        let counts = Counts::new(self.0 != Kind::Off);
        match self.0 {
            Kind::Off => (counts, Arc::new(NoHooks), None),
            Kind::Counting => {
                let hooks = Arc::new(Counting(counts.clone()));
                (counts, hooks, None)
            }
            Kind::Full => {
                let translations = Arc::new(Translations::new(counts.clone()));
                (
                    counts,
                    Arc::clone(&translations) as Arc<dyn CodeHooks>,
                    Some(translations),
                )
            }
        }
    }
}

/// Cells of the counts' block besides the counters: the PC of the last slow call (a full recorder's `SlowCall` site).
const SLOW_PC: usize = Counter::COUNT;

/// The run counters of a machine: a handle of the recorder's cell block. Two forms of the same add: [`Counts::add`]
/// where the instantiation is known to count (`ProfileHooks::counter`), [`Counts::count`] where no instantiation
/// reaches (behind `dyn`, outside slices): one branch on whether the recorder counts.
#[derive(Clone, Debug)]
pub(crate) struct Counts {
    cells: Arc<CellBlock>,
    /// The recorder counts (not [`Recorder::off`]).
    on: bool,
}

impl Counts {
    /// The counts of a recorder that is off (nothing counts).
    pub(crate) fn off() -> Self {
        Self::new(false)
    }

    /// The counts of a counting recorder, for tests of what counts.
    #[cfg(test)]
    pub(crate) fn counting() -> Self {
        Self::new(true)
    }

    /// Counts at zero; `on` if the recorder counts.
    fn new(on: bool) -> Self {
        Self {
            cells: CellBlock::new(SLOW_PC + 1),
            on,
        }
    }

    /// Adds `n` to `counter` (an instantiation that counts).
    #[inline]
    pub(crate) fn add(&self, counter: Counter, n: u64) {
        self.cells.add(counter.index(), n);
    }

    /// Adds `n` to `counter` if the recorder counts.
    #[inline]
    pub(crate) fn count(&self, counter: Counter, n: u64) {
        if self.on {
            self.add(counter, n);
        }
    }

    /// The value of `counter` now.
    pub(crate) fn get(&self, counter: Counter) -> u64 {
        self.cells.get(counter.index()).unwrap_or(0)
    }

    /// Every counter now; `blocks` with the blocks entered by chaining.
    pub(crate) fn run_counts(&self) -> RunCounts {
        let mut counts = RunCounts(Counter::ALL.map(|c| self.get(c)));
        counts.0[Counter::Blocks.index()] += self.get(Counter::Chained);
        counts
    }

    /// The PC the last slow call's site set (a full recorder; 0 before the first).
    pub(crate) fn slow_pc(&self) -> u32 {
        let pc = self.cells.get(SLOW_PC).unwrap_or(0);
        u32::try_from(pc).unwrap_or(0)
    }

    /// The `Add(n)` action on `counter`'s cell.
    fn add_action(&self, counter: Counter, n: u64) -> Option<Action> {
        CellBlock::cell(&self.cells, counter.index()).map(|cell| Action::Add(cell, n))
    }
}

/// The code hooks of a counting recorder: a chained transition counts.
struct Counting(Counts);

impl CodeHooks for Counting {
    fn at(&self, site: Site, out: &mut Actions) {
        if let Site::Chained { .. } = site {
            out.extend(self.0.add_action(Counter::Chained, 1));
        }
    }

    fn installed(&self, _: Unit, _: u32, _: u64) {}

    fn worker_clock(&self) -> Option<fn() -> u64> {
        None
    }
}

/// The cells of a translation's slot, in slot order.
#[derive(Clone, Copy)]
enum Field {
    Entries,
    FastLoads,
    FastStores,
    /// Cycles of the instructions that early exits skipped.
    Skipped,
}

/// Cells per slot.
const FIELDS: usize = 4;
/// Slots per chunk of the arena.
const CHUNK: usize = 1024;

/// What a translation counted, by its start PC (profiling.md "Code hooks").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Counted {
    /// Times a block starting here ran compiled (a block, or the head of a loop-region member).
    pub(crate) entries: u64,
    /// Loads and stores that took the fast path (compiled or interpreted).
    pub(crate) fast_loads: u64,
    pub(crate) fast_stores: u64,
    /// The estimate's weight: entries times hot-path instructions, less the share of the skipped cycles.
    pub(crate) weight: u64,
}

/// A translation's slot: its cells (in its chunk, from `first`), its block's start PC, and what its installs said.
struct Slot {
    /// The chunk that holds the slot's cells; it keeps the chunk alive.
    chunk: Arc<CellBlock>,
    /// The slot's first cell in `chunk`.
    first: usize,
    start: u32,
    /// Hot-path instructions of an entry (summed over its installs: a block's own code and a region's share).
    hot: u64,
    /// Cycles of the block (summed as `hot`).
    cycles: u64,
}

impl Slot {
    /// The cell of `field`.
    fn cell(&self, field: Field) -> Option<sim_engine::Cell> {
        CellBlock::cell(&self.chunk, self.first + field as usize)
    }

    /// The value of `field`.
    fn get(&self, field: Field) -> u64 {
        self.cell(field).map_or(0, |c| c.get())
    }
}

/// The arena: chunks of slots that never move (each slot holds its own), and the slots by unit identity.
struct Arena {
    /// The chunk new slots go into: empty before the first slot, a new one at every [`CHUNK`]th.
    chunk: Arc<CellBlock>,
    slots: BTreeMap<u64, Slot>,
}

impl Default for Arena {
    fn default() -> Self {
        Self {
            chunk: CellBlock::new(0),
            slots: BTreeMap::new(),
        }
    }
}

impl Arena {
    /// The slot of `unit`, made on first ask.
    fn slot(&mut self, unit: Unit) -> &mut Slot {
        let next = self.slots.len();
        let chunk = &mut self.chunk;
        self.slots.entry(unit.id).or_insert_with(|| {
            if next.is_multiple_of(CHUNK) {
                *chunk = CellBlock::new(CHUNK * FIELDS);
            }
            Slot {
                chunk: Arc::clone(chunk),
                first: (next % CHUNK) * FIELDS,
                start: unit.start,
                hot: 0,
                cycles: 0,
            }
        })
    }
}

/// The code hooks of a full recorder (profiling.md "Code hooks"): the counting hooks' chained transitions, the slow
/// call's PC, and per translation a slot of its own for its entries, fast accesses and the cycles its early exits
/// skipped; at install it keeps the translation's hot instructions and cycles, the weight of its entries.
pub(crate) struct Translations {
    counts: Counts,
    arena: Mutex<Arena>,
}

impl Translations {
    fn new(counts: Counts) -> Self {
        Self {
            counts,
            arena: Mutex::new(Arena::default()),
        }
    }

    fn arena(&self) -> std::sync::MutexGuard<'_, Arena> {
        self.arena.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// What the translations counted, by start PC (ascending; several translations of one PC add up).
    pub(crate) fn counted(&self) -> BTreeMap<u32, Counted> {
        let arena = self.arena();
        let mut by_pc: BTreeMap<u32, Counted> = BTreeMap::new();
        for slot in arena.slots.values() {
            let entries = slot.get(Field::Entries);
            let skipped = slot.get(Field::Skipped);
            let c = by_pc.entry(slot.start).or_default();
            c.entries += entries;
            c.fast_loads += slot.get(Field::FastLoads);
            c.fast_stores += slot.get(Field::FastStores);
            c.weight += executed_weight(entries, skipped, slot.hot, slot.cycles);
        }
        by_pc
    }
}

impl CodeHooks for Translations {
    fn at(&self, site: Site, out: &mut Actions) {
        let field = match site {
            Site::Chained { .. } => {
                out.extend(self.counts.add_action(Counter::Chained, 1));
                return;
            }
            Site::SlowCall { pc, .. } => {
                let cell = CellBlock::cell(&self.counts.cells, SLOW_PC);
                out.extend(cell.map(|c| Action::Set(c, u64::from(pc))));
                return;
            }
            Site::BlockEntry { unit } | Site::MemberEntry { unit, .. } => (unit, Field::Entries, 1),
            Site::FastAccess { unit, store: false } => (unit, Field::FastLoads, 1),
            Site::FastAccess { unit, store: true } => (unit, Field::FastStores, 1),
            Site::EarlyExit {
                unit,
                skipped_cycles,
                ..
            } => (unit, Field::Skipped, skipped_cycles),
        };
        let (unit, field, n) = field;
        let mut arena = self.arena();
        out.extend(arena.slot(unit).cell(field).map(|c| Action::Add(c, n)));
    }

    fn installed(&self, unit: Unit, hot: u32, cycles: u64) {
        let mut arena = self.arena();
        let slot = arena.slot(unit);
        slot.hot += u64::from(hot);
        slot.cycles += cycles;
    }

    fn worker_clock(&self) -> Option<fn() -> u64> {
        Some(host_ticks)
    }

    /// A full profile counts every image-served access at its own PC, so the slow path serves each one
    /// (profiling.md "MMIO and slow-path reasons").
    fn plans_image(&self) -> bool {
        false
    }
}

/// The weight of `entries` entries of a block of `cycles` cycles and `hot` hot-path instructions per entry, less the
/// share of the `skipped` cycles of instructions that early exits did not run (profiling.md "The estimate for
/// generated code").
fn executed_weight(entries: u64, skipped: u64, hot: u64, cycles: u64) -> u64 {
    let not_run = (skipped * hot).checked_div(cycles).unwrap_or(0);
    (entries * hot).saturating_sub(not_run)
}

#[cfg(test)]
#[path = "recorder_tests.rs"]
mod tests;

impl Default for Counts {
    /// [`Counts::off`].
    fn default() -> Self {
        Self::off()
    }
}

/// A full recorder's use of the heap tally (profiling.md "Heap allocations"): opened while the machine lives, closed
/// when it goes, so that every frame is charged the allocations made while it was innermost.
#[derive(Debug)]
pub(crate) struct Attribution(());

impl Attribution {
    /// Opens the tally of this machine.
    pub(crate) fn open() -> Self {
        sim_engine::set_attribution(true);
        Self(())
    }
}

impl Drop for Attribution {
    fn drop(&mut self) {
        sim_engine::set_attribution(false);
    }
}

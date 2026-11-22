//! What the tests of the engine and of its users count of the engine's work (the product counts it in the machine's
//! recorder, profiling.md "Code hooks"): the probes of a thread's runs, which a test environment hands to [`probe`],
//! and the chained transitions, which [`ChainCount`] code hooks add up in a cell. Not part of the engine's API.
#![forbid(unsafe_code)]

use std::cell::RefCell;
use std::sync::Arc;

use crate::env::EngineProbe;
use crate::hooks::{Action, Actions, CellBlock, CodeHooks, Site, Unit};

/// The counts of the probes this thread's runs sent to [`probe`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    /// Blocks entered: by the dispatcher ([`EngineProbe::Ran`]), and by chaining in a tally of [`ChainCount::tally`].
    pub blocks: u64,
    /// Blocks entered by chaining ([`ChainCount::tally`]; 0 in [`tally`]).
    pub chained: u64,
    /// Runs and steps that ended.
    pub runs: u64,
    /// Blocks translated.
    pub translations: u64,
    /// Code-cache flushes during runs.
    pub flushes: u64,
    /// Slow loads, slow stores and helper calls ([`EngineProbe::At`]).
    pub slow_loads: u64,
    pub slow_stores: u64,
    pub helper_calls: u64,
    /// Accesses the slow path served from a register image ([`EngineProbe::ImageServed`]).
    pub image_served: u64,
    /// Blocks the interpreter ran.
    pub interpreted: u64,
    /// The loop-region former's counts ([`crate::LoopRegionStats::counts`]), summed.
    pub loop_regions: [u64; 21],
}

impl Tally {
    /// What was counted after `before` (field by field).
    #[must_use]
    pub fn since(&self, before: &Self) -> Self {
        let mut loop_regions = self.loop_regions;
        for (n, b) in loop_regions.iter_mut().zip(before.loop_regions) {
            *n -= b;
        }
        Self {
            blocks: self.blocks - before.blocks,
            chained: self.chained - before.chained,
            runs: self.runs - before.runs,
            translations: self.translations - before.translations,
            flushes: self.flushes - before.flushes,
            slow_loads: self.slow_loads - before.slow_loads,
            slow_stores: self.slow_stores - before.slow_stores,
            helper_calls: self.helper_calls - before.helper_calls,
            image_served: self.image_served - before.image_served,
            interpreted: self.interpreted - before.interpreted,
            loop_regions,
        }
    }

    /// Adds what `probe` reports.
    pub fn count(&mut self, probe: EngineProbe<'_>) {
        match probe {
            EngineProbe::Open(crate::EngineFrame::Interpret { .. }) => self.interpreted += 1,
            EngineProbe::At { call } => match call {
                crate::SlowCall::Load => self.slow_loads += 1,
                crate::SlowCall::Store => self.slow_stores += 1,
                crate::SlowCall::Helper => self.helper_calls += 1,
            },
            EngineProbe::ImageServed { .. } => self.image_served += 1,
            EngineProbe::Translated => self.translations += 1,
            EngineProbe::Flushed => self.flushes += 1,
            EngineProbe::Ran { dispatched } => {
                self.blocks += dispatched;
                self.runs += 1;
            }
            EngineProbe::Formed(stats) => {
                for (sum, n) in self.loop_regions.iter_mut().zip(stats.counts()) {
                    *sum += n;
                }
            }
            EngineProbe::Open(_) | EngineProbe::Close(_) | EngineProbe::Served { .. } => {}
        }
    }
}

thread_local! {
    static TALLY: RefCell<Tally> = RefCell::new(Tally::default());
}

/// Counts `probe` in this thread's tally (what a test environment's [`crate::Env::probe`] calls).
pub fn probe(probe: EngineProbe<'_>) {
    TALLY.with(|t| t.borrow_mut().count(probe));
}

/// Starts this thread's tally again from zero (a test's helper that makes an engine calls it, so that the tally is
/// that engine's while it is the only one that runs).
pub fn reset() {
    TALLY.with(|t| *t.borrow_mut() = Tally::default());
}

/// This thread's tally so far.
#[must_use]
pub fn tally() -> Tally {
    TALLY.with(|t| *t.borrow())
}

/// Code hooks that count chained transitions (the `Chained` site) in a cell, and nothing else.
#[derive(Debug)]
pub struct ChainCount {
    cells: Arc<CellBlock>,
}

impl ChainCount {
    /// Hooks with a count of 0.
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            cells: CellBlock::new(1),
        })
    }

    /// The chained transitions counted so far.
    #[must_use]
    pub fn chained(&self) -> u64 {
        self.cells.get(0).unwrap_or(0)
    }

    /// This thread's [`tally`] with the chained transitions of these hooks (in `chained` and in `blocks`).
    #[must_use]
    pub fn tally(&self) -> Tally {
        let tally = tally();
        let chained = self.chained();
        Tally {
            blocks: tally.blocks + chained,
            chained,
            ..tally
        }
    }
}

impl CodeHooks for ChainCount {
    fn at(&self, site: Site, out: &mut Actions) {
        if let (Site::Chained { .. }, Some(cell)) = (site, CellBlock::cell(&self.cells, 0)) {
            out.push(Action::Add(cell, 1));
        }
    }

    fn installed(&self, _: Unit, _: u32, _: u64) {}

    fn worker_clock(&self) -> Option<fn() -> u64> {
        None
    }
}

/// Hooks that add nothing ([`crate::NoHooks`]), as the engine takes them.
#[must_use]
pub fn no_hooks() -> Arc<dyn CodeHooks> {
    Arc::new(crate::NoHooks)
}

/// Code hooks that act at every site, each kind of site counting into a cell of its own.
///
/// A `SlowCall` site also sets the last cell to its PC ([`EverySite::count`]). For tests that the actions of any site
/// change no behavior.
#[derive(Debug)]
pub struct EverySite {
    cells: Arc<CellBlock>,
}

/// The kinds of site of [`EverySite`], in cell order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SiteKind {
    BlockEntry,
    MemberEntry,
    FastLoad,
    FastStore,
    SlowCall,
    /// Adds the skipped cycles.
    EarlyExit,
    Chained,
    /// Set to the PC of the last slow call.
    SlowPc,
}

impl EverySite {
    /// Hooks with every count 0.
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            cells: CellBlock::new(8),
        })
    }

    /// What the sites of `kind` counted.
    #[must_use]
    pub fn count(&self, kind: SiteKind) -> u64 {
        self.cells.get(kind as usize).unwrap_or(0)
    }
}

impl CodeHooks for EverySite {
    fn at(&self, site: Site, out: &mut Actions) {
        let cell = |kind: SiteKind| CellBlock::cell(&self.cells, kind as usize);
        let (kind, by) = match site {
            Site::BlockEntry { .. } => (SiteKind::BlockEntry, 1),
            Site::MemberEntry { .. } => (SiteKind::MemberEntry, 1),
            Site::FastAccess { store: false, .. } => (SiteKind::FastLoad, 1),
            Site::FastAccess { store: true, .. } => (SiteKind::FastStore, 1),
            Site::SlowCall { pc, .. } => {
                out.extend(cell(SiteKind::SlowPc).map(|c| Action::Set(c, u64::from(pc))));
                (SiteKind::SlowCall, 1)
            }
            Site::EarlyExit { skipped_cycles, .. } => (SiteKind::EarlyExit, skipped_cycles),
            Site::Chained { .. } => (SiteKind::Chained, 1),
        };
        out.extend(cell(kind).map(|c| Action::Add(c, by)));
    }

    fn installed(&self, _: Unit, _: u32, _: u64) {}

    fn worker_clock(&self) -> Option<fn() -> u64> {
        None
    }
}

/// Does what compiled code does for each of `actions` (for tests of hooks outside the engine); how many there were.
#[must_use]
pub fn run_actions(actions: &Actions) -> usize {
    for action in actions.as_slice() {
        action.run();
    }
    actions.as_slice().len()
}

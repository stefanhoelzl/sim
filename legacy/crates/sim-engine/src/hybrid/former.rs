//! Loop regions (crate docs "Loop regions"): the observation on interpreted dispatches and the former on the main
//! thread, with its counters ([`LoopRegionStats`]). The engine compiles the region the former returns
//! (`Engine::adopt`) only with `EngineConfig::regions`; otherwise the former only counts.
//!
//! - Observation ([`Observer`]): an interpreted dispatch of a whole block with background compilation notes the
//!   block the dispatcher ran just before it in the same run, if that one was interpreted too. Interpreted blocks
//!   are never linked, so that block is its predecessor; a compiled predecessor (it may have chained) and a run
//!   start record nothing. The block keeps up to two predecessors (cache indexes) or "many" ([`Preds`]), and the
//!   back-edge bit: a predecessor at or above the block's PC left through a constant exit (a jump or branch, the
//!   edges the walk follows). Every interpreted execution is noted as the next block's predecessor, but only a
//!   block's first [`OBSERVED`] executions note its own entry. The dispatch that installs a block's code notes its
//!   entry too (missed headers).
//! - Formation ([`form`]): at the [`REGION_THRESHOLD`]-th interpreted execution of a block B with the back-edge bit
//!   (the trigger), in no region, at the default entry state (it chains), the walk visits from B, breadth first,
//!   only blocks that are translated and interpreted with a live job, within the cap of [`MAX_MEMBERS`] blocks and
//!   [`MAX_INSTRS`] guest instructions. It follows their constant exits and guarded returns. It ends, as a chained
//!   exit, at every other block: one that is not translated or not interpreted, a member of another region, one
//!   with the back-edge bit (an inner header: inner loops form first; but see the latch exception), or one that
//!   does not fit the cap. No front-end pass: the walk only looks blocks up.
//! - Guarded returns: a block C whose single constant exit goes to E, not to the block T
//!   after C, is a call when one of T's observed predecessors left through an indirect exit (T is the return site).
//!   The walk enters E as a callee copy in T's context (despite the back-edge bit). A copy whose indirect exit T's
//!   predecessors name returns to T: a guarded internal edge. The return-site depth is 1: a call inside a copy ends
//!   the walk ([`LoopRegionStats::calls_depth`]), as does a call to B (recursion) or to a compiled callee. A copy
//!   counts against the cap, but is not owned: it joins no region and is never cut.
//! - The latch exception: the first owned block X with the back-edge bit, in no region,
//!   with a constant exit to B, is a tentative member: its exits are not followed and it does not count against
//!   the cap during the visit. It is dropped if a visited owned block of the loop at or above it exits to it (an
//!   inner header) or the loop with it exceeds the cap, and kept only as the region's entry.
//! - The region: the natural loop L of B in the visited blocks (those that lead back to it). If exactly one owned
//!   member M other than B is outside-entered (a predecessor outside L, or "many"), the region is L entered at M (a
//!   rotated loop). Otherwise it is L entered at B, less every owned member other than B with a predecessor
//!   outside the region or "many" (the cut at formation), until no member has one. It needs an edge back to its
//!   entry (a self-loop is a region of one block). The members join the region of the entry.
#![forbid(unsafe_code)]

use std::cell::Cell;

use super::Upgrade;
use crate::exit::word::{self, Reason};
use crate::lower::Edge;

/// The region threshold R: a block's interpreted execution that forms its region, if it has the
/// back-edge bit by then.
pub(crate) const REGION_THRESHOLD: u32 = 2;
/// The interpreted executions of a block that note its entry (every execution is noted as the next block's
/// predecessor). Past the region threshold, so a header and the members that run once per iteration of it are
/// observed up to its formation; later executions only note themselves as the predecessor (measured: noting every
/// entry cost the main thread of `s1_coremark` 1.9 % in lockstep, ~29 instructions per interpreted dispatch). At
/// least the threshold: a trigger's own entry, and that of a return site (once per iteration), is noted up to its
/// formation.
pub(crate) const OBSERVED: u32 = if REGION_THRESHOLD > 16 {
    REGION_THRESHOLD
} else {
    16
};
/// The cap: blocks of a region.
pub(crate) const MAX_MEMBERS: usize = 8;
/// The cap: guest instructions of a region.
pub(crate) const MAX_INSTRS: u32 = 32;
/// The walk's blocks: the cap and a latch candidate.
const STATES: usize = MAX_MEMBERS + 1;

/// What the loop-region former counted in one attempt, or for one missed header (crate docs "Loop regions"): the
/// value of [`EngineProbe::Formed`](crate::EngineProbe::Formed).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct LoopRegionStats {
    /// Triggers that reached the region threshold with the back-edge bit (each block at most once).
    pub attempts: u64,
    /// Regions formed.
    pub regions: u64,
    /// Owned blocks of the regions formed (entries included).
    pub members: u64,
    /// Callee copies in the regions formed (not owned: they join no region).
    pub copies: u64,
    /// Guest instructions of the regions formed (copies included).
    pub instructions: u64,
    /// Edges between blocks of the regions formed (back edges and guarded returns included).
    pub internal_edges: u64,
    /// Of those, guarded returns: a copy's indirect exit to its call's return site.
    pub guarded_edges: u64,
    /// Candidate members left out because a predecessor outside the region entered them (or "many").
    pub cut: u64,
    /// Regions entered at their single outside-entered member, not at the trigger (rotated loops).
    pub rotated: u64,
    /// Loops with two or more outside-entered members (the cut applies).
    pub entries_several: u64,
    /// Attempts that formed no region after the walk reached a compiled block through a constant exit, among
    /// them a rotated loop whose entry was compiled before the trigger's region threshold.
    pub entry_compiled: u64,
    /// Calls that end the walk because the callee is compiled (its job is gone, a copy would need a decode).
    pub calls_compiled: u64,
    /// Call candidates whose return site is translated but was never entered from an indirect exit (the walk
    /// follows them as a jump).
    pub calls_unconfirmed: u64,
    /// Calls inside a callee copy: they end the walk (return-site depth 1).
    pub calls_depth: u64,
    /// Calls to the trigger (recursion): they end the walk.
    pub calls_recursive: u64,
    /// Latch candidates kept as the region's entry.
    pub latch_kept: u64,
    /// Latch candidates dropped as inner headers (a block of the loop at or above them exits to them).
    pub latch_inner: u64,
    /// Latch candidates dropped because the loop with them exceeds the cap.
    pub latch_cap: u64,
    /// Latch candidates dropped because they would not be the region's entry.
    pub latch_cut: u64,
    /// Further latch candidates of a walk: they end it.
    pub latches_several: u64,
    /// Blocks with the back-edge bit whose code was installed before their region threshold, in no region: the
    /// triggers that never form one.
    pub missed_headers: u64,
}

impl LoopRegionStats {
    /// Every counter, in the order of the fields.
    #[must_use]
    pub const fn counts(&self) -> [u64; 21] {
        [
            self.attempts,
            self.regions,
            self.members,
            self.copies,
            self.instructions,
            self.internal_edges,
            self.guarded_edges,
            self.cut,
            self.rotated,
            self.entries_several,
            self.entry_compiled,
            self.calls_compiled,
            self.calls_unconfirmed,
            self.calls_depth,
            self.calls_recursive,
            self.latch_kept,
            self.latch_inner,
            self.latch_cap,
            self.latch_cut,
            self.latches_several,
            self.missed_headers,
        ]
    }
}

/// The predecessors an interpreted block was entered from: up to two cache indexes, in the order seen, or many.
/// Kept in two words, with the two values no cache index reaches as markers (measured: the observation runs at
/// every interpreted dispatch of production execution mode).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Preds([u32; 2]);

/// A free predecessor slot.
const FREE: u32 = u32::MAX;
/// Both slots: more than two predecessors.
const MANY: u32 = u32::MAX - 1;

impl Default for Preds {
    fn default() -> Self {
        Self([FREE; 2])
    }
}

impl Preds {
    /// Whether `idx` needs no update: it is a predecessor already, or there are many.
    fn has(self, idx: u32) -> bool {
        let [first, second] = self.0;
        first == idx || second == idx || first == MANY
    }

    /// These predecessors and `idx`.
    #[must_use]
    pub(crate) fn with(self, idx: u32) -> Self {
        match self.0 {
            _ if self.has(idx) => self,
            [FREE, _] => Self([idx, FREE]),
            [first, FREE] => Self([first, idx]),
            _ => Self([MANY; 2]),
        }
    }

    /// Whether every predecessor is one that `inside` accepts (false for many).
    fn within(self, inside: impl Fn(u32) -> bool) -> bool {
        self.0[0] != MANY && self.0.into_iter().filter(|&i| i != FREE).all(inside)
    }

    /// Whether a known predecessor is one that `pick` accepts (false for many).
    fn any(self, pick: impl Fn(u32) -> bool) -> bool {
        self.0[0] != MANY && self.0.into_iter().filter(|&i| i != FREE).any(pick)
    }
}

/// What the former knows of an interpreted whole block (kept in its [`Upgrade`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Seen {
    /// A predecessor at or above the block's PC entered it through a constant exit.
    pub(crate) back_edge: bool,
    pub(crate) preds: Preds,
    /// The entry (cache index) of the region the block is a member of.
    pub(crate) region: Option<u32>,
}

impl Seen {
    /// Whether the block is a missed header when its code is installed after `count` interpreted executions:
    /// it has the back-edge bit, is in no region and never reaches the region threshold.
    pub(crate) const fn missed(self, count: u32) -> bool {
        self.back_edge && self.region.is_none() && count < REGION_THRESHOLD
    }
}

/// The interpreted block of the dispatcher's previous dispatch.
#[derive(Clone, Copy, Default)]
struct Last {
    idx: u32,
    pc: u32,
    /// It left through a constant exit (a jump or branch).
    direct: bool,
}

/// [`Observer::at`] when there is no previous interpreted dispatch: the number after it, 0, is no dispatch number
/// (the dispatcher counts a block before it runs, so they start at 1).
const NEVER: u64 = u64::MAX;

/// The observation of interpreted dispatches (main thread). It runs at every interpreted dispatch of production
/// execution mode, so its common case (a known predecessor) only compares, and forgetting at a run start is one store.
pub(crate) struct Observer {
    /// The dispatch number (the engine's dispatch counter) of `last`; [`NEVER`]: none.
    at: Cell<u64>,
    last: Cell<Last>,
}

impl Default for Observer {
    fn default() -> Self {
        Self {
            at: Cell::new(NEVER),
            last: Cell::new(Last::default()),
        }
    }
}

impl Observer {
    /// Forgets the previous dispatch: at a run start (no predecessor) and a code reset (its index is gone).
    pub(crate) fn forget(&self) {
        self.at.set(NEVER);
    }

    /// `upgrade`'s block ran interpreted as dispatch number `clock`, its `count`-th interpreted execution, and
    /// returned exit word `w`: notes itself as the next block's predecessor, and its entry if it is one of its
    /// first [`OBSERVED`] executions. Whether its region is due now.
    #[inline]
    pub(crate) fn interpreted(&self, upgrade: &Upgrade, count: u32, clock: u64, w: u64) -> bool {
        let at = self.at.replace(clock);
        let last = self.last.replace(Last {
            idx: upgrade.idx,
            pc: upgrade.pc,
            direct: word::unpack(w).0 == Reason::Jump as u8,
        });
        if count > OBSERVED {
            return false;
        }
        note((at, last), upgrade, clock);
        count == REGION_THRESHOLD && {
            let seen = upgrade.seen.get();
            seen.back_edge && seen.region.is_none() && upgrade.job.unit.chain.is_some()
        }
    }

    /// The cache index of the block noted last as a predecessor: the interpreted block that ran last.
    pub(crate) fn last_block(&self) -> u32 {
        self.last.get().idx
    }

    /// Notes the entry of `upgrade`'s block at dispatch number `clock` (a dispatch that installs its code). What
    /// the block's observation is now.
    pub(crate) fn entered(&self, upgrade: &Upgrade, clock: u64) -> Seen {
        note((self.at.get(), self.last.get()), upgrade, clock);
        upgrade.seen.get()
    }
}

/// Notes `last`, interpreted as dispatch number `at`, as the predecessor of `upgrade`'s block at dispatch number
/// `clock` if it ran just before, in the same run.
#[inline]
fn note((at, last): (u64, Last), upgrade: &Upgrade, clock: u64) {
    if at.wrapping_add(1) != clock {
        return;
    }
    let seen = upgrade.seen.get();
    let back = last.direct && last.pc >= upgrade.pc;
    if !seen.preds.has(last.idx) || (back && !seen.back_edge) {
        learn(upgrade, last.idx, back);
    }
}

/// Adds predecessor `idx` (`back`: over a back edge) to the observation of `upgrade`'s block: rare, once per new
/// predecessor.
#[cold]
#[inline(never)]
fn learn(upgrade: &Upgrade, idx: u32, back: bool) {
    let seen = upgrade.seen.get();
    upgrade.seen.set(Seen {
        preds: seen.preds.with(idx),
        back_edge: seen.back_edge || back,
        ..seen
    });
}

/// What the cache keeps of a block besides its upgrade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct NodeShape {
    /// Its guest instructions.
    pub(crate) instrs: u32,
    /// The guest address after its last instruction (where a call it makes returns).
    pub(crate) end: u32,
    /// It ends with an indirect exit.
    pub(crate) indirect: bool,
}

/// The former's view of a translated, interpreted whole block with a live job, with `U` its compilation inputs
/// (what the region's job takes of it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Node<U> {
    /// Its cache index.
    pub(crate) idx: u32,
    pub(crate) pc: u32,
    pub(crate) shape: NodeShape,
    /// Its constant exits (the PCs it chains to).
    pub(crate) targets: [Option<u32>; 2],
    pub(crate) seen: Seen,
    pub(crate) unit: U,
}

/// What the walk finds at a PC: the whole block at the default entry state.
pub(crate) enum Found<U> {
    Untranslated,
    /// Translated, but not an interpreted block with a live job (its code is installed or due).
    Compiled,
    Node(Node<U>),
}

/// The blocks the walk looks up (the code cache).
pub(crate) trait Lookup {
    /// The compilation inputs of a block ([`Node::unit`]).
    type Unit: Clone;
    /// The block at `pc`. A lookup, no translation.
    fn at(&mut self, pc: u32) -> Found<Self::Unit>;
    /// Whether block `idx` (any translated block, compiled ones included) ends with an indirect exit.
    fn indirect(&self, idx: u32) -> bool;
}

/// A block the walk visited, in the call it was reached in.
#[derive(Clone)]
struct State<U> {
    node: Node<U>,
    /// The return site of the call it is a callee copy in; `None`: an owned block.
    call: Option<Node<U>>,
}

/// A formed region (lowered as one function, `crate::lower::lower_region`): its entry, its other blocks in visit
/// order and the edges between them (by position, the entry is 0; back edges and guarded returns included).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Region<U> {
    /// The entry, an owned member.
    pub(crate) entry: RegionBlock<U>,
    /// The other blocks (positions 1..) and whether each is owned (a member; else a callee copy, which joins no
    /// region).
    pub(crate) rest: Vec<(RegionBlock<U>, bool)>,
    pub(crate) edges: Vec<Edge>,
}

/// A block of a [`Region`]: its cache index and its compilation inputs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RegionBlock<U> {
    pub(crate) idx: u32,
    pub(crate) unit: U,
}

impl<U> Region<U> {
    /// The cache indexes of its blocks, the entry first (a callee's block once per copy).
    pub(crate) fn blocks(&self) -> impl Iterator<Item = u32> + '_ {
        std::iter::once(self.entry.idx).chain(self.rest.iter().map(|(b, _)| b.idx))
    }

    /// The owned members (cache indexes), the entry first.
    pub(crate) fn members(&self) -> impl Iterator<Item = u32> + '_ {
        let rest = (self.rest.iter()).filter_map(|(b, owned)| owned.then_some(b.idx));
        std::iter::once(self.entry.idx).chain(rest)
    }
}

/// The region of trigger `trigger` (see the module documentation), with `blocks` the blocks the walk looks up,
/// counted into `stats` (all but the attempt); `None`: no region.
pub(crate) fn form<L: Lookup>(
    trigger: Node<L::Unit>,
    blocks: &mut L,
    stats: &mut LoopRegionStats,
) -> Option<Region<L::Unit>> {
    let mut walk = Walk {
        blocks,
        stats,
        states: Vec::with_capacity(STATES),
        edges: Vec::new(),
        instrs: trigger.shape.instrs,
        latch: None,
        compiled: false,
    };
    walk.states.push(State {
        node: trigger,
        call: None,
    });
    walk.visit();
    let region = walk.region();
    walk.stats.entry_compiled += u64::from(region.is_none() && walk.compiled);
    region
}

/// One attempt: the visited blocks and their edges, the trigger first.
struct Walk<'a, L: Lookup> {
    blocks: &'a mut L,
    stats: &'a mut LoopRegionStats,
    states: Vec<State<L::Unit>>,
    edges: Vec<Edge>,
    /// Guest instructions of the visited blocks (the latch candidate not included).
    instrs: u32,
    /// The latch candidate.
    latch: Option<usize>,
    /// A constant exit reached a compiled block.
    compiled: bool,
}

impl<L: Lookup> Walk<'_, L> {
    /// Visits from the trigger, breadth first; a latch candidate's exits are not followed.
    fn visit(&mut self) {
        let mut i = 0;
        while let Some(s) = self.states.get(i).cloned() {
            if self.latch != Some(i) {
                self.expand(i, s);
            }
            i += 1;
        }
        if let Some(x) = self.latch {
            self.link_latch(x);
        }
    }

    /// Follows the exits of `s`, the visited block `from`.
    fn expand(&mut self, from: usize, s: State<L::Unit>) {
        for t in s.node.targets.into_iter().flatten() {
            if !self.call(from, &s, t) {
                self.jump(from, &s, t);
            }
        }
        if let Some(site) = s.call.filter(|_| s.node.shape.indirect) {
            self.ret(from, &s.node, site);
        }
    }

    /// Records the edges of latch candidate `x` to the visited owned blocks it exits to.
    fn link_latch(&mut self, x: usize) {
        for t in self.states[x].node.targets.into_iter().flatten() {
            if let Some(j) = self.find(t, None) {
                self.link(x, j, false);
            }
        }
    }

    /// Whether exit `t` of `s` is a call (handled here: followed into a callee copy, or the walk ends there).
    fn call(&mut self, from: usize, s: &State<L::Unit>, t: u32) -> bool {
        if s.node.targets[1].is_some() || t == s.node.shape.end {
            return false;
        }
        let site = match self.blocks.at(s.node.shape.end) {
            Found::Untranslated => return false,
            Found::Compiled => None,
            Found::Node(site) => {
                Some(site).filter(|site| site.seen.preds.any(|q| self.blocks.indirect(q)))
            }
        };
        let Some(site) = site else {
            self.stats.calls_unconfirmed += 1;
            return false;
        };
        if s.call.is_some() {
            self.stats.calls_depth += 1;
        } else if t == self.states[0].node.pc {
            self.stats.calls_recursive += 1;
        } else {
            match self.blocks.at(t) {
                Found::Node(callee) if callee.seen.region.is_none() => {
                    self.enter(from, callee, site);
                }
                Found::Compiled => self.stats.calls_compiled += 1,
                Found::Node(_) | Found::Untranslated => {}
            }
        }
        true
    }

    /// Follows a call into `callee` as a copy in the context of return site `site`.
    fn enter(&mut self, from: usize, callee: Node<L::Unit>, site: Node<L::Unit>) {
        match self.find(callee.pc, Some(site.pc)) {
            Some(j) => self.link(from, j, false),
            None if self.fits(&callee) => self.push(from, callee, Some(site), false),
            None => {}
        }
    }

    /// Follows constant exit `t` of `s`.
    fn jump(&mut self, from: usize, s: &State<L::Unit>, t: u32) {
        if let Some(j) = self.find(t, s.call.as_ref().map(|c| c.pc)) {
            self.link(from, j, false);
            return;
        }
        let n = match self.blocks.at(t) {
            Found::Node(n) => n,
            Found::Compiled => {
                self.compiled = true;
                return;
            }
            Found::Untranslated => return,
        };
        let latch = s.call.is_none() && n.targets.contains(&Some(self.states[0].node.pc));
        match (n.seen.region, n.seen.back_edge) {
            (None, false) if self.fits(&n) => self.push(from, n, s.call.clone(), false),
            (None, true) if latch => self.admit_latch(from, n),
            _ => {}
        }
    }

    /// Admits `n`, an owned block with the back-edge bit that exits to the trigger, as the latch candidate if it
    /// is the first.
    fn admit_latch(&mut self, from: usize, n: Node<L::Unit>) {
        if self.latch.is_some() {
            self.stats.latches_several += 1;
            return;
        }
        self.latch = Some(self.states.len());
        self.states.push(State {
            node: n,
            call: None,
        });
        self.link(from, self.states.len() - 1, false);
    }

    /// Follows the indirect exit of copy `x` to its call's return site `site` if the site was entered from `x`.
    fn ret(&mut self, from: usize, x: &Node<L::Unit>, site: Node<L::Unit>) {
        if !site.seen.preds.any(|q| q == x.idx) {
            return;
        }
        match self.find(site.pc, None) {
            Some(j) => self.link(from, j, true),
            None if site.seen.region.is_none() && !site.seen.back_edge && self.fits(&site) => {
                self.push(from, site, None, true);
            }
            None => {}
        }
    }

    /// The visited block at `pc` in the call of the return site at `site`.
    fn find(&self, pc: u32, site: Option<u32>) -> Option<usize> {
        (self.states.iter()).position(|s| s.node.pc == pc && s.call.as_ref().map(|c| c.pc) == site)
    }

    /// Whether `n` fits the cap.
    fn fits(&self, n: &Node<L::Unit>) -> bool {
        let blocks = self.states.len() - usize::from(self.latch.is_some());
        blocks < MAX_MEMBERS && self.instrs + n.shape.instrs <= MAX_INSTRS
    }

    fn push(
        &mut self,
        from: usize,
        node: Node<L::Unit>,
        call: Option<Node<L::Unit>>,
        guarded: bool,
    ) {
        self.instrs += node.shape.instrs;
        self.states.push(State { node, call });
        self.link(from, self.states.len() - 1, guarded);
    }

    fn link(&mut self, from: usize, to: usize, guarded: bool) {
        self.edges.push(Edge { from, to, guarded });
    }

    /// The region: the latch candidate as the entry, or else the rotated-loop rule and the cut without it.
    fn region(&mut self) -> Option<Region<L::Unit>> {
        let mut alive = [true; STATES];
        if let Some(x) = self.latch {
            if let Some(region) = self.latch_entry(x) {
                return Some(region);
            }
            alive[x] = false;
        }
        let back = self.leads_back(&alive);
        if self.closes(&back) {
            match *self.outside(&back).as_slice() {
                [m] if m != 0 => {
                    self.stats.rotated += 1;
                    return Some(self.members(&back, m));
                }
                [_, _, ..] => self.stats.entries_several += 1,
                _ => {}
            }
        }
        loop {
            let back = self.leads_back(&alive);
            match self.outside(&back).into_iter().find(|&j| j != 0) {
                Some(j) => {
                    alive[j] = false;
                    self.stats.cut += 1;
                }
                None if self.closes(&back) => return Some(self.members(&back, 0)),
                None => return None,
            }
        }
    }

    /// The region entered at latch candidate `x`, if it is not explained inside the loop, fits the cap with it,
    /// and is its only outside-entered member (its edges in come from owned blocks only).
    fn latch_entry(&mut self, x: usize) -> Option<Region<L::Unit>> {
        let back = self.leads_back(&[true; STATES]);
        let pc = self.states[x].node.pc;
        let explained = (self.edges.iter())
            .any(|e| e.to == x && back[e.from] && self.states[e.from].node.pc >= pc);
        let members = || self.states.iter().zip(&back).filter(|&(_, &b)| b);
        let instrs: u32 = members().map(|(s, _)| s.node.shape.instrs).sum();
        if explained {
            self.stats.latch_inner += 1;
        } else if members().count() > MAX_MEMBERS || instrs > MAX_INSTRS {
            self.stats.latch_cap += 1;
        } else if self.outside(&back) == [x] {
            self.stats.latch_kept += 1;
            self.stats.rotated += 1;
            return Some(self.members(&back, x));
        } else {
            self.stats.latch_cut += 1;
        }
        None
    }

    /// Which visited blocks of those `alive` lead back to the trigger through blocks that do.
    fn leads_back(&self, alive: &[bool; STATES]) -> [bool; STATES] {
        let mut back = [false; STATES];
        back[0] = true;
        let mut grew = true;
        while grew {
            grew = false;
            for e in &self.edges {
                let grows = alive[e.from] && !back[e.from] && back[e.to];
                back[e.from] |= grows;
                grew |= grows;
            }
        }
        back
    }

    /// Whether a block of `back` exits to the trigger.
    fn closes(&self, back: &[bool; STATES]) -> bool {
        self.edges.iter().any(|e| e.to == 0 && back[e.from])
    }

    /// The owned blocks of `back` with a predecessor outside it, or many.
    fn outside(&self, back: &[bool; STATES]) -> Vec<usize> {
        let inside =
            |idx: u32| (self.states.iter().zip(back)).any(|(s, &b)| b && s.node.idx == idx);
        (self.states.iter().enumerate())
            .filter(|&(j, s)| back[j] && s.call.is_none() && !s.node.seen.preds.within(inside))
            .map(|(j, _)| j)
            .collect()
    }

    /// Counts the region of the blocks of `keep` entered at `entry`: its blocks in visit order, the entry first, and
    /// the edges between them.
    fn members(&mut self, keep: &[bool; STATES], entry: usize) -> Region<L::Unit> {
        let stats = &mut *self.stats;
        stats.regions += 1;
        let block = |s: &State<L::Unit>| RegionBlock {
            idx: s.node.idx,
            unit: s.node.unit.clone(),
        };
        let first = &self.states[entry];
        stats.instructions += u64::from(first.node.shape.instrs);
        let mut at = [0; STATES];
        let mut rest = Vec::with_capacity(STATES);
        for j in (0..self.states.len()).filter(|&j| keep[j] && j != entry) {
            let s = &self.states[j];
            rest.push((block(s), s.call.is_none()));
            at[j] = rest.len();
            stats.instructions += u64::from(s.node.shape.instrs);
            stats.copies += u64::from(s.call.is_some());
        }
        stats.members += 1 + rest.iter().filter(|(_, owned)| *owned).count() as u64;
        let edges: Vec<Edge> = (self.edges.iter())
            .filter(|e| keep[e.from] && keep[e.to])
            .map(|e| Edge {
                from: at[e.from],
                to: at[e.to],
                guarded: e.guarded,
            })
            .collect();
        stats.internal_edges += edges.len() as u64;
        stats.guarded_edges += edges.iter().filter(|e| e.guarded).count() as u64;
        Region {
            entry: block(first),
            rest,
            edges,
        }
    }
}

#[cfg(test)]
mod tests;

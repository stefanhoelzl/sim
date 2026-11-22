//! Code cache (jit-memory.md "Code-write detection", execution.md "Freeing code memory", core-machine.md "Translation inputs"): the
//! block registry (code handles, guest ranges, the per-page index for code-write detection, the per-page index of baked
//! loads for the machine bits, garbage accounting) and, per table key (`TableKey`), one lookup table keyed by `(pc,
//! entry state, length)`: whole blocks at the default entry state in flash in direct arrays, every other block (also
//! every prefix: single instructions, shortened variants) in a map. The current key's lookups are the cache's own; a
//! switch of the key swaps them with a parked view's ([`Cache::switch`]), so the lookup costs nothing more. Chained
//! blocks do not look up their successors here: they go through the runtime's entry cells of their key, which
//! invalidation clears (crates/sim-engine/README.md "Block chaining").
#![forbid(unsafe_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::hash::Hash;
use std::num::{NonZeroU16, NonZeroU32};
use std::sync::Arc;

use sim_ir::BlockStart;

#[expect(
    clippy::disallowed_types,
    reason = "lookup only, never iterated (determinism hygiene is about iteration order)"
)]
type KeyMap<E> = std::collections::HashMap<Key<E>, u32>;

use crate::exit::JitError;
use crate::hybrid::{Background, Built, Found, Job, Lookup, Node, NodeShape, Unit, Upgrade};
use crate::interp::{Kept, Program};
use crate::runtime::{
    CodeError, CodeHandle, MemoryMut, PAGE_BITS, PageBits, Swap, TableKey, ZeroedSlice,
};

/// A compilation ready to install: its job and its result.
type Ready = (Arc<Job>, Result<Built, CodeError>);

const NONE: u32 = u32::MAX;

/// A direct slot holds the complement of its block index, so that zero (a fresh array, which costs no host memory)
/// is `NONE`.
const fn slot_index(slot: u32) -> u32 {
    !slot
}
/// Guest instructions are at least halfword aligned (Thumb, RISC-V C): one direct slot per halfword.
const PC_SHIFT: u32 = 1;

/// One translated block (what code-write detection needs; its code is in the cache's side data).
pub(crate) struct CachedBlock {
    /// Guest address of the block's first instruction.
    pub(crate) pc: u32,
    /// Guest bytes `pc .. end` the block was decoded from.
    end: u64,
    size: usize,
    live: bool,
    /// The table key it was compiled under: its loads at constant addresses read that key's page table, and its
    /// entry cell is in that key's entry table.
    table: TableKey,
    /// Whether the block may be linked at its PC's entry cell (a chain target, see [`NewBlock::linkable`]).
    pub(crate) linkable: bool,
    /// The pages its baked loads read (see [`NewBlock::baked`]).
    baked: Box<[u32]>,
    /// The guest bytes (address, length) of the loads folded into the block (see [`NewBlock::reads`]).
    reads: Box<[(u32, u32)]>,
    /// Background compilation: the block's compile job (invalidation cancels it); of a loop region's entry, the
    /// region's job.
    job: Option<Arc<Job>>,
    /// Loop regions: the entries of the regions the block is in (as a member or a callee copy).
    holders: Vec<u32>,
    /// Loop regions: of a region's entry, the region's blocks (the entry first).
    members: Box<[u32]>,
}

/// Every block of the current code generation, independent of the translation key: what code-write
/// detection needs (also during a run, through [`BusCx`](crate::BusCx)).
#[derive(Default)]
pub(crate) struct Blocks {
    entries: Vec<CachedBlock>,
    pages: BTreeMap<u32, Vec<u32>>,
    /// Per page, the blocks with loads baked to host addresses on it (constant addresses, `Path::Direct`),
    /// including loads that cross into it from the previous page: a page that gets
    /// [`PageBits::SlowAccess`] invalidates exactly these blocks (machine-description.md "JIT view").
    baked: BTreeMap<u32, Vec<u32>>,
    /// Pages that once had [`PageBits::SlowAccess`]: lowering keeps their loads on the flag-checking path,
    /// so the next change invalidates nothing. Survives code resets.
    sticky: BTreeSet<u32>,
    garbage: usize,
    /// What slow paths of the running run asked of the views, applied when the run ends.
    requests: ViewRequests,
}

/// The switch and the evictions of views slow paths ask for during a run ([`Blocks::request_switch`],
/// [`Blocks::request_evict`]).
#[derive(Default)]
struct ViewRequests {
    switch: Option<TableKey>,
    /// Drained in place at the run's end, so it keeps its capacity: a run that evicts allocates nothing once one did.
    evict: Vec<TableKey>,
}

/// What the cache of the current code generation holds (gauges: they fall back at a flush, unlike a
/// recorder's counts).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CacheSize {
    /// Blocks registered since the last flush; invalidated ones count until the flush.
    pub blocks: usize,
    /// Host bytes of their generated code or interpreter programs (garbage included).
    pub code_bytes: usize,
}

/// The host memory the engine holds, by what it is for (profiling.md "Memory figures").
///
/// Bytes of the data structures themselves, shallow: what a block's or a table's own boxes point to is counted where
/// the cache sizes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EngineMemory {
    /// Guest RAM regions.
    pub guest_ram: usize,
    /// Guest flash regions.
    pub guest_rom: usize,
    /// The page tables of the guest memory.
    pub page_tables: usize,
    /// Generated code of the live blocks.
    pub code: usize,
    /// Interpreter programs of the live blocks.
    pub programs: usize,
    /// Code and programs of invalidated blocks, until the next flush.
    pub garbage: usize,
    /// The block registry, its side data and the direct slots.
    pub block_cache: usize,
}

/// Where the generated code of a live block is (profiling.md "The estimate for generated code": the
/// calibration check maps a callgrind profile of the host to blocks with it).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodeRange {
    /// Guest address of the block's first instruction.
    pub pc: u32,
    /// Host address of its code.
    pub address: usize,
    /// Its size in bytes.
    pub bytes: usize,
}

impl CachedBlock {
    /// The pages of the guest bytes the block depends on: those of its instructions and of its folded reads.
    fn code_pages(&self) -> impl Iterator<Item = u32> + '_ {
        let read_pages = self
            .reads
            .iter()
            .flat_map(|&(addr, len)| pages(u64::from(addr), u64::from(addr) + u64::from(len)));
        pages(u64::from(self.pc), self.end).chain(read_pages)
    }

    /// Whether a change of the guest bytes `start .. end` changes what the block depends on.
    fn overlaps(&self, start: u64, end: u64) -> bool {
        let read = self
            .reads
            .iter()
            .any(|&(addr, len)| u64::from(addr) < end && start < u64::from(addr) + u64::from(len));
        read || (u64::from(self.pc) < end && start < self.end)
    }
}

impl Blocks {
    /// The guest PC of block `idx`'s first instruction (0 for an index that is not a block): free of side effects,
    /// so a probe argument that nobody reads compiles away.
    #[inline]
    pub(crate) fn pc(&self, idx: u32) -> u32 {
        self.entries.get(idx as usize).map_or(0, |b| b.pc)
    }

    /// Writes host-backed guest memory and invalidates the blocks the bytes overlap. Returns whether every
    /// byte had host memory (nothing is written otherwise) and whether block `running` was invalidated.
    pub(crate) fn write(
        &mut self,
        mut mem: MemoryMut<'_>,
        addr: u32,
        data: &[u8],
        running: Option<u32>,
    ) -> (bool, bool) {
        let ok = mem.write(addr, data);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "guest ranges are below 4 GiB"
        )]
        let hit = self.invalidate(mem, addr, data.len() as u32, running);
        (ok, hit)
    }

    /// Invalidates every block overlapping `addr .. addr + len`; returns whether `running` was among them.
    /// Allocation free (it runs in slow paths of the run loop): killed blocks leave the registry, so the
    /// search for the next overlapping block terminates.
    pub(crate) fn invalidate(
        &mut self,
        mut mem: MemoryMut<'_>,
        addr: u32,
        len: u32,
        running: Option<u32>,
    ) -> bool {
        // A page holds translated code exactly while a registered block covers it (`insert` sets the flag,
        // `kill` clears it with the last block), so a range without code pages needs no walk.
        if !mem.has_code(addr, len.max(1)) {
            return false;
        }
        let (start, end) = (u64::from(addr), u64::from(addr) + u64::from(len.max(1)));
        let mut hit = false;
        for page in pages(start, end) {
            while let Some(i) = self.overlapping(page, start, end) {
                hit |= self.kill(mem.reborrow(), i, running);
            }
        }
        hit
    }

    /// Sets the machine bits of the page holding `addr` in the current view. A page that gets
    /// [`PageBits::SlowAccess`] invalidates the blocks of the current table key with baked loads on it (another key's
    /// blocks read their own key's page table), and becomes sticky if it invalidated one: the next change then
    /// invalidates nothing. A page slowed before any block baked a load on it (a machine's start, which makes every
    /// page slow until a place teaches it) stays bakeable. Returns whether `running` was among the invalidated blocks.
    pub(crate) fn set_page_bits(
        &mut self,
        mut mem: MemoryMut<'_>,
        addr: u32,
        bits: PageBits,
        running: Option<u32>,
    ) -> bool {
        let slowed = bits == PageBits::SlowAccess && mem.page_bits(addr) != PageBits::SlowAccess;
        mem.set_machine_bits(addr, bits);
        if !slowed {
            return false;
        }
        let page = addr >> PAGE_BITS;
        let (mut hit, mut killed) = (false, false);
        let key = mem.key();
        while let Some(i) = self.baked_of(page, key) {
            killed = true;
            hit |= self.kill(mem.reborrow(), i, running);
        }
        if killed {
            self.sticky.insert(page);
        }
        hit
    }

    /// A block of table key `key` with a baked load on page `page`.
    fn baked_of(&self, page: u32, key: TableKey) -> Option<u32> {
        let list = self.baked.get(&page)?;
        (list.iter().copied()).find(|&i| self.entries[i as usize].table == key)
    }

    /// The view of table key `key` goes ([`MemoryMut::evict`]), then every block of the key is invalidated: no
    /// view of the CPU's table key holds the key any more. Between runs only.
    pub(crate) fn evict(&mut self, mut mem: MemoryMut<'_>, key: TableKey) {
        mem.evict(key);
        for i in 0..self.next_index() {
            let block = &self.entries[i as usize];
            if block.live && block.table == key {
                self.kill(mem.reborrow(), i, None);
            }
        }
    }

    /// Asks for a switch to the view of table key `key` once the run ends (`BusCx::switch_table`): a running block
    /// keeps its key's page table and entry cells to its end. A later request replaces an earlier one.
    pub(crate) const fn request_switch(&mut self, key: TableKey) {
        self.requests.switch = Some(key);
    }

    /// Asks for the eviction of the view of table key `key` once the run ends, after the switch the run asked for
    /// (`BusCx::evict_table`): the evicted view is then never the current one when it goes, unless no switch moves
    /// away from it, and its slot is free for the next new key, as between runs.
    pub(crate) fn request_evict(&mut self, key: TableKey) {
        self.requests.evict.push(key);
    }

    /// Whether a slow path of the running run asked for a switch or an eviction.
    #[inline]
    pub(crate) const fn requested(&self) -> bool {
        self.requests.switch.is_some() || !self.requests.evict.is_empty()
    }

    /// The switch a slow path asked for during the run that ended, once.
    pub(crate) const fn take_switch(&mut self) -> Option<TableKey> {
        self.requests.switch.take()
    }

    /// The `i`-th eviction slow paths asked for during the run that ended, if there is one.
    pub(crate) fn evict_request(&self, i: usize) -> Option<TableKey> {
        self.requests.evict.get(i).copied()
    }

    /// Forgets the evictions of the run that ended, once applied; the list keeps its capacity.
    pub(crate) fn clear_evict_requests(&mut self) {
        self.requests.evict.clear();
    }

    /// The pages that once had [`PageBits::SlowAccess`].
    pub(crate) const fn sticky(&self) -> &BTreeSet<u32> {
        &self.sticky
    }

    /// A block registered on `page` that overlaps the byte range `start .. end`.
    fn overlapping(&self, page: u32, start: u64, end: u64) -> Option<u32> {
        self.pages
            .get(&page)?
            .iter()
            .copied()
            .find(|&i| self.entries[i as usize].overlaps(start, end))
    }

    /// The index the next registered block gets (its identity in its code, `LowerCx::index`).
    fn next_index(&self) -> u32 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "block count is far below 2^32"
        )]
        let idx = self.entries.len() as u32;
        idx
    }

    /// Registers `block` at `pc` (covering `pc .. pc + block.len` and its folded reads), flags its pages as code
    /// pages and indexes its baked loads.
    fn insert<F>(&mut self, mut mem: MemoryMut<'_>, pc: u32, block: &mut NewBlock<F>) -> u32 {
        let idx = self.next_index();
        let end = u64::from(pc) + u64::from(block.len.max(1));
        let baked = std::mem::take(&mut block.baked);
        for &page in &baked {
            self.baked.entry(page).or_default().push(idx);
        }
        let entry = CachedBlock {
            pc,
            end,
            size: block.size,
            live: true,
            table: mem.key(),
            linkable: block.linkable,
            baked,
            reads: std::mem::take(&mut block.reads),
            job: block.body.job(),
            holders: Vec::new(),
            members: Box::default(),
        };
        for page in entry.code_pages() {
            self.pages.entry(page).or_default().push(idx);
            mem.set_code(page << PAGE_BITS, true);
        }
        self.entries.push(entry);
        idx
    }

    /// Loop regions (crate docs "Loop regions"): live block `entry` holds the region of the live `blocks` (the entry
    /// first, a callee's block once per copy) and its `job`. The region is registered under each of its blocks:
    /// whatever kills one of them (a store into its range, a breakpoint, a baked page that gets `SLOW_ACCESS`)
    /// kills the entry too, which cancels the queued job or unlinks the installed region at the entry's cell.
    fn hold(&mut self, entry: u32, blocks: Box<[u32]>, job: Arc<Job>) {
        for &b in &blocks {
            self.entries[b as usize].holders.push(entry);
        }
        let e = &mut self.entries[entry as usize];
        e.members = blocks;
        e.job = Some(job);
    }

    /// Marks block `i` (a registered, so live, block) dead: out of the registry and the baked-load index, its
    /// code counted as garbage, its entry cell unlinked (chained blocks no longer enter it); lookups that still
    /// name it miss. Pages left without blocks lose their code flag. The live entries of the regions it is in die
    /// with it. Whether block `running` was among them: the block itself, or a region whose blocks include it (a
    /// region's code passes its blocks' indexes as the running block, and its internal edges bypass their cells).
    fn kill(&mut self, mut mem: MemoryMut<'_>, i: u32, running: Option<u32>) -> bool {
        let e = &mut self.entries[i as usize];
        let mut hit = running.is_some_and(|r| r == i || e.members.contains(&r));
        e.live = false;
        if let Some(job) = e.job.take() {
            job.cancel();
        }
        self.garbage += e.size;
        let pc = e.pc;
        if e.linkable {
            mem.unlink(e.table, pc);
        }
        for page in self.entries[i as usize].code_pages() {
            if remove(&mut self.pages, page, i) {
                mem.set_code(page << PAGE_BITS, false);
            }
        }
        for &page in &self.entries[i as usize].baked {
            remove(&mut self.baked, page, i);
        }
        for h in std::mem::take(&mut self.entries[i as usize].holders) {
            if self.entries[h as usize].live {
                hit |= self.kill(mem.reborrow(), h, running);
            }
        }
        hit
    }

    /// The registry's size.
    fn size(&self) -> CacheSize {
        CacheSize {
            blocks: self.entries.len(),
            code_bytes: self.entries.iter().map(|e| e.size).sum(),
        }
    }

    /// Whether block `idx` was not invalidated.
    pub(crate) fn live(&self, idx: u32) -> bool {
        self.entries[idx as usize].live
    }

    /// Block `idx` got generated code of `size` bytes (its job is done); its PC and whether it is linkable.
    pub(crate) fn installed(&mut self, idx: u32, size: usize) -> (u32, bool) {
        let e = &mut self.entries[idx as usize];
        e.size = size;
        e.job = None;
        (e.pc, e.linkable)
    }
}

struct Direct {
    base: u32,
    slots: ZeroedSlice<u32>,
}

impl Direct {
    fn new(base: u32, size: u32) -> Self {
        Self {
            base,
            slots: ZeroedSlice::zeroed((size >> PC_SHIFT) as usize),
        }
    }

    /// The bytes of flash its slots cover.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a slot per halfword of a 32-bit flash region"
    )]
    fn size(&self) -> u32 {
        (self.slots.len() << PC_SHIFT) as u32
    }
}

/// How many instructions a block has: as many as the front-end puts into one block (up to the block cap),
/// or at most `n`: the first `n` instructions of the whole block (a shortened variant at the end of a run,
/// engine.md "Exact budget"), or a single instruction for [`Engine::step`](crate::Engine::step), kept apart from a
/// shortened variant of one instruction because compile-first execution mode compiles steps (the differential tests of the
/// lowering step through instructions) but interprets shortened variants.
///
/// One `u32` with the two special cases outside the range of prefix lengths: a three-variant enum with a
/// `NonZeroU32` payload has only one niche and would double the size of the key (+2 host instructions per
/// block lookup, `FAILED_APPROACHES.md`).
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Length(u32);

/// The cases of a [`Length`].
pub(crate) enum Span {
    Whole,
    Prefix(NonZeroU32),
    Step,
}

impl Length {
    const STEP_RAW: u32 = u32::MAX;
    pub(crate) const WHOLE: Self = Self(0);
    pub(crate) const STEP: Self = Self(Self::STEP_RAW);

    /// The shortened variant of `n` instructions; `n` is below the block cap, far from [`Self::STEP`].
    pub(crate) const fn prefix(n: NonZeroU16) -> Self {
        Self(n.get() as u32)
    }

    pub(crate) const fn span(self) -> Span {
        match NonZeroU32::new(self.0) {
            None => Span::Whole,
            Some(_) if self.0 == Self::STEP_RAW => Span::Step,
            Some(n) => Span::Prefix(n),
        }
    }
}

/// What a block is cached by: where it starts (PC and entry state) and its length.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Key<E> {
    pub(crate) start: BlockStart<E>,
    pub(crate) len: Length,
}

/// How a block executes (specs/architecture/execution.md "Concepts").
pub(crate) enum Body {
    /// Generated code.
    Compiled(CodeHandle),
    /// The interpreter's program; with background compilation, for whole blocks, what compiling it needs.
    Interpreted(Box<Program>, Option<Box<Upgrade>>),
}

impl Body {
    /// The background compilation data of an interpreted whole block.
    fn upgrade(&self) -> Option<&Upgrade> {
        match self {
            Self::Interpreted(_, Some(upgrade)) => Some(upgrade),
            _ => None,
        }
    }

    /// [`Body::upgrade`], to change.
    pub(crate) fn upgrade_mut(&mut self) -> Option<&mut Upgrade> {
        match self {
            Self::Interpreted(_, Some(upgrade)) => Some(upgrade),
            _ => None,
        }
    }

    /// The compile job of an interpreted whole block with background compilation.
    fn job(&self) -> Option<Arc<Job>> {
        self.upgrade().map(|upgrade| Arc::clone(&upgrade.job))
    }
}

/// The bodies and registry of the cache (what background compilation installs into).
pub(crate) struct Parts<'a> {
    pub(crate) blocks: &'a mut Blocks,
    /// Per block, indexed like the registry.
    pub(crate) bodies: &'a mut [Body],
    /// Per block, indexed like the registry ([`Cache::kept`]).
    pub(crate) kept: &'a mut [Option<Box<Kept>>],
}

/// What the dispatcher needs of a block besides its body: the data its exits refer to.
struct Side<F> {
    /// Faults of constant unmapped accesses with the PC of their instruction, indexed by the exit payload.
    faults: Vec<(u32, F)>,
    /// Cycles from the block start to the end of each instruction.
    ends: Box<[u64]>,
    /// It ends with an indirect exit (loop regions: a return the walk may follow).
    indirect: bool,
}

pub(crate) struct Cache<F, E> {
    blocks: Blocks,
    /// Per block, indexed like the registry.
    bodies: Vec<Body>,
    /// Per block, indexed like the registry.
    sides: Vec<Side<F>>,
    /// Per block, indexed like the registry: what a compiled block with `Resume` exits keeps for them (tail-less
    /// Stop: the interpreter runs the rest of an instruction after a stop request), its interpreter program and
    /// the exits. `jit` builds the program for it, `hybrid` keeps the program the block was interpreted with.
    kept: Vec<Option<Box<Kept>>>,
    /// Whole blocks at the default entry state in flash: one slot per halfword of every flash region.
    direct: Vec<Direct>,
    /// Every other block (RAM, other entry states, prefixes: single instructions, shortened variants).
    map: KeyMap<E>,
    /// The lookups of the parked views, by the views' slots (`GuestMemory::switch`): `direct` and `map` are the
    /// current table key's, so a block is found only under the key it was compiled under.
    parked: Vec<Lookups<E>>,
    /// Code generation of the blocks (`CodeModule::generation`).
    generation: u64,
}

/// A parked view's lookups ([`Cache::switch`]).
struct Lookups<E> {
    direct: Vec<Direct>,
    map: KeyMap<E>,
}

impl<F, E: Copy + Eq + Hash + Default> Cache<F, E> {
    pub(crate) fn new(generation: u64) -> Self {
        Self {
            blocks: Blocks::default(),
            bodies: Vec::new(),
            sides: Vec::new(),
            kept: Vec::new(),
            direct: Vec::new(),
            map: KeyMap::default(),
            parked: Vec::new(),
            generation,
        }
    }

    /// Adds a flash region: whole blocks at the default entry state get a direct array for it, in every view.
    pub(crate) fn add_direct(&mut self, base: u32, size: u32) {
        self.direct.push(Direct::new(base, size));
        for lookups in &mut self.parked {
            lookups.direct.push(Direct::new(base, size));
        }
    }

    /// Makes the lookups of the view the runtime switched in (`Runtime::switch_table`) the current ones, parked in
    /// the slot of `swap`: a fresh view's start empty.
    pub(crate) fn switch(&mut self, swap: Swap) {
        if swap.fresh {
            let direct = self.direct.iter().map(|d| Direct::new(d.base, d.size()));
            let fresh = Lookups {
                direct: direct.collect(),
                map: KeyMap::default(),
            };
            match self.parked.get_mut(swap.slot) {
                Some(lookups) => *lookups = fresh,
                None => self.parked.push(fresh),
            }
        }
        let lookups = &mut self.parked[swap.slot];
        std::mem::swap(&mut self.direct, &mut lookups.direct);
        std::mem::swap(&mut self.map, &mut lookups.map);
    }

    pub(crate) fn block(&self, idx: u32) -> &CachedBlock {
        &self.blocks.entries[idx as usize]
    }

    /// [`Blocks::pc`].
    pub(crate) fn pc(&self, idx: u32) -> u32 {
        self.blocks.pc(idx)
    }

    /// The generated code of block `idx` (`None`: it is interpreted).
    pub(crate) fn code(&self, idx: u32) -> Option<CodeHandle> {
        match self.bodies[idx as usize] {
            Body::Compiled(code) => Some(code),
            Body::Interpreted(..) => None,
        }
    }

    /// How block `idx` executes, and the block registry for the slow paths of its execution.
    pub(crate) fn body(&mut self, idx: u32) -> (&Body, &mut Blocks) {
        (&self.bodies[idx as usize], &mut self.blocks)
    }

    /// The background compilation data of block `idx` if it is an interpreted whole block with background
    /// compilation.
    pub(crate) fn upgrade(&self, idx: u32) -> Option<&Upgrade> {
        self.bodies[idx as usize].upgrade()
    }

    /// The loop-region former's view of block `idx` (`None`: it is not an interpreted whole block with a live
    /// compile job).
    pub(crate) fn node(&self, idx: u32) -> Option<Node<Arc<Unit>>> {
        let side = &self.sides[idx as usize];
        #[expect(
            clippy::cast_possible_truncation,
            reason = "blocks have at most `max_block_instrs: u16` instructions"
        )]
        let instrs = side.ends.len() as u32;
        // A block that ends at the top of the address space has no block after it (no call returns there).
        let end = u32::try_from(self.blocks.entries[idx as usize].end).unwrap_or(u32::MAX);
        let shape = NodeShape {
            instrs,
            end,
            indirect: side.indirect,
        };
        self.upgrade(idx).map(|upgrade| upgrade.node(shape))
    }

    /// Test hook for loop regions: the PCs of the blocks of every live region entry (the entry first), and whether
    /// the region's code is installed, in cache order.
    #[cfg(test)]
    pub(crate) fn regions(&self) -> Vec<(Vec<u32>, bool)> {
        (self.blocks.entries.iter().enumerate())
            .filter(|(_, e)| e.live && !e.members.is_empty())
            .map(|(idx, e)| {
                let pcs = e.members.iter().map(|&m| self.blocks.pc(m)).collect();
                (pcs, matches!(self.bodies[idx], Body::Compiled(_)))
            })
            .collect()
    }

    /// Test hook for loop regions: `(pc, pc of its region's entry)` of every live block in a region, in cache
    /// order.
    #[cfg(test)]
    pub(crate) fn region_members(&self) -> Vec<(u32, u32)> {
        (0..self.next_index())
            .filter(|&idx| self.blocks.live(idx))
            .filter_map(|idx| {
                let entry = self.node(idx)?.seen.region?;
                Some((self.blocks.pc(idx), self.blocks.pc(entry)))
            })
            .collect()
    }

    /// Test hook: whether interpreted block `idx` has a compilation that is ready at its next dispatch (a
    /// finished result, or one due on the main thread; false: it has no compile job, the job is not ready, or it
    /// was canceled).
    #[cfg(test)]
    pub(crate) fn compile_ready(&self, idx: u32) -> bool {
        match &self.bodies[idx as usize] {
            Body::Interpreted(_, Some(upgrade)) => upgrade.job.ready(),
            _ => false,
        }
    }

    /// The ready compilation of interpreted block `idx`, once ([`Background::collect`]).
    ///
    /// # Errors
    /// A compile worker died while the block's compilation was awaited (lockstep).
    pub(crate) fn take_compiled(
        &self,
        idx: u32,
        background: &mut Background,
    ) -> Result<Option<Ready>, JitError> {
        self.bodies[idx as usize]
            .upgrade()
            .map_or(Ok(None), |upgrade| {
                let ready = background.collect(upgrade)?;
                Ok(ready.map(|result| (Arc::clone(&upgrade.job), result)))
            })
    }

    /// Loop regions (crate docs "Loop regions"): the region of the interpreted whole blocks `blocks` (the entry
    /// first), formed at guest time `clock`, with its compile `job`: the job replaces the entry's own and is queued
    /// on `background` ([`Background::adopt`]), and the region is registered under its blocks ([`Blocks::hold`]).
    pub(crate) fn adopt(
        &mut self,
        blocks: Box<[u32]>,
        job: Arc<Job>,
        (background, clock): (&Background, u64),
    ) {
        let entry = job.index();
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: region-entry-job a region's entry is an interpreted whole block with a \
                      job (`Cache::node`)"
        )]
        let upgrade = self.bodies[entry as usize].upgrade_mut().expect("a job");
        background.adopt(upgrade, Arc::clone(&job), clock);
        self.blocks.hold(entry, blocks, job);
    }

    /// The bodies and the registry.
    pub(crate) fn parts(&mut self) -> Parts<'_> {
        Parts {
            blocks: &mut self.blocks,
            bodies: &mut self.bodies,
            kept: &mut self.kept,
        }
    }

    /// What compiled block `idx` keeps for its `Resume` exits, and the block registry for the slow paths of the
    /// rest of the instruction.
    pub(crate) fn kept(&mut self, idx: u32) -> (Option<&Kept>, &mut Blocks) {
        let kept = self.kept.get(idx as usize).and_then(Option::as_deref);
        (kept, &mut self.blocks)
    }

    /// The fault of payload `i` of block `idx` with the PC of its instruction.
    pub(crate) fn fault(&self, idx: u32, i: usize) -> &(u32, F) {
        &self.sides[idx as usize].faults[i]
    }

    /// The shortest prefix of block `idx` whose cost reaches `budget` (which the block's total cost does).
    pub(crate) fn prefix(&self, idx: u32, budget: u64) -> NonZeroU16 {
        let short = self.sides[idx as usize]
            .ends
            .partition_point(|&end| end < budget);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "blocks have at most `max_block_instrs: u16` instructions"
        )]
        NonZeroU16::MIN.saturating_add(short as u16)
    }

    /// The live compiled blocks: guest start PC, host address of the code and its size in bytes.
    pub(crate) fn code_ranges(&self) -> Vec<CodeRange> {
        let live = self.blocks.entries.iter().zip(&self.bodies);
        live.filter_map(|(block, body)| match body {
            Body::Compiled(code) if block.live => Some(CodeRange {
                pc: block.pc,
                address: code.address(),
                bytes: block.size,
            }),
            _ => None,
        })
        .collect()
    }

    /// The size of the registry and its code.
    pub(crate) fn size(&self) -> CacheSize {
        self.blocks.size()
    }

    /// The host memory of the cache by use (the guest fields are the engine's to fill, [`EngineMemory`]).
    pub(crate) fn memory(&self) -> EngineMemory {
        let mut memory = EngineMemory {
            garbage: self.blocks.garbage,
            ..EngineMemory::default()
        };
        for (block, body) in self.blocks.entries.iter().zip(&self.bodies) {
            if block.live {
                match body {
                    Body::Compiled(_) => memory.code += block.size,
                    Body::Interpreted(..) => memory.programs += block.size,
                }
            }
        }
        let per_block = size_of::<CachedBlock>()
            + size_of::<Body>()
            + size_of::<Side<F>>()
            + size_of::<Option<Box<Kept>>>();
        let parked = self.parked.iter().flat_map(|lookups| &lookups.direct);
        let direct: usize = (self.direct.iter().chain(parked))
            .map(|d| d.slots.len() * size_of::<u32>())
            .sum();
        memory.block_cache = self.blocks.entries.len() * per_block + direct;
        memory
    }

    /// The block registry (code-write detection).
    pub(crate) const fn blocks_mut(&mut self) -> &mut Blocks {
        &mut self.blocks
    }

    /// The pages that once had [`PageBits::SlowAccess`] (lowering keeps their loads on the flag-checking
    /// path).
    pub(crate) const fn sticky(&self) -> &BTreeSet<u32> {
        self.blocks.sticky()
    }

    /// The code generation the blocks belong to.
    pub(crate) const fn generation(&self) -> u64 {
        self.generation
    }

    pub(crate) const fn garbage(&self) -> usize {
        self.blocks.garbage
    }

    /// The direct slot of `key`, if it has one: a whole block at the default entry state at a
    /// halfword-aligned flash PC.
    fn slot_mut(&mut self, key: Key<E>) -> Option<&mut u32> {
        let BlockStart { pc, entry } = key.start;
        if key.len != Length::WHOLE || entry != E::default() || pc & ((1 << PC_SHIFT) - 1) != 0 {
            return None;
        }
        self.direct.iter_mut().find_map(|d| {
            let i = (pc.wrapping_sub(d.base) >> PC_SHIFT) as usize;
            d.slots.get_mut(i)
        })
    }

    /// The live block of `key`. Inlined into the dispatch loop, with the map lookup out of line.
    #[inline]
    pub(crate) fn lookup(&mut self, key: Key<E>) -> Option<u32> {
        let idx = match self.slot_mut(key) {
            Some(slot) => slot_index(*slot),
            None => self.mapped(key),
        };
        (idx != NONE && self.blocks.live(idx)).then_some(idx)
    }

    /// The index the map holds for `key`, or `NONE`.
    #[inline(never)]
    fn mapped(&self, key: Key<E>) -> u32 {
        self.map.get(&key).copied().unwrap_or(NONE)
    }

    /// The index the next inserted block gets.
    pub(crate) fn next_index(&self) -> u32 {
        self.blocks.next_index()
    }

    /// Registers a new block translated for `key` and caches it.
    pub(crate) fn insert(
        &mut self,
        mem: MemoryMut<'_>,
        key: Key<E>,
        mut block: NewBlock<F>,
    ) -> u32 {
        let idx = self.blocks.insert(mem, key.start.pc, &mut block);
        let NewBlock {
            body,
            kept,
            faults,
            ends,
            indirect,
            ..
        } = block;
        self.bodies.push(body);
        self.sides.push(Side {
            faults,
            ends,
            indirect,
        });
        self.kept.push(kept);
        match self.slot_mut(key) {
            Some(slot) => *slot = slot_index(idx),
            None => {
                self.map.insert(key, idx);
            }
        }
        idx
    }

    /// Forgets every block (after the code module was reset) and clears the code flags; the direct arrays,
    /// every view's, and the sticky pages stay.
    pub(crate) fn clear(&mut self, mut mem: MemoryMut<'_>, generation: u64) {
        for &page in self.blocks.pages.keys() {
            mem.set_code(page << PAGE_BITS, false);
        }
        self.blocks.entries.clear();
        self.blocks.pages.clear();
        self.blocks.baked.clear();
        self.blocks.garbage = 0;
        self.bodies.clear();
        self.sides.clear();
        self.kept.clear();
        self.map.clear();
        for lookups in &mut self.parked {
            lookups.map.clear();
        }
        let parked = self
            .parked
            .iter_mut()
            .flat_map(|lookups| &mut lookups.direct);
        for d in self.direct.iter_mut().chain(parked) {
            d.slots = ZeroedSlice::zeroed(d.slots.len());
        }
        self.generation = generation;
    }
}

impl<F, E: Copy + Eq + Hash + Default> Lookup for Cache<F, E> {
    type Unit = Arc<Unit>;

    /// The whole block at the default entry state at `pc`. A lookup, no translation.
    fn at(&mut self, pc: u32) -> Found<Arc<Unit>> {
        let start = BlockStart {
            pc,
            entry: E::default(),
        };
        let key = Key {
            start,
            len: Length::WHOLE,
        };
        self.lookup(key).map_or(Found::Untranslated, |idx| {
            self.node(idx).map_or(Found::Compiled, Found::Node)
        })
    }

    fn indirect(&self, idx: u32) -> bool {
        self.sides[idx as usize].indirect
    }
}

/// What [`Cache::insert`] registers.
pub(crate) struct NewBlock<F> {
    pub(crate) body: Body,
    /// What a compiled block keeps for its `Resume` exits ([`Cache::kept`]).
    pub(crate) kept: Option<Box<Kept>>,
    pub(crate) len: u32,
    /// Host bytes of its code or program (garbage once it is invalidated).
    pub(crate) size: usize,
    pub(crate) faults: Vec<(u32, F)>,
    pub(crate) ends: Box<[u64]>,
    /// Whether chained blocks may enter the block (a whole block at the default entry state at a
    /// halfword-aligned PC that is no exit target, with chaining on): invalidation then unlinks its entry cell.
    pub(crate) linkable: bool,
    /// The pages its loads at constant addresses read through baked host addresses (no page-table check at
    /// run time): the page of each such load and, for a load running into the next page, that page too.
    pub(crate) baked: Box<[u32]>,
    /// The guest bytes (address, length) of the loads folded into constants: like its instructions, a write to them
    /// invalidates the block.
    pub(crate) reads: Box<[(u32, u32)]>,
    /// It ends with an indirect exit.
    pub(crate) indirect: bool,
}

/// Removes block `i` from the list of `page` in `index`; whether the list became empty (and was dropped).
fn remove(index: &mut BTreeMap<u32, Vec<u32>>, page: u32, i: u32) -> bool {
    let list = index.entry(page).or_default();
    list.retain(|&j| j != i);
    let empty = list.is_empty();
    if empty {
        index.remove(&page);
    }
    empty
}

/// Page numbers touched by the byte range `start .. end` (`end > start`).
#[expect(
    clippy::cast_possible_truncation,
    reason = "page numbers of 32-bit addresses"
)]
fn pages(start: u64, end: u64) -> impl Iterator<Item = u32> {
    let first = (start >> PAGE_BITS) as u32;
    let last = ((end - 1).min(u64::from(u32::MAX)) >> PAGE_BITS) as u32;
    first..=last
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key is its block start and a 4-byte length: the cache map's keys stay as small as the start they extend.
    #[test]
    fn a_key_is_its_start_and_a_four_byte_length() {
        assert_eq!(size_of::<Length>(), 4);
        assert_eq!(size_of::<Key<()>>(), size_of::<BlockStart<()>>() + 4);
    }

    #[test]
    fn a_fresh_direct_slot_gives_no_block() {
        let d = Direct::new(0x0800_0000, 64);
        assert_eq!(d.slots.len(), 32);
        assert!(d.slots.iter().all(|&s| slot_index(s) == NONE));
    }

    /// A block of the bytes `pc .. end` with folded `reads`.
    fn block(pc: u32, end: u64, reads: &[(u32, u32)]) -> CachedBlock {
        CachedBlock {
            pc,
            end,
            size: 0,
            live: true,
            table: TableKey::UNSELECTED,
            linkable: false,
            baked: Box::default(),
            reads: reads.into(),
            job: None,
            holders: Vec::new(),
            members: Box::default(),
        }
    }

    #[test]
    fn a_block_is_on_the_pages_of_its_instructions_and_its_folded_reads() {
        let (flash, page) = (0x0800_0000_u32, 1_u32 << PAGE_BITS);
        let b = block(
            flash + page - 0x10,
            u64::from(flash + page + 4),
            &[(flash + 4 * page - 2, 4)],
        );
        let pages: Vec<u32> = b.code_pages().collect();
        let first = flash >> PAGE_BITS;
        assert_eq!(pages, [first, first + 1, first + 3, first + 4]);
    }

    #[test]
    fn a_change_of_its_instructions_or_folded_reads_overlaps_a_block_and_nothing_else_does() {
        let b = block(0x0800_0010, 0x0800_0020, &[(0x0800_3FFE, 4)]);
        let overlaps = |start: u32, end: u32| b.overlaps(u64::from(start), u64::from(end));
        assert!(
            overlaps(0x0800_001F, 0x0800_0030),
            "the last instruction byte"
        );
        assert!(overlaps(0x0800_4001, 0x0800_4002), "the last folded byte");
        assert!(overlaps(0x0800_3FF0, 0x0800_3FFF), "the first folded byte");
        assert!(
            !overlaps(0x0800_0020, 0x0800_0030),
            "just after the instructions"
        );
        assert!(
            !overlaps(0x0800_4002, 0x0800_4003),
            "just after the folded bytes"
        );
        assert!(!overlaps(0x0800_0800, 0x0800_0810), "between them");
    }
}

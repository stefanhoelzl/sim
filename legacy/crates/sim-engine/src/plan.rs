//! The plan of a block (specs/architecture/execution.md): what is decided about a well-formed, optimized
//! block on the main thread when its IR is built, shared as code by the interpreter and the lowering. Building
//! it raises the validation errors (zero cost, registers, helper arguments: "validation errors at IR build
//! time"), and it holds the cost of each instruction and how each memory op at a constant address is done
//! (jit-memory.md "Constant addresses"): the faults of constant unmapped accesses and the pages of loads baked to host addresses.
//! A plan holds only host constants that stay valid for the runtime's lifetime (host addresses of guest pages
//! and of the entries of the current view's page table; regions are add-only and no view's table is freed), never a
//! reference to main-thread state.
#![forbid(unsafe_code)]

use std::cell::Cell;
use std::collections::BTreeSet;

use sim_ir::{Block, Op, RegId, Size, Ty};
use sim_types::scratch::{self, Scratch, ScratchSlot};
use sim_types::{AccessKind, Addr, StateLayout};

use crate::env::{Access, ConstTarget, Env};
use crate::exit::{JitError, word};
use crate::hooks::Unit;
use crate::runtime::{
    FormulaTarget, GuestMemory, PAGE_BITS, PAGE_MAPPED, PAGE_READONLY, slow_mask,
};

/// How a memory access is done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Path {
    /// Page-table lookup, then the fast path or a slow-path call.
    Generic,
    /// Constant host address (RAM/flash at a constant guest address): loads read it without a check; stores
    /// still check the page entry at `entry` (the host address of the page-table entry) against `mask`.
    Direct {
        host: usize,
        entry: usize,
        mask: usize,
    },
    /// Constant guest address `addr`: the page-table entry at host address `entry` is checked against
    /// `mask` at run time, the host address is `addr` plus the entry's base. The mask holds `PAGE_MAPPED` where the
    /// page had no host memory at translation time; a page that had it keeps it (regions are add-only).
    Paged {
        entry: usize,
        addr: u32,
        mask: usize,
    },
    /// A word of a register image at a constant address: the kind byte at host address `kind` is tested at run
    /// time; while it holds the direction's kind a load reads the word at host address `host` and a store writes
    /// it under the register's store mask `mask`, else the slow path takes the access. A load of a counter register
    /// has `formula`, its record and the run times, and computes its value from them while the byte holds
    /// `KIND_FORMULA` (and the run has run times).
    Image {
        host: usize,
        kind: usize,
        mask: u32,
        formula: Option<FormulaTarget>,
    },
    /// Direct slow-path call (MMIO, flash stores).
    Slow,
    /// Constant unmapped address: fault exit with this index of the block's fault table.
    Fault(usize),
}

/// The plan of one block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    /// Cost of each instruction (in `InstrStart` order; their sum is not 0).
    pub(crate) costs: Box<[u64]>,
    /// How each memory op at a constant address is done, by op index in ascending order (every other access is
    /// [`Path::Generic`]).
    paths: Box<[(usize, Path)]>,
    /// The pages the block's baked loads ([`Path::Direct`]) read: the page of each such load and, for a load
    /// running into the next page, that page too (`NewBlock::baked`).
    pub(crate) baked: Box<[u32]>,
    /// The translation the plan is for, what the code hooks see at its sites (profiling.md "Code hooks"). Numbered by
    /// the engine after planning, from 1; 0 in a plan that is no translation (inspection).
    pub(crate) unit: Unit,
}

impl Plan {
    /// Adds `pages` (sorted, without repeats) to the pages of the baked loads.
    pub(crate) fn bake(&mut self, pages: &[u32]) {
        if pages.is_empty() {
            return;
        }
        let mut all = self.baked.to_vec();
        all.extend_from_slice(pages);
        all.sort_unstable();
        all.dedup();
        self.baked = all.into();
    }

    /// How memory op `op` (an op index) is done.
    pub(crate) fn path(&self, op: usize) -> Path {
        self.paths
            .binary_search_by_key(&op, |&(at, _)| at)
            .map_or(Path::Generic, |i| self.paths[i].1)
    }

    /// Cycles from the block start to the end of each instruction.
    pub(crate) fn ends(&self) -> Box<[u64]> {
        let mut end = 0;
        self.costs
            .iter()
            .map(|&c| {
                end += c;
                end
            })
            .collect()
    }
}

/// What [`optimize`] read to fold loads into constants: the block depends on it like on its instructions.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Folded {
    /// The guest bytes (address, length) of the folded loads, in program order: a write to them invalidates the
    /// block (`NewBlock::reads`).
    pub(crate) reads: Vec<(u32, u32)>,
}

impl Folded {
    /// The pages of the folded loads, sorted and without repeats: as the pages of baked loads (`Plan::baked`), a
    /// page that gets `SLOW_ACCESS` invalidates the block.
    pub(crate) fn pages(&self) -> Vec<u32> {
        let mut pages: Vec<u32> = self
            .reads
            .iter()
            .flat_map(|&(addr, len)| pages_of_bytes(addr, len))
            .collect();
        pages.sort_unstable();
        pages.dedup();
        pages
    }
}

/// Folds the block's loads of constants that cannot change into constants and removes what became dead
/// (`sim_ir::optimize_reading`): literal pools. A `Data` load folds when it is a constant access that [`plan`]
/// would bake to a host address ([`Plan::path`] `Direct`) on a read-only page (flash): the loaded value is then
/// what the program image holds, and only a write to those bytes (or `SLOW_ACCESS` on their page) invalidates the
/// block, like a write to its instructions. Without constant-address specialization nothing folds.
///
/// A word that points into RAM folds too (human decision 2026-10-30 ram-folding): the block's accesses through it
/// become constant accesses, baked loads of RAM, which a bus master's page bits invalidate (the block is killed and
/// translated again, once per page: `machine/s3_dma` +3 blocks, +5.9 % `cache_blocks`, approved). Measured in
/// A-isa-thumb-debt: `machine/s5_crc32` 213,416 -> 195,550 Ir/iter (-8.4 %; -2.8 % with flash pointers only).
pub(crate) fn optimize<E: Env>(block: &mut Block, cx: &PlanCx<'_, E>) -> Folded {
    let mem = cx.mem;
    let mut folded = Folded::default();
    sim_ir::optimize_reading(block, &mut |addr, size| {
        let access = Access {
            addr: Addr::new(addr),
            size,
            kind: AccessKind::Data,
            unprivileged: false,
        };
        let foldable = cx.specialize
            && mem.entry(addr, true) & PAGE_READONLY != 0
            && !pages_of(addr, size).any(|p| cx.sticky.contains(&p))
            && matches!(cx.env.resolve(access, false), ConstTarget::Memory);
        let value = foldable.then(|| mem.fast_load(addr, size)).flatten()?;
        folded.reads.push((addr, size.bits() / 8));
        Some(value)
    });
    folded
}

/// A plan and the faults of the block's constant unmapped accesses with the PC of their instruction (indexed
/// by [`Path::Fault`]; they stay on the main thread).
pub(crate) struct Planned<F> {
    pub(crate) plan: Plan,
    pub(crate) faults: Vec<(u32, F)>,
    /// The block with each register access resolved to its slot.
    pub(crate) block: PlannedBlock,
}

/// A register access the plan validated: the register has a slot in the layout, wide enough for the access. Only
/// [`plan`] makes one (private fields), so the interpreter and the lowering read the slot without a lookup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PlannedReg {
    offset: u32,
    width: u8,
}

impl PlannedReg {
    /// Byte offset of the slot in the state.
    pub(crate) const fn offset(self) -> u32 {
        self.offset
    }

    /// Storage width of the slot in bytes.
    pub(crate) const fn width(self) -> u8 {
        self.width
    }
}

/// A planned block: its register operands are [`PlannedReg`]s.
pub(crate) type PlannedBlock = Block<PlannedReg>;
/// An op of a planned block.
pub(crate) type PlannedOp = Op<PlannedReg>;

/// What a plan is made from besides the block.
pub(crate) struct PlanCx<'a, E> {
    pub(crate) layout: &'a StateLayout,
    pub(crate) mem: &'a GuestMemory,
    /// Pages that once had the `SLOW_ACCESS` machine bit: loads there are never baked.
    pub(crate) sticky: &'a BTreeSet<u32>,
    pub(crate) env: &'a E,
    /// Constant-address specialization (`EngineConfig::specialize`).
    pub(crate) specialize: bool,
    /// Whether a constant-address word of a register image gets [`Path::Image`] ([`crate::CodeHooks::plans_image`]);
    /// otherwise the slow path serves it.
    pub(crate) images: bool,
}

/// Value indices of a block are below this: the interpreter's value slots are `u16`, the last one a sink
/// (`interp::SINK`).
pub(crate) const MAX_VALUES: usize = u16::MAX as usize;

/// One more than the highest value index defined in `block`.
pub(crate) fn value_count<R>(block: &Block<R>) -> usize {
    let mut n = 0;
    for op in block.ops() {
        op.for_each_def(|v| n = n.max(v.index() as usize + 1));
    }
    n
}

/// The plan of `block` (well-formed).
///
/// # Errors
/// A block that costs nothing, value indices of [`MAX_VALUES`] or more, a helper call with more than 255
/// arguments, a register missing from the layout or narrower than its accesses (in this order, each the first
/// in program order: the registers are resolved after the scan, [`Block::try_map_regs`]).
pub(crate) fn plan<E: Env>(
    block: Block,
    cx: &PlanCx<'_, E>,
) -> Result<Planned<E::Fault>, JitError> {
    scratch::with(&WORK, |work| plan_with(block, cx, work))
}

/// The work areas of [`plan`], per thread (see [`sim_types::scratch`]): the plan allocates only what it keeps.
#[derive(Default)]
struct Work {
    /// Per value index: the constant it was defined as, if any.
    consts: Vec<Option<u64>>,
    /// Cost of each instruction.
    costs: Vec<u64>,
    /// The plan's `paths`.
    paths: Vec<(usize, Path)>,
    /// The pages of baked loads, with repeats.
    baked: Vec<u32>,
}

impl Scratch for Work {
    fn recycle(&mut self) {
        scratch::recycle(&mut self.consts);
        scratch::recycle(&mut self.costs);
        scratch::recycle(&mut self.paths);
        scratch::recycle(&mut self.baked);
    }
}

thread_local! {
    static WORK: ScratchSlot<Work> = Cell::default();
}

fn plan_with<E: Env>(
    block: Block,
    cx: &PlanCx<'_, E>,
    work: &mut Work,
) -> Result<Planned<E::Fault>, JitError> {
    let costs = instr_costs(&block, &mut work.costs)?;
    if value_count(&block) > MAX_VALUES {
        return Err(JitError::TooManyValues {
            pc: block.entry_pc(),
        });
    }
    let mut p = Planner {
        work,
        pc: block.entry_pc(),
        faults: Vec::new(),
    };
    for (i, op) in block.ops().iter().enumerate() {
        validate(op)?;
        p.note(op);
        if let Some(a) = constant_access(op, &p.work.consts, cx.specialize) {
            let access = Access {
                addr: Addr::new(a.addr),
                size: a.size,
                kind: a.kind,
                unprivileged: a.unprivileged,
            };
            let image = cx
                .images
                .then(|| cx.mem.image_target(a.addr, a.size, a.store))
                .flatten();
            let path = match (cx.env.resolve(access, a.store), image) {
                (ConstTarget::Bus | ConstTarget::Mmio, Some(t)) => Path::Image {
                    host: t.host,
                    kind: t.kind,
                    mask: t.mask,
                    formula: t.formula,
                },
                (ConstTarget::Bus, None) => paged_path(cx.mem, a),
                (ConstTarget::Mmio, None) => Path::Slow,
                (ConstTarget::Unmapped(f), _) => p.fault(f),
                (ConstTarget::Memory, _) => p.memory_path(cx.mem, cx.sticky, a),
            };
            p.work.paths.push((i, path));
        }
    }
    let Planner { work, faults, .. } = p;
    let block = block.try_map_regs(|r, ty| resolve(cx.layout, r, ty))?;
    work.baked.sort_unstable();
    work.baked.dedup();
    Ok(Planned {
        plan: Plan {
            costs,
            paths: work.paths.as_slice().into(),
            baked: work.baked.as_slice().into(),
            unit: Unit {
                id: 0,
                start: block.entry_pc(),
            },
        },
        faults,
        block,
    })
}

/// The scan of one block.
struct Planner<'a, F> {
    /// The constants defined so far, the paths and the baked pages found so far.
    work: &'a mut Work,
    /// PC of the current instruction.
    pc: u32,
    faults: Vec<(u32, F)>,
}

impl<F> Planner<'_, F> {
    /// Notes the instruction boundaries and constants of `op`.
    fn note(&mut self, op: &Op) {
        match *op {
            Op::InstrStart { pc, .. } => self.pc = pc,
            Op::Const(d, c) => {
                let (consts, i) = (&mut self.work.consts, d.index() as usize);
                if consts.len() <= i {
                    consts.resize(i + 1, None);
                }
                consts[i] = Some(c);
            }
            _ => {}
        }
    }

    /// A constant unmapped access in the current instruction: its fault-table entry.
    fn fault(&mut self, f: F) -> Path {
        self.faults.push((self.pc, f));
        Path::Fault(self.faults.len() - 1)
    }

    /// RAM/flash at constant `a`: bake the host address if the access may load there directly now; stores
    /// check the entry at run time. Both read the page table of the current table key's view, and the block runs
    /// only under that key. A baked load stays correct while its pages keep their flags in that view: regions are
    /// add-only, and a page that gets the `SLOW_ACCESS` machine bit invalidates the view's blocks with baked loads
    /// on it (the block registers its pages, [`Plan::baked`]). Loads touching a page that once had it
    /// (sticky) are not baked.
    fn memory_path(&mut self, mem: &GuestMemory, sticky: &BTreeSet<u32>, a: ConstAccess) -> Path {
        let ConstAccess {
            addr, size, store, ..
        } = a;
        let (load, readonly) = (
            mem.entry(addr, false),
            mem.entry(addr, true) & PAGE_READONLY != 0,
        );
        let sticky = !store && pages_of(addr, size).any(|p| sticky.contains(&p));
        let path = match mem.host_address(addr) {
            Some(_) if store && readonly => Path::Slow,
            Some(host) if !sticky && load & slow_mask(addr, size, false) == 0 => Path::Direct {
                host,
                entry: mem.entry_address(addr, true),
                mask: slow_mask(addr, size, true),
            },
            _ => paged_path(mem, a),
        };
        if !store && matches!(path, Path::Direct { .. }) {
            self.work.baked.extend(pages_of(addr, size));
        }
        path
    }
}

/// Any page at constant `a`: the entry is checked at run time against the flags this access can meet (the
/// next page's only if it runs into it; whether it has host memory if it had none at translation time).
fn paged_path(mem: &GuestMemory, a: ConstAccess) -> Path {
    let unmapped = if mem.host_address(a.addr).is_some() {
        0
    } else {
        PAGE_MAPPED
    };
    Path::Paged {
        entry: mem.entry_address(a.addr, a.store),
        addr: a.addr,
        mask: slow_mask(a.addr, a.size, a.store) | unmapped,
    }
}

/// A load or store at a constant address.
#[derive(Clone, Copy)]
struct ConstAccess {
    addr: u32,
    size: Size,
    kind: AccessKind,
    unprivileged: bool,
    store: bool,
}

/// The load or store `op` if its address is a constant (with specialization on).
fn constant_access(op: &Op, consts: &[Option<u64>], specialize: bool) -> Option<ConstAccess> {
    let (addr, size, kind, unprivileged, store) = match *op {
        Op::Load {
            addr,
            size,
            kind,
            unprivileged,
            ..
        } => (addr, size, kind, unprivileged, false),
        Op::Store {
            addr,
            size,
            kind,
            unprivileged,
            ..
        } => (addr, size, kind, unprivileged, true),
        _ => return None,
    };
    let a = consts
        .get(addr.index() as usize)
        .copied()
        .flatten()
        .filter(|_| specialize)?;
    #[expect(clippy::cast_possible_truncation, reason = "I32 constant")]
    let addr = a as u32;
    Some(ConstAccess {
        addr,
        size,
        kind,
        unprivileged,
        store,
    })
}

/// The validation error of one op: a helper call with more arguments than the slow-path encoding carries (the
/// registers are checked by [`resolve`]).
fn validate(op: &Op) -> Result<(), JitError> {
    match *op {
        Op::Helper { ref args, .. } if args.len() > usize::from(u8::MAX) => {
            Err(JitError::TooManyHelperArgs)
        }
        _ => Ok(()),
    }
}

/// The slot of `reg` for an access of type `ty`: missing from the layout or narrower than the access is an error.
fn resolve(layout: &StateLayout, reg: RegId, ty: Ty) -> Result<PlannedReg, JitError> {
    let slot = layout.slot(reg).ok_or(JitError::UnknownRegister(reg))?;
    if u32::from(slot.width) * 8 < ty.bits() {
        return Err(JitError::NarrowSlot(reg));
    }
    Ok(PlannedReg {
        offset: slot.offset,
        width: slot.width,
    })
}

/// Cost of each instruction (in `InstrStart` order).
///
/// # Errors
/// A block whose instructions cost no cycles (a loop of it would never
/// use up a budget; in a loop of chained blocks not even the dispatcher would see it).
fn instr_costs(block: &Block, costs: &mut Vec<u64>) -> Result<Box<[u64]>, JitError> {
    for op in block.ops() {
        if let Op::InstrStart { pc, cycles } = op {
            if u32::from(*cycles) > word::MAX_STOP_COST {
                return Err(JitError::InstrCost {
                    pc: *pc,
                    cycles: u32::from(*cycles),
                });
            }
            costs.push(u64::from(*cycles));
        }
    }
    if costs.iter().sum::<u64>() == 0 {
        return Err(JitError::ZeroCost {
            pc: block.entry_pc(),
        });
    }
    Ok(costs.as_slice().into())
}

/// The pages an access of `size` at `a` touches: its own and, if it runs into it, the next one.
fn pages_of(a: u32, size: Size) -> impl Iterator<Item = u32> {
    pages_of_bytes(a, size.bits() / 8)
}

/// The pages `len` bytes at `a` touch: its own and, if it runs into it, the next one.
fn pages_of_bytes(a: u32, len: u32) -> impl Iterator<Item = u32> {
    let first = a >> PAGE_BITS;
    let last = a.wrapping_add(len - 1) >> PAGE_BITS;
    [first, last]
        .into_iter()
        .take(if first == last { 1 } else { 2 })
}

#[cfg(test)]
mod tests {
    use sim_ir::{Builder, Terminator};

    use super::*;
    use crate::runtime::PageBits;
    use crate::runtime::Runtime;
    use crate::tests::{FLASH, Plain, r0_layout};

    /// Two bytes before the end of the first page of flash: a word there runs into the next page.
    const EDGE: u32 = FLASH + (1 << PAGE_BITS) - 2;

    /// Loads at two constant addresses with a computed one between them.
    fn block() -> Block {
        let mut b = Builder::new(0);
        b.instr(0, 3);
        let first = b.constant(Ty::I32, 0x2000_0000);
        let word = b.load(Ty::I32, first, Size::Word, (AccessKind::Data, false));
        let sum = b.bin(sim_ir::BinOp::Add, word, word);
        let _ = b.load(Ty::I32, sum, Size::Word, (AccessKind::Data, false));
        let second = b.constant(Ty::I32, 0x2000_0100);
        let byte = b.load(Ty::I32, second, Size::Byte, (AccessKind::Data, false));
        b.set_reg(RegId(0), byte);
        b.finish(Terminator::Jump(2)).unwrap()
    }

    fn planned(rt: &Runtime, block: &Block, layout: &StateLayout) -> Result<Plan, JitError> {
        let cx = PlanCx {
            layout,
            mem: rt.memory(),
            sticky: &BTreeSet::new(),
            env: &Plain(0),
            specialize: true,
            images: true,
        };
        plan(block.clone(), &cx).map(|p| p.plan)
    }

    #[test]
    fn paths_are_found_by_op_index() {
        let plan = planned(&Runtime::new(), &block(), &r0_layout()).unwrap();
        assert_eq!(&*plan.costs, [3]);
        let addr = |op| match plan.path(op) {
            Path::Paged { addr, .. } => Some(addr),
            _ => None,
        };
        assert_eq!(addr(2), Some(0x2000_0000));
        assert_eq!(addr(6), Some(0x2000_0100));
        // Everything else, the computed address included, takes the generic path.
        for op in [0, 1, 3, 4, 5, 7, 100] {
            assert_eq!((plan.path(op), addr(op)), (Path::Generic, None));
        }
    }

    /// A constant access to a page without host memory at translation time tests `MAPPED` at run time; one to a
    /// page with host memory leaves it out (the page keeps it: regions are add-only).
    #[test]
    fn paged_masks_test_mapped_only_where_the_page_had_no_host_memory() {
        let path = |rt: &Runtime| planned(rt, &block(), &r0_layout()).unwrap().path(2);
        let paged = |rt: &Runtime, mask| Path::Paged {
            entry: rt.memory().entry_address(0x2000_0000, false),
            addr: 0x2000_0000,
            mask,
        };
        let own = slow_mask(0x2000_0000, Size::Word, false);
        let mut rt = Runtime::new();
        assert_eq!(path(&rt), paged(&rt, own | PAGE_MAPPED));
        rt.memory_mut()
            .add_region(0x2000_0000, 0x1000, crate::RegionKind::Ram)
            .unwrap();
        assert_eq!(path(&rt), paged(&rt, own));
    }

    /// A constant defined after one with a higher value index (as a pass may reorder them) is known at its use
    /// all the same: the table of constants is already long enough for it.
    #[test]
    fn constants_are_known_in_any_definition_order() {
        let mut b = Builder::new(0);
        b.instr(0, 1);
        let low = b.constant(Ty::I32, 0x2000_0000);
        let high = b.constant(Ty::I32, 0x2000_0100);
        let word = b.load(Ty::I32, low, Size::Word, (AccessKind::Data, false));
        let byte = b.load(Ty::I32, high, Size::Byte, (AccessKind::Data, false));
        let sum = b.bin(sim_ir::BinOp::Add, word, byte);
        b.set_reg(RegId(0), sum);
        let block = b.finish(Terminator::Jump(2)).unwrap();
        let mut ops = block.ops().to_vec();
        ops.swap(1, 2);
        assert_eq!(
            (&ops[1], &ops[2]),
            (&Op::Const(high, 0x2000_0100), &Op::Const(low, 0x2000_0000)),
            "the higher value index is defined first"
        );
        let reordered = Block::replay(0, ops, Terminator::Jump(2)).unwrap();
        let plan = planned(&Runtime::new(), &reordered, &r0_layout()).unwrap();
        let addr = |op| match plan.path(op) {
            Path::Paged { addr, .. } => Some(addr),
            _ => None,
        };
        assert_eq!(
            [addr(3), addr(4), addr(5)],
            [Some(0x2000_0000), Some(0x2000_0100), None],
            "both constant loads are paged, the addition is no access"
        );
    }

    /// Flash holding `0x2000_0010` at `FLASH + 0x20` (a pointer into RAM), `FLASH + 0x60` at `FLASH + 0x40` (a
    /// pointer into flash, which holds 5), and 7 at [`EDGE`] (across the page edge); and RAM.
    fn pool_runtime() -> Runtime {
        let mut rt = Runtime::new();
        let mut mem = rt.memory_mut();
        mem.add_region(FLASH, 0x2000, crate::RegionKind::Rom)
            .unwrap();
        mem.add_region(0x2000_0000, 0x1000, crate::RegionKind::Ram)
            .unwrap();
        for (at, word) in [
            (FLASH + 0x20, 0x2000_0010),
            (FLASH + 0x40, FLASH + 0x60),
            (FLASH + 0x60, 5),
            (EDGE, 7),
        ] {
            assert!(mem.write(at, &u32::to_le_bytes(word)));
        }
        rt
    }

    /// A block at FLASH + 0x10 that loads the word at `pool`, then the word it points to, and adds the two.
    fn pool_block(pool: u32) -> Block {
        let mut b = Builder::new(FLASH + 0x10);
        b.instr(FLASH + 0x10, 1);
        let at = b.constant(Ty::I32, u64::from(pool));
        let pointer = b.load(Ty::I32, at, Size::Word, (AccessKind::Data, false));
        let word = b.load(Ty::I32, pointer, Size::Word, (AccessKind::Data, false));
        let sum = b.bin(sim_ir::BinOp::Add, word, pointer);
        b.set_reg(RegId(0), sum);
        b.finish(Terminator::Jump(2)).unwrap()
    }

    /// The loads left in `pool_block(pool)` after [`optimize`], and what it folded.
    fn folded_loads(
        rt: &Runtime,
        sticky: &BTreeSet<u32>,
        specialize: bool,
        pool: u32,
    ) -> (usize, Folded) {
        let mut block = pool_block(pool);
        let layout = r0_layout();
        let cx = PlanCx {
            layout: &layout,
            mem: rt.memory(),
            sticky,
            env: &Plain(0),
            specialize,
            images: true,
        };
        let folded = optimize(&mut block, &cx);
        let loads = block
            .ops()
            .iter()
            .filter(|op| matches!(op, Op::Load { .. }))
            .count();
        (loads, folded)
    }

    fn nothing() -> Folded {
        Folded::default()
    }

    /// A literal in flash folds into a constant, which makes the load of what it points to (flash) a constant
    /// access that folds as well. The block depends on the bytes it read and their page.
    #[test]
    fn literal_loads_from_flash_fold_and_are_recorded() {
        let (loads, folded) = folded_loads(&pool_runtime(), &BTreeSet::new(), true, FLASH + 0x40);
        assert_eq!(loads, 0);
        let reads = vec![(FLASH + 0x40, 4), (FLASH + 0x60, 4)];
        assert_eq!(folded, Folded { reads });
        assert_eq!(folded.pages(), [FLASH >> PAGE_BITS]);
    }

    /// A pointer into RAM folds; the load through it is a constant access to RAM, which stays a load.
    #[test]
    fn a_literal_pointing_into_ram_folds() {
        let (loads, folded) = folded_loads(&pool_runtime(), &BTreeSet::new(), true, FLASH + 0x20);
        assert_eq!((loads, folded.reads), (1, vec![(FLASH + 0x20, 4)]));
    }

    /// A literal across a page edge depends on both pages.
    #[test]
    fn a_literal_across_a_page_edge_records_both_pages() {
        let (loads, folded) = folded_loads(&pool_runtime(), &BTreeSet::new(), true, EDGE);
        assert_eq!(loads, 1, "the word at address 7 is not memory: it stays");
        let page = FLASH >> PAGE_BITS;
        assert_eq!(folded.reads, [(EDGE, 4)]);
        assert_eq!(folded.pages(), [page, page + 1]);
    }

    /// What cannot be relied on stays a load: a block translated without specialization, a page that had
    /// `SLOW_ACCESS` or has it, a pool the environment does not call memory.
    #[test]
    fn loads_that_cannot_be_relied_on_stay() {
        let rt = pool_runtime();
        let none = BTreeSet::new();
        let stays = |rt: &Runtime, sticky: &BTreeSet<u32>, specialize: bool, pool: u32| {
            assert_eq!(folded_loads(rt, sticky, specialize, pool), (2, nothing()));
        };
        stays(&rt, &none, false, FLASH + 0x40);
        stays(
            &rt,
            &BTreeSet::from([FLASH >> PAGE_BITS]),
            true,
            FLASH + 0x40,
        );
        let mut slow = pool_runtime();
        slow.memory_mut()
            .set_machine_bits(FLASH, PageBits::SlowAccess);
        stays(&slow, &none, true, FLASH + 0x40);
        let mut elsewhere = Runtime::new();
        elsewhere
            .memory_mut()
            .add_region(0x0A00_0000, 0x1000, crate::RegionKind::Rom)
            .unwrap();
        stays(&elsewhere, &none, true, 0x0A00_0020);
    }

    #[test]
    fn baking_pages_merges_them_into_the_sorted_pages_of_the_baked_loads() {
        let mut plan = planned(&Runtime::new(), &block(), &r0_layout()).unwrap();
        plan.baked = vec![3, 9].into();
        plan.bake(&[1, 3, 4]);
        assert_eq!(&*plan.baked, [1, 3, 4, 9]);
    }

    #[test]
    fn a_plan_does_not_see_the_one_before_it() {
        let (rt, layout) = (Runtime::new(), r0_layout());
        let first = planned(&rt, &block(), &layout).unwrap();
        // A plan that fails after its scan has started (the register is not in the layout) ...
        let empty = StateLayout::from_vec(Vec::new()).unwrap();
        assert_eq!(
            planned(&rt, &block(), &empty).unwrap_err().to_string(),
            JitError::UnknownRegister(RegId(0)).to_string()
        );
        // ... leaves nothing behind for the next one.
        assert_eq!(planned(&rt, &block(), &layout).unwrap(), first);
    }

    /// The planned block of one instruction with the ops `f` builds, for `layout`.
    fn plan_of(
        layout: &StateLayout,
        f: impl FnOnce(&mut Builder),
    ) -> Result<PlannedBlock, JitError> {
        let rt = Runtime::new();
        let mut b = Builder::new(0);
        b.instr(0, 1);
        f(&mut b);
        let block = b.finish(Terminator::Jump(2)).unwrap();
        let cx = PlanCx {
            layout,
            mem: rt.memory(),
            sticky: &BTreeSet::new(),
            env: &Plain(0),
            specialize: true,
            images: true,
        };
        plan(block, &cx).map(|p| p.block)
    }

    /// A word at 0 and a byte at 4.
    fn two_slots() -> StateLayout {
        StateLayout::from_vec(vec![
            sim_types::StateSlot {
                name: "w",
                offset: 0,
                width: 4,
            },
            sim_types::StateSlot {
                name: "b",
                offset: 4,
                width: 1,
            },
        ])
        .unwrap()
    }

    /// Each register access of the planned block carries the offset and width of its slot.
    #[test]
    fn planned_register_accesses_carry_their_slots() {
        let planned = plan_of(&two_slots(), |b| {
            let w = b.get_reg(Ty::I32, RegId(0));
            let byte = b.constant(Ty::I8, 1);
            b.set_reg(RegId(1), byte);
            b.set_reg(RegId(0), w);
        })
        .unwrap();
        let slots: Vec<(u32, u8)> = planned
            .ops()
            .iter()
            .filter_map(|op| match *op {
                Op::GetReg(_, s) | Op::SetReg(s, _) => Some((s.offset(), s.width())),
                _ => None,
            })
            .collect();
        assert_eq!(slots, [(0, 4), (4, 1), (0, 4)]);
    }

    /// The registers are resolved after the scan: a block with both a missing register and a helper call with
    /// too many arguments reports the helper call, wherever the register is; of two register errors, the first in
    /// program order.
    #[test]
    fn register_errors_come_after_helper_argument_errors_and_in_program_order() {
        let layout = two_slots();
        let e = plan_of(&layout, |b| {
            let v = b.get_reg(Ty::I32, RegId(9));
            b.call(sim_ir::HelperId(0), &[v; 256]);
        })
        .unwrap_err();
        assert_eq!(e.to_string(), JitError::TooManyHelperArgs.to_string());
        let e = plan_of(&layout, |b| {
            let wide = b.constant(Ty::I32, 1);
            b.set_reg(RegId(1), wide);
            let v = b.get_reg(Ty::I32, RegId(9));
            b.set_reg(RegId(0), v);
        })
        .unwrap_err();
        assert_eq!(e.to_string(), JitError::NarrowSlot(RegId(1)).to_string());
    }
}

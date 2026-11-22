//! Memory and helper lowering (jit-memory.md "Constant addresses", "Code-write detection").

use cranelift_codegen::ir::condcodes::IntCC;
use cranelift_codegen::ir::{
    self, AbiParam, BlockArg, InstBuilder, MemFlagsData, Signature, StackSlotData, StackSlotKind,
    Type, Value, types,
};
use cranelift_codegen::isa::CallConv;
use cranelift_frontend::FunctionBuilder;
use sim_ir::{HelperId, Ty, Val};
use sim_types::image::{KIND_FORMULA, KIND_LOAD, KIND_PLACED, KIND_STORE};
use sim_types::{AccessKind, Size};

use super::{Lower, cl_ty, info, trusted};
use crate::exit::word::{self, Reason};
use crate::hooks::Site;
use crate::plan::Path;
use crate::runtime::{
    FAST_BYTE, FormulaTarget, PAGE_BITS, PAGE_MAPPED, PAGE_SIZE, SLOW_ON_LOAD, SLOW_ON_STORE,
    STORE_TABLE_OFFSET, SlowPath, frame_offsets as fo, next_only_byte,
};

/// The bias of a fast-path host address: the entry of a fast page is its base plus [`PAGE_MAPPED`], so `addr +
/// entry` is the host address plus `PAGE_MAPPED`; the access subtracts it in its address offset, at no cost.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    reason = "PAGE_MAPPED is a small flag"
)]
const BIAS: i32 = PAGE_MAPPED as i32;

/// Size, kind and privilege of an access.
#[derive(Clone, Copy)]
pub(super) struct Acc {
    pub size: Size,
    pub kind: AccessKind,
    pub unprivileged: bool,
}

impl Acc {
    pub(super) const fn new(size: Size, kind: AccessKind, unprivileged: bool) -> Self {
        Self {
            size,
            kind,
            unprivileged,
        }
    }

    const fn bytes(self) -> u32 {
        self.size.bits() / 8
    }

    const fn ty(self) -> Type {
        match self.size {
            Size::Byte => types::I8,
            Size::Half => types::I16,
            Size::Word => types::I32,
        }
    }
}

/// Signatures of the slow-path adapters (see `crate::runtime::frame_offsets`) and of the blocks (chain sites).
pub(super) struct Sigs {
    load: ir::SigRef,
    store: ir::SigRef,
    helper: ir::SigRef,
    pub(super) tail: ir::SigRef,
}

impl Sigs {
    /// The slow-path adapters (`preserve_all`) and the blocks with signature `block`.
    pub(super) fn import(b: &mut FunctionBuilder<'_>, block: &Signature, p: Type) -> Self {
        let mut import = |cc: CallConv, params: &[Type], ret: Option<Type>| {
            let mut s = Signature::new(cc);
            s.params.extend(params.iter().map(|&t| AbiParam::new(t)));
            s.returns.extend(ret.map(AbiParam::new));
            b.import_signature(s)
        };
        let mut slow = |kind: SlowPath| import(CallConv::PreserveAll, &kind.params(p), None);
        Self {
            load: slow(SlowPath::Load),
            store: slow(SlowPath::Store),
            helper: slow(SlowPath::Helper),
            tail: b.import_signature(block.clone()),
        }
    }
}

/// Little-endian guest memory access; host addresses are not necessarily aligned.
fn le() -> MemFlagsData {
    MemFlagsData::new()
        .with_endianness(ir::Endianness::Little)
        .with_notrap()
}

impl Lower<'_, '_> {
    /// A load into `dst`.
    pub(super) fn load_op(&mut self, dst: Val, addr: Val, acc: Acc, signed: bool) {
        let raw = self.load(addr, acc);
        let x = self.loaded(dst, raw, signed);
        self.set(dst, x);
    }

    /// The value of `dst` from the `raw` result of a load (of the access size; sign- or zero-extended).
    fn loaded(&mut self, dst: Val, raw: Value, signed: bool) -> Value {
        let to = cl_ty(dst.ty());
        let from = self.b.func.dfg.value_type(raw);
        match (to == from, signed) {
            (true, _) => raw,
            (false, true) => self.b.ins().sextend(to, raw),
            (false, false) => self.b.ins().uextend(to, raw),
        }
    }

    /// Loads `acc.size` bytes; the result (raw) has the size's type.
    fn load(&mut self, addr: Val, acc: Acc) -> Value {
        let path = self.cx.plan.path(self.at);
        let a = self.val(addr);
        let join = self.b.create_block();
        self.b.append_block_param(join, acc.ty());
        match path {
            Path::Generic => {
                let (slow, host) = self.lookup(a, acc, false);
                self.fast_load(host, acc, join);
                self.b.switch_to_block(slow);
                self.slow_load(a, acc, join);
            }
            Path::Direct { host, .. } => {
                let host = self.biased_const(host);
                self.fast_load(host, acc, join);
            }
            Path::Paged { entry, addr, mask } => {
                let (slow, host) = self.paged(entry, addr, (mask, false));
                self.fast_load(host, acc, join);
                self.b.switch_to_block(slow);
                self.slow_load(a, acc, join);
            }
            Path::Image {
                kind,
                formula: Some(formula),
                ..
            } => {
                let (placed, slow) = self.formula_check(kind);
                self.formula_load(formula, (false, slow), join);
                self.b.switch_to_block(placed);
                self.formula_load(formula, (true, slow), join);
                self.b.switch_to_block(slow);
                self.slow_load(a, acc, join);
            }
            Path::Image { host, kind, .. } => {
                let slow = self.kind_check(kind, KIND_LOAD);
                let host = self.host_const(host);
                let v = self.b.ins().load(types::I32, trusted(), host, 0);
                self.b.ins().jump(join, &[BlockArg::Value(v)]);
                self.b.switch_to_block(slow);
                self.slow_load(a, acc, join);
            }
            Path::Slow => self.slow_load(a, acc, join),
            Path::Fault(i) => {
                self.const_fault(i);
                let v = self.b.ins().iconst(acc.ty(), 0);
                self.b.ins().jump(join, &[BlockArg::Value(v)]);
            }
        }
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    /// A word load computed from the counter formula record and the run times of `formula`
    /// (`sim_types::image::{run_time, formula_value}`): the access's cycle `n0 - budget - rest`, its instant, then
    /// the count. A run without run times (`ok` 0) takes `slow`. The kind byte says `KIND_FORMULA` only once the
    /// record holds a `FormulaRecord` (`GuestMemory::set_formula` writes both), so its period and cycle length,
    /// which the code divides by, are nonzero. `placed`: the kind byte says `KIND_PLACED`, so the count goes in its
    /// field ([`Self::in_field`]); else the count is the whole register's value, and the place words are unread.
    fn formula_load(
        &mut self,
        formula: FormulaTarget,
        (placed, slow): (bool, ir::Block),
        join: ir::Block,
    ) {
        let times = self.host_const(formula.times);
        let ok = self.word64(times, 0);
        let go = self.b.create_block();
        self.b.ins().brif(ok, go, &[], slow, &[]);
        self.b.switch_to_block(go);
        let n0 = self.word64(times, 1);
        let budget = self.frame_load(types::I64, fo::BUDGET);
        let n = self.b.ins().isub(n0, budget);
        let rest = self.rest_from().cast_signed();
        let n = self.b.ins().iadd_imm_s(n, -rest);
        let t = self.cycle_time(times, n);
        let record = self.host_const(formula.record);
        let k = self.formula_count(record, t);
        let v = self.formula_value(record, k);
        let v = if placed { self.in_field(record, v) } else { v };
        self.b.ins().jump(join, &[BlockArg::Value(v)]);
    }

    /// The test of a formula's kind byte at host address `kind`, in the block it ends: on to the whole register's
    /// formula where the byte says `KIND_FORMULA` alone; else the blocks of a placed formula (`KIND_FORMULA` with
    /// `KIND_PLACED`) and of the slow path (cold), returned.
    fn formula_check(&mut self, kind: usize) -> (ir::Block, ir::Block) {
        let k = self.host_const(kind);
        let byte = self.b.ins().load(types::I8, trusted(), k, 0);
        let shape = self
            .b
            .ins()
            .band_imm_u(byte, i64::from(KIND_FORMULA | KIND_PLACED));
        let whole = (self.b.ins()).icmp_imm_s(IntCC::Equal, shape, i64::from(KIND_FORMULA));
        let (go, other) = (self.b.create_block(), self.cold_block());
        self.b.ins().brif(whole, go, &[], other, &[]);
        self.b.switch_to_block(other);
        let full = KIND_FORMULA | KIND_PLACED;
        let placed = self
            .b
            .ins()
            .icmp_imm_s(IntCC::Equal, shape, i64::from(full));
        let (to_placed, slow) = (self.b.create_block(), self.cold_block());
        self.b.ins().brif(placed, to_placed, &[], slow, &[]);
        self.b.switch_to_block(go);
        (to_placed, slow)
    }

    /// Word `k` (a `u64`) at host address `base`.
    fn word64(&mut self, base: Value, k: i32) -> Value {
        self.b.ins().load(types::I64, trusted(), base, 8 * k)
    }

    /// The count at instant `t` of the record at `record`: `t >= first ? (t - first) / period + 1 + kbase :
    /// kbase`.
    fn formula_count(&mut self, record: Value, t: Value) -> Value {
        let first = self.word64(record, 0);
        let kbase = self.word64(record, 2);
        let (ticking, counted) = (self.b.create_block(), self.b.create_block());
        self.b.append_block_param(counted, types::I64);
        let past = (self.b.ins()).icmp(IntCC::UnsignedGreaterThanOrEqual, t, first);
        (self.b.ins()).brif(past, ticking, &[], counted, &[BlockArg::Value(kbase)]);
        self.b.switch_to_block(ticking);
        let period = self.word64(record, 1);
        let d = self.b.ins().isub(t, first);
        let q = self.b.ins().udiv(d, period);
        let q = self.b.ins().iadd_imm_s(q, 1);
        let k = self.b.ins().iadd(q, kbase);
        self.b.ins().jump(counted, &[BlockArg::Value(k)]);
        self.b.switch_to_block(counted);
        self.b.block_params(counted)[0]
    }

    /// The counter's value of count `count` of the record at `record`: `(steps, from) = count < s0 ? (count, v0) :
    /// ((count - s0) % len, base2)`, then `from + (steps ^ neg) - neg`, its low 32 bits.
    fn formula_value(&mut self, record: Value, count: Value) -> Value {
        let s0 = self.word64(record, 3);
        let v0 = self.word64(record, 5);
        let (wrapped, walked) = (self.b.create_block(), self.b.create_block());
        self.b.append_block_param(walked, types::I64);
        self.b.append_block_param(walked, types::I64);
        let before = self.b.ins().icmp(IntCC::UnsignedLessThan, count, s0);
        let start = [BlockArg::Value(count), BlockArg::Value(v0)];
        self.b.ins().brif(before, walked, &start, wrapped, &[]);
        self.b.switch_to_block(wrapped);
        let len = self.word64(record, 4);
        let base2 = self.word64(record, 6);
        let past = self.b.ins().isub(count, s0);
        let steps = self.b.ins().urem(past, len);
        let cycled = [BlockArg::Value(steps), BlockArg::Value(base2)];
        self.b.ins().jump(walked, &cycled);
        self.b.switch_to_block(walked);
        let (steps, from) = (
            self.b.block_params(walked)[0],
            self.b.block_params(walked)[1],
        );
        let neg = self.word64(record, 7);
        let flipped = self.b.ins().bxor(steps, neg);
        let value = self.b.ins().iadd(from, flipped);
        let value = self.b.ins().isub(value, neg);
        self.b.ins().ireduce(types::I32, value)
    }

    /// The 32-bit count `value` of the placed record at `record` in its register: `((value << lsb) & mask) | other`,
    /// the shift modulo 32 (an `i32` shift masks its amount). A placed record's mask isn't all ones
    /// (`FormulaRecord::has_place`).
    fn in_field(&mut self, record: Value, value: Value) -> Value {
        let lsb = self.word64(record, 8);
        let mask = self.word64(record, 9);
        let other = self.word64(record, 10);
        let mask = self.b.ins().ireduce(types::I32, mask);
        let other = self.b.ins().ireduce(types::I32, other);
        let shifted = self.b.ins().ishl(value, lsb);
        let field = self.b.ins().band(shifted, mask);
        self.b.ins().bor(field, other)
    }

    /// The start of cycle `n` of the run times at `times` in picoseconds (`sim_types::image::run_time`):
    /// `n * whole + ceil((n * rem - excess) / num)+ + base`, the division only past the excess.
    fn cycle_time(&mut self, times: Value, n: Value) -> Value {
        let rem = self.word64(times, 3);
        let excess = self.word64(times, 5);
        let frac = self.b.ins().imul(n, rem);
        let (carried, started) = (self.b.create_block(), self.b.create_block());
        self.b.append_block_param(started, types::I64);
        let zero = self.b.ins().iconst(types::I64, 0);
        let over = (self.b.ins()).icmp(IntCC::UnsignedGreaterThan, frac, excess);
        (self.b.ins()).brif(over, carried, &[], started, &[BlockArg::Value(zero)]);
        self.b.switch_to_block(carried);
        let num = self.word64(times, 4);
        let x = self.b.ins().isub(frac, excess);
        let x = self.b.ins().iadd_imm_s(x, -1);
        let q = self.b.ins().udiv(x, num);
        let q = self.b.ins().iadd_imm_s(q, 1);
        self.b.ins().jump(started, &[BlockArg::Value(q)]);
        self.b.switch_to_block(started);
        let carry = self.b.block_params(started)[0];
        let whole = self.word64(times, 2);
        let base = self.word64(times, 6);
        let t = self.b.ins().imul(n, whole);
        let t = self.b.ins().iadd(t, carry);
        self.b.ins().iadd(t, base)
    }

    fn fast_load(&mut self, host: Value, acc: Acc, join: ir::Block) {
        self.act(Site::FastAccess {
            unit: self.cx.plan.unit,
            store: false,
        });
        let v = self.b.ins().load(acc.ty(), le(), host, -BIAS);
        self.b.ins().jump(join, &[BlockArg::Value(v)]);
    }

    pub(super) fn store(&mut self, addr: Val, val: Val, acc: Acc) {
        let path = self.cx.plan.path(self.at);
        let a = self.val(addr);
        let v = self.val(val);
        let data = Stored {
            narrow: self.narrow(v, cl_ty(val.ty()), acc.ty()),
            low32: self.low32(v, val.ty()),
        };
        let join = self.b.create_block();
        match path {
            Path::Generic => {
                let (slow, host) = self.lookup(a, acc, true);
                self.fast_store(host, data.narrow, join);
                self.b.switch_to_block(slow);
                self.slow_store(a, data.low32, acc, join);
            }
            Path::Direct { host, entry, mask } => {
                let (slow, _) = self.entry_check(entry, mask);
                let host = self.biased_const(host);
                self.fast_store(host, data.narrow, join);
                self.b.switch_to_block(slow);
                self.slow_store(a, data.low32, acc, join);
            }
            Path::Paged { entry, addr, mask } => {
                let (slow, host) = self.paged(entry, addr, (mask, true));
                self.fast_store(host, data.narrow, join);
                self.b.switch_to_block(slow);
                self.slow_store(a, data.low32, acc, join);
            }
            Path::Image {
                host, kind, mask, ..
            } => {
                let slow = self.kind_check(kind, KIND_STORE);
                let host = self.host_const(host);
                let v = self.masked(host, data.narrow, mask);
                self.b.ins().store(trusted(), v, host, 0);
                self.b.ins().jump(join, &[]);
                self.b.switch_to_block(slow);
                self.slow_store(a, data.low32, acc, join);
            }
            Path::Slow => self.slow_store(a, data.low32, acc, join),
            Path::Fault(i) => {
                self.const_fault(i);
                self.b.ins().jump(join, &[]);
            }
        }
        self.b.switch_to_block(join);
    }

    fn fast_store(&mut self, host: Value, v: Value, join: ir::Block) {
        self.act(Site::FastAccess {
            unit: self.cx.plan.unit,
            store: true,
        });
        self.b.ins().store(le(), v, host, -BIAS);
        self.b.ins().jump(join, &[]);
    }

    /// The low 32 bits of an IR value (what a slow-path store receives, as in the evaluator).
    fn low32(&mut self, v: Value, ty: Ty) -> Value {
        match ty.bits() {
            64 => self.b.ins().ireduce(types::I32, v),
            32 => v,
            _ => self.b.ins().uextend(types::I32, v),
        }
    }

    #[expect(clippy::cast_possible_wrap, reason = "host addresses are bit patterns")]
    pub(super) fn host_const(&mut self, host: usize) -> Value {
        self.b.ins().iconst(self.cx.ptr, host as i64)
    }

    /// Host address `host` as a fast-path access takes it (biased, [`BIAS`]).
    fn biased_const(&mut self, host: usize) -> Value {
        self.host_const(host.wrapping_add(PAGE_MAPPED))
    }

    /// Tests bit `bit` of the kind byte at constant host address `kind`: leaves the builder where it is set and
    /// returns the cold block where it is clear.
    fn kind_check(&mut self, kind: usize, bit: u8) -> ir::Block {
        let k = self.host_const(kind);
        let byte = self.b.ins().load(types::I8, trusted(), k, 0);
        let set = self.b.ins().band_imm_u(byte, i64::from(bit));
        let (fast, slow) = (self.b.create_block(), self.cold_block());
        self.b.ins().brif(set, fast, &[], slow, &[]);
        self.b.switch_to_block(fast);
        slow
    }

    /// The word an inline store of `v` writes at host address `host`: `v` where `mask` is all ones, else the old
    /// word outside `mask` and `v` inside it (read-only and reserved bits keep their value).
    fn masked(&mut self, host: Value, v: Value, mask: u32) -> Value {
        if mask == u32::MAX {
            return v;
        }
        let old = self.b.ins().load(types::I32, trusted(), host, 0);
        let keep = self.b.ins().band_imm_u(old, i64::from(!mask));
        let new = self.b.ins().band_imm_u(v, i64::from(mask));
        self.b.ins().bor(keep, new)
    }

    /// Loads the page-table entry at constant host address `entry` and checks `slow_mask` ([`Self::failed`]);
    /// leaves the builder in the fast block and returns (slow block, entry).
    fn entry_check(&mut self, entry: usize, slow_mask: usize) -> (ir::Block, Value) {
        let e = self.host_const(entry);
        let e = self.b.ins().load(self.cx.ptr, trusted(), e, 0);
        let flags = self.failed(e, slow_mask);
        let (fast, slow) = (self.b.create_block(), self.cold_block());
        self.b.ins().brif(flags, slow, &[], fast, &[]);
        self.b.switch_to_block(fast);
        (slow, e)
    }

    /// The page entry at constant host address `entry` for constant guest address `addr`: as
    /// [`Self::lookup`] with the entry address known at translation time (biased host address, [`BIAS`]).
    fn paged(
        &mut self,
        entry: usize,
        addr: u32,
        (slow_mask, store): (usize, bool),
    ) -> (ir::Block, Value) {
        let (slow, e) = self.entry_check(entry, slow_mask);
        let base = self.base(e, (slow_mask, store));
        let host = self.b.ins().iadd_imm_u(base, i64::from(addr));
        (slow, host)
    }

    /// Page-table lookup for an access of `acc` (a store if `store`) at `a` (jit-memory.md "Dynamic addresses"): the fast
    /// path compares the entry's low byte with [`FAST_BYTE`] (host memory, no flag), no page crossing. A page
    /// whose `NEXT_*` flag of the kind is set (the next page needs the slow path, e.g. at a region end) sends every
    /// access to an edge check off the fast path, which continues on the fast path if that flag is the page's only
    /// one besides `MAPPED` ([`next_only_byte`]) and the access stays in the page. The entry comes from the table of the kind and carries no flag of the other kind, so it is
    /// the base plus `MAPPED` where the byte matches. Leaves the builder in the fast block and returns (slow
    /// block, biased host address `a + base + MAPPED`, [`BIAS`]).
    fn lookup(&mut self, a: Value, acc: Acc, store: bool) -> (ir::Block, Value) {
        let p = self.cx.ptr;
        let a64 = self.b.ins().uextend(p, a);
        let page = self.b.ins().ushr_imm_u(a64, i64::from(PAGE_BITS));
        let index = self.b.ins().ishl_imm_u(page, 3);
        let entry_addr = self.b.ins().iadd(self.table, index);
        let offset = if store { STORE_TABLE_OFFSET } else { 0 };
        let entry = self.b.ins().load(p, trusted(), entry_addr, offset);
        let low = self.b.ins().ireduce(types::I8, entry);
        let flags = self
            .b
            .ins()
            .icmp_imm_u(IntCC::NotEqual, low, i64::from(FAST_BYTE));
        let (slow, edge, fast) = (self.cold_block(), self.cold_block(), self.b.create_block());
        // The base the fast block adds (plus `MAPPED`): the entry itself on the fast path (no flag but `MAPPED`),
        // the entry without its other flags after the edge check.
        self.b.append_block_param(fast, p);
        self.b
            .ins()
            .brif(flags, edge, &[], fast, &[BlockArg::Value(entry)]);
        self.b.switch_to_block(edge);
        let to_slow = self.edge_check(low, (a64, acc), store);
        let stripped = self.strip(entry);
        self.b
            .ins()
            .brif(to_slow, slow, &[], fast, &[BlockArg::Value(stripped)]);
        self.b.switch_to_block(fast);
        let base = self.b.block_params(fast)[0];
        let host = self.b.ins().iadd(a64, base);
        (slow, host)
    }

    /// The edge check of [`Self::lookup`] for the low byte `low` of a page entry of the table of `store`: non-zero
    /// (slow path) unless the byte is [`next_only_byte`] (host memory, no flag but the kind's `NEXT_*`), or if the
    /// access runs into the next page.
    fn edge_check(&mut self, low: Value, (a64, acc): (Value, Acc), store: bool) -> Value {
        let byte = i64::from(next_only_byte(store));
        let flags = self.b.ins().icmp_imm_u(IntCC::NotEqual, low, byte);
        if acc.bytes() == 1 {
            return flags;
        }
        let off = self.b.ins().band_imm_u(a64, i64::from(PAGE_SIZE - 1));
        let limit = i64::from(PAGE_SIZE - acc.bytes());
        let crosses = self
            .b
            .ins()
            .icmp_imm_u(IntCC::UnsignedGreaterThan, off, limit);
        self.b.ins().bor(flags, crosses)
    }

    /// The base plus `MAPPED` of page entry `e` of the table of `store` on the fast path of `slow_mask`: the entry
    /// itself if the mask covers every flag of the kind (they are all clear then), else [`Self::strip`].
    fn base(&mut self, e: Value, (slow_mask, store): (usize, bool)) -> Value {
        if slow_mask == if store { SLOW_ON_STORE } else { SLOW_ON_LOAD } {
            e
        } else {
            self.strip(e)
        }
    }

    /// Page entry `e` without its flag bits but `MAPPED` (set on every fast path): base plus `MAPPED`.
    fn strip(&mut self, e: Value) -> Value {
        self.b
            .ins()
            .band_imm_u(e, !i64::from(PAGE_SIZE - 1) | mask(PAGE_MAPPED))
    }

    /// Non-zero if page entry `e` fails the page test of `slow_mask` (the runtime's): a flag of the mask is set,
    /// or `MAPPED` is clear where the mask holds it. Without `MAPPED` in the mask the test leaves it out: the page
    /// is known to have host memory, which it keeps (regions are add-only).
    fn failed(&mut self, e: Value, slow_mask: usize) -> Value {
        let flags = self.b.ins().band_imm_u(e, mask(slow_mask));
        if slow_mask & PAGE_MAPPED == 0 {
            flags
        } else {
            self.b.ins().bxor_imm_u(flags, mask(PAGE_MAPPED))
        }
    }

    /// Calls the adapter of slow path `kind` (the int-only one if the block may call it) with the frame and
    /// `args`.
    /// The call is a `SlowCall` site: its actions run first (profiling.md "Roots").
    fn slow_call(&mut self, kind: SlowPath, sig: ir::SigRef, args: &[Value]) {
        self.act(Site::SlowCall {
            unit: self.cx.plan.unit,
            pc: self.pc,
            kind: kind.call(),
        });
        let slot = if self.int_only {
            kind.int_adapter()
        } else {
            kind.adapter()
        };
        let adapter = self.frame_load(self.cx.ptr, slot);
        self.call_address(adapter, sig, args);
    }

    fn call_address(&mut self, callee: Value, sig: ir::SigRef, args: &[Value]) -> Vec<Value> {
        let mut all = vec![self.frame];
        all.extend_from_slice(args);
        let call = self.b.ins().call_indirect(sig, callee, &all);
        self.b.inst_results(call).to_vec()
    }

    /// The `info` word of the access: with [`info::IMAGE_DECIDED`] on [`Path::Image`], whose kind test generated
    /// code just made.
    fn info(&mut self, acc: Acc) -> Value {
        let decided = match self.cx.plan.path(self.at) {
            Path::Image { .. } => info::IMAGE_DECIDED,
            _ => 0,
        };
        let word = info::access(acc.size, acc.kind, acc.unprivileged, self.rest_from()) | decided;
        self.b.ins().iconst(types::I64, word.cast_signed())
    }

    /// The block's identity (the last argument of every slow-path call).
    fn block_id(&mut self) -> Value {
        self.b
            .ins()
            .iconst(types::I32, i64::from(self.cx.index.cast_signed()))
    }

    fn slow_load(&mut self, addr: Value, acc: Acc, join: ir::Block) {
        let info = self.info(acc);
        let block = self.block_id();
        self.slow_call(SlowPath::Load, self.sigs.load, &[addr, info, block]);
        let raw = self.frame_load(types::I64, fo::VALUE);
        let value = self.b.ins().ireduce(acc.ty(), raw);
        self.after_slow_call(join, Some(value));
    }

    fn slow_store(&mut self, addr: Value, low32: Value, acc: Acc, join: ir::Block) {
        let info = self.info(acc);
        let block = self.block_id();
        self.slow_call(
            SlowPath::Store,
            self.sigs.store,
            &[addr, low32, info, block],
        );
        self.after_slow_call(join, None);
    }

    /// After a slow-path call: reload the register-block pointer (the call may have moved the block), then
    /// dispatch on the status: continue to `join` (with the raw result `value`), fault exit, or stop (`stop.rs`:
    /// the exit at the next instruction, or the op's `Resume` exit).
    fn after_slow_call(&mut self, join: ir::Block, value: Option<Value>) {
        let state = self.frame_load(self.cx.ptr, fo::STATE);
        self.b.def_var(self.state, state);
        let status = self.frame_load(types::I64, fo::STATUS);
        let args: Vec<BlockArg> = value.into_iter().map(BlockArg::Value).collect();
        let not_ok = self.cold_block();
        self.b.ins().brif(status, not_ok, &[], join, &args);
        self.b.switch_to_block(not_ok);
        let is_fault = self.b.ins().icmp_imm_u(IntCC::Equal, status, 1);
        let fault = self.exit_block(
            word::pack_stop(Reason::Fault, self.pc, 0, self.cost()),
            self.rest_after(),
        );
        let (stop, resumes) = self.stop_target();
        self.b.ins().brif(is_fault, fault, &[], stop, &[]);
        if resumes {
            self.resume_exit(stop);
        }
    }

    /// Unconditional fault exit (with the fault at `index` of the block's table); code after it (until the
    /// join) is unreachable.
    fn const_fault(&mut self, index: usize) {
        let w = word::pack_stop(Reason::ConstFault, self.cx.index, index as u64, self.cost());
        let out = self.exit_block(w, self.rest_after());
        self.b.ins().jump(out, &[]);
        let dead = self.b.create_block();
        self.b.switch_to_block(dead);
    }

    /// A helper call into `dst` (if any).
    pub(super) fn helper_op(&mut self, dst: Option<Val>, id: HelperId, args: &[Val]) {
        let raw = self.helper(id, args);
        if let Some(d) = dst {
            let x = self.helper_value(d, raw);
            self.set(d, x);
        }
    }

    /// Calls helper `id` (the plan checked that its arguments fit the encoding); returns its raw result
    /// (`I64`).
    fn helper(&mut self, id: HelperId, args: &[Val]) -> Value {
        let args_ptr = self.helper_args(args);
        #[expect(
            clippy::cast_possible_wrap,
            reason = "at most 255 arguments (validated by the plan)"
        )]
        let count = self.b.ins().iconst(types::I32, args.len() as i64);
        let word = info::helper(id, self.rest_from());
        let info = self.b.ins().iconst(types::I64, word.cast_signed());
        let block = self.block_id();
        self.slow_call(
            SlowPath::Helper,
            self.sigs.helper,
            &[args_ptr, count, info, block],
        );
        let result = self.frame_load(types::I64, fo::VALUE);
        let join = self.b.create_block();
        self.b.append_block_param(join, types::I64);
        self.after_slow_call(join, Some(result));
        self.b.switch_to_block(join);
        self.b.block_params(join)[0]
    }

    /// The value of `dst` from the `raw` result of a helper call.
    fn helper_value(&mut self, dst: Val, raw: Value) -> Value {
        self.fit(raw, types::I64, dst.ty())
    }

    /// The helper arguments, zero-extended to `u64`, in a stack slot (null without arguments).
    fn helper_args(&mut self, args: &[Val]) -> Value {
        let p = self.cx.ptr;
        if args.is_empty() {
            return self.b.ins().iconst(p, 0);
        }
        #[expect(clippy::cast_possible_truncation, reason = "at most 255 arguments")]
        let bytes = 8 * args.len() as u32;
        let slot = self.b.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            bytes,
            3,
        ));
        for (offset, a) in (0i32..).step_by(8).zip(args) {
            let x = self.val(*a);
            let x = self.widen(x, cl_ty(a.ty()), types::I64);
            self.b.ins().stack_store(p, x, slot, offset);
        }
        self.b.ins().stack_addr(p, slot, 0)
    }
}

/// A store's value as the access size (fast path) and as the low 32 bits (slow path).
struct Stored {
    narrow: Value,
    low32: Value,
}

#[expect(clippy::cast_possible_wrap, reason = "page flag masks are small")]
const fn mask(flags: usize) -> i64 {
    flags as i64
}

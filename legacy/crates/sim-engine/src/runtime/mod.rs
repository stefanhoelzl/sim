//! The runtime, the only unsafe code of the simulator (specs/architecture/coding-guidelines.md): the guest
//! memory arena and its page table, executable code (via `cranelift-jit`), entering generated code
//! and the `extern "C"` trampolines generated code calls for its slow paths.
//!
//! Trust boundaries (crates/sim-engine/README.md "Trust boundary"):
//! - **Crate boundary (residual trust):** the public API of `sim-engine` accepts only `sim-ir` blocks, which
//!   cannot express host addresses. [`Runtime::install`] is the one crate-visible item that hands arbitrary
//!   machine code to the runtime; inside the crate only the lowering (`crate::lower`, via the JIT's
//!   translate path) and tests may call it. Generated code must access memory only through the pointers
//!   this module hands out (frame, page table, host pointers of guest pages, of image words and of their kind
//!   bytes, of formula records and of the run times). A fast-path access may run up
//!   to 3 bytes past its page only where the page's `NEXT_*` flag of its kind is clear, i.e. the next page
//!   has host memory of the same base (memory module documentation). That is trusted, not
//!   checked at run time; tests check it (crates/sim-engine/README.md "Trust boundary"): a property test compares every
//!   page's host address with the regions. No test checks that each fast access computes its host address from its
//!   page entry.
//! - **Module boundary (soundness):** for everything else, this module is the boundary. Every `SAFETY`
//!   argument in it relies only on items private to `runtime` (visibility `pub(super)` or narrower): the
//!   entry address inside a [`CodeHandle`], the [`Frame`] and its pointers, the code module and the
//!   executable memory, `&mut GuestMemory` and its constructor. The `pub(crate)` items this module exports
//!   are either read-only, plain values (page flags, frame offsets, budget, monitor), or safe operations
//!   whose invariants are kept inside the module ([`MemoryMut`], [`Callbacks`]). Safe code in the other
//!   modules of the crate (`#![forbid(unsafe_code)]`) therefore cannot forge a handle, point the frame
//!   elsewhere, or replace or free memory that generated code uses.
//!
//! Ownership model (what makes the unsafe code sound):
//! - Every buffer of the runtime that generated code touches, except the image words, the formula records and
//!   the run times (below), is a [`buf::RawBuf`]: a heap allocation owned
//!   exclusively and only ever accessed through raw pointers, so Rust references never alias the bytes
//!   generated code reads and writes.
//! - The register block (the core's `bytemuck::Pod` registers) is worked on in place
//!   (specs/architecture/core-machine.md "Registers in place"): it lives inside the callbacks' data (the JIT's handler,
//!   which
//!   borrows the environment that owns the core), and [`Callbacks::registers`] says where. The frame holds a
//!   raw pointer to it only while generated code runs: [`Runtime::enter`] derives it through the callback
//!   pointer, and every trampoline derives it again after its callback returned. During a callback,
//!   generated code is suspended and holds no Rust reference, so the callback may use, replace or move the
//!   register block (through `&mut` to the whole environment); the pointer left in the frame is stale until
//!   the trampoline overwrites it and is never dereferenced in between. Generated code reloads the pointer
//!   from the frame after every call (lowering).
//! - A register image that generated code reads and writes (a constant-address word of an image mapping) is
//!   no [`buf::RawBuf`] but `Arc<[ImagePage]>` of relaxed atomics, shared with the model's register block:
//!   every Rust access to it goes through a shared reference to an atomic word, so no reference asserts
//!   uniqueness over the words either. The mapping's kind bytes are a [`buf::RawArray`]. Its formula records
//!   (a boxed slice) and the memory's run times (a box) are relaxed atomics too, owned by the mapping and the
//!   memory, written only through shared references to the atomic words, and never moved or freed while the
//!   memory lives.
//! - Guest memory regions and image mappings are add-only and live as long as the [`Runtime`] (a mapping keeps
//!   its own clone of its image); host pointers baked into
//!   generated code or stored in the page table therefore stay valid for as long as any code exists. The
//!   memory and the code module never leave their runtime, so they cannot be swapped between runtimes or
//!   replaced. This holds structurally: the fields of [`Runtime`] are private to this module, no function
//!   of the module returns `&mut GuestMemory` or `&mut CodeModule` (callbacks and callers get the
//!   [`MemoryMut`] view, whose field is private and which implements `Deref` but not `DerefMut`), and
//!   `GuestMemory` cannot be constructed outside the module. Outside code cannot even name the fields, so a compile-fail test would only
//!   test Rust's privacy rules; the one thing a later change could add by accident, `DerefMut` for
//!   [`MemoryMut`], is guarded mechanically by the `memory_mut_has_no_deref_mut` unit test (it stops compiling).
//!   The rest is kept by reviewing this module, the soundness boundary.
//! - Code is entered only through [`Runtime::enter`], which checks the (process-unique) code generation and
//!   fills the [`Frame`] with pointers derived from the live `&mut` borrows of that call (guest memory, entry
//!   table, callbacks, register block). They stay in the frame afterwards, stale and never read: only
//!   trampolines dereference them, trampolines run only inside `enter`, and every `enter` overwrites all four
//!   before it runs code. The other frame fields are written outside `enter`, each by one owner: the spill
//!   pointer by [`Runtime::new`] (the area is allocated once per runtime and never replaced), the
//!   page-table pointer by [`Runtime::new`] and [`Runtime::switch_table`] (each view's table is allocated once per
//!   [`GuestMemory`] and never freed while it lives: a switch swaps the tables' owners, not their allocations, and
//!   the memory never leaves the runtime), the process-wide int-only adapters by `Frame::default`, and
//!   the slow-path adapters by the code module with each code generation (`code` module documentation).
//!   Handles cannot be forged: the entry address of a [`CodeHandle`] is private to this module.
//! - Block chaining (crates/sim-engine/README.md "Block chaining"): during an `enter` call, generated code may tail-call other
//!   blocks through the entry table of the current view (`entries::EntryTables`, one table per view of the guest
//!   memory, owned by the code module). Every cell of every table holds the
//!   entry of a finalized block of the module's current generation or of that generation's unlinked stub (a
//!   function that returns the exit word it is given, so no cell is ever 0 while code runs): [`Runtime::link`]
//!   accepts only handles of the current generation, unlinking ([`MemoryMut::unlink`]) only writes the stub,
//!   a table that joins with a new view starts with the current stub, and every reset of the code module
//!   (`Runtime::reset_code`, a failed install) empties all cells of every table (0, until the
//!   next generation installs its stub) before the code is freed; when
//!   the runtime is dropped, the tables go with the code. This holds whatever order safe callers use. Chained
//!   blocks run inside the same `enter` call, on the same frame (the stub's stack frame is the only one: tail
//!   calls replace the caller's frame).
//! - Executable memory (`exec::CodeMemory`) packs blocks into shared pages; a page is writable only while
//!   `CodeModule::install` writes a new block into it, which excludes running generated code (W^X).
//! - Trampolines are generic over the [`Callbacks`] type and are installed into the frame by every `enter`,
//!   so a trampoline always reinterprets the callback pointer as the type of the running call (one runtime
//!   may be entered with different types). Generated code reaches the slow-path trampolines through adapters
//!   of its code generation (`preserve_all` functions that call the trampoline in the frame, [`SlowPath`]),
//!   which the code module writes into the frame when it creates the generation and zeroes when it frees it.
//! - Trusted, not checked here: the guest state type `S` of the environment matches the layout the code was
//!   lowered for (offsets and widths of every register slot). Generated code reads the register block through
//!   the pointer of [`Callbacks::registers`] at those offsets. The engine takes the layout as a
//!   `sim_types::LayoutOf<S>` (`Engine::with_exit_targets`), which holds only when `S` is at least as large and
//!   as aligned as the layout, checked where the layout is made (for a core's constant at compile time); the
//!   module cannot see the offsets of `S`, and the environment declares the layout next to its state type.
#![expect(
    unsafe_code,
    reason = "the only module with unsafe code (specs/architecture/crates.md)"
)]

mod buf;
mod code;
mod entries;
mod exec;
mod frame;
mod heap;
mod int_adapters;
mod memory;

use cranelift_codegen::ir::{Function, Signature};
use cranelift_codegen::isa::TargetIsa;
use cranelift_frontend::FunctionBuilderContext;

pub(crate) use buf::ZeroedSlice;
use buf::{Bounded, RawArray};
pub use code::CodeError;
use code::CodeModule;
pub(crate) use code::{CodeHandle, Compiled, Compiler};
use frame::Frame;
pub(crate) use frame::{Callbacks, Reply, Slow, SlowPath, Status, frame_offsets};
pub use heap::{
    Allocs, CountingAlloc, discard_allocs, heap_peak, set_attribution, set_counting, take_allocs,
};
#[cfg(all(test, target_arch = "x86_64", unix))]
pub(crate) use int_adapters::clobber_caller_saved;
pub(crate) use memory::{
    FAST_BYTE, FormulaTarget, ImageSlot, MemoryMut, PAGE_IMAGE, PAGE_MAPPED, PAGE_READONLY,
    PAGE_SIZE, SLOW_ON_LOAD, SLOW_ON_STORE, STORE_TABLE_OFFSET, Swap, next_only_byte, slow_mask,
};
pub use memory::{
    GuestMemory, HostRegion, MapError, MappingId, PAGE_BITS, PageBits, RegionKind, TableKey,
};

/// Executable code (with the entry table of chained blocks), guest memory and the frame shared with generated
/// code.
///
/// Keeping the three together guarantees that host pointers baked into code (guest pages, the page
/// table, entry cells) always belong to live memory of the same runtime. Neither the code module nor the
/// guest memory is handed out by `&mut` (only forwarding methods and the [`MemoryMut`] view), so neither can
/// be moved to or swapped with another runtime.
pub(crate) struct Runtime {
    /// The code module, which also owns the frame shared with generated code ([`CodeModule::frame`]).
    code: CodeModule,
    mem: GuestMemory,
    /// The spill area (tail-less Stop): a `Resume` exit of generated code stores the `k`-th value it hands to
    /// the interpreter at index `k` ([`Runtime::spilled`]). One slot per possible value index (`2^16`, more than
    /// the distinct values of a block, `plan::MAX_VALUES`), so every store of generated code is inside. A zeroed
    /// mapping: a runtime whose code spills nothing touches none of its pages and pays nothing for them (a heap
    /// area of that size cost 0.5 M Ir of zeroing per runtime, S4 :main +3.6 %). The frame points into it
    /// (`Frame::spill`, set once in [`Runtime::new`], so that `enter` pays nothing for it).
    spill: RawArray<u64, 16>,
}

impl Runtime {
    /// A runtime with an empty memory map and an empty code module.
    #[must_use]
    pub(crate) fn new() -> Self {
        let spill = RawArray::zeroed();
        let mut code = CodeModule::new();
        let mem = GuestMemory::new();
        let frame = code.frame_mut();
        frame.spill = spill.as_ptr();
        // The current view's page table is allocated once per `GuestMemory`, never freed while it lives, and `mem`
        // never leaves this runtime (module documentation), so the pointer is valid for the runtime's life and
        // `enter` need not store it; a switch of the view points the frame at another such table
        // (`Runtime::switch_table`).
        frame.table = mem.table_ptr();
        Self { code, mem, spill }
    }

    /// Slot `k` of the spill area: the `k`-th value the last `Resume` exit stored (`k` is below the distinct
    /// values of a block, so below the area's `2^16` slots).
    #[must_use]
    pub(crate) fn spilled(&self, k: usize) -> u64 {
        self.spill.get(Bounded::masked(k))
    }

    /// The result of the last slow-path load or helper call of generated code (as its callback replied). A
    /// `Resume` exit returns right after the slow op that asked to stop, so after one it is that op's result.
    #[must_use]
    pub(crate) fn slow_value(&self) -> u64 {
        self.code.frame().value
    }

    /// The host target ISA (pointer type, calling convention) generated functions are built for.
    #[must_use]
    pub(crate) fn isa(&self) -> &dyn TargetIsa {
        self.code.isa()
    }

    /// The signature every installed function must have: a pointer argument (the frame) and an `i64` one (the
    /// exit word a chain site hands to the unlinked stub; blocks ignore it), one `i64` result (the exit word),
    /// `tail` calling convention (chained blocks tail-call each other).
    #[must_use]
    pub(crate) fn signature(&self) -> Signature {
        self.code.signature()
    }

    /// Compiles and finalizes `func`; returns its handle and code size in bytes.
    ///
    /// The residual trust of the JIT (see the module documentation): `func` runs unchecked, so it must come
    /// from our lowering (or a test), never from anything a caller of the crate controls. This is the only
    /// crate-visible item that bypasses the module's soundness boundary.
    ///
    /// # Errors
    /// A signature other than [`Runtime::signature`], or a Cranelift code generation, allocation
    /// or page-protection error (the verifier never runs: malformed IR may panic inside Cranelift; the lowering
    /// tests verify every lowered function, crates/sim-engine/README.md "Trust boundary"). Every error except the signature check frees all code (like
    /// [`Runtime::reset_code`]): a failed protection change can leave earlier code non-executable.
    #[cfg(test)]
    pub(crate) fn install(&mut self, func: Function) -> Result<(CodeHandle, usize), CodeError> {
        self.code.install(func)
    }

    /// Installs a function a [`Compiler`] of [`Runtime::compiler`] compiled (from our lowering, like
    /// [`Runtime::install`]); its handle and code size in bytes.
    ///
    /// # Errors
    /// Another signature than [`Runtime::signature`], or an allocation or page-protection error (which frees
    /// all code, like [`Runtime::reset_code`]).
    pub(crate) fn install_compiled(
        &mut self,
        compiled: Compiled,
    ) -> Result<(CodeHandle, usize), CodeError> {
        self.code.install_compiled(compiled)
    }

    /// Compiles the function `lower` builds with the runtime's own compiler ([`Compiler::compile_with`]); the
    /// result of `lower` and the compiled code, for [`Runtime::install_compiled`].
    pub(crate) fn compile_with<R>(
        &mut self,
        lower: impl FnOnce(&mut Function, &mut FunctionBuilderContext) -> R,
    ) -> (R, Result<Compiled, CodeError>) {
        self.code.compile_with(lower)
    }

    /// A compiler for this runtime's ISA, which a compile worker can own: what it compiles,
    /// [`Runtime::install_compiled`] installs.
    pub(crate) fn compiler(&self) -> Compiler {
        self.code.compiler()
    }

    /// The CLIF of every function compiled so far, by this runtime's compilers, workers included (tests).
    #[cfg(test)]
    pub(crate) fn clif_log(&self) -> std::sync::Arc<std::sync::Mutex<Vec<String>>> {
        self.code.clif_log()
    }

    /// Frees all code and starts a new code generation; every earlier handle becomes invalid and every entry
    /// cell is emptied (none refers to the freed code; the next generation's stub fills them again).
    pub(crate) fn reset_code(&mut self) {
        self.code.reset();
    }

    /// The current code generation: unique in the process, replaced by every reset.
    #[must_use]
    pub(crate) const fn code_generation(&self) -> u64 {
        self.code.generation()
    }

    /// Links halfword-aligned `pc` to the block of `code`: blocks of this runtime whose exit reaches `pc` enter
    /// it without returning to the dispatcher, until it is unlinked ([`MemoryMut::unlink`]) or the code is
    /// reset.
    ///
    /// An odd `pc` has no cell: nothing is linked.
    ///
    /// # Panics
    /// If `code` belongs to another module or an earlier code generation.
    pub(crate) fn link(&mut self, pc: u32, code: CodeHandle) {
        self.code.link(pc, code);
    }

    /// Host address of the entry table's top level: `pc >> 16` indexes null or the address of the chunk of
    /// cells, `(pc & 0xFFFF) >> 1` the cell in it (valid as long as the runtime).
    #[must_use]
    pub(crate) fn entry_table(&self) -> usize {
        self.code.entry_table()
    }

    /// Host address of the slot that holds the entry of the current generation's unlinked stub, the value of every
    /// entry cell without a block (0 until the generation has code); chain sites that tell the two apart compare
    /// a cell's entry with it (valid as long as the runtime).
    #[must_use]
    pub(crate) fn unlinked_slot(&self) -> usize {
        self.code.unlinked_slot()
    }

    /// Host address of the entry cell of halfword-aligned `pc` (valid as long as the runtime; created if
    /// missing); `None` for an odd `pc`, which has no cell.
    pub(crate) fn entry_cell(&mut self, pc: u32) -> Option<usize> {
        self.code.entries_mut().cell_address(pc)
    }

    /// Guest memory and page table.
    #[must_use]
    pub(crate) const fn memory(&self) -> &GuestMemory {
        &self.mem
    }

    /// Guest memory and page table, mutable through a view (the memory itself never leaves the runtime,
    /// so host pointers baked into its code stay valid; the code module is not exposed for the same reason).
    pub(crate) const fn memory_mut(&mut self) -> MemoryMut<'_> {
        MemoryMut::new(&mut self.mem, self.code.tables_mut())
    }

    /// Makes the view of table key `key` the current one ([`GuestMemory::switch`]): its page table and its entry
    /// table swap in by pointer, from the same slot, and the frame points at the page table. `None` where `key` is
    /// current already.
    pub(crate) fn switch_table(&mut self, key: TableKey) -> Option<Swap> {
        let swap = self.mem.switch(key)?;
        self.code.tables_mut().swap(swap);
        // Every view's page table is allocated once and lives as long as `self.mem` (a swap moves the owning
        // `RawArray`, never its allocation), so the pointer is valid for the runtime's life, as `Runtime::new`'s.
        self.code.frame_mut().table = self.mem.table_ptr();
        Some(swap)
    }

    /// Remaining cycle budget (generated code decrements it by the block cost at block entry).
    #[must_use]
    pub(crate) const fn budget(&self) -> i64 {
        self.code.frame().budget
    }

    /// Sets the remaining cycle budget.
    pub(crate) fn set_budget(&mut self, budget: i64) {
        self.code.frame_mut().budget = budget;
    }

    /// What a slow path called by the interpreter gets (a trampoline gives the same to the callbacks of
    /// generated code): the guest memory, the budget and the running block `current`.
    pub(crate) fn slow(&mut self, current: u32) -> Slow<'_> {
        let budget = self.code.frame().budget;
        Slow {
            mem: MemoryMut::new(&mut self.mem, self.code.tables_mut()),
            budget,
            current,
        }
    }

    /// The interpreter's fast-path store ([`GuestMemory::load`] has the conditions); `false` if nothing was
    /// written.
    pub(crate) fn store(
        &mut self,
        addr: u32,
        size: sim_types::Size,
        mask: usize,
        value: u32,
    ) -> bool {
        self.mem.store(addr, size, mask, value)
    }

    /// Runs one generated function on the register block of `callbacks` and returns its exit word (of the
    /// last block that ran: the function may chain to further blocks).
    ///
    /// During the call, slow paths of the generated code call back into `callbacks` with this runtime's
    /// guest memory; after each callback the register block is located again.
    ///
    /// # Panics
    /// If `code` belongs to another module or an earlier code generation (freed by [`Runtime::reset_code`]);
    /// callers drop all handles when they reset the module, so this is an invariant check.
    pub(crate) fn enter<C: Callbacks>(&mut self, code: CodeHandle, callbacks: &mut C) -> u64 {
        let (stub, entry) = self.code.entry(code);
        let (frame, entries) = self.code.frame_and_entries();
        frame.install::<C>(&mut self.mem, entries, callbacks);
        let frame_ptr: *mut Frame = frame;
        // SAFETY: `stub` is the entry stub of this module's current code generation and `entry` a
        // finalized block of the same generation (both checked by `CodeModule::entry`) with the signature
        // `fn(*mut Frame, u64) -> u64` in the `tail` convention (the only signature `CodeModule::install` accepts),
        // which the stub calls. Blocks chain only to entries of the same generation (cell invariant, module
        // documentation), all with that signature, and pass on the same frame. The slow-path adapters in the
        // frame belong to the same generation (the code module writes them when it creates the generation's stub
        // and zeroes them when it frees its code, which also makes `code` unenterable), so they live as long as
        // the blocks that call them; each calls the trampoline of its kind for `C` (installed into the frame above) with the signature both are
        // built from (`SlowPath::params`). The int-only adapters in the frame are the process-wide assembly of
        // `int_adapters`: they live forever and call the trampoline of their kind the same way. The frame holds pointers derived from the `&mut` borrows of
        // `self.mem`, the entry table and `callbacks` (the register pointer through the latter), written by the
        // `install` above (stale ones of an earlier call are all overwritten), which outlive the call; nothing else accesses them until it returns, and trampolines re-derive the register
        // pointer after every callback (see the module documentation). The page tables (the frame's pointer set in
        // `Runtime::new` and `Runtime::switch_table`, no view's table ever freed or reallocated, so the entry
        // addresses that every view's blocks bake stay valid too) and all host pointers belong to `self.mem`, which is
        // borrowed for the call and never frees regions or image mappings (whose baked words lie inside the
        // mapping's own clone of its image: the mapping's tables hold only slots inside it; whose formula records,
        // like the memory's run times, are boxes of atomics that never move); the entry cells' chunks, those of every
        // view's entry table, live as long as the code module. The spill pointer (set in `Runtime::new`) is the `RawArray`
        // pointer of `self.spill` (never accessed through references), which is never replaced and is borrowed
        // with `self` for the call; generated code stores there only at `8 * k` for the `k`-th spilled value of a
        // `Resume` exit, `k` below the distinct values of a block (`plan::MAX_VALUES`), so inside its `2^16` slots.
        unsafe { stub(frame_ptr, entry) }
    }
}

#[cfg(test)]
mod adapter_tests;
#[cfg(test)]
mod tests;

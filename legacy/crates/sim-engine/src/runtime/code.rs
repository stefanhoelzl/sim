//! Executable code via `cranelift-jit`: installing generated functions, entering them through the entry stub,
//! the entry table of chained blocks, and freeing all code at once.
//!
//! Cranelift cannot free single functions (specs/architecture/execution.md "Freeing code memory"): invalidated blocks stay as
//! garbage until [`CodeModule::reset`] frees the whole module. Handles carry the generation they belong to;
//! generations are unique per process, so a handle from before a reset or of another module is never entered.
//!
//! Block chaining (crates/sim-engine/README.md "Block chaining"): blocks use Cranelift's `tail` calling convention, so a block can
//! end in a tail call (`return_call_indirect`) to its successor without growing the stack. Rust cannot call a
//! `tail` function, so every code generation has one entry stub in the host's calling convention that calls
//! a block. Blocks find their successors in the module's [`EntryTables`], the entry table of their table key's
//! view; their cell invariant (the entry of a finalized block of the current generation, or of the generation's
//! unlinked stub) is kept here, in every table:
//! [`CodeModule::link`] accepts only handles of the current generation, the unlinked stub is installed with
//! the generation's runtime functions, and [`CodeModule::reset`] (also run by a failed install) takes the stub
//! and the blocks out of every cell before the code is freed.
//!
//! Slow-path adapters (A-jit-codegen-1): blocks call their slow paths in the `preserve_all` convention, so a
//! call clobbers no register and blocks need no callee-saved registers (which they would save and restore on
//! every entry). Every code generation has one adapter per [`SlowPath`]: a `preserve_all` function that calls
//! the slow path's trampoline (host convention, address in the frame) with its own arguments and stores the
//! trampoline's result in the frame (`preserve_all` functions return nothing). The stub and the adapters are
//! installed together, with the generation's first block.
//!
//! The module owns the frame shared with generated code, so that the adapter slots of the frame are the one copy
//! of the generation's adapter addresses: written in the step that creates the generation's entry stub, zeroed
//! in the step that forgets it ([`CodeModule::reset`]). A handle of a generation exists only after that
//! generation's first install wrote them, and the reset that ends the generation makes its handles
//! unenterable, so the frame never holds another generation's adapters while a handle can be entered.
//! Blocks without float or vector values call the int-only adapters instead (`int_adapters.rs`), which are not
//! part of the generation: they save only the general-purpose registers.
//!
//! Compiling and installing are separate steps (specs/architecture/execution.md "Background compilation"): a [`Compiler`]
//! turns a function into position-independent machine code ([`Compiled`]: bytes without relocations), on the
//! main thread or on a compile worker (it needs only the ISA, never the module); [`CodeModule`] copies the bytes
//! into its executable memory, one finalize per batch.

use std::sync::atomic::{AtomicU64, Ordering};

use cranelift_codegen::Context;
use cranelift_codegen::control::ControlPlane;
use cranelift_codegen::ir::{
    AbiParam, Function, InstBuilder, MemFlagsData, Signature, UserFuncName, types,
};
use cranelift_codegen::isa::{CallConv, OwnedTargetIsa, TargetIsa};
use cranelift_codegen::settings::Configurable;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};
use cranelift_jit::{JITBuilder, JITModule};
use cranelift_module::{FuncId, Module, ModuleError, default_libcall_names};

use super::entries::{EntryTable, EntryTables};
use super::exec::CodeMemory;
use super::frame::{Frame, SlowPath, frame_offsets};

/// A finalized generated function of one code generation.
///
/// Only [`CodeModule::install`] creates handles: the fields are private to the runtime module, so code
/// elsewhere in the crate can copy a handle but not forge or alter its entry address or generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct CodeHandle {
    pub(super) entry: usize,
    generation: u64,
}

impl CodeHandle {
    /// The host address of the function.
    pub(crate) const fn address(self) -> usize {
        self.entry
    }
}

/// Cranelift rejected a function (verifier or code generation error).
#[derive(Debug, thiserror::Error)]
#[error("code generation failed: {0}")]
pub struct CodeError(String);

impl From<ModuleError> for CodeError {
    fn from(e: ModuleError) -> Self {
        Self(e.to_string())
    }
}

/// Signature of the entry stub: `extern "C" fn(frame: *mut Frame, block: usize) -> u64` calls the block at
/// host address `block` (a `tail` function, [`CodeModule::signature`]) and returns its exit word.
pub(super) type Stub = unsafe extern "C" fn(*mut Frame, usize) -> u64;

/// Machine code of one function, position independent (no relocations: generated code reaches everything
/// through the frame or through host constants), ready to be installed by a [`CodeModule`] of the same ISA.
///
/// Only a [`Compiler`] creates it (the fields are private to the runtime module), from a Cranelift function.
pub(crate) struct Compiled {
    bytes: Vec<u8>,
    alignment: u64,
    signature: Signature,
    /// The instructions outside cold blocks (see [`hot_instructions`]).
    hot: usize,
}

impl Compiled {
    /// The IR instructions that run when nothing leaves the fast path: the weight of one entry of the block in the
    /// profiler's estimate (profiling.md "The estimate for generated code").
    pub(crate) const fn hot_instructions(&self) -> usize {
        self.hot
    }
}

/// The instructions of `func` in blocks not marked cold. The slow paths, chain exits and edge cases are cold blocks,
/// laid out after the hot code and run only when taken: their stubs can be most of the bytes of a block with memory
/// accesses, but not of what it executes (calibration, profiling.md "The estimate for generated code":
/// the hot instructions follow the host instructions callgrind counted within a few percent, the code bytes do not).
fn hot_instructions(func: &Function) -> usize {
    (func.layout.blocks())
        .filter(|&b| !func.layout.is_cold(b))
        .map(|b| func.layout.block_insts(b).count())
        .sum()
}

/// Compiles Cranelift functions for a host ISA (that of a [`CodeModule`]). Owns no executable memory, so a compile
/// worker can own one ([`Runtime::compiler`](super::Runtime::compiler)).
pub(crate) struct Compiler {
    isa: OwnedTargetIsa,
    /// The context, whose function ([`Compiler::compile_with`]) and buffers keep their capacity across compiles.
    ctx: Context,
    /// The frontend's builder context, kept for the same reason.
    builder: FunctionBuilderContext,
    /// The CLIF of every function compiled, shared by the compilers of a module (tests compare the code of
    /// different runs, `Runtime::clif_log`).
    #[cfg(test)]
    log: std::sync::Arc<std::sync::Mutex<Vec<String>>>,
}

impl Compiler {
    fn new(isa: OwnedTargetIsa) -> Self {
        Self {
            isa,
            ctx: Context::new(),
            builder: FunctionBuilderContext::new(),
            #[cfg(test)]
            log: std::sync::Arc::default(),
        }
    }

    /// The ISA functions are compiled for (pointer type, calling conventions, frontend configuration).
    pub(crate) fn isa(&self) -> &dyn TargetIsa {
        &*self.isa
    }

    /// Compiles `func`. Cranelift's verifier does not run (crates/sim-engine/README.md "Trust boundary"): the lowering tests
    /// verify every lowered function (`Engine::inspect`).
    ///
    /// # Errors
    /// A Cranelift code generation error, or code that needs relocations (a call by name: generated
    /// code never makes one).
    pub(crate) fn compile(&mut self, func: Function) -> Result<Compiled, CodeError> {
        self.ctx.func = func;
        self.compile_loaded()
    }

    /// Compiles the function `lower` builds in the compiler's own (empty) function with its builder context, so
    /// that translation after translation reuses their buffers; returns what `lower` returns and the result of
    /// [`Compiler::compile`].
    pub(crate) fn compile_with<R>(
        &mut self,
        lower: impl FnOnce(&mut Function, &mut FunctionBuilderContext) -> R,
    ) -> (R, Result<Compiled, CodeError>) {
        let lowered = lower(&mut self.ctx.func, &mut self.builder);
        (lowered, self.compile_loaded())
    }

    /// Compiles the context's function and clears it.
    fn compile_loaded(&mut self) -> Result<Compiled, CodeError> {
        #[cfg(test)]
        self.log
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .push(self.ctx.func.display().to_string());
        let signature = self.ctx.func.signature.clone();
        let hot = hot_instructions(&self.ctx.func);
        let compiled = match self.ctx.compile(&*self.isa, &mut ControlPlane::default()) {
            Ok(code) if code.buffer.relocs().is_empty() => Ok(Compiled {
                bytes: code.code_buffer().to_vec(),
                alignment: u64::from(code.buffer.alignment),
                signature,
                hot,
            }),
            Ok(_) => Err(CodeError("generated code needs relocations".into())),
            Err(e) => Err(CodeError(e.inner.to_string())),
        };
        self.ctx.clear();
        compiled
    }
}

/// A `cranelift-jit` module plus the generation that guards its handles, its runtime functions and the entry
/// table of chained blocks.
pub(super) struct CodeModule {
    module: JITModule,
    compiler: Compiler,
    generation: u64,
    /// The entry stub of the current generation (`None` until the generation's first block). Set and cleared
    /// together with the frame's adapter slots (`runtime_functions`, `reset`).
    stub: Option<Stub>,
    /// The frame shared with generated code; its adapter slots hold the current generation's adapters (none
    /// while `stub` is `None`), the rest is written by the runtime (`Runtime::new`, `Runtime::enter`).
    frame: Box<Frame>,
    entries: EntryTables,
}

/// Cranelift's optimization level for every generated function, under every execution mode:
/// `none` (decided 2026-10-21, human; specs/architecture/execution.md "Concepts", amended after measurement
/// M1/M2): `speed` costs +0.44 M host instructions per translation for 1.8 % smaller code
/// (specs/archive/reviews/2026-10-21-tiering-measurements.md at 922dd838). Not a setting.
const OPT_LEVEL: &str = "none";

/// The first module of a [`CodeModule`]: for the host ISA with the module's flags. Every later one is made for the
/// same ISA ([`module_for`]).
fn first_module(memory: CodeMemory) -> JITModule {
    // Cranelift's tail calls (chained blocks) rely on frame pointers.
    let flags = [
        ("opt_level", OPT_LEVEL),
        // Never in the product, also not in debug builds (crates/sim-engine/README.md "Trust boundary"): the lowering tests
        // verify every lowered function (`Engine::inspect`).
        ("enable_verifier", "false"),
        ("preserve_frame_pointers", "true"),
        // Frames over a page touch each page in order: Windows commits the stack one guard page at a time.
        // Inline probes need no probestack libcall; frames under a page are unchanged.
        ("enable_probestack", "true"),
        ("probestack_strategy", "inline"),
    ];
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: host-resources the flags are constants valid for every host ISA"
    )]
    let mut builder = JITBuilder::with_flags(&flags, default_libcall_names())
        .expect("constant Cranelift flags are valid");
    builder.memory_provider(Box::new(memory));
    JITModule::new(builder)
}

/// A module for `isa` (that of a [`Compiler`] of the [`CodeModule`]: the ISA its first module was made for).
fn module_for(isa: OwnedTargetIsa, memory: CodeMemory) -> JITModule {
    let mut builder = JITBuilder::with_isa(isa, default_libcall_names());
    builder.memory_provider(Box::new(memory));
    JITModule::new(builder)
}

/// An ISA equal to `isa` (same target, shared and ISA-specific flags), owned: what a [`Compiler`] of a module
/// compiles for.
fn replica(isa: &dyn TargetIsa) -> OwnedTargetIsa {
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: host-resources the target comes from an existing ISA"
    )]
    let mut builder =
        cranelift_codegen::isa::lookup(isa.triple().clone()).expect("a supported target");
    for flag in isa.isa_flags() {
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: host-resources a flag of an existing ISA"
        )]
        builder
            .set(flag.name, &flag.value_string())
            .expect("a flag of the same ISA");
    }
    #[expect(
        clippy::expect_used,
        reason = "invariant-not-enforced: host-resources the flags of an existing ISA"
    )]
    let isa = builder
        .finish(isa.flags().clone())
        .expect("the flags of an existing ISA");
    isa
}

fn wrong_signature() -> CodeError {
    CodeError("generated function has the wrong signature".into())
}

/// A generation no module of this process has used before: a handle matches only the module and the
/// generation it was installed in, even after that module was reset or dropped.
fn next_generation() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl CodeModule {
    /// An empty module for the host ISA.
    #[must_use]
    pub(super) fn new() -> Self {
        Self::with_memory(CodeMemory::new())
    }

    /// An empty module for the host ISA whose code lives in `memory`.
    pub(super) fn with_memory(memory: CodeMemory) -> Self {
        let module = first_module(memory);
        let compiler = Compiler::new(replica(module.isa()));
        Self {
            module,
            compiler,
            generation: next_generation(),
            stub: None,
            frame: Box::default(),
            entries: EntryTables::new(),
        }
    }

    /// The host target ISA (pointer type, calling convention) generated functions are built for.
    #[must_use]
    pub(super) fn isa(&self) -> &dyn TargetIsa {
        self.compiler.isa()
    }

    /// [`Compiler::compile_with`] of the module's own compiler.
    pub(super) fn compile_with<R>(
        &mut self,
        lower: impl FnOnce(&mut Function, &mut FunctionBuilderContext) -> R,
    ) -> (R, Result<Compiled, CodeError>) {
        self.compiler.compile_with(lower)
    }

    /// A compiler for this module's ISA (for a compile worker).
    pub(super) fn compiler(&self) -> Compiler {
        let compiler = Compiler::new(std::sync::Arc::clone(&self.compiler.isa));
        #[cfg(test)]
        let compiler = Compiler {
            log: std::sync::Arc::clone(&self.compiler.log),
            ..compiler
        };
        compiler
    }

    /// The CLIF log of this module's compilers.
    #[cfg(test)]
    pub(super) fn clif_log(&self) -> std::sync::Arc<std::sync::Mutex<Vec<String>>> {
        std::sync::Arc::clone(&self.compiler.log)
    }

    /// The signature every installed function must have: a pointer argument (the frame) and an `i64` one (the
    /// exit word a chain site hands to the unlinked stub; blocks ignore it), one `i64` result (the exit word),
    /// `tail` calling convention (blocks may tail-call each other).
    #[must_use]
    pub(super) fn signature(&self) -> Signature {
        let mut sig = Signature::new(CallConv::Tail);
        sig.params.push(AbiParam::new(self.isa().pointer_type()));
        sig.params.push(AbiParam::new(types::I64));
        sig.returns.push(AbiParam::new(types::I64));
        sig
    }

    /// Compiles and finalizes `func`; returns its handle and code size in bytes. The first function of a
    /// generation installs the generation's runtime functions (entry stub, slow-path adapters) before it.
    ///
    /// # Errors
    /// A signature other than [`CodeModule::signature`], a [`Compiler::compile`] error, or an allocation or
    /// page-protection error (see [`CodeModule::install_compiled`]).
    #[cfg(test)]
    pub(super) fn install(&mut self, func: Function) -> Result<(CodeHandle, usize), CodeError> {
        if func.signature != self.signature() {
            return Err(wrong_signature());
        }
        let compiled = self.compiler.compile(func)?;
        self.install_compiled(compiled)
    }

    /// Installs a function compiled for this module's ISA with [`CodeModule::signature`] (by a [`Compiler`] of
    /// [`CodeModule::compiler`], so from our lowering); returns its handle and code size in bytes. The first
    /// install of a generation installs the generation's runtime functions (entry stub, slow-path adapters)
    /// first.
    ///
    /// # Errors
    /// A signature other than [`CodeModule::signature`] (nothing is installed), or an allocation or
    /// page-protection error (it resets the module).
    pub(super) fn install_compiled(
        &mut self,
        compiled: Compiled,
    ) -> Result<(CodeHandle, usize), CodeError> {
        if compiled.signature != self.signature() {
            return Err(wrong_signature());
        }
        if self.stub.is_none() {
            self.stub = Some(self.runtime_functions()?);
        }
        let (entry, size) = self.define(vec![compiled])?[0];
        let generation = self.generation;
        Ok((CodeHandle { entry, generation }, size))
    }

    /// Compiles and finalizes the entry stub, the slow-path adapters and the unlinked stub of the current
    /// generation; returns the entry stub, writes the adapters into the frame, and the unlinked stub becomes the
    /// value of every unlinked entry cell.
    ///
    /// # Errors
    /// As [`CodeModule::define`].
    fn runtime_functions(&mut self) -> Result<Stub, CodeError> {
        let [load, store, helper] = SlowPath::ALL.map(|kind| self.adapter_function(kind));
        let funcs = [
            self.stub_function(),
            load,
            store,
            helper,
            self.unlinked_function(),
        ];
        #[expect(
            clippy::expect_used,
            reason = "invariant-not-enforced: host-resources the runtime's own functions are valid and need no \
                      relocations"
        )]
        let compiled = funcs
            .into_iter()
            .map(|f| self.compiler.compile(f).expect("runtime functions compile"))
            .collect();
        let defined = self.define(compiled)?;
        let [stub, load, store, helper, unlinked] =
            [defined[0], defined[1], defined[2], defined[3], defined[4]];
        // SAFETY: `stub` is the address of the finalized function `stub_function` built, with the signature
        // `fn(ptr, ptr) -> i64` in the host's default calling convention, i.e. `Stub`. It is used only while
        // its generation is current (`reset` forgets it before its code is freed).
        let stub = unsafe { std::mem::transmute::<usize, Stub>(stub.0) };
        // Cell invariant: `unlinked` is a finalized function of this generation (it is freed by the `reset` that
        // clears the cells first).
        self.entries.set_unlinked(unlinked.0);
        // Adapter invariant (module documentation): finalized functions of this generation, zeroed by the
        // `reset` that frees them.
        self.frame.set_adapters([load.0, store.0, helper.0]);
        Ok(stub)
    }

    /// The unlinked stub: what every entry cell without a linked block points to. A `tail` function with the
    /// block signature that returns its second argument, the exit word the chain site passed: a block that
    /// exits through an unlinked cell thus returns to the dispatcher with its exit word, no null check needed.
    fn unlinked_function(&self) -> Function {
        let mut func = Function::with_name_signature(UserFuncName::default(), self.signature());
        let mut fctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut func, &mut fctx);
        let block = b.create_block();
        b.append_block_params_for_function_params(block);
        b.switch_to_block(block);
        let word = b.block_params(block)[1];
        b.ins().return_(&[word]);
        b.seal_all_blocks();
        b.finalize(self.isa().frontend_config());
        func
    }

    /// The entry stub: calls the `tail` block whose address is its second argument with the frame (its first
    /// argument) and returns the block's exit word; host calling convention, so Rust can call it. The block's
    /// exit-word parameter is 0 (only the unlinked stub reads it).
    fn stub_function(&self) -> Function {
        let ptr = self.isa().pointer_type();
        let mut sig = Signature::new(self.isa().default_call_conv());
        sig.params.extend([AbiParam::new(ptr), AbiParam::new(ptr)]);
        sig.returns.push(AbiParam::new(types::I64));
        let mut func = Function::with_name_signature(UserFuncName::default(), sig);
        let mut fctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut func, &mut fctx);
        let block = b.create_block();
        b.append_block_params_for_function_params(block);
        b.switch_to_block(block);
        let (frame, entry) = (b.block_params(block)[0], b.block_params(block)[1]);
        let tail = b.import_signature(self.signature());
        let no_word = b.ins().iconst(types::I64, 0);
        let call = b.ins().call_indirect(tail, entry, &[frame, no_word]);
        let word = b.inst_results(call)[0];
        b.ins().return_(&[word]);
        b.seal_all_blocks();
        b.finalize(self.isa().frontend_config());
        func
    }

    /// The adapter of slow path `kind`: a `preserve_all` function with the slow path's parameters (the frame
    /// first) that calls the trampoline at the slow path's frame offset with the same arguments in the host's
    /// calling convention, and stores its result (if any) at [`frame_offsets::VALUE`]. Cranelift saves and
    /// restores every register the call clobbers, as the convention requires.
    fn adapter_function(&self, kind: SlowPath) -> Function {
        let ptr = self.isa().pointer_type();
        let params: Vec<AbiParam> = kind.params(ptr).into_iter().map(AbiParam::new).collect();
        let mut sig = Signature::new(CallConv::PreserveAll);
        sig.params.clone_from(&params);
        let mut func = Function::with_name_signature(UserFuncName::default(), sig);
        let mut fctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut func, &mut fctx);
        let block = b.create_block();
        b.append_block_params_for_function_params(block);
        b.switch_to_block(block);
        let args = b.block_params(block).to_vec();
        let frame = args[0];
        let mut tramp_sig = Signature::new(self.isa().default_call_conv());
        tramp_sig.params = params;
        if kind.returns() {
            tramp_sig.returns.push(AbiParam::new(types::I64));
        }
        let tramp_sig = b.import_signature(tramp_sig);
        let tramp = b
            .ins()
            .load(ptr, MemFlagsData::trusted(), frame, kind.trampoline());
        let call = b.ins().call_indirect(tramp_sig, tramp, &args);
        if let Some(&value) = b.inst_results(call).first() {
            b.ins()
                .store(MemFlagsData::trusted(), value, frame, frame_offsets::VALUE);
        }
        b.ins().return_(&[]);
        b.seal_all_blocks();
        b.finalize(self.isa().frontend_config());
        func
    }

    /// Copies compiled `funcs` into executable memory and finalizes them together (one protection change); returns
    /// their host addresses and code sizes in bytes.
    ///
    /// # Errors
    /// An allocation or protection error; each resets the module.
    fn define(&mut self, funcs: Vec<Compiled>) -> Result<Vec<(usize, usize)>, CodeError> {
        // Allocation and protection errors share one path. Any failure resets the module: a failed protection
        // change can leave pages of earlier code writable and not executable, so no handle from before the
        // failure may be entered again.
        let defined = self.place(funcs).inspect_err(|_| self.reset())?;
        Ok(defined
            .into_iter()
            .map(|(id, size)| (self.module.get_finalized_function(id) as usize, size))
            .collect())
    }

    /// Declares and defines `funcs` from their bytes and finalizes them; their ids and code sizes in bytes.
    fn place(&mut self, funcs: Vec<Compiled>) -> Result<Vec<(FuncId, usize)>, CodeError> {
        let mut placed = Vec::with_capacity(funcs.len());
        for f in funcs {
            let id = self
                .module
                .declare_anonymous_function(&f.signature)
                .map_err(CodeError::from)
                .and_then(|id| {
                    let defined = self
                        .module
                        .define_function_bytes(id, f.alignment, &f.bytes, &[]);
                    defined.map(|()| id).map_err(CodeError::from)
                })?;
            placed.push((id, f.bytes.len()));
        }
        self.module.finalize_definitions()?;
        Ok(placed)
    }

    /// Frees all code and starts a new generation; every earlier handle becomes invalid and every entry cell
    /// is cleared.
    pub(super) fn reset(&mut self) {
        // The cells, the stub and the adapters point into the code freed below: forget them first (cell and
        // adapter invariants).
        self.entries.clear();
        self.stub = None;
        self.frame.set_adapters([0; 3]);
        let new = module_for(std::sync::Arc::clone(&self.compiler.isa), CodeMemory::new());
        let old = std::mem::replace(&mut self.module, new);
        // SAFETY: `reset` takes `&mut self`, so no `Runtime::enter` (which borrows the module for the whole
        // call) is running and no generated function of `old` is executing. Handles of `old` can no longer be
        // entered or linked: `check` rejects their generation, which is replaced by a never used one here; no
        // entry cell, stub or adapter (in the frame) refers to `old` any more (cleared above).
        unsafe { old.free_memory() };
        self.generation = next_generation();
    }

    /// The current generation (a new process-wide unique value after every reset).
    #[must_use]
    pub(super) const fn generation(&self) -> u64 {
        self.generation
    }

    /// The entry stub of `handle`'s generation, the current one of this module: `install` installs the runtime
    /// functions before the first handle of a generation exists, and `reset` forgets them when it starts the next.
    ///
    /// # Panics
    /// If `handle` belongs to another module or an earlier generation (its code has been freed).
    fn check(&self, handle: CodeHandle) -> Stub {
        match self.stub {
            Some(stub) if handle.generation == self.generation => stub,
            // invariant-not-enforced: code-handle-generation
            _ => panic!("code handle of another module or of a freed code generation"),
        }
    }

    /// The entry stub of the current generation and the address of `handle`'s block to pass to it (the frame
    /// holds the generation's adapters, [`CodeModule::frame`]).
    ///
    /// # Panics
    /// If `handle` belongs to another module or an earlier generation (its code has been freed).
    #[inline]
    pub(super) fn entry(&self, handle: CodeHandle) -> (Stub, usize) {
        (self.check(handle), handle.entry)
    }

    /// The frame shared with generated code.
    #[must_use]
    pub(super) const fn frame(&self) -> &Frame {
        &self.frame
    }

    /// The frame, mutable (its adapter slots are written only by this module, `Frame::set_adapters`).
    pub(super) fn frame_mut(&mut self) -> &mut Frame {
        &mut self.frame
    }

    /// The frame and the entry tables, both borrowed for one `enter` call.
    pub(super) fn frame_and_entries(&mut self) -> (&mut Frame, &mut EntryTables) {
        (&mut self.frame, &mut self.entries)
    }

    /// Links `pc` to the block of `handle` in the current view's table: blocks of the current table key whose exit
    /// reaches `pc` enter it directly.
    ///
    /// # Panics
    /// If `handle` belongs to another module or an earlier generation. An odd `pc` has no cell: nothing is linked.
    pub(super) fn link(&mut self, pc: u32, handle: CodeHandle) {
        // Cell invariant: only finalized blocks of the current generation (`check`; only `install` creates
        // handles, for functions with `CodeModule::signature`).
        self.check(handle);
        self.entries.current_mut().link(pc, handle.entry);
    }

    /// The current view's entry table (cell addresses; linking goes through [`CodeModule::link`]).
    pub(super) const fn entries_mut(&mut self) -> &mut EntryTable {
        self.entries.current_mut()
    }

    /// Every view's entry table (unlinking, the swap of the current view).
    pub(super) const fn tables_mut(&mut self) -> &mut EntryTables {
        &mut self.entries
    }

    /// Host address of the current view's entry table's top level (valid as long as the module).
    pub(super) fn entry_table(&self) -> usize {
        self.entries.current().top_address()
    }

    /// Host address of the slot of the current view's entry table that holds the entry of the current generation's
    /// unlinked stub (valid as long as the module).
    pub(super) fn unlinked_slot(&self) -> usize {
        self.entries.current().unlinked_address()
    }
}

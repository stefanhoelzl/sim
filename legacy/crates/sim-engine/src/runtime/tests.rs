//! Runtime tests with hand-built Cranelift functions: entering code, frame access, trampolines through
//! generated calls, code generations, and the guest memory map.

use cranelift_codegen::ir::{self, InstBuilder, MemFlagsData, types};
use cranelift_codegen::isa::CallConv;
use cranelift_frontend::FunctionBuilder;

use super::*;

/// Builds a function with the generated-code signature; `body` gets the builder and the frame pointer and
/// returns the exit word.
pub(super) fn build(
    rt: &mut Runtime,
    body: impl FnOnce(&mut FunctionBuilder, ir::Value) -> ir::Value,
) -> ir::Function {
    let sig = rt.signature();
    let config = rt.isa().frontend_config();
    let mut func = ir::Function::with_name_signature(ir::UserFuncName::default(), sig);
    let mut fctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut fctx);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let frame = b.block_params(entry)[0];
    let ret = body(&mut b, frame);
    b.ins().return_(&[ret]);
    b.seal_all_blocks();
    b.finalize(config);
    func
}

#[derive(Default)]
struct Recorder {
    regs: [u32; 2],
    /// Address, info and running block of each load.
    loads: Vec<(u32, u64, u32)>,
    stores: Vec<(u32, u32, u64)>,
    helpers: Vec<(Vec<u64>, u64)>,
}

impl Callbacks for Recorder {
    fn registers(&mut self) -> &mut [u8] {
        bytemuck::bytes_of_mut(&mut self.regs)
    }

    fn load(&mut self, slow: Slow<'_>, addr: u32, info: u64) -> Reply {
        self.loads.push((addr, info, slow.current));
        let mut b = [0; 4];
        let ok = slow.mem.read(addr, &mut b);
        Reply {
            value: u64::from(u32::from_le_bytes(b)),
            status: if ok { Status::Continue } else { Status::Fault },
        }
    }

    fn store(&mut self, mut slow: Slow<'_>, addr: u32, v: u32, info: u64) -> Status {
        self.stores.push((addr, v, info));
        slow.mem.write(addr, &v.to_le_bytes());
        Status::Stop
    }

    fn helper(&mut self, _: Slow<'_>, args: &[u64], info: u64) -> Reply {
        self.helpers.push((args.to_vec(), info));
        self.registers()
            .copy_from_slice(&args.iter().sum::<u64>().to_le_bytes());
        Reply {
            value: 0x77,
            status: Status::Continue,
        }
    }
}

fn load_field(b: &mut FunctionBuilder, ty: ir::Type, frame: ir::Value, offset: i32) -> ir::Value {
    b.ins().load(ty, MemFlagsData::trusted(), frame, offset)
}

#[test]
fn enter_returns_the_exit_word_and_reads_the_frame() {
    let mut rt = Runtime::new();
    rt.set_budget(40);
    // exit = budget + state[0] (u32) ; state[1] = 5 ; budget -= 1
    let f = build(&mut rt, |b, frame| {
        let budget = load_field(b, types::I64, frame, frame_offsets::BUDGET);
        let state = load_field(b, types::I64, frame, frame_offsets::STATE);
        let r0 = b.ins().load(types::I32, MemFlagsData::trusted(), state, 0);
        let r0 = b.ins().uextend(types::I64, r0);
        let five = b.ins().iconst(types::I32, 5);
        b.ins().store(MemFlagsData::trusted(), five, state, 4);
        let less = b.ins().iadd_imm_s(budget, -1);
        b.ins()
            .store(MemFlagsData::trusted(), less, frame, frame_offsets::BUDGET);
        b.ins().iadd(budget, r0)
    });
    let (h, size) = rt.install(f).unwrap();
    assert!(size > 0);
    let mut rec = Recorder {
        regs: [2, 0],
        ..Recorder::default()
    };
    assert_eq!(rt.enter(h, &mut rec), 42);
    assert_eq!(rt.budget(), 39);
    assert_eq!(rec.regs[1], 5);
}

fn import(b: &mut FunctionBuilder, cc: CallConv, params: &[ir::Type], ret: bool) -> ir::SigRef {
    let mut sig = ir::Signature::new(cc);
    sig.params
        .extend(params.iter().map(|&t| ir::AbiParam::new(t)));
    if ret {
        sig.returns.push(ir::AbiParam::new(types::I64));
    }
    b.import_signature(sig)
}

/// Loads `[0x2000_0010]`, stores it to `[0x2000_0020]`, passes (1, status) to the helper; returns helper
/// result + loaded value. Through the slow-path adapters, which return their results in the frame.
fn call_trampolines(b: &mut FunctionBuilder, frame: ir::Value, ptr: ir::Type) -> ir::Value {
    let cc = CallConv::PreserveAll;
    let info = b.ins().iconst(types::I64, 9);
    let block = b.ins().iconst(types::I32, 5);
    let sig = import(b, cc, &SlowPath::Load.params(ptr), false);
    let tramp = load_field(b, ptr, frame, frame_offsets::LOAD);
    let addr = b.ins().iconst(types::I32, 0x2000_0010);
    b.ins()
        .call_indirect(sig, tramp, &[frame, addr, info, block]);
    let loaded = load_field(b, types::I64, frame, frame_offsets::VALUE);

    let sig = import(b, cc, &SlowPath::Store.params(ptr), false);
    let tramp = load_field(b, ptr, frame, frame_offsets::STORE);
    let addr = b.ins().iconst(types::I32, 0x2000_0020);
    let val = b.ins().ireduce(types::I32, loaded);
    b.ins()
        .call_indirect(sig, tramp, &[frame, addr, val, info, block]);
    let status = load_field(b, types::I64, frame, frame_offsets::STATUS);

    let slot = b.create_sized_stack_slot(ir::StackSlotData::new(
        ir::StackSlotKind::ExplicitSlot,
        16,
        3,
    ));
    let one = b.ins().iconst(types::I64, 1);
    b.ins().stack_store(ptr, one, slot, 0);
    b.ins().stack_store(ptr, status, slot, 8);
    let args = b.ins().stack_addr(ptr, slot, 0);
    let count = b.ins().iconst(types::I32, 2);
    let sig = import(b, cc, &SlowPath::Helper.params(ptr), false);
    let tramp = load_field(b, ptr, frame, frame_offsets::HELPER);
    b.ins()
        .call_indirect(sig, tramp, &[frame, args, count, info, block]);
    let r = load_field(b, types::I64, frame, frame_offsets::VALUE);
    b.ins().iadd(r, loaded)
}

/// A function that calls the load, store and helper trampolines through their adapters in the frame, like a
/// slow path.
#[test]
fn generated_code_calls_the_trampolines() {
    let mut rt = Runtime::new();
    rt.memory_mut()
        .add_region(0x2000_0000, 0x1000, RegionKind::Ram)
        .unwrap();
    assert!(rt.memory_mut().write(0x2000_0010, &[1, 2, 3, 4]));
    let ptr = rt.isa().pointer_type();
    let f = build(&mut rt, |b, frame| call_trampolines(b, frame, ptr));
    let (h, _) = rt.install(f).unwrap();
    let mut rec = Recorder::default();
    assert_eq!(rt.enter(h, &mut rec), 0x77 + 0x0403_0201);
    assert_eq!(rec.loads, [(0x2000_0010, 9, 5)]);
    assert_eq!(rec.stores, [(0x2000_0020, 0x0403_0201, 9)]);
    assert_eq!(rec.helpers, [(vec![1, Status::Stop as u64], 9)]);
    let mut b = [0; 4];
    assert!(rt.memory().read(0x2000_0020, &mut b));
    assert_eq!((rec.regs, b), ([3, 0], [1, 2, 3, 4]));
}

/// The exit word a chain site hands to the unlinked stub in these tests.
const WORD: i64 = 0x1_2345_6789;

/// A block that tail-calls the function in the entry cell `cell` with the exit word `WORD`, as a chain site
/// does: a linked block runs, the unlinked stub returns `WORD`.
fn chaining_block(rt: &mut Runtime, cell: usize) -> ir::Function {
    let sig = rt.signature();
    let ptr = rt.isa().pointer_type();
    let config = rt.isa().frontend_config();
    let mut func = ir::Function::with_name_signature(ir::UserFuncName::default(), sig.clone());
    let mut fctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut fctx);
    let entry = b.create_block();
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let frame = b.block_params(entry)[0];
    let tail = b.import_signature(sig);
    let addr = b.ins().iconst(ptr, i64::try_from(cell).unwrap());
    let target = b.ins().load(ptr, MemFlagsData::trusted(), addr, 0);
    let word = b.ins().iconst(types::I64, WORD);
    b.ins().return_call_indirect(tail, target, &[frame, word]);
    b.seal_all_blocks();
    b.finalize(config);
    func
}

const PC: u32 = 0x2000_0010;
const OTHER: u32 = 0x0800_0000;
const LATE: u32 = 0x2001_0000;

/// The cells of `PC`, `OTHER` and `LATE`.
fn cells(rt: &mut Runtime) -> [usize; 3] {
    let e = rt.code.entries_mut();
    [e.cell(PC), e.cell(OTHER), e.cell(LATE)]
}

/// A runtime with a chaining block on the cell of `PC` and a block returning 7, both installed, and the
/// cells of `OTHER` created: the table has a stub and the blocks' handles.
fn chained_runtime() -> (Runtime, CodeHandle, CodeHandle) {
    let mut rt = Runtime::new();
    let cell = rt.entry_cell(PC).unwrap();
    rt.entry_cell(OTHER).unwrap();
    let a = chaining_block(&mut rt, cell);
    let (a, _) = rt.install(a).unwrap();
    let seven = build(&mut rt, |b, _| b.ins().iconst(types::I64, 7));
    let (seven, _) = rt.install(seven).unwrap();
    (rt, a, seven)
}

/// An unlinked cell holds the generation's unlinked stub, which returns the exit word the caller passed (so
/// the cell is never 0 and generated code never tests it). Without code there is no stub; the first install of
/// a generation puts it into the cells that exist, chunks created later start with it.
#[test]
fn unlinked_cells_hold_the_stub_which_returns_the_exit_word() {
    let mut rt = Runtime::new();
    let cell = rt.entry_cell(PC).unwrap();
    rt.entry_cell(OTHER).unwrap();
    assert_eq!(cells(&mut rt), [0; 3]);
    let a = chaining_block(&mut rt, cell);
    let (a, _) = rt.install(a).unwrap();
    let stub = rt.code.entries_mut().unlinked();
    assert_ne!(stub, 0);
    assert_eq!(cells(&mut rt), [stub, stub, 0]);
    rt.entry_cell(LATE).unwrap();
    assert_eq!(cells(&mut rt), [stub; 3]);
    assert_eq!(rt.enter(a, &mut Recorder::default()), WORD.cast_unsigned());
}

/// Generated code enters linked blocks through their entry cells; unlinking (code-write invalidation,
/// breakpoints) restores the stub, never 0.
#[test]
fn linking_and_unlinking_switch_between_a_block_and_the_stub() {
    let (mut rt, a, seven) = chained_runtime();
    let stub = rt.code.entries_mut().unlinked();
    rt.link(PC, seven);
    assert_eq!(cells(&mut rt), [seven.entry, stub, 0]);
    assert_eq!(rt.enter(a, &mut Recorder::default()), 7);
    rt.memory_mut().unlink(TableKey::UNSELECTED, PC);
    assert_eq!(cells(&mut rt), [stub, stub, 0]);
    assert_eq!(rt.enter(a, &mut Recorder::default()), WORD.cast_unsigned());
    // Unlinking a cell without a chunk or an odd PC leaves the table alone.
    rt.memory_mut().unlink(TableKey::UNSELECTED, 0x3000_0000);
    rt.memory_mut().unlink(TableKey::UNSELECTED, PC + 1);
    assert_eq!(cells(&mut rt), [stub, stub, 0]);
}

/// Every code reset takes the stub and the blocks out of every cell, linked or not (whatever the caller
/// does), and handles of the freed generation cannot be linked. Cell addresses stay valid (generated code
/// bakes them): the next generation's first install fills the existing cells with its own stub and generated
/// code enters it through the same address.
#[test]
fn a_code_reset_empties_every_cell_and_the_next_install_fills_them_again() {
    let (mut rt, a, seven) = chained_runtime();
    let cell = rt.entry_cell(PC).unwrap();
    rt.entry_cell(LATE).unwrap();
    rt.link(PC, seven);
    rt.link(OTHER, seven);
    let generation = rt.code_generation();
    rt.reset_code();
    assert_ne!(rt.code_generation(), generation);
    assert_eq!(cells(&mut rt), [0; 3]);
    assert_eq!(rt.entry_cell(PC).unwrap(), cell);
    let stale = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| rt.link(PC, seven)));
    assert!(stale.is_err());
    assert_eq!(cells(&mut rt), [0; 3]);
    let a2 = chaining_block(&mut rt, cell);
    let (a2, _) = rt.install(a2).unwrap();
    let stub = rt.code.entries_mut().unlinked();
    assert_ne!(stub, 0);
    assert_eq!(cells(&mut rt), [stub; 3]);
    assert_eq!(rt.enter(a2, &mut Recorder::default()), WORD.cast_unsigned());
    let entered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rt.enter(a, &mut Recorder::default())
    }));
    assert!(entered.is_err());
}

#[test]
#[should_panic(expected = "freed code generation")]
fn stale_handles_cannot_be_entered() {
    let mut rt = Runtime::new();
    let f = build(&mut rt, |b, _| b.ins().iconst(types::I64, 1));
    let (h, _) = rt.install(f).unwrap();
    let generation = rt.code_generation();
    rt.reset_code();
    assert_ne!(rt.code_generation(), generation);
    rt.enter(h, &mut Recorder::default());
}

/// A runtime with RAM at `0x2000_0000` (`[0x2000_0010]` = `0x0403_0201`) and an installed block that calls
/// every slow path through the adapters in the frame (`call_trampolines`).
fn slow_path_block(rt: &mut Runtime) -> CodeHandle {
    let ptr = rt.isa().pointer_type();
    let f = build(rt, |b, frame| call_trampolines(b, frame, ptr));
    rt.install(f).unwrap().0
}

/// The adapters in the frame belong to the current code generation: a code reset removes them (the old
/// generation's code is freed, its handles cannot be entered), the next generation's first install writes its
/// own, and its blocks reach their slow paths through them.
#[test]
fn a_new_code_generation_brings_its_own_adapters() {
    let mut rt = Runtime::new();
    rt.memory_mut()
        .add_region(0x2000_0000, 0x1000, RegionKind::Ram)
        .unwrap();
    assert!(rt.memory_mut().write(0x2000_0010, &[1, 2, 3, 4]));
    assert_eq!(rt.code.frame().adapters(), [0; 3]);
    let old = slow_path_block(&mut rt);
    assert!(rt.code.frame().adapters().iter().all(|&a| a != 0));
    assert_eq!(rt.enter(old, &mut Recorder::default()), 0x77 + 0x0403_0201);
    rt.reset_code();
    assert_eq!(rt.code.frame().adapters(), [0; 3]);
    let new = slow_path_block(&mut rt);
    assert!(rt.code.frame().adapters().iter().all(|&a| a != 0));
    let mut rec = Recorder::default();
    assert_eq!(rt.enter(new, &mut rec), 0x77 + 0x0403_0201);
    assert_eq!(rec.loads, [(0x2000_0010, 9, 5)]);
    let entered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        rt.enter(old, &mut Recorder::default())
    }));
    assert!(
        entered.is_err(),
        "the old generation's blocks cannot be entered"
    );
}

/// A failed install ends the generation like a reset: the frame keeps none of its adapters, and the next
/// install writes the new generation's.
#[test]
fn a_failed_install_removes_the_adapters_from_the_frame() {
    let (mut code, mut rt, _) = module_with_a_failing_install();
    assert!(code.frame().adapters().iter().all(|&a| a != 0));
    let second = build(&mut rt, |b, _| b.ins().iconst(types::I64, 2));
    assert!(code.install(second).is_err());
    assert_eq!(code.frame().adapters(), [0; 3]);
    let third = build(&mut rt, |b, _| b.ins().iconst(types::I64, 3));
    assert!(code.install(third).is_ok());
    assert!(code.frame().adapters().iter().all(|&a| a != 0));
}

/// Callbacks of a second type, which answer every slow load with `0x55`.
struct Constant(u32);

impl Callbacks for Constant {
    fn registers(&mut self) -> &mut [u8] {
        bytemuck::bytes_of_mut(&mut self.0)
    }

    fn load(&mut self, _: Slow<'_>, _: u32, _: u64) -> Reply {
        Reply {
            value: 0x55,
            status: Status::Continue,
        }
    }

    fn store(&mut self, _: Slow<'_>, _: u32, _: u32, _: u64) -> Status {
        Status::Continue
    }

    fn helper(&mut self, _: Slow<'_>, _: &[u64], _: u64) -> Reply {
        Reply {
            value: 1,
            status: Status::Continue,
        }
    }
}

/// One runtime entered with callbacks of different types, alternately: every `enter` installs the trampolines
/// of its own type (they are not part of the code generation).
#[test]
fn every_enter_uses_the_trampolines_of_its_callbacks() {
    let mut rt = Runtime::new();
    rt.memory_mut()
        .add_region(0x2000_0000, 0x1000, RegionKind::Ram)
        .unwrap();
    assert!(rt.memory_mut().write(0x2000_0010, &[1, 2, 3, 4]));
    let h = slow_path_block(&mut rt);
    for _ in 0..2 {
        let mut rec = Recorder::default();
        assert_eq!(rt.enter(h, &mut rec), 0x77 + 0x0403_0201);
        assert_eq!(rec.loads.len(), 1);
        assert_eq!(rt.enter(h, &mut Constant(0)), 1 + 0x55);
    }
}

#[test]
fn install_rejects_bad_functions() {
    let mut rt = Runtime::new();
    let wrong = ir::Function::with_name_signature(
        ir::UserFuncName::default(),
        ir::Signature::new(rt.isa().default_call_conv()),
    );
    assert!(
        rt.install(wrong)
            .unwrap_err()
            .to_string()
            .contains("signature")
    );
}

/// Code a compiler of the runtime compiled installs one function at a time; a function with another signature
/// than the blocks' is rejected (nothing installed).
#[test]
fn compiled_functions_install() {
    let mut rt = Runtime::new();
    let mut compiler = rt.compiler();
    for i in 0..3 {
        let f = build(&mut rt, |b, _| b.ins().iconst(types::I64, i));
        let (h, size) = rt.install_compiled(compiler.compile(f).unwrap()).unwrap();
        assert!(size > 0);
        assert_eq!(rt.enter(h, &mut Recorder::default()), i.cast_unsigned());
    }
    let mut sig = ir::Signature::new(rt.isa().default_call_conv());
    sig.returns.push(ir::AbiParam::new(types::I64));
    let mut func = ir::Function::with_name_signature(ir::UserFuncName::default(), sig);
    let mut fctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut fctx);
    let entry = b.create_block();
    b.switch_to_block(entry);
    let one = b.ins().iconst(types::I64, 1);
    b.ins().return_(&[one]);
    b.seal_all_blocks();
    b.finalize(rt.isa().frontend_config());
    let other = compiler.compile(func).unwrap();
    let e = rt.install_compiled(other).unwrap_err();
    assert!(e.to_string().contains("wrong signature"), "{e}");
}

/// A compiler builds one function after another in its own function and builder context (cleared after each
/// compile): each one compiles and runs, and the lowering's result comes back.
#[test]
fn compile_with_reuses_its_function_and_context() {
    let mut rt = Runtime::new();
    let mut cc = rt.compiler();
    let config = rt.isa().frontend_config();
    let signature = rt.signature();
    for i in 0..3 {
        let (tag, code) = cc.compile_with(|func, fctx| {
            func.signature.call_conv = signature.call_conv;
            func.signature.params.extend_from_slice(&signature.params);
            func.signature.returns.extend_from_slice(&signature.returns);
            let mut b = FunctionBuilder::new(func, fctx);
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            let ret = b.ins().iconst(types::I64, i);
            b.ins().return_(&[ret]);
            b.seal_all_blocks();
            b.finalize(config);
            i * 10
        });
        assert_eq!(tag, i * 10);
        let (h, _) = rt.install_compiled(code.unwrap()).unwrap();
        assert_eq!(rt.enter(h, &mut Recorder::default()), i.cast_unsigned());
    }
}

#[test]
fn runtime_is_send() {
    fn send<T: Send>(_: &T) {}
    send(&Runtime::new());
}

/// Separately finalized functions share host pages, and earlier functions stay executable while later ones
/// are written into their pages.
#[test]
fn functions_are_packed_into_shared_pages() {
    let mut rt = Runtime::new();
    let handles: Vec<CodeHandle> = (0..64)
        .map(|i| {
            let f = build(&mut rt, |b, _| b.ins().iconst(types::I64, i));
            rt.install(f).unwrap().0
        })
        .collect();
    let pages: std::collections::BTreeSet<usize> = handles.iter().map(|h| h.entry >> 12).collect();
    assert!(
        pages.len() <= 2,
        "64 small functions on {} pages",
        pages.len()
    );
    for (h, i) in handles.into_iter().zip(0u64..) {
        assert_eq!(rt.enter(h, &mut Recorder::default()), i);
    }
}

#[test]
#[should_panic(expected = "another module")]
fn handles_of_other_modules_cannot_be_entered() {
    let mut a = Runtime::new();
    let f = build(&mut a, |b, _| b.ins().iconst(types::I64, 1));
    let (h, _) = a.install(f).unwrap();
    Runtime::new().enter(h, &mut Recorder::default());
}

#[test]
#[should_panic(expected = "another module")]
fn handles_of_dropped_modules_cannot_be_entered() {
    let mut a = Runtime::new();
    let f = build(&mut a, |b, _| b.ins().iconst(types::I64, 1));
    let (h, _) = a.install(f).unwrap();
    drop(a);
    Runtime::new().enter(h, &mut Recorder::default());
}

thread_local! {
    /// Pages made executable by `exec_fails_at` on this thread.
    static EXEC_CALLS: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    /// The call of `exec_fails_at` that fails.
    static EXEC_FAIL_AT: std::cell::Cell<u32> = const { std::cell::Cell::new(u32::MAX) };
}

/// Making pages executable fails at call `EXEC_FAIL_AT` on this thread (`SELinux` without `execmem`,
/// map-count limit).
unsafe fn exec_fails_at(_: *const u8, _: usize, p: region::Protection) -> region::Result<()> {
    if p != region::Protection::READ_EXECUTE {
        return Ok(());
    }
    let n = EXEC_CALLS.get() + 1;
    EXEC_CALLS.set(n);
    if n == EXEC_FAIL_AT.get() {
        Err(region::Error::InvalidParameter("execmem denied"))
    } else {
        Ok(())
    }
}

/// Every protection change fails.
const unsafe fn protect_fails(_: *const u8, _: usize, _: region::Protection) -> region::Result<()> {
    Err(region::Error::InvalidParameter("map count limit"))
}

/// The cells of `0x0800_0000` (linked by the tests) and `0x2000_0000` (never linked) of `code`.
fn module_cells(code: &mut CodeModule) -> [usize; 2] {
    let e = code.entries_mut();
    [e.cell(0x0800_0000), e.cell(0x2000_0000)]
}

/// A module (and a runtime to build functions with) whose first install worked and whose next one fails: it
/// links the first block at `0x0800_0000` and has an unlinked cell at `0x2000_0000`.
fn module_with_a_failing_install() -> (CodeModule, Runtime, CodeHandle) {
    EXEC_CALLS.set(0);
    EXEC_FAIL_AT.set(u32::MAX);
    let mut code = CodeModule::with_memory(exec::CodeMemory::with_protect(exec_fails_at));
    let mut rt = Runtime::new();
    let first = build(&mut rt, |b, _| b.ins().iconst(types::I64, 1));
    let (old, _) = code.install(first).unwrap();
    EXEC_FAIL_AT.set(EXEC_CALLS.get() + 1);
    code.link(0x0800_0000, old);
    code.entries_mut().cell_address(0x2000_0000);
    (code, rt, old)
}

/// A failed install discards all code of the module: the block and the stub are out of every entry cell,
/// linked or not, and the next install of the new generation fills the cells with its stub.
#[test]
fn a_failed_install_empties_every_entry_cell() {
    let (mut code, mut rt, old) = module_with_a_failing_install();
    let stub = code.entries_mut().unlinked();
    assert_ne!(stub, 0);
    assert_eq!(module_cells(&mut code), [old.entry, stub]);
    let second = build(&mut rt, |b, _| b.ins().iconst(types::I64, 2));
    assert!(code.install(second).is_err());
    assert_eq!(code.entries_mut().unlinked(), 0);
    assert_eq!(module_cells(&mut code), [0; 2]);
    let third = build(&mut rt, |b, _| b.ins().iconst(types::I64, 3));
    assert!(code.install(third).is_ok());
    let stub = code.entries_mut().unlinked();
    assert_ne!(stub, 0);
    assert_eq!(module_cells(&mut code), [stub; 2]);
}

/// A failed protection change is an install error, discards all code of the module (earlier handles
/// are rejected) and leaves the module usable.
#[test]
fn protection_failures_are_install_errors_and_discard_the_code() {
    let (mut code, mut rt, old) = module_with_a_failing_install();
    let generation = code.generation();
    let second = build(&mut rt, |b, _| b.ins().iconst(types::I64, 2));
    let e = code.install(second).unwrap_err();
    assert!(e.to_string().contains("execmem denied"), "{e}");
    assert_ne!(code.generation(), generation);
    let entered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| code.entry(old)));
    assert!(entered.is_err());
    let linked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        code.link(0x0800_0000, old);
    }));
    assert!(
        linked.is_err(),
        "handles of a freed generation cannot be linked"
    );
    // After the reset the module uses fresh memory.
    let third = build(&mut rt, |b, _| b.ins().iconst(types::I64, 3));
    assert!(code.install(third).is_ok());
}

#[test]
fn allocation_fails_when_pages_cannot_be_made_writable() {
    use cranelift_jit::{JITMemoryKind, JITMemoryProvider};
    let mut m = exec::CodeMemory::with_protect(protect_fails);
    let e = m.allocate(16, 16, JITMemoryKind::Executable).unwrap_err();
    assert!(e.to_string().contains("map count limit"), "{e}");
}

/// The entry stub is installed with a generation's first block: if that fails, the install fails and the
/// module starts a new generation (without a stub, installed again with the next block).
#[test]
fn a_failed_stub_install_is_an_install_error() {
    let mut code = CodeModule::with_memory(exec::CodeMemory::with_protect(protect_fails));
    let mut rt = Runtime::new();
    let generation = code.generation();
    let first = build(&mut rt, |b, _| b.ins().iconst(types::I64, 1));
    let e = code.install(first).unwrap_err();
    assert!(e.to_string().contains("map count limit"), "{e}");
    assert_ne!(code.generation(), generation);
    let second = build(&mut rt, |b, _| b.ins().iconst(types::I64, 2));
    assert_eq!(code.entries_mut().unlinked(), 0);
    let (h, _) = code.install(second).unwrap();
    assert_ne!(code.entries_mut().unlinked(), 0);
    code.link(0x0800_0000, h);
}

#[test]
fn code_memory_allocates_executable_memory_only() {
    use cranelift_jit::{BranchProtection, JITMemoryKind, JITMemoryProvider};
    let mut m = exec::CodeMemory::new();
    let data = m.allocate(16, 8, JITMemoryKind::Writable).unwrap_err();
    assert_eq!(data.kind(), std::io::ErrorKind::Unsupported);
    assert!(
        m.allocate(usize::MAX / 2, 16, JITMemoryKind::Executable)
            .is_err()
    );
    let small = m.allocate(0, 16, JITMemoryKind::Executable).unwrap() as usize;
    let big = m.allocate(1 << 20, 64, JITMemoryKind::Executable).unwrap() as usize;
    assert_eq!((small % 16, big % 64), (0, 0));
    assert_ne!(small, big);
    m.finalize(BranchProtection::None).unwrap();
    // SAFETY: nothing allocated from `m` is used any more.
    unsafe { m.free_memory() };
    let again = m.allocate(4, 4, JITMemoryKind::Executable).unwrap();
    assert!(!again.is_null());
}

mod memory {
    use super::*;
    use sim_types::Size;

    use crate::runtime::memory::{
        NEXT_SLOW_LOAD, NEXT_SLOW_STORE, OWN_SLOW_LOAD, OWN_SLOW_STORE, PAGE_CODE, PAGE_COUNT,
        PAGE_SLOW_ACCESS, PAGE_SLOW_STORE, UNIT_BYTES, next_flag, passes,
    };

    /// One page: every page address of these tests follows the page size.
    const P: u32 = PAGE_SIZE;
    /// One host allocation unit: regions are whole units, whatever the page size.
    #[expect(clippy::cast_possible_truncation, reason = "4 KiB")]
    const U: u32 = UNIT_BYTES as u32;
    /// The flag bits of an entry: below the page's base.
    const LOW_BITS: usize = P as usize - 1;
    /// A RAM base of the tests.
    const R: u32 = 0x2000_0000;

    /// `MemoryMut` has `Deref` but never `DerefMut` (runtime/mod.rs, soundness boundary): with a `DerefMut`
    /// impl the two blanket impls below both apply to it and the call is ambiguous, a compile error.
    #[test]
    fn memory_mut_has_no_deref_mut() {
        trait AmbiguousIfDerefMut<A> {
            fn check() {}
        }
        impl<T: ?Sized> AmbiguousIfDerefMut<()> for T {}
        struct Invalid;
        impl<T: ?Sized + std::ops::DerefMut> AmbiguousIfDerefMut<Invalid> for T {}
        <MemoryMut<'static> as AmbiguousIfDerefMut<_>>::check();
    }

    /// The flag bits of the load entry of the page holding `addr` but `MAPPED`.
    fn load_flags(m: &GuestMemory, addr: u32) -> usize {
        m.entry(addr, false) & LOW_BITS & !PAGE_MAPPED
    }

    /// The flag bits of the store entry of the page holding `addr` but `MAPPED`.
    fn store_flags(m: &GuestMemory, addr: u32) -> usize {
        m.entry(addr, true) & LOW_BITS & !PAGE_MAPPED
    }

    /// The flag bits of the load and the store entry of the page holding `addr`.
    fn flags(m: &GuestMemory, addr: u32) -> (usize, usize) {
        (load_flags(m, addr), store_flags(m, addr))
    }

    /// Both `NEXT_*` flags, one in each table.
    const NEXT: (usize, usize) = (NEXT_SLOW_LOAD, NEXT_SLOW_STORE);

    #[test]
    fn debug_lists_the_regions() {
        let mut m = GuestMemory::new();
        m.add_region(0x2000_0000, 0x1000, RegionKind::Ram).unwrap();
        assert_eq!(
            format!("{m:?}"),
            "GuestMemory { regions: [(536870912, 4096, Ram)], .. }"
        );
    }

    #[test]
    fn regions_are_validated() {
        let mut m = GuestMemory::new();
        let top = 0u32.wrapping_sub(U);
        assert_eq!(
            m.add_region(U, 0, RegionKind::Ram),
            Err(MapError::Unaligned)
        );
        assert_eq!(
            m.add_region(U + 1, U, RegionKind::Ram),
            Err(MapError::Unaligned)
        );
        assert_eq!(
            m.add_region(U, U + U / 2, RegionKind::Ram),
            Err(MapError::Unaligned)
        );
        assert_eq!(
            m.add_region(top, 2 * U, RegionKind::Ram),
            Err(MapError::Wraps)
        );
        m.add_region(top, U, RegionKind::Rom).unwrap();
        m.add_region(2 * U, 2 * U, RegionKind::Ram).unwrap();
        for (base, size) in [(U, 2 * U), (3 * U, U), (2 * U, U)] {
            assert_eq!(
                m.add_region(base, size, RegionKind::Ram),
                Err(MapError::Overlap)
            );
        }
        m.add_region(U, U, RegionKind::Ram).unwrap();
        m.add_region(4 * U, U, RegionKind::Ram).unwrap();
        let regions: Vec<_> = m.regions().collect();
        assert_eq!(regions[0], (top, U, RegionKind::Rom));
        assert_eq!(regions.len(), 4);
        assert_eq!(
            MapError::Overlap.to_string(),
            "region overlaps an existing region"
        );
    }

    /// A region is whole host allocation units (4 KiB, whatever the page size): a base or size of whole pages
    /// but not of whole units is refused, and a region's pages are host-contiguous across its units.
    #[test]
    fn a_region_is_whole_units_and_host_contiguous_across_them() {
        let mut m = GuestMemory::new();
        let half = U / 2;
        assert_eq!(
            m.add_region(R + half, U, RegionKind::Ram),
            Err(MapError::Unaligned)
        );
        assert_eq!(
            m.add_region(R, half, RegionKind::Ram),
            Err(MapError::Unaligned)
        );
        m.add_region(R, 3 * U, RegionKind::Ram).unwrap();
        let first = m.host_address(R).unwrap();
        assert_eq!(first % UNIT_BYTES, 0, "a unit is 4 KiB aligned");
        assert_eq!(
            m.host_address(R + 3 * U - 1),
            Some(first + 3 * UNIT_BYTES - 1)
        );
        assert!(m.write(R + U - 2, &[1, 2, 3, 4]));
        let mut b = [0; 4];
        assert!(m.read(R + U - 2, &mut b));
        assert_eq!(b, [1, 2, 3, 4], "across the edge of two units");
        assert_eq!(
            flags(&m, R + U - P),
            (0, 0),
            "the next unit continues the host memory"
        );
    }

    /// The page size: the flags take the low byte of an entry (at least 8 bits) and a host unit of 4 KiB holds
    /// whole pages (at most 12 bits).
    #[test]
    fn the_page_size_keeps_the_flags_and_the_units_apart() {
        assert!((8..=12).contains(&PAGE_BITS), "{PAGE_BITS}");
        assert_eq!(U % P, 0);
        assert_eq!(LOW_BITS & 0xFF, 0xFF);
    }

    /// An entry with every bit of the low byte set (every flag) keeps its base, and the low-byte test reads each
    /// flag alone: an entry passes a mask exactly where it has `MAPPED` and no bit of the mask.
    #[test]
    fn an_entry_with_every_flag_keeps_its_base_and_each_flag_reads_alone() {
        let base = 0x7654_3C00_usize & !LOW_BITS;
        let all = base | 0xFF;
        assert_eq!(all & !LOW_BITS, base);
        assert_eq!((base | PAGE_MAPPED) & 0xFF, usize::from(FAST_BYTE));
        for bit in (0..8).map(|b| 1_usize << b).filter(|&b| b != PAGE_MAPPED) {
            assert!(!passes(all, bit), "{bit:#x}");
            assert!(passes(all & !bit, bit), "{bit:#x}");
            assert!(passes(base | PAGE_MAPPED, bit), "{bit:#x}");
            assert!(!passes(base | PAGE_MAPPED | bit, bit), "{bit:#x}");
        }
        assert!(
            !passes(all & !PAGE_MAPPED, 0),
            "without MAPPED nothing passes"
        );
    }

    /// The highest page of the address space has the last entry of each table, both inside the one allocation.
    #[test]
    fn the_highest_page_index_is_inside_the_table() {
        let mut m = GuestMemory::new();
        let top = 0u32.wrapping_sub(P);
        m.add_region(0u32.wrapping_sub(U), U, RegionKind::Ram)
            .unwrap();
        let start = m.table_ptr() as usize;
        let entry = size_of::<usize>();
        assert_eq!(m.page_table_bytes(), 2 * PAGE_COUNT * entry);
        assert_eq!(
            m.entry_address(u32::MAX, false),
            start + (PAGE_COUNT - 1) * entry
        );
        assert_eq!(
            m.entry_address(u32::MAX, true),
            start + m.page_table_bytes() - entry
        );
        assert_eq!(m.entry_address(top, true), m.entry_address(u32::MAX, true));
        assert_eq!(
            m.entry_address(top - 1, false),
            start + (PAGE_COUNT - 2) * entry
        );
        assert!(m.write(u32::MAX - 3, &[1, 2, 3, 4]));
        assert_eq!(
            flags(&m, top),
            NEXT,
            "guest addresses wrap, host addresses do not"
        );
    }

    /// Entry = host address minus guest address of the page, flags in the low bits: `host = addr + entry`
    /// on a page without flags, in the load table and in the store table; the store table follows the load
    /// table.
    #[test]
    fn page_entries() {
        let mut m = GuestMemory::new();
        m.add_region(R, 2 * U, RegionKind::Ram).unwrap();
        let ram = m.host_address(R + 0x23).unwrap();
        assert_eq!(
            (
                m.entry(0x4000_0000, false),
                m.entry(0x4000_0000, true),
                m.host_address(0x4000_0000)
            ),
            (0, 0, None)
        );
        assert_eq!(flags(&m, R), (0, 0));
        for store in [false, true] {
            assert_eq!(
                m.entry(R, store).wrapping_add((R + 0x23) as usize) - PAGE_MAPPED,
                ram
            );
        }
        let end = R + 2 * U;
        let last = m.host_address(end - 1).unwrap();
        assert_eq!(
            last,
            ram + (2 * U - 1 - 0x23) as usize,
            "a region is host-contiguous"
        );
        for store in [false, true] {
            assert_eq!(
                (m.entry(end - P, store) & !LOW_BITS).wrapping_add((end - 1) as usize),
                last
            );
        }
        let index = (0x2000_0000 >> PAGE_BITS) * size_of::<usize>();
        assert_eq!(
            (
                m.entry_address(0x2000_0000, false),
                m.entry_address(0x2000_0000, true)
            ),
            (
                m.table_ptr() as usize + index,
                m.table_ptr() as usize + index + STORE_TABLE_OFFSET as usize
            )
        );
        assert_eq!(PAGE_COUNT * PAGE_SIZE as usize, 1 << 32);
    }

    /// A fresh table is all zero (zeroed memory, nothing written at build), and the zero entry is a page without
    /// host memory for every reader, in both tables; generated code sees no `FAST_BYTE` in it.
    #[test]
    fn a_fresh_table_is_zero_and_slow_everywhere() {
        let m = GuestMemory::new();
        let pages = 0..1_u32 << (32 - PAGE_BITS);
        assert!(
            pages
                .map(|p| p << PAGE_BITS)
                .all(|a| m.entry(a, false) | m.entry(a, true) == 0)
        );
        for addr in [0, 0x2000_0000, 0xFFFF_FFFC] {
            let seen = (
                m.host_address(addr),
                m.fast_load(addr, Size::Word),
                m.is_host_backed(addr, 4, false),
                m.page_bits(addr),
                m.machine_sees(addr, 4, true),
            );
            assert_eq!(
                seen,
                (None, None, false, PageBits::Fast, false),
                "{addr:#x}"
            );
        }
        assert!(!passes(0, 0) && FAST_BYTE != 0);
    }

    /// The first map of a page sets the fast encoding in both tables: low byte `FAST_BYTE` (flash: in the load
    /// table; its store entry adds `READONLY`), the host address is `addr + entry - MAPPED`.
    #[test]
    fn the_first_map_sets_the_fast_encoding() {
        let mut m = GuestMemory::new();
        m.add_region(0x2000_0000, 0x2000, RegionKind::Ram).unwrap();
        m.add_region(0x0800_0000, 0x2000, RegionKind::Rom).unwrap();
        let low = |addr, store| m.entry(addr, store) & 0xFF;
        let fast = usize::from(FAST_BYTE);
        assert_eq!(
            [
                low(0x2000_0000, false),
                low(0x2000_0000, true),
                low(0x0800_0000, false)
            ],
            [fast; 3]
        );
        assert_eq!(
            low(0x0800_0000, true),
            fast | PAGE_READONLY | NEXT_SLOW_STORE
        );
        let host = m.entry(0x2000_0000, true).wrapping_add(0x2000_0010) - PAGE_MAPPED;
        assert_eq!(Some(host), m.host_address(0x2000_0010));
    }

    /// Every reader agrees with the byte compares of generated code: for every combination of a kind's flags,
    /// `MAPPED` included, the entry passes the whole mask of the kind exactly where its low byte is `FAST_BYTE`
    /// (a mask holding `MAPPED` tests the same), and where it does not, it passes the kind's own flags (an access
    /// staying in the page) exactly where the byte is `next_only_byte` (the edge check).
    #[test]
    fn every_flag_reader_agrees_with_the_fast_bytes() {
        for (store, own, all) in [
            (false, OWN_SLOW_LOAD, SLOW_ON_LOAD),
            (true, OWN_SLOW_STORE, SLOW_ON_STORE),
        ] {
            let kind = all | PAGE_MAPPED;
            for f in (0..=0xFF).filter(|f| f & !kind == 0) {
                let e = 0x7000_0000 | f;
                let fast = f == usize::from(FAST_BYTE);
                assert_eq!((passes(e, all), passes(e, kind)), (fast, fast), "{f:#x}");
                let edge = f == usize::from(next_only_byte(store));
                assert_eq!(passes(e, own), fast || edge, "{f:#x}");
            }
        }
    }

    /// Flash: stores are slow on the page and when they run into the next (flash) page; loads add the base.
    /// The masks: loads ignore code, the kinds' masks are their own and their `NEXT_*` flags.
    #[test]
    fn flash_entries_and_masks() {
        let mut m = GuestMemory::new();
        m.add_region(0x0800_0000, 0x2000, RegionKind::Rom).unwrap();
        assert_eq!(
            flags(&m, 0x0800_0000),
            (0, PAGE_READONLY | NEXT_SLOW_STORE),
            "READONLY is a store flag; a load of flash is clean"
        );
        let flash = m.host_address(0x0800_0004).unwrap();
        assert_eq!(
            m.entry(0x0800_0000, false).wrapping_add(0x0800_0004) - PAGE_MAPPED,
            flash
        );
        assert_eq!(
            (SLOW_ON_LOAD & PAGE_CODE, SLOW_ON_STORE & PAGE_CODE),
            (0, PAGE_CODE)
        );
        assert_eq!(
            (
                OWN_SLOW_LOAD | NEXT_SLOW_LOAD,
                OWN_SLOW_STORE | NEXT_SLOW_STORE
            ),
            (SLOW_ON_LOAD, SLOW_ON_STORE)
        );
    }

    /// The last page of a region always carries both `NEXT_*` flags when unmapped memory follows, and when
    /// another region follows whose host memory does not continue it; the last page of the address space
    /// always (guest addresses wrap, host addresses do not). Adding a region updates the page before it.
    #[test]
    fn region_ends_flag_their_last_page() {
        let mut m = GuestMemory::new();
        let end = R + 2 * U;
        m.add_region(R, 2 * U, RegionKind::Ram).unwrap();
        assert_eq!(
            (flags(&m, R), flags(&m, end - 2 * P), flags(&m, end - P)),
            ((0, 0), (0, 0), NEXT)
        );
        assert_eq!(
            (m.entry(R - P, false), m.entry(R - P, true)),
            (0, 0),
            "no flags on slow pages"
        );
        // A region right after it, and one right before it.
        m.add_region(end, U, RegionKind::Ram).unwrap();
        m.add_region(R - U, U, RegionKind::Ram).unwrap();
        for (last, next) in [(end - 1, end), (R - 1, R)] {
            let continues = m.host_address(last).unwrap() + 1 == m.host_address(next).unwrap();
            let expected = if continues { (0, 0) } else { NEXT };
            assert_eq!(flags(&m, last), expected, "{last:#x}");
        }
        assert_eq!(flags(&m, end + U - P), NEXT);
        // The top of the address space, with RAM at the bottom.
        let top = 0u32.wrapping_sub(P);
        m.add_region(0, U, RegionKind::Ram).unwrap();
        m.add_region(0u32.wrapping_sub(U), U, RegionKind::Ram)
            .unwrap();
        assert_eq!(
            (flags(&m, top), flags(&m, U - P)),
            (NEXT, NEXT),
            "the last page of the address space, and the one before unmapped memory"
        );
    }

    /// Code flags and machine bits on a page, and the `NEXT_*` flags they give the page before it (also
    /// across pages of the same region; page 0 has no page before it).
    #[test]
    fn code_flags_and_machine_bits_update_the_previous_page() {
        let mut m = GuestMemory::new();
        m.add_region(R, 3 * U, RegionKind::Ram).unwrap();
        let (prev, page) = (R, R + P);
        let ram = m.host_address(page + 0x23);
        m.set_code(page, true);
        assert_eq!(
            (flags(&m, prev), flags(&m, page)),
            ((0, NEXT_SLOW_STORE), (0, PAGE_CODE)),
            "CODE is a store flag: the load entries stay clean"
        );
        m.set_machine_bits(page, PageBits::SlowAccess);
        let both = (
            flags(&m, prev),
            flags(&m, page),
            m.host_address(page + 0x23),
            m.page_bits(page),
        );
        assert_eq!(
            both,
            (
                NEXT,
                (PAGE_SLOW_ACCESS, PAGE_CODE | PAGE_SLOW_ACCESS),
                ram,
                PageBits::SlowAccess
            )
        );
        m.set_code(page, false);
        assert_eq!(
            (flags(&m, prev), flags(&m, page)),
            (NEXT, (PAGE_SLOW_ACCESS, PAGE_SLOW_ACCESS))
        );
        m.set_machine_bits(page, PageBits::SlowStore);
        let store_only = (flags(&m, prev), flags(&m, page), m.page_bits(page));
        assert_eq!(
            store_only,
            (
                (0, NEXT_SLOW_STORE),
                (0, PAGE_SLOW_STORE),
                PageBits::SlowStore
            )
        );
        m.set_machine_bits(page, PageBits::Fast);
        assert_eq!((flags(&m, prev), flags(&m, page)), ((0, 0), (0, 0)));
        assert_eq!(m.page_bits(page), PageBits::Fast);
        // The previous page keeps its own flags.
        m.set_code(prev, true);
        m.set_code(page, true);
        assert_eq!(flags(&m, prev), (0, PAGE_CODE | NEXT_SLOW_STORE));
        let mut low = GuestMemory::new();
        low.add_region(0, U, RegionKind::Ram).unwrap();
        let (load, store) = flags(&low, 0);
        low.set_machine_bits(0, PageBits::SlowAccess);
        assert_eq!(
            flags(&low, 0),
            (PAGE_SLOW_ACCESS | load, PAGE_SLOW_ACCESS | store),
            "page 0 gains its own flags and keeps the ones of its next page"
        );
    }

    /// Reset and invalidation clear both tables: removing the code flags and the machine bits leaves every
    /// entry of the page and of the page before it as freshly mapped memory has them.
    #[test]
    fn clearing_flags_clears_both_tables() {
        let mut m = GuestMemory::new();
        m.add_region(R, 3 * U, RegionKind::Ram).unwrap();
        let end = R + 3 * U;
        let pages = [end - 3 * P, end - 2 * P, end - P];
        for page in pages {
            m.set_code(page, true);
            m.set_machine_bits(page, PageBits::SlowAccess);
        }
        m.set_machine_bits(end - 2 * P, PageBits::SlowStore);
        for page in pages {
            m.set_code(page, false);
            m.set_machine_bits(page, PageBits::Fast);
        }
        assert_eq!(pages.map(|page| flags(&m, page)), [(0, 0), (0, 0), NEXT]);
    }

    /// Flash (`READONLY`), a code page and a `SLOW_STORE` page, with known bytes on the first two.
    fn restricted_pages() -> GuestMemory {
        let mut m = GuestMemory::new();
        m.add_region(0x0800_0000, U, RegionKind::Rom).unwrap();
        m.add_region(R, 4 * U, RegionKind::Ram).unwrap();
        assert!(m.write(0x0800_0000, &[0x11, 0x22, 0x33, 0x44]));
        assert!(m.write(R + P, &[0x55, 0x66, 0x77, 0x88]));
        m.set_code(R + P, true);
        m.set_machine_bits(R + 2 * P, PageBits::SlowStore);
        m
    }

    fn fast_load(m: &GuestMemory, addr: u32, size: Size) -> Option<u32> {
        m.fast_load(addr, size)
    }

    fn fast_store(m: &mut GuestMemory, addr: u32, size: Size) -> bool {
        m.fast_store(addr, size, 0xAA)
    }

    /// A load from a `READONLY` or `CODE` page stays on the fast path (its load entry is clean, the
    /// interpreter's fast load finds the bytes), also on a `SLOW_STORE` page and when it runs into a code page.
    #[test]
    fn loads_stay_fast_on_readonly_code_and_store_slow_pages() {
        let m = restricted_pages();
        assert_eq!(fast_load(&m, 0x0800_0000, Size::Word), Some(0x4433_2211));
        assert_eq!(fast_load(&m, R + P, Size::Word), Some(0x8877_6655));
        assert_eq!(fast_load(&m, R + P + 2, Size::Half), Some(0x8877));
        assert_eq!(fast_load(&m, R + 2 * P, Size::Word), Some(0));
        assert_eq!(
            fast_load(&m, R + P - 2, Size::Word),
            Some(0x6655_0000),
            "into a code page"
        );
    }

    /// A store to a `READONLY`, `CODE` or `SLOW_STORE` page goes slow (nothing written), also when it only
    /// reaches the page with its last byte; a store to plain memory is done.
    #[test]
    fn stores_to_readonly_code_and_store_slow_pages_are_refused() {
        let mut m = restricted_pages();
        assert!(!fast_store(&mut m, 0x0800_0000, Size::Byte));
        assert!(!fast_store(&mut m, R + P, Size::Byte));
        assert!(!fast_store(&mut m, R + P - 2, Size::Word));
        assert!(!fast_store(&mut m, R + 2 * P, Size::Byte));
        assert_eq!(
            (
                fast_load(&m, 0x0800_0000, Size::Word),
                fast_load(&m, R + P, Size::Word)
            ),
            (Some(0x4433_2211), Some(0x8877_6655)),
            "refused stores wrote nothing"
        );
        assert!(fast_store(&mut m, R + 3 * P, Size::Byte));
        assert_eq!(fast_load(&m, R + 3 * P, Size::Byte), Some(0xAA));
    }

    /// The direct memory path (machine-description.md "Access path") is the page test of generated code: it misses on a
    /// `SLOW_ACCESS` page for both kinds, and for an access running into a page it must not reach directly
    /// (no host memory, `SLOW_ACCESS`); it hits plain memory with the bytes of the slow path.
    #[test]
    fn the_direct_memory_path_misses_where_generated_code_goes_slow() {
        let mut m = GuestMemory::new();
        let end = R + 2 * U;
        // The last page of the region is slow.
        let slow = end - P;
        m.add_region(R, 2 * U, RegionKind::Ram).unwrap();
        m.set_machine_bits(slow, PageBits::SlowAccess);
        assert!(m.fast_store(slow - 4, Size::Word, 0x1234_5678));
        let mut b = [0; 4];
        assert!(m.read(slow - 4, &mut b));
        assert_eq!(
            u32::from_le_bytes(b),
            0x1234_5678,
            "written to the host bytes"
        );
        assert_eq!(m.fast_load(slow - 4, Size::Word), Some(0x1234_5678));
        // SLOW_ACCESS, into SLOW_ACCESS, into no memory, no memory.
        let misses = [
            (slow, Size::Byte),
            (slow - 2, Size::Word),
            (end - 2, Size::Word),
            (0x4000_0000, Size::Word),
        ];
        let answers = misses.map(|(a, size)| (m.fast_load(a, size), m.fast_store(a, size, 1)));
        assert_eq!(answers, [(None, false); 4]);
    }

    /// Accesses of 1, 2 and 4 bytes inside a page take one lookup; 0, 3 and more than 4 bytes, and any access
    /// running into the next page, take the page-by-page path; all of them see the same bytes, and a missing page
    /// fails the whole access, at either end.
    #[test]
    fn small_accesses_and_chunked_ones_see_the_same_bytes() {
        let mut m = GuestMemory::new();
        m.add_region(R, 2 * U, RegionKind::Ram).unwrap();
        let data = [1, 2, 3, 4, 5, 6, 7, 8];
        let round_trip = |m: &mut GuestMemory, addr: u32, n: usize| {
            let mut out = [0; 8];
            m.write(addr, &data[..n]) && m.read(addr, &mut out[..n]) && out[..n] == data[..n]
        };
        let trips = [(R + 3, 1), (R + P - 2, 2), (R + P - 4, 4), (R + 0x10, 3)]
            .map(|(addr, n)| round_trip(&mut m, addr, n));
        assert_eq!(trips, [true; 4], "sizes 1, 2, 4 and 3");
        // Over the page end: 4 bytes of a small access's size, 2 + 2 by pages; the bytes are the page-by-page ones.
        assert!(m.write(R + P - 2, &data[..4]));
        let (mut lo, mut hi) = ([0; 2], [0; 2]);
        assert!(m.read(R + P - 2, &mut lo) && m.read(R + P, &mut hi));
        assert_eq!((lo, hi), ([1, 2], [3, 4]));
        let mut out = [0; 8];
        assert!(m.read(R + P - 4, &mut out), "more than four bytes");
        assert_eq!(out, [1, 2, 1, 2, 3, 4, 0, 0]);
        assert!(m.read(R, &mut []) && m.write(R, &[]), "empty");
    }

    /// A missing page fails the whole access, small or not, at either end of the memory, and reads and writes
    /// nothing.
    #[test]
    fn an_access_to_a_missing_page_fails_as_a_whole() {
        let mut m = GuestMemory::new();
        m.add_region(R, 2 * U, RegionKind::Ram).unwrap();
        let end = R + 2 * U;
        let mut out = [0xEE; 4];
        assert!(!m.read(end, &mut out[..1]));
        assert!(!m.read(end - 2, &mut out));
        assert!(!m.write(R - 2, &[1, 2, 3, 4]));
        assert!(!m.write(end - 1, &[1, 2]));
        assert_eq!(out, [0xEE; 4], "a miss reads nothing");
        assert!(m.read(end - 4, &mut out));
        assert_eq!(out, [0; 4], "a miss writes nothing");
    }

    /// A region added over pages that already carry flags (code that spans into them, machine bits) keeps them.
    #[test]
    fn adding_a_region_keeps_the_flags_of_its_pages() {
        let mut m = GuestMemory::new();
        let page = R + P;
        m.set_code(page, true);
        m.set_machine_bits(page, PageBits::SlowStore);
        m.add_region(R, 2 * U, RegionKind::Ram).unwrap();
        assert_eq!(
            (
                m.entry(page, true) & PAGE_CODE,
                m.entry(page, true) & PAGE_MAPPED,
                m.page_bits(page),
                m.has_code(page, 4)
            ),
            (PAGE_CODE, PAGE_MAPPED, PageBits::SlowStore, true)
        );
        assert_eq!(m.entry(0x2000_0000, true) & PAGE_CODE, 0);
    }

    /// Code-write detection: the page with translated code is found by `has_code` through the store table, and
    /// a store there is refused by the fast path.
    #[test]
    fn code_pages_are_seen_through_the_store_table() {
        let mut m = GuestMemory::new();
        m.add_region(R, 2 * U, RegionKind::Ram).unwrap();
        m.set_code(R + P, true);
        assert_eq!(
            (
                m.has_code(R + P, 4),
                m.entry(R + P, false) & PAGE_CODE,
                m.entry(R + P, true) & PAGE_CODE
            ),
            (true, 0, PAGE_CODE)
        );
        assert!(!m.store(R + P, Size::Word, slow_mask(R + P, Size::Word, true), 1));
    }

    /// Which accesses the machine sees: every one on a `SLOW_ACCESS` page, only stores on a `SLOW_STORE`
    /// page, also when only the last byte reaches the page.
    #[test]
    fn the_machine_sees_accesses_by_the_bits_of_every_page_they_touch() {
        let mut m = GuestMemory::new();
        m.add_region(R, 3 * U, RegionKind::Ram).unwrap();
        m.set_machine_bits(R + P, PageBits::SlowAccess);
        m.set_machine_bits(R + 2 * P, PageBits::SlowStore);
        let sees = |a, n, store| m.machine_sees(a, n, store);
        assert!(!sees(R + P - 4, 4, true));
        assert!(sees(R + P - 2, 4, false));
        assert!(sees(R + 2 * P - 4, 4, false));
        assert!(!sees(R + 2 * P, 4, false));
        assert!(sees(R + 2 * P, 1, true));
    }

    /// Code pages, by every page a range touches.
    #[test]
    fn a_range_has_code_where_one_of_its_pages_does() {
        let mut m = GuestMemory::new();
        m.add_region(R, 3 * U, RegionKind::Ram).unwrap();
        m.set_code(R + P, true);
        assert!(!m.has_code(R, P));
        assert!(
            m.has_code(R + P - 1, 2),
            "the last byte reaches the code page"
        );
        assert!(m.has_code(R, 3 * P));
        assert!(!m.has_code(R + 2 * P, 4));
        assert!(!m.has_code(0xFFFF_FFF0, 0x100), "saturates at the end");
        m.set_code(R + P, false);
        assert!(!m.has_code(R, 3 * P));
    }

    /// The `NEXT_*` flag of each kind for every combination of the next page's flags (in the table of the
    /// kind): loads need the slow path only where the next page has no host memory, has the `SLOW_ACCESS`
    /// machine bit or has another base; stores also before flash, code and `SLOW_STORE` pages.
    #[test]
    fn next_flags_follow_the_next_page() {
        let base = 0x7000_0000 | PAGE_MAPPED;
        // Bit 0 of `own` clears `MAPPED`: the next page has no host memory.
        for own in 0..32 {
            let n = base ^ own;
            let slow_load = own & (PAGE_MAPPED | PAGE_SLOW_ACCESS) != 0;
            let slow_store = own != 0;
            assert_eq!(
                (
                    next_flag(base, Some(n), false),
                    next_flag(base, Some(n), true)
                ),
                (
                    if slow_load { NEXT_SLOW_LOAD } else { 0 },
                    if slow_store { NEXT_SLOW_STORE } else { 0 }
                ),
                "next page flags {own:#x}"
            );
        }
        for store in [false, true] {
            let flag = if store {
                NEXT_SLOW_STORE
            } else {
                NEXT_SLOW_LOAD
            };
            assert_eq!(next_flag(base, Some(base + P as usize), store), flag);
            assert_eq!(next_flag(base, None, store), flag);
            assert_eq!(next_flag(0, Some(0), store), 0);
        }
    }

    #[test]
    fn reads_and_writes_need_host_memory() {
        let mut m = GuestMemory::new();
        let (rom, end) = (8 * U, 3 * U);
        m.add_region(U, 2 * U, RegionKind::Ram).unwrap();
        m.add_region(rom, U, RegionKind::Rom).unwrap();
        let (mut b, mut c) = ([0; 4], [0; 4]);
        let writes = [
            m.write(2 * U - 2, &[1, 2, 3, 4]),
            m.write(end - 2, &[9, 9, 9, 9]),
            m.write(rom, &[5]),
        ];
        let reads = [
            m.read(2 * U - 2, &mut b),
            m.read(end - 4, &mut c),
            m.read(end - 2, &mut c),
        ];
        assert_eq!(
            (writes, reads, b, c),
            (
                [true, false, true],
                [true, true, false],
                [1, 2, 3, 4],
                [0; 4]
            )
        );
        let backed = [
            m.is_host_backed(2 * U - 2, 4, true),
            m.is_host_backed(rom, 4, false),
            m.is_host_backed(rom, 4, true),
            m.is_host_backed(end - 2, 4, false),
        ];
        assert_eq!(backed, [true, true, false, false]);
    }

    /// The debug JIT mode's host check: byte by byte from the regions, so an access across two pages of a
    /// region passes, one that leaves the region or wraps at 4 GiB does not.
    #[test]
    fn host_checks_detect_inconsistent_pages() {
        let mut m = GuestMemory::new();
        m.add_region(U, 2 * U, RegionKind::Ram).unwrap();
        m.add_region(0u32.wrapping_sub(U), U, RegionKind::Ram)
            .unwrap();
        m.add_region(0, U, RegionKind::Ram).unwrap();
        let h = m.host_address(2 * U - 2).unwrap();
        assert!(m.check_host(2 * U - 2, h, 4));
        assert!(!m.check_host(2 * U - 2, h + 1, 4));
        assert!(!m.check_host(3 * U - 2, h + U as usize, 4));
        assert!(!m.check_host(U - 1, h, 1));
        let top = m.host_address(0xFFFF_FFFE).unwrap();
        assert!(m.check_host(0xFFFF_FFFE, top, 2));
        assert!(!m.check_host(0xFFFF_FFFE, top, 4), "wraps");
        assert!(!m.check_host(0, usize::MAX, 2), "host address overflows");
        m.alias_page_to_scratch(U);
        let aliased = m.host_address(U + 4).unwrap();
        assert!(!m.check_host(U + 4, aliased, 4));
        assert_eq!(flags(&m, U), NEXT, "the alias does not continue the region");
    }

    /// Rule 15a on a fixed map: a page of a region has the host address the region gives, in both tables, and
    /// a page outside every region has none.
    #[test]
    fn page_table_matches_a_fixed_map() {
        let mut m = GuestMemory::new();
        m.add_region(U, 2 * U, RegionKind::Ram).unwrap();
        m.add_region(4 * U, U, RegionKind::Rom).unwrap();
        for addr in [U, 2 * U - 1, 2 * U, 3 * U - 1, 4 * U, 5 * U - 1] {
            let h = m.host_address(addr).unwrap();
            assert!(m.check_host(addr, h, 1), "{addr:#x}");
            assert_eq!(
                m.entry(addr, true) & !LOW_BITS,
                m.entry(addr, false) & !LOW_BITS,
                "{addr:#x}"
            );
        }
        for addr in [0, U - 1, 3 * U, 5 * U, 0u32.wrapping_sub(U)] {
            assert_eq!(m.host_address(addr), None, "{addr:#x}");
        }
    }

    /// One change of the memory map or of the page flags (the property test below).
    #[derive(Clone, Copy, Debug)]
    enum Change {
        Map(usize, RegionKind),
        Bits(u32, PageBits),
        Code(u32, bool),
    }

    /// Region candidates `(base, size)`: adjacent, separated by one unit, at both ends of the address space.
    const REGIONS: [(u32, u32); 5] = [
        (0, 2 * U),
        (2 * U, U),
        (4 * U, 3 * U),
        (R, U),
        (0u32.wrapping_sub(2 * U), 2 * U),
    ];

    fn change() -> impl proptest::strategy::Strategy<Value = Change> {
        use proptest::prelude::*;
        let page =
            (0..12u32).prop_map(|i| [0, U, 2 * U, 4 * U, 6 * U, R][i as usize % 6] + (i / 6) * P);
        let bits = prop_oneof![
            Just(PageBits::Fast),
            Just(PageBits::SlowStore),
            Just(PageBits::SlowAccess)
        ];
        let kind = prop_oneof![Just(RegionKind::Ram), Just(RegionKind::Rom)];
        prop_oneof![
            (0..REGIONS.len(), kind).prop_map(|(r, k)| Change::Map(r, k)),
            (page.clone(), bits).prop_map(|(p, b)| Change::Bits(p, b)),
            (page, any::<bool>()).prop_map(|(p, on)| Change::Code(p, on)),
        ]
    }

    proptest::proptest! {
        /// The page table against its source, the regions (the oracle of the fast paths' host addresses, which no
        /// run-time check repeats; crates/sim-engine/README.md "Trust boundary"): after any sequence of region additions and
        /// machine-bit and code-flag changes, every page of a region has the host address the region gives, in
        /// both tables, and every other page has none.
        #[test]
        fn page_table_entries_follow_the_regions(changes in proptest::collection::vec(change(), 0..24)) {
            let mut m = GuestMemory::new();
            for c in changes {
                match c {
                    Change::Map(r, kind) => {
                        let (base, size) = REGIONS[r];
                        // Overlaps are refused; the table must not change then either.
                        let _ = m.add_region(base, size, kind);
                    }
                    Change::Bits(page, bits) => m.set_machine_bits(page, bits),
                    Change::Code(page, on) => m.set_code(page, on),
                }
            }
            let mapped: Vec<_> = m.regions().map(|(base, size, _)| (base, size)).collect();
            // Every page of the low regions, of the region at `R` and the page after it, and of the top region
            // and the page before it.
            let (ram, last, unit) = (R >> PAGE_BITS, u32::MAX >> PAGE_BITS, U >> PAGE_BITS);
            for page in (0..8 * unit).chain(ram..=ram + unit).chain(last - 2 * unit..=last) {
                let addr = page << PAGE_BITS;
                let inside = mapped.iter().any(|&(b, s)| addr >= b && addr - b < s);
                match m.host_address(addr) {
                    Some(h) => {
                        proptest::prop_assert!(inside, "{addr:#x} has host memory outside every region");
                        proptest::prop_assert!(m.check_host(addr, h, 1), "{addr:#x}: wrong host address");
                        proptest::prop_assert!(m.check_host(addr + (P - 1), h + LOW_BITS, 1));
                        // The store table holds the same base.
                        let base = |store| m.entry(addr, store) & !LOW_BITS;
                        proptest::prop_assert_eq!(base(true), base(false));
                    }
                    None => proptest::prop_assert!(!inside, "{addr:#x} lost its host memory"),
                }
            }
        }
    }
}

/// The product never runs Cranelift's IR verifier, also not in debug builds (crates/sim-engine/README.md "Trust boundary"):
/// the lowering tests verify every lowered function.
#[test]
fn the_ir_verifier_is_off() {
    assert!(!CodeModule::new().isa().flags().enable_verifier());
}

/// Generated code probes large frames inline (the Windows stack guard page commits one page at a time).
#[test]
fn modules_probe_the_stack_inline() {
    let code = CodeModule::new();
    let flags = code.isa().flags().to_string();
    assert!(flags.contains("enable_probestack = true"), "{flags}");
    assert!(
        flags.contains("probestack_strategy = \"inline\""),
        "{flags}"
    );
}

/// Generated code is compiled without Cranelift optimizations (execution.md "Concepts", decided
/// 2026-10-21).
#[test]
fn modules_compile_with_opt_level_none() {
    assert_eq!(
        CodeModule::new().isa().flags().opt_level(),
        cranelift_codegen::settings::OptLevel::None
    );
}

/// A function Cranelift cannot compile (a 128-bit division has no lowering): the compiler and the install that
/// compiles report the code generation error, nothing is installed.
#[test]
fn code_generation_errors_are_reported() {
    let mut rt = Runtime::new();
    let unsupported = |rt: &mut Runtime| {
        build(rt, |b, _| {
            let one = b.ins().iconst(types::I64, 1);
            let wide = b.ins().uextend(types::I128, one);
            b.ins().sdiv(wide, wide);
            one
        })
    };
    let f = unsupported(&mut rt);
    let e = rt.compiler().compile(f).err().unwrap();
    assert!(e.to_string().contains("Unsupported"), "{e}");
    let f = unsupported(&mut rt);
    let e = rt.install(f).unwrap_err();
    assert!(e.to_string().contains("Unsupported"), "{e}");
    // The compiler is reusable after an error.
    let ok = build(&mut rt, |b, _| b.ins().iconst(types::I64, 7));
    let (h, _) = rt.install(ok).unwrap();
    assert_eq!(rt.enter(h, &mut Recorder::default()), 7);
}

/// The hot instructions of a function are those outside cold blocks (the profiler's weight of an entry): cold stubs
/// add code bytes, not weight.
#[test]
fn only_the_instructions_outside_cold_blocks_are_hot() {
    let mut rt = Runtime::new();
    let mut compiler = rt.compiler();
    let plain = build(&mut rt, |b, _| b.ins().iconst(types::I64, 1));
    let weigh = |c: &mut Compiler, f: ir::Function| c.compile_with(|g, _| *g = f).1.unwrap();
    assert_eq!(weigh(&mut compiler, plain).hot_instructions(), 2);
    // A branch to a cold block of many instructions.
    let sig = rt.signature();
    let config = rt.isa().frontend_config();
    let mut func = ir::Function::with_name_signature(ir::UserFuncName::default(), sig);
    let mut fctx = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut func, &mut fctx);
    let (entry, warm, cold) = (b.create_block(), b.create_block(), b.create_block());
    b.set_cold_block(cold);
    b.append_block_params_for_function_params(entry);
    b.switch_to_block(entry);
    let arg = b.block_params(entry)[1];
    b.ins().brif(arg, cold, &[], warm, &[]);
    b.switch_to_block(warm);
    let one = b.ins().iconst(types::I64, 1);
    b.ins().return_(&[one]);
    b.switch_to_block(cold);
    let mut v = arg;
    for i in 0..64 {
        let c = b.ins().iconst(types::I64, 0x1234_5678 + i);
        v = b.ins().imul(v, c);
    }
    b.ins().return_(&[v]);
    b.seal_all_blocks();
    b.finalize(config);
    let code = weigh(&mut compiler, func);
    assert_eq!(code.hot_instructions(), 3, "brif, iconst, return");
    let (_, bytes) = rt.install_compiled(code).unwrap();
    assert!(bytes > 300, "the cold block is most of the code: {bytes}");
}

/// Every region has host memory: its bytes are those the guest sees, in insertion order.
#[test]
fn host_regions_hold_the_bytes_of_their_regions() {
    let mut m = GuestMemory::new();
    m.add_region(0x2000_0000, 0x2000, RegionKind::Ram).unwrap();
    m.add_region(0x0800_0000, 0x1000, RegionKind::Rom).unwrap();
    assert!(m.write(0x2000_1FFF, &[7]));
    let regions: Vec<_> = m
        .host_regions()
        .map(|r| (r.base(), r.size(), r.bytes()))
        .collect();
    assert_eq!(regions.len(), 2);
    assert_eq!(
        (regions[0].0, regions[0].1, regions[0].2.len()),
        (0x2000_0000, 0x2000, 0x2000)
    );
    assert_eq!(regions[0].2[0x1FFF], 7);
    assert_eq!((regions[1].0, regions[1].1), (0x0800_0000, 0x1000));
    assert!(regions[1].2.iter().all(|&b| b == 0));
    assert!(format!("{:?}", m.host_regions().next().unwrap()).contains("536870912"));
}

/// Filling the regions sets as many bytes of each as both have, in the region's own memory.
#[test]
fn filling_the_regions_sets_their_bytes() {
    let mut m = GuestMemory::new();
    m.add_region(0x2000_0000, 0x2000, RegionKind::Ram).unwrap();
    m.add_region(0x0800_0000, 0x1000, RegionKind::Rom).unwrap();
    m.fill_regions([vec![1, 2, 3], vec![9; 0x1001]]);
    let mut out = [0; 4];
    assert!(m.read(0x2000_0000, &mut out));
    assert_eq!(out, [1, 2, 3, 0]);
    assert!(m.read(0x0800_0FFE, &mut out[..2]));
    assert_eq!(out[..2], [9, 9]);
    assert!(
        m.host_regions()
            .nth(1)
            .unwrap()
            .bytes()
            .iter()
            .all(|&b| b == 9)
    );
}

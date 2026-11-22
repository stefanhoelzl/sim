//! Adapter choice (A-adapter-int-only): lowered blocks without float values call the int-only adapters, blocks
//! with one call the full ones, and each adapter keeps the value a function holds across a slow path whose
//! callee clobbers every register (`clobber_caller_saved`).
#![forbid(unsafe_code)]

use std::collections::BTreeSet;

use cranelift_codegen::ir::{Function, InstructionData};
use sim_ir::{AccessKind, Builder, HelperId, Op, RegId, Terminator, Ty};
use sim_types::Size;

use super::adapters::int_only;
use super::{LowerCx, Member, lower_region, lower_with};
use crate::plan::{PlanCx, plan};
use crate::runtime::{Runtime, SlowPath};
use crate::tests::{Plain, r0_layout};

/// The frame slots the adapter calls of `func` load their callee from, sorted.
fn adapter_slots(func: &Function) -> Vec<i32> {
    let mut slots = BTreeSet::new();
    for inst in func
        .layout
        .blocks()
        .flat_map(|b| func.layout.block_insts(b))
    {
        if !matches!(func.dfg.insts[inst], InstructionData::CallIndirect { .. }) {
            continue;
        }
        let callee = func.dfg.inst_args(inst)[0];
        if let Some(def) = func.dfg.value_def(callee).inst()
            && let InstructionData::Load { offset, .. } = func.dfg.insts[def]
        {
            slots.insert(i32::from(offset));
        }
    }
    slots.into_iter().collect()
}

const KINDS: [SlowPath; 3] = [SlowPath::Load, SlowPath::Store, SlowPath::Helper];

/// The sorted frame slots of the adapters of every slow path: `int_only` ones or the full ones.
fn slots_of_all(adapter: fn(SlowPath) -> i32) -> Vec<i32> {
    let mut slots = KINDS.map(adapter).to_vec();
    slots.sort_unstable();
    slots
}

/// A block that does one slow load, one slow store and one helper call (the address is a register, so each
/// access takes the page-table fast path or a slow-path call), lowered with the adapter choice of the block
/// (`int_only` `None`) or the given one (the IR reserves floats, so no block chooses the full adapters today).
fn slow_path_block(rt: &Runtime, int_only: Option<bool>) -> Function {
    let mut b = Builder::new(0x0800_0000);
    b.instr(0x0800_0000, 1);
    let addr = b.get_reg(Ty::I32, RegId(0));
    let v = b.load(Ty::I32, addr, Size::Word, (AccessKind::Data, false));
    b.store(addr, v, Size::Word, (AccessKind::Data, false));
    b.call(HelperId(0), &[addr]);
    let block = b.finish(Terminator::Indirect(v)).unwrap();
    let layout = r0_layout();
    let planned = plan(
        block,
        &PlanCx {
            layout: &layout,
            mem: rt.memory(),
            sticky: &BTreeSet::new(),
            env: &Plain(0),
            specialize: true,
            images: true,
        },
    )
    .unwrap();
    let cx = LowerCx {
        plan: &planned.plan,
        signature: rt.signature(),
        ptr: rt.isa().pointer_type(),
        frontend: rt.isa().frontend_config(),
        index: 0,
        chain: None,
        hooks: &crate::NoHooks,
    };
    match int_only {
        None => {
            lower_region(
                Member {
                    block: &planned.block,
                    cx: &cx,
                },
                &[],
                &[],
            )
            .0
            .func
        }
        Some(int_only) => lower_with(&planned.block, &cx, int_only).func,
    }
}

#[test]
fn lowered_blocks_without_float_values_call_the_int_only_adapters() {
    let rt = Runtime::new();
    let func = slow_path_block(&rt, None);
    assert_eq!(adapter_slots(&func), slots_of_all(SlowPath::int_adapter));
}

#[test]
fn blocks_not_int_only_call_the_full_adapters() {
    let rt = Runtime::new();
    let func = slow_path_block(&rt, Some(false));
    assert_eq!(adapter_slots(&func), slots_of_all(SlowPath::adapter));
}

/// Only a value of float type makes a block not int-only. The IR reserves floats (the builder rejects such an
/// op), so the ops are a test-only sequence; the value comes from a builder, which hands out the value of an
/// op it rejects.
#[test]
fn a_float_value_makes_a_block_not_int_only() {
    let mut b = Builder::new(0);
    b.instr(0, 1);
    let x = b.constant(Ty::I32, 0);
    let f = b.constant(Ty::F32, 0);
    let ints = [Op::Const(x, 0), Op::SetReg(RegId(0), x)];
    assert!(int_only(&ints));
    assert!(!int_only(&[ints[0].clone(), Op::Const(f, 0)]));
    assert!(b.finish(Terminator::Jump(0)).is_err());
}

#[cfg(all(target_arch = "x86_64", unix))]
mod execution {
    use cranelift_codegen::ir::{
        AbiParam, InstBuilder, MemFlagsData, Signature, UserFuncName, types,
    };
    use cranelift_codegen::isa::CallConv;
    use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext};

    use super::*;
    use crate::runtime::{
        Callbacks, Reply, Slow, Status, clobber_caller_saved, frame_offsets as fo,
    };

    /// Callbacks whose slow load clobbers every register a callee may.
    struct Clobbering([u8; 8]);

    impl Callbacks for Clobbering {
        fn registers(&mut self) -> &mut [u8] {
            &mut self.0
        }

        fn load(&mut self, _: Slow<'_>, _: u32, _: u64) -> Reply {
            clobber_caller_saved();
            Reply {
                value: 0,
                status: Status::Continue,
            }
        }

        fn store(&mut self, _: Slow<'_>, _: u32, _: u32, _: u64) -> Status {
            Status::Continue
        }

        fn helper(&mut self, _: Slow<'_>, _: &[u64], _: u64) -> Reply {
            Reply {
                value: 0,
                status: Status::Continue,
            }
        }
    }

    /// The value the function holds across the slow call and returns as its exit word: a float (kept in a
    /// vector register) or an integer (in a general-purpose one).
    #[derive(Clone, Copy)]
    enum Held {
        Float,
        Int,
    }

    #[derive(Clone, Copy)]
    enum Adapter {
        Full,
        IntOnly,
    }

    const INT: u64 = 0x0123_4567_89AB_CDEF;
    const FLOAT: f64 = 1.5;

    /// A function that holds a value across a slow load through `adapter` and returns it as its exit word: the
    /// code of a block of the kind `held`, with the adapter chosen by the test.
    fn holds_across_slow_load(rt: &Runtime, held: Held, adapter: Adapter) -> Function {
        let ptr = rt.isa().pointer_type();
        let mut func = Function::with_name_signature(UserFuncName::default(), rt.signature());
        let mut fctx = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut func, &mut fctx);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let frame = b.block_params(entry)[0];
        let trusted = MemFlagsData::trusted();
        let value = match held {
            Held::Float => b.ins().f64const(FLOAT),
            Held::Int => b.ins().load(types::I64, trusted, frame, fo::BUDGET),
        };

        let slot = match adapter {
            Adapter::Full => SlowPath::Load.adapter(),
            Adapter::IntOnly => SlowPath::Load.int_adapter(),
        };
        let callee = b.ins().load(ptr, trusted, frame, slot);
        let mut sig = Signature::new(CallConv::PreserveAll);
        sig.params
            .extend(SlowPath::Load.params(ptr).into_iter().map(AbiParam::new));
        let sig = b.import_signature(sig);
        let addr = b.ins().iconst(types::I32, 0x4000_0000);
        let info = b.ins().iconst(types::I64, 0);
        let block = b.ins().iconst(types::I32, 0);
        b.ins()
            .call_indirect(sig, callee, &[frame, addr, info, block]);

        let word = match held {
            Held::Float => b.ins().bitcast(types::I64, MemFlagsData::new(), value),
            Held::Int => value,
        };
        b.ins().return_(&[word]);
        b.seal_all_blocks();
        b.finalize(rt.isa().frontend_config());
        func
    }

    /// Runs the function with budget `INT` (what the integer variant returns) and returns its exit word.
    fn run(held: Held, adapter: Adapter) -> u64 {
        let mut rt = Runtime::new();
        let func = holds_across_slow_load(&rt, held, adapter);
        rt.set_budget(INT.cast_signed());
        let (h, _) = rt.install(func).unwrap();
        rt.enter(h, &mut Clobbering([0; 8]))
    }

    #[test]
    fn values_survive_a_slow_path_through_the_adapter_that_preserves_their_register() {
        assert_eq!(run(Held::Int, Adapter::IntOnly), INT);
        assert_eq!(run(Held::Int, Adapter::Full), INT);
        assert_eq!(run(Held::Float, Adapter::Full), FLOAT.to_bits());
    }

    /// Why blocks with float values must not call the int-only adapter, and that the test above can fail: such
    /// a value is lost.
    #[test]
    fn the_int_only_adapter_loses_a_float_value() {
        assert_ne!(run(Held::Float, Adapter::IntOnly), FLOAT.to_bits());
    }
}

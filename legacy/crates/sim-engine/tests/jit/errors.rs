//! Host-side errors: blocks the JIT cannot compile and layout errors.

use sim_engine::{Access, BusCx, EngineConfig, Env, Exit, JitError};
use sim_ir::Translation;
use sim_ir::{AccessKind, Block, BlockStart, Builder, HelperId, RegId, Size, Terminator, Ty};
use sim_types::{LayoutError, LayoutOf};

use crate::support::{ENTRY, MODES, OneBlock, TestEnv, TestState, in_mode, jit, layout};

/// Compiles and runs `block`.
fn compile(block: Block) -> Result<Exit<u32>, JitError> {
    let mut j = jit(EngineConfig::default());
    let mut env = TestEnv::new(OneBlock(block));
    j.step(ENTRY, &mut env).map(|r| r.exit)
}

fn block(f: impl FnOnce(&mut Builder)) -> Block {
    let mut b = Builder::new(ENTRY);
    b.instr(ENTRY, 1);
    f(&mut b);
    b.finish(Terminator::Jump(0)).unwrap()
}

/// A block of cost 0 would never use up a budget (a chained loop of it would never return).
#[test]
fn zero_cost_blocks_are_errors() {
    let mut b = Builder::new(ENTRY);
    b.instr(ENTRY, 0);
    let mut j = jit(EngineConfig::default());
    let mut env = TestEnv::new(OneBlock(b.finish(Terminator::Jump(0)).unwrap()));
    let e = j.run(ENTRY, &mut env, 100).unwrap_err();
    assert!(matches!(e, JitError::ZeroCost { pc: ENTRY }), "{e}");
    assert_eq!(e.to_string(), "block at 0x00000100 costs no cycles");
}

/// An exit word carries the cost of the instruction it stops at in one byte: a dearer instruction is an error.
#[test]
fn instructions_costing_more_than_an_exit_word_carries_are_errors() {
    let mut b = Builder::new(ENTRY);
    b.instr(ENTRY, 256);
    let mut j = jit(EngineConfig::default());
    let mut env = TestEnv::new(OneBlock(b.finish(Terminator::Jump(0)).unwrap()));
    let e = j.run(ENTRY, &mut env, 100).unwrap_err();
    assert!(
        matches!(
            e,
            JitError::InstrCost {
                pc: ENTRY,
                cycles: 256
            }
        ),
        "{e}"
    );
    assert_eq!(e.to_string(), "instruction at 0x00000100 costs 256 cycles");
}

/// A block writing r0 from a value with index `last` (all lower indices are dead constants).
fn wide(last: u32) -> Block {
    let mut b = Builder::new(ENTRY);
    b.instr(ENTRY, 1);
    let mut v = b.constant(Ty::I32, 0);
    while v.index() < last {
        v = b.constant(Ty::I32, u64::from(v.index()));
    }
    b.set_reg(RegId(0), v);
    b.finish(Terminator::Jump(0)).unwrap()
}

/// Value indices must fit the interpreter's 16-bit value slots (one is its sink), in every mode: validated
/// when the block's IR is built.
#[test]
fn value_indices_must_fit() {
    for mode in MODES {
        let mut j = jit(in_mode(mode));
        let mut env = TestEnv::new(OneBlock(wide(u32::from(u16::MAX))));
        let e = j.step(ENTRY, &mut env).unwrap_err();
        assert!(matches!(e, JitError::TooManyValues { pc: ENTRY }), "{e}");
        assert_eq!(
            e.to_string(),
            "block at 0x00000100 has value indices of 65535 or more"
        );
        let mut env = TestEnv::new(OneBlock(wide(u32::from(u16::MAX) - 1)));
        assert_eq!(j.step(ENTRY, &mut env).unwrap().exit, Exit::Stepped);
        assert_eq!(env.reg(0), u64::from(u16::MAX) - 2);
    }
}

#[test]
fn registers_and_helper_arguments_must_fit() {
    // The read is used, so the dead-value pass keeps it.
    let e = compile(block(|b| {
        let v = b.get_reg(Ty::I32, RegId(99));
        b.set_reg(RegId(0), v);
    }))
    .unwrap_err();
    assert!(matches!(e, JitError::UnknownRegister(RegId(99))));
    assert!(e.to_string().contains("not in the state layout"));

    let e = compile(block(|b| {
        let v = b.constant(Ty::I64, 1);
        b.set_reg(RegId(0), v);
    }))
    .unwrap_err();
    assert!(matches!(e, JitError::NarrowSlot(RegId(0))));
    assert!(e.to_string().contains("wider than its slot"));

    let e = compile(block(|b| {
        let v = b.constant(Ty::I8, 1);
        b.call(HelperId(0), &[v; 256]);
    }))
    .unwrap_err();
    assert!(matches!(e, JitError::TooManyHelperArgs));
    assert!(e.to_string().contains("255"));
}

/// Where [`Mismatched`] blocks are: a load, a store and a helper call; every other PC fetch-faults.
const LOAD_PC: u32 = 0x10;
const STORE_PC: u32 = 0x20;
const HELPER_PC: u32 = 0x30;
/// An unmapped address.
const NOWHERE: u32 = 0xF000_0000;

/// An environment with its own register type and a bus on which everything faults.
struct Mismatched<S>(S);

impl<S: bytemuck::Pod> Env for Mismatched<S> {
    type Fault = u32;
    type State = S;
    type Config = ();
    type Entry = ();

    fn registers(&mut self) -> &mut S {
        &mut self.0
    }

    fn config(&self) {}

    fn entry(&self) {}

    fn translate(
        &mut self,
        _: &mut BusCx<'_>,
        start: BlockStart<()>,
        (): (),
        _: u32,
    ) -> Result<Translation, u32> {
        let pc = start.pc;
        let mut b = Builder::new(pc);
        b.instr(pc, 1);
        let a = b.constant(Ty::I32, u64::from(NOWHERE));
        match pc {
            LOAD_PC => {
                b.load(Ty::I32, a, Size::Word, (AccessKind::Data, false));
            }
            STORE_PC => b.store(a, a, Size::Word, (AccessKind::Data, false)),
            HELPER_PC => b.call(HelperId(7), &[a]),
            _ => return Err(pc),
        }
        let block = b.finish(Terminator::Jump(0)).unwrap();
        Ok(Translation {
            block,
            len: 2,
            leaves_default: true,
        })
    }

    fn read(&mut self, a: Access, _: &mut BusCx<'_>) -> Result<u32, u32> {
        Err(a.addr.get())
    }

    fn write(&mut self, a: Access, _: u32, _: &mut BusCx<'_>) -> Result<(), u32> {
        Err(a.addr.get() + 1)
    }

    fn helper(&mut self, id: HelperId, _: &[u64], _: &mut BusCx<'_>) -> Result<u64, u32> {
        Err(u32::from(id.0))
    }
}

/// The error of taking the test layout as a layout of register type `S` (what an engine for `S` is made with), if any.
fn layout_error<S>() -> Option<LayoutError> {
    LayoutOf::<S>::fit(layout()).err()
}

/// The register type holds the layout by its type: one smaller than the layout gives no layout to make an engine with.
#[test]
fn states_must_cover_the_layout() {
    let e = layout_error::<[u64; 1]>().unwrap();
    assert!(matches!(e, LayoutError::StateType));
    assert_eq!(
        e.to_string(),
        "state type smaller or less aligned than the layout"
    );
    assert!(layout_error::<[u64; 15]>().is_some());
    assert!(layout_error::<TestState>().is_none());
}

/// A register type of the layout's size but less aligned than its widest slot gives no layout either.
#[test]
fn states_must_be_aligned_for_the_layout() {
    assert!(matches!(
        layout_error::<[u32; 32]>(),
        Some(LayoutError::StateType)
    ));
}

#[test]
fn mismatched_env_faults() {
    let mut env = Mismatched(TestState::default());
    let mut j = jit(EngineConfig::default());
    for (pc, fault) in [
        (ENTRY, ENTRY),
        (LOAD_PC, NOWHERE),
        (STORE_PC, NOWHERE + 1),
        (HELPER_PC, 7),
    ] {
        let r = j.run(pc, &mut env, 10).unwrap();
        assert_eq!((r.exit, r.pc), (Exit::Fault(fault), pc));
    }
}

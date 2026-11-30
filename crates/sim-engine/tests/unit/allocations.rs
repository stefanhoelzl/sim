//! Runtime hygiene (coding-guidelines.md, "Runtime hygiene"; specs/planned/vectors-and-speed/compile-buffers.md): once
//! the translator is warm, neither compiling a block nor the rest of a run allocates: the slow-path calls and the
//! address space's lookup behind them, a run that ends in a fault, and one that raises. Each is measured with
//! `allocation_counter` as `the_steady_state_allocates_nothing` measures the chained run.

use core::num::NonZeroUsize;

use sim::memory::{Access, AccessKind, AddressSpaceBuilder, Align, Fault, FaultKind, Width};
use sim::time::CycleAt;
use sim::{Core, RunEnd};
use sim_engine::__private::{blocks, stats};
use sim_engine::Translator;
use sim_isa_armv8m::__private::with_block_cap;
use sim_isa_armv8m::{Armv8m, Exception};

use crate::{B_SELF, CODE, CODE_SIZE, Field, RAM, RAM_SIZE, core, isa, run};

/// A small read-write region beside the RAM: not the largest one, so its accesses take the slow path.
const EXTRA: u32 = 0x3000_0000;

/// The core of `program` with a third region at [`EXTRA`], whose first word is 0x100.
fn with_extra(program: &[u16], regs: &[(Field, u32)]) -> Core<Armv8m> {
    let mut core = core(program, regs);
    let mut bytes: Vec<u8> = program.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CODE_SIZE as usize, 0);
    let mut extra = vec![0; 0x100];
    extra[..4].copy_from_slice(&0x100_u32.to_le_bytes());
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(CODE, Access::ReadOnly, bytes)
        .and_then(|b| b.region(RAM, Access::ReadWrite, vec![0; RAM_SIZE as usize]))
        .and_then(|b| b.region(EXTRA, Access::ReadWrite, extra))
        .unwrap();
    core.address_space = builder.build();
    core
}

/// The blocks the compile test measures, after a warm-up block, each ended by a branch to the next:
/// - the warm-up: `MOVS r6, #1` (T1, §C2.4.119); `B` to the next (T2, §C2.4.19);
/// - slow calls and cold paths: `LDR r1, [r2]` (T1, §C2.4.78) from the flash, its cold path; `STR r1, [r3]` (T1,
///   §C2.4.224) into the RAM; `LDR r4, [r5]` and `STR r4, [r5, #4]` in [`EXTRA`], the slow path; `B`;
/// - a conditional block: `CMP r6, #1` (T1, §C2.4.40); `ITE EQ` (§C2.4.66); `MOVEQ r7, #1`; `MOVNE r7, #2`; `BEQ` to
///   the next (T1, §C2.4.19);
/// - a block of the cap of the longest emitter, 48 `STMDB r0, {r0-r12, lr}` (T1, §C2.4.223);
/// - `B .`.
fn compiled_program() -> Vec<u16> {
    let mut program = vec![
        0x2601, 0xE7FF, 0x6811, 0x6019, 0x682C, 0x606C, 0xE7FF, 0x2E01, 0xBF0C, 0x2701, 0x2702,
        0xD0FF,
    ];
    program.extend([0xE900, 0x5FFF].repeat(48));
    program.push(B_SELF);
    program
}

#[test]
fn compiling_allocates_nothing_once_the_translator_is_warm() {
    let program = compiled_program();
    let regs = [
        (access!(r[0]), RAM + 0x100),
        (access!(r[2]), CODE),
        (access!(r[3]), RAM + 0x200),
        (access!(r[5]), EXTRA),
    ];
    let mut core = with_extra(&program, &regs);
    let mut translator = Translator::new().unwrap();
    // The warm-up block alone: MOVS, a cycle, then B, in which the deadline falls; the run stops at its exit.
    assert_eq!(run(&mut translator, &mut core, 2), RunEnd::BudgetSpent);
    assert_eq!((core.state.pc, stats(&translator).blocks), (CODE + 4, 1));
    core.budget.set_deadline(CycleAt::new(100_000));
    let mut end = None;
    let info = allocation_counter::measure(|| end = Some(translator.run(&mut core)));
    assert_eq!(end, Some(RunEnd::BudgetSpent));
    // The four blocks and `B .` compiled, each run.
    assert_eq!(stats(&translator).blocks, 5);
    let ran = (
        core.state.pc,
        core.state.r[1],
        core.state.r[4],
        core.state.r[7],
    );
    assert_eq!(ran, (CODE + 216, 0xE7FF_2601, 0x100, 1));
    let stored = core.address_space.read(EXTRA + 4, Width::W32, Align::Any);
    assert_eq!(stored, Ok(0x100));
    assert_eq!(info.count_total, 0);
}

#[test]
fn a_slow_path_load_and_store_allocate_nothing() {
    // LDR r4, [r5]; STR r4, [r5, #4] in EXTRA; B back to the LDR (T2, -8).
    let mut core = with_extra(&[0x682C, 0x606C, 0xE7FC], &[(access!(r[5]), EXTRA)]);
    let mut translator = Translator::new().unwrap();
    assert_eq!(run(&mut translator, &mut core, 10_000), RunEnd::BudgetSpent);
    core.budget.set_deadline(CycleAt::new(1_000_000));
    let mut end = None;
    let info = allocation_counter::measure(|| end = Some(translator.run(&mut core)));
    assert_eq!(end, Some(RunEnd::BudgetSpent));
    assert_eq!(core.state.r[4], 0x100);
    assert_eq!(info.count_total, 0);
}

/// Runs `core` from `CODE` again, `times` times, each to `end`; the allocations counted.
fn rerun(translator: &mut Translator<Armv8m>, core: &mut Core<Armv8m>, end: RunEnd) -> u64 {
    let mut ends = Vec::with_capacity(100);
    let info = allocation_counter::measure(|| {
        for _ in 0..100 {
            core.state.pc = CODE;
            core.state.exception = 0;
            ends.push(translator.run(core));
        }
    });
    assert!(ends.iter().all(|&e| e == end), "{ends:?}");
    info.count_total
}

#[test]
fn a_run_that_faults_and_one_that_raises_allocate_nothing() {
    // LDR r1, [r2] (T1, §C2.4.78) at an unmapped address.
    let mut translator = Translator::new().unwrap();
    let mut core = core(&[0x6811], &[(access!(r[2]), 0x4000_0000)]);
    let fault = RunEnd::Fault {
        pc: CODE,
        fault: Fault {
            kind: FaultKind::Unmapped,
            addr: 0x4000_0000,
            access: AccessKind::Read,
        },
    };
    assert_eq!(run(&mut translator, &mut core, 1_000_000), fault);
    assert_eq!(rerun(&mut translator, &mut core, fault), 0);
    // MOVS r0, #1; 0xB650, which no description describes: UNDEFINSTR.
    let mut translator = Translator::new().unwrap();
    let mut core = self::core(&[0x2001, 0xB650], &[]);
    assert_eq!(run(&mut translator, &mut core, 1_000_000), RunEnd::Sync);
    assert_eq!(core.state.exception, u32::from(Exception::UndefInstr));
    assert_eq!(rerun(&mut translator, &mut core, RunEnd::Sync), 0);
}

/// The cache reserves room for an arena of blocks of 64 bytes: the smallest blocks take at least that, aligned to 16
/// as the arena places them: the INVSTATE of
/// a block entered with EPSR.T 0, an undefined first instruction (0xB650), and `B .`.
#[test]
fn the_smallest_blocks_take_at_least_64_bytes() {
    for (code, t) in [(&[0x2001][..], 0), (&[0xB650][..], 1), (&[B_SELF][..], 1)] {
        let mut translator = Translator::new().unwrap();
        let mut core = core(code, &[(access!(t), t)]);
        run(&mut translator, &mut core, 1);
        let map = blocks(&translator);
        assert_eq!(map.len(), 1);
        let taken = map[0].code.len().next_multiple_of(16);
        assert!(taken >= 64, "{code:04x?}: {taken}");
    }
}

/// A block cap above 48 is refused, a block's lists being fixed arrays of that bound; 48 is taken.
#[test]
fn a_block_cap_above_48_is_refused() {
    let takes = |cap| with_block_cap(isa(1), NonZeroUsize::new(cap).unwrap()).is_some();
    assert_eq!((takes(48), takes(49)), (true, false));
}

//! The edges of a run: fetch faults where a run starts, after a direct and an indirect exit, and inside a block; the
//! slow path of an access outside the RAM and the flash, and its faults; and the UNPREDICTABLE instructions of an IT
//! block. Every expected value is worked out by hand from the program and the test's cost of each class.

use sim::memory::{Access, AccessKind, AddressSpaceBuilder, Fault, FaultKind};
use sim::time::CycleAt;
use sim::{Core, RunEnd};
use sim_engine::__private::{stats, with_arena};
use sim_engine::Translator;
use sim_isa_armv8m::{Armv8m, Exception};

use crate::{B_SELF, CODE, CODE_SIZE, Field, RAM, RAM_SIZE, core, run};

/// A region beside the code and the RAM, whose accesses take the slow path.
const EXTRA: u32 = 0x3000_0000;

fn fetch(addr: u32) -> Fault {
    Fault {
        kind: FaultKind::Unmapped,
        addr,
        access: AccessKind::Fetch,
    }
}

#[test]
fn an_arena_below_256_kib_or_of_2_gib_or_more_is_an_error() {
    for bytes in [(256 << 10) - 1, 1 << 31, usize::MAX] {
        let error = with_arena::<Armv8m>(bytes).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{bytes}");
    }
    assert!(with_arena::<Armv8m>(256 << 10).is_ok());
    assert!(with_arena::<Armv8m>((1 << 31) - 1).is_ok());
}

#[test]
fn a_run_without_budget_runs_nothing() {
    let mut translator = Translator::new().unwrap();
    let mut core = core(&[0x2001], &[]);
    assert_eq!(run(&mut translator, &mut core, 0), RunEnd::BudgetSpent);
    assert_eq!((core.state.pc, core.state.r[0]), (CODE, 0));
    assert_eq!(stats(&translator).entries, 0);
}

#[test]
fn a_32_bit_instruction_whose_second_halfword_is_unmapped_faults_its_fetch() {
    // The first halfword of MOV.W (T2, §C2.4.119) in the code region's last halfword.
    let mut program = vec![0; (CODE_SIZE / 2) as usize];
    *program.last_mut().unwrap() = 0xF04F;
    let mut translator = Translator::new().unwrap();
    let mut core = core(&program, &[]);
    let at = CODE + CODE_SIZE - 2;
    core.state.pc = at;
    let end = run(&mut translator, &mut core, 1000);
    let fault = fetch(CODE + CODE_SIZE);
    assert_eq!(end, RunEnd::Fault { pc: at, fault });
}

#[test]
fn a_run_that_starts_at_an_unmapped_pc_faults_its_fetch() {
    let mut translator = Translator::new().unwrap();
    let mut core = core(&[0x2001], &[]);
    core.state.pc = 0x4000_0000;
    let fault = fetch(0x4000_0000);
    let end = run(&mut translator, &mut core, 1000);
    assert_eq!(
        end,
        RunEnd::Fault {
            pc: 0x4000_0000,
            fault
        }
    );
    assert_eq!(core.budget.now(), CycleAt::ZERO);
}

#[test]
fn a_direct_branch_to_an_unmapped_address_faults_there() {
    // B.W to 64 KiB past the code's start (T4, §C2.4.19: imm32 0xFFFC): past the code region.
    let mut translator = Translator::new().unwrap();
    let mut core = core(&[0xF00F, 0xBFFE], &[]);
    let target = CODE + CODE_SIZE;
    let end = run(&mut translator, &mut core, 1000);
    assert_eq!(
        end,
        RunEnd::Fault {
            pc: target,
            fault: fetch(target)
        }
    );
    // B 20 and its refill 100.
    assert_eq!(
        (core.state.pc, core.budget.now()),
        (target, CycleAt::new(120))
    );
}

#[test]
fn an_indirect_branch_to_an_unmapped_address_faults_there() {
    let mut translator = Translator::new().unwrap();
    let mut core = core(&[0x4700], &[(access!(r[0]), 0x4000_0001)]);
    let end = run(&mut translator, &mut core, 1000);
    assert_eq!(
        end,
        RunEnd::Fault {
            pc: 0x4000_0000,
            fault: fetch(0x4000_0000)
        }
    );
    assert_eq!(core.budget.now(), CycleAt::new(120));
}

#[test]
fn a_block_ends_before_an_instruction_whose_fetch_faults() {
    // MOVS r0, #1 in the code region's last halfword.
    let mut program = vec![0; (CODE_SIZE / 2) as usize];
    *program.last_mut().unwrap() = 0x2001;
    let mut translator = Translator::new().unwrap();
    let mut core = core(&program, &[]);
    core.state.pc = CODE + CODE_SIZE - 2;
    assert_eq!(run(&mut translator, &mut core, 1), RunEnd::BudgetSpent);
    assert_eq!((core.state.pc, core.state.r[0]), (CODE + CODE_SIZE, 1));
    let end = run(&mut translator, &mut core, 2);
    let at = CODE + CODE_SIZE;
    assert_eq!(
        end,
        RunEnd::Fault {
            pc: at,
            fault: fetch(at)
        }
    );
}

/// The core of `program` with a third region, read-write, at [`EXTRA`].
fn with_extra(program: &[u16], regs: &[(Field, u32)]) -> Core<Armv8m> {
    let mut core = core(program, regs);
    let mut bytes: Vec<u8> = program.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CODE_SIZE as usize, 0);
    let extra = (0..64_u32)
        .flat_map(|i| (0x100 + i).to_le_bytes())
        .collect();
    let mut builder = AddressSpaceBuilder::new();
    builder
        .region(CODE, Access::ReadOnly, bytes)
        .and_then(|b| b.region(RAM, Access::ReadWrite, vec![0; RAM_SIZE as usize]))
        .and_then(|b| b.region(EXTRA, Access::ReadWrite, extra))
        .unwrap();
    core.address_space = builder.build();
    core
}

#[test]
fn an_access_outside_the_ram_and_the_flash_takes_the_slow_path() {
    // LDR r1, [r2]; STR r1, [r3]; LDR r6, [r5] (T1, §C2.4.78, §C2.4.224) from the flash; STR r1, [r4] into it.
    let program = [0x6811, 0x6019, 0x682E, 0x6021];
    let regs = [
        (access!(r[2]), EXTRA),
        (access!(r[3]), EXTRA + 4),
        (access!(r[4]), CODE),
        (access!(r[5]), CODE),
    ];
    let mut translator = Translator::new().unwrap();
    let mut core = with_extra(&program, &regs);
    let fault = Fault {
        kind: FaultKind::ReadOnly,
        addr: CODE,
        access: AccessKind::Write,
    };
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        RunEnd::Fault {
            pc: CODE + 6,
            fault
        }
    );
    assert_eq!((core.state.r[1], core.state.r[6]), (0x100, 0x6019_6811));
    let written =
        core.address_space
            .read(EXTRA + 4, sim::memory::Width::W32, sim::memory::Align::Any);
    assert_eq!(written, Ok(0x100));
    // LDR 3, STR 4, LDR 3.
    assert_eq!(core.budget.now(), CycleAt::new(10));
}

#[test]
fn an_unaligned_word_of_a_load_multiple_faults() {
    // LDM r0!, {r1} (T1, §C2.4.76) at a halfword address: MemA[] faults.
    let mut translator = Translator::new().unwrap();
    let mut core = core(&[0xC802], &[(access!(r[0]), RAM + 2)]);
    let fault = Fault {
        kind: FaultKind::Unaligned,
        addr: RAM + 2,
        access: AccessKind::Read,
    };
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        RunEnd::Fault { pc: CODE, fault }
    );
    assert_eq!(core.state.r[0], RAM + 2);
}

/// The instructions UNPREDICTABLE in an IT block but as its last one, and IT and a conditional branch in one at all:
/// B, BL, BX, IT, B<c>, ADD and MOV to the pc, LDR of the pc, and POP of the pc (DDI0553 rB.z §C2.4).
const MISPLACED: [&[u16]; 10] = [
    &[0xE7FE],         // B .
    &[0xF000, 0xF801], // BL
    &[0x4770],         // BX LR
    &[0xBF08],         // IT EQ
    &[0xD0FE],         // BEQ . (T1)
    &[0x4487],         // ADD pc, r0
    &[0x4687],         // MOV pc, r0
    &[0xF8DD, 0xF000], // LDR pc, [sp]
    &[0xBD00],         // POP {pc}
    &[0xE8BB, 0x8800], // LDM r11!, {r11, pc}: its base in the list too
];

#[test]
fn an_instruction_misplaced_in_an_it_block_raises_undefined_whatever_its_condition_on_the_m33() {
    for misplaced in MISPLACED {
        for z in [0, 1] {
            // ITT EQ (§C2.4.66: mask 0100), the misplaced instruction, MOVS r0, #1: UNDEFINSTR at it whether its
            // condition passes or fails [100230 r1p0-08 §C.7 p.123-124], the state before it, ITSTATE IT's; IT 30,
            // the raise 40.
            let program = [&[0xBF04], misplaced, &[0x2001, B_SELF]].concat();
            let mut translator = Translator::new().unwrap();
            let mut core = core(&program, &[(access!(z), z)]);
            let end = run(&mut translator, &mut core, 1000);
            assert_eq!(end, RunEnd::Sync, "{misplaced:04x?} Z {z}");
            let raised = (core.state.exception, core.budget.now());
            let undefined = u32::from(Exception::UndefInstr);
            assert_eq!(raised, (undefined, CycleAt::new(70)), "{misplaced:04x?}");
            assert_eq!(
                (core.state.pc, core.state.itstate),
                (CODE + 2, 0x04),
                "{misplaced:04x?} Z {z}"
            );
        }
    }
}

#[test]
fn an_unshifted_mov_in_an_it_block_moves_where_its_condition_passes_on_the_m33() {
    // IT EQ; MOVS r0, r1 (T2, §C2.4.120 p.743: UNPREDICTABLE in an IT block, which may execute as MOV Rd, Rm); B .:
    // with Z set the MOV executes, as the board does [NUCLEO-U575ZI-Q, `DBGMCU_IDCODE` `0x2001_6482`,
    // tests/vectors/results/mov-register.txt, T2 it-unshifted-mov-run-1: r1 = r0], and the run reaches B .; with Z
    // clear, the MOV, in which the deadline falls (IT 30), is skipped.
    let program = [0xBF08, 0x0008, B_SELF];
    let mut translator = Translator::new().unwrap();
    let mut core = core(&program, &[(access!(z), 1), (access!(r[1]), 5)]);
    assert_eq!(run(&mut translator, &mut core, 1000), RunEnd::BudgetSpent);
    assert_eq!(core.state.exception, u32::from(Exception::None));
    assert_eq!((core.state.pc, core.state.r[0]), (CODE + 4, 5));
    let mut translator = Translator::new().unwrap();
    let mut core = self::core(&program, &[(access!(z), 0), (access!(r[1]), 5)]);
    assert_eq!(run(&mut translator, &mut core, 31), RunEnd::BudgetSpent);
    assert_eq!((core.state.pc, core.state.r[0]), (CODE + 4, 0));
}

/// The accesses of a load multiple inside its stage reach the context past the stage: the flash's cold path and the
/// slow path. A slow-path fault inside the stage drops it, so that the same translator runs on.
#[test]
fn the_accesses_inside_a_stage_reach_the_context_and_a_fault_there_drops_it() {
    // LDM r0!, {r1, r2} from the flash; LDM r3!, {r4, r5} from EXTRA (T1, §C2.4.76); B .
    let program = [0xC806, 0xCB30, B_SELF];
    let regs = [(access!(r[0]), CODE), (access!(r[3]), EXTRA)];
    let mut translator = Translator::new().unwrap();
    let mut core = with_extra(&program, &regs);
    assert_eq!(run(&mut translator, &mut core, 1000), RunEnd::BudgetSpent);
    let loaded = [0, 1, 2, 3, 4, 5].map(|r| core.state.r[r]);
    let words = [
        CODE + 8,
        0xCB30_C806,
        u32::from(B_SELF),
        EXTRA + 8,
        0x100,
        0x101,
    ];
    assert_eq!(loaded, words);
    // LDM of two words 7 (5 + 2), twice, then B . of 120 (a branch 20, its refill 100) up to the first block end at or
    // after 1000: 14 + 9 * 120.
    assert_eq!(core.budget.now(), CycleAt::new(14 + 9 * 120));
    // The second word past EXTRA's end: the slow path faults inside the stage.
    core.state.pc = CODE;
    core.state.r[0] = CODE;
    core.state.r[3] = EXTRA + 252;
    let fault = Fault {
        kind: FaultKind::Unmapped,
        addr: EXTRA + 256,
        access: AccessKind::Read,
    };
    assert_eq!(
        run(&mut translator, &mut core, 2000),
        RunEnd::Fault {
            pc: CODE + 2,
            fault
        }
    );
    assert_eq!((core.state.r[3], core.state.r[4]), (EXTRA + 252, 0x100));
    // The same blocks run on: the fault left the stack as the entry found it.
    core.state.pc = CODE;
    core.state.r[0] = CODE;
    core.state.r[3] = EXTRA + 248;
    assert_eq!(run(&mut translator, &mut core, 3000), RunEnd::BudgetSpent);
    assert_eq!((core.state.r[4], core.state.r[5]), (0x13E, 0x13F));
}

/// A stop at the boundary after a load multiple runs the stop routine at the context's base, and a resume there enters
/// through the resume stub at the base.
#[test]
fn a_stop_and_a_resume_after_a_stage_run_at_the_context_s_base() {
    // LDM r0!, {r1, r2} from the flash (7); ADDS r6, #1 (1); B .
    let program = [0xC806, 0x3601, B_SELF];
    let mut translator = Translator::new().unwrap();
    let mut core = with_extra(&program, &[(access!(r[0]), CODE)]);
    assert_eq!(run(&mut translator, &mut core, 7), RunEnd::BudgetSpent);
    assert_eq!(
        (core.state.pc, core.budget.now()),
        (CODE + 2, CycleAt::new(7))
    );
    assert_eq!((core.state.r[1], core.state.r[6]), (0x3601_C806, 0));
    assert_eq!(run(&mut translator, &mut core, 8), RunEnd::BudgetSpent);
    assert_eq!(
        (core.state.pc, core.budget.now()),
        (CODE + 4, CycleAt::new(8))
    );
    assert_eq!((core.state.r[0], core.state.r[6]), (CODE + 8, 1));
    assert_eq!(run(&mut translator, &mut core, 1000), RunEnd::BudgetSpent);
    assert_eq!(core.state.pc, CODE + 4);
}

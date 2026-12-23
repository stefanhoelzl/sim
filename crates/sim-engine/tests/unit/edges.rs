//! The edges of a run: fetch faults where a run starts, after a direct and an indirect exit, and inside a block; an
//! access outside the RAM and the flash, and its faults; and the UNPREDICTABLE instructions of an IT
//! block. Every expected value is worked out by hand from the program and the test's cost of each class.

use crate::{TAKEN, Timed};
use sim::CoreState;
use sim::time::CycleAt;
use sim::{AccessKind, Fault, FaultKind};
use sim_arch_armv8m::{Armv8m, Exception};
use sim_engine::__private::{stats, with_arena};
use sim_engine::Translator;

use crate::{B_SELF, CODE, CODE_SIZE, Field, Memories, RAM, RAM_SIZE, chip, run, timed, word};

/// A region beside the code and the RAM.
const EXTRA: u32 = 0x3000_0000;

fn fetch(addr: u32) -> Fault {
    Fault {
        kind: FaultKind::Bus,
        addr,
        access: AccessKind::Fetch,
    }
}

#[test]
fn an_arena_below_512_kib_or_of_2_gib_or_more_is_an_error() {
    for bytes in [(512 << 10) - 1, 1 << 31, usize::MAX] {
        let error = with_arena::<Armv8m, Memories>(bytes).expect_err("the arena size is refused");
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput, "{bytes}");
    }
    assert!(with_arena::<Armv8m, Memories>(512 << 10).is_ok());
    assert!(with_arena::<Armv8m, Memories>((1 << 31) - 1).is_ok());
}

#[test]
fn a_run_without_budget_runs_nothing() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&[0x2001], &[]);
    assert_eq!(run(&mut translator, &mut core, 0), CoreState::Running);
    assert_eq!((core.state().pc, core.state().r[0]), (CODE, 0));
    assert_eq!(stats(&translator).entries, 0);
}

#[test]
fn a_32_bit_instruction_whose_second_halfword_is_unmapped_faults_its_fetch() {
    // The first halfword of MOV.W (T2, §C2.4.119) in the code region's last halfword.
    let mut program = vec![0; (CODE_SIZE / 2) as usize];
    *program
        .last_mut()
        .expect("the code region has a last halfword") = 0xF04F;
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&program, &[]);
    let at = CODE + CODE_SIZE - 2;
    core.jump(at);
    let end = run(&mut translator, &mut core, 1000);
    let fault = fetch(CODE + CODE_SIZE);
    assert_eq!(end, core.faulted(at, fault));
}

#[test]
fn a_run_that_starts_at_an_unmapped_pc_faults_its_fetch() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&[0x2001], &[]);
    core.jump(0x1000_0000);
    let fault = fetch(0x1000_0000);
    let end = run(&mut translator, &mut core, 1000);
    assert_eq!(end, core.faulted(0x1000_0000, fault));
    assert_eq!(core.now(), CycleAt::new(TAKEN));
}

#[test]
fn a_direct_branch_to_an_unmapped_address_faults_there() {
    // B.W to 64 KiB past the code's start (T4, §C2.4.19: imm32 0xFFFC): past the code region.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&[0xF00F, 0xBFFE], &[]);
    let target = CODE + CODE_SIZE;
    let end = run(&mut translator, &mut core, 1000);
    assert_eq!(end, core.faulted(target, fetch(target)));
    // B 20 and its refill 100, then the entry and the handler's BKPT.
    assert_eq!(core.now(), CycleAt::new(120 + TAKEN));
}

#[test]
fn an_indirect_branch_to_an_unmapped_address_faults_there() {
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&[0x4700], &[(access!(r[0]), 0x1000_0001)]);
    let end = run(&mut translator, &mut core, 1000);
    assert_eq!(end, core.faulted(0x1000_0000, fetch(0x1000_0000)));
    assert_eq!(core.now(), CycleAt::new(120 + TAKEN));
}

#[test]
fn a_block_ends_before_an_instruction_whose_fetch_faults() {
    // MOVS r0, #1 in the code region's last halfword.
    let mut program = vec![0; (CODE_SIZE / 2) as usize];
    *program
        .last_mut()
        .expect("the code region has a last halfword") = 0x2001;
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&program, &[]);
    core.jump(CODE + CODE_SIZE - 2);
    assert_eq!(run(&mut translator, &mut core, 1), CoreState::Running);
    assert_eq!((core.state().pc, core.state().r[0]), (CODE + CODE_SIZE, 1));
    // The fetch's fault is taken in the next run, which ends at the first boundary at or after its deadline: the
    // handler's, after the entry, 50 [DDI0553 rB.z §E2.1.122 p.1973-1974]; its return address the fetched one, IBUSERR.
    let end = run(&mut translator, &mut core, 2);
    let at = CODE + CODE_SIZE;
    let hard_fault = crate::handler(crate::VECTORS, crate::HARD_FAULT);
    assert_eq!((end, core.state().pc), (CoreState::Running, hard_fault));
    assert_eq!((core.frame()[6], core.state().cfsr), (at, 1 << 8));
    assert_eq!(core.now(), CycleAt::new(1 + 50));
}

/// The core of `program` with a third region, read-write, at [`EXTRA`].
fn with_extra(program: &[u16], regs: &[(Field, u32)]) -> Timed<Memories> {
    let mut core = timed(program, regs);
    let mut bytes: Vec<u8> = program.iter().flat_map(|h| h.to_le_bytes()).collect();
    bytes.resize(CODE_SIZE as usize, 0);
    let extra = (0..64_u32)
        .flat_map(|i| (0x100 + i).to_le_bytes())
        .collect();
    *core.bus_mut() = chip(bytes, vec![0; RAM_SIZE as usize], extra);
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
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = with_extra(&program, &regs);
    // The flash ignores the write: the program runs on to the deadline after the last STR, and the flash keeps its bytes.
    assert_eq!(run(&mut translator, &mut core, 14), CoreState::Running);
    assert_eq!((core.state().r[1], core.state().r[6]), (0x100, 0x6019_6811));
    assert_eq!(word(core.bus(), EXTRA, EXTRA + 4), 0x100);
    let flash = core.bus().view(CODE).expect("the code region has a view");
    assert_eq!(flash[..4], [0x11, 0x68, 0x19, 0x60]);
    // LDR 3, STR 4, LDR 3, STR 4.
    assert_eq!((core.state().pc, core.now()), (CODE + 8, CycleAt::new(14)));
}

#[test]
fn an_unaligned_word_of_a_load_multiple_faults() {
    // LDM r0!, {r1} (T1, §C2.4.76) at a halfword address: MemA[] faults.
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&[0xC802], &[(access!(r[0]), RAM + 2)]);
    let fault = Fault {
        kind: FaultKind::Unaligned,
        addr: RAM + 2,
        access: AccessKind::Read,
    };
    assert_eq!(
        run(&mut translator, &mut core, 1000),
        core.faulted(CODE, fault)
    );
    assert_eq!(core.state().r[0], RAM + 2);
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
            let mut translator = Translator::new().expect("the translator builds");
            let mut core = timed(&program, &[(access!(z), z)]);
            // Then the exception taken, RETPSR's ITSTATE 0x04, IT[7:2] at bits 15:10 [DDI0553 rB.z §D1.2.221
            // p.1817-1818].
            let end = run(&mut translator, &mut core, 1000);
            let undefined = core.took(Exception::UndefInstr, CODE + 2);
            assert_eq!(end, undefined, "{misplaced:04x?} Z {z}");
            let taken = CycleAt::new(70 + TAKEN);
            assert_eq!(core.now(), taken, "{misplaced:04x?}");
            assert_eq!(
                core.frame()[7] & 0x0600_FC00,
                1 << 10,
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
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = timed(&program, &[(access!(z), 1), (access!(r[1]), 5)]);
    assert_eq!(run(&mut translator, &mut core, 1000), CoreState::Running);
    assert_eq!(core.state().exception, u32::from(Exception::None));
    assert_eq!((core.state().pc, core.state().r[0]), (CODE + 4, 5));
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = self::timed(&program, &[(access!(z), 0), (access!(r[1]), 5)]);
    assert_eq!(run(&mut translator, &mut core, 31), CoreState::Running);
    assert_eq!((core.state().pc, core.state().r[0]), (CODE + 4, 0));
}

/// The accesses of a load multiple inside its stage reach the context past the stage: the flash's cold path and the
/// slow path. A slow-path fault inside the stage drops it, so that the same translator runs on.
#[test]
fn the_accesses_inside_a_stage_reach_the_context_and_a_fault_there_drops_it() {
    // LDM r0!, {r1, r2} from the flash; LDM r3!, {r4, r5} from EXTRA (T1, §C2.4.76); B .
    let program = [0xC806, 0xCB30, B_SELF];
    let regs = [(access!(r[0]), CODE), (access!(r[3]), EXTRA)];
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = with_extra(&program, &regs);
    assert_eq!(run(&mut translator, &mut core, 1000), CoreState::Running);
    let loaded = [0, 1, 2, 3, 4, 5].map(|r| core.state().r[r]);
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
    assert_eq!(core.now(), CycleAt::new(14 + 9 * 120));
    // The second word past EXTRA's end: the slow path faults inside the stage.
    core.jump(CODE);
    core.state_mut().r[0] = CODE;
    core.state_mut().r[3] = EXTRA + 252;
    let fault = Fault {
        kind: FaultKind::Bus,
        addr: EXTRA + 256,
        access: AccessKind::Read,
    };
    assert_eq!(
        run(&mut translator, &mut core, 2000),
        core.faulted(CODE + 2, fault)
    );
    assert_eq!((core.state().r[3], core.state().r[4]), (EXTRA + 252, 0x100));
    // The same blocks run on: the fault left the stack as the entry found it.
    core.jump(CODE);
    core.state_mut().r[0] = CODE;
    core.state_mut().r[3] = EXTRA + 248;
    assert_eq!(run(&mut translator, &mut core, 3000), CoreState::Running);
    assert_eq!((core.state().r[4], core.state().r[5]), (0x13E, 0x13F));
}

/// A stop at the boundary after a load multiple leaves the stepping version at the context's base, and a run on from
/// there enters the version at the base.
#[test]
fn a_stop_and_a_resume_after_a_stage_run_at_the_context_s_base() {
    // LDM r0!, {r1, r2} from the flash (7); ADDS r6, #1 (1); B .
    let program = [0xC806, 0x3601, B_SELF];
    let mut translator = Translator::new().expect("the translator builds");
    let mut core = with_extra(&program, &[(access!(r[0]), CODE)]);
    assert_eq!(run(&mut translator, &mut core, 7), CoreState::Running);
    assert_eq!((core.state().pc, core.now()), (CODE + 2, CycleAt::new(7)));
    assert_eq!((core.state().r[1], core.state().r[6]), (0x3601_C806, 0));
    assert_eq!(run(&mut translator, &mut core, 8), CoreState::Running);
    assert_eq!((core.state().pc, core.now()), (CODE + 4, CycleAt::new(8)));
    assert_eq!((core.state().r[0], core.state().r[6]), (CODE + 8, 1));
    assert_eq!(run(&mut translator, &mut core, 1000), CoreState::Running);
    assert_eq!(core.state().pc, CODE + 4);
}

//! Dispatcher and code-cache tests with the toy ISA: loops, budget, stepping, code-write
//! detection and self-modifying code, flushes, indirect branches, exit requests, faults, the
//! register block worked on in place, entry states and translation configurations, and guest memory lent
//! to slow paths.

use sim_engine::{Engine, Exit, PageBits};
use sim_ir::{AccessKind, Builder, RegId, Size, Terminator, TrapId, Ty, WaitKind};

use crate::support::{
    CONFIG_HELPER, DMA_HELPER, MMIO, MODES, Machine, OneBlock, RAM, ROM, TestEnv, TestState,
    in_mode, jit,
};
use crate::toy::*;

/// r1 = 10; loop: r1 -= 1; r2 += 3; bnz r1 loop; trap 1
fn counting_loop() -> Vec<[u8; 4]> {
    vec![
        ins(ADDI, 1, 1, 10),
        ins(ADDI, 1, 1, 0xFF),
        ins(ADDI, 2, 2, 3),
        ins(BNZ, 1, 0xFE, 0),
        ins(TRAP, 1, 0, 0),
    ]
}

/// Cycles of `counting_loop`: costs are opcode + 1.
const LOOP_CYCLES: u64 = 2 + 10 * (2 + 2 + 6) + 8;

#[test]
fn loops_run_from_flash_and_ram() {
    for mode in MODES {
        for base in [ROM, RAM] {
            let mut m = Machine::new(in_mode(mode), base, &counting_loop());
            let r = m.run(base, 1_000);
            assert_eq!(
                (r.exit, r.pc, r.cycles),
                (Exit::Trap(TrapId(1)), base + 16, LOOP_CYCLES)
            );
            assert_eq!((m.reg(1), m.reg(2)), (0, 30));
            // entry block, loop body, trap block
            assert_eq!(m.stats().translations, 3);
        }
    }
}

/// Stepping executes one instruction per step, from blocks cached apart from the run's blocks: no flush,
/// and the run's blocks survive.
#[test]
fn steps_execute_one_instruction_each_without_a_flush() {
    for mode in MODES {
        let mut m = Machine::new(in_mode(mode), RAM, &counting_loop());
        assert_eq!(m.run(RAM, 1_000).exit, Exit::Trap(TrapId(1)));
        assert_eq!(m.stats().translations, 3);
        m.set_reg(RegId(2), 0);
        let mut pcs = vec![RAM];
        let exit = loop {
            let r = m.step(*pcs.last().unwrap());
            if r.exit != Exit::Stepped {
                break r.exit;
            }
            pcs.push(r.pc);
        };
        assert_eq!(
            (exit, pcs.len(), m.reg(2)),
            (Exit::Trap(TrapId(1)), 1 + 3 * 10 + 1, 30)
        );
        assert_eq!(
            pcs[..6],
            [RAM, RAM + 4, RAM + 8, RAM + 12, RAM + 4, RAM + 8]
        );
        // One single-instruction block per instruction, no flush; the run's blocks are still cached.
        assert_eq!((m.stats().translations, m.stats().flushes), (3 + 5, 0));
        assert_eq!(m.run(RAM, 1_000).exit, Exit::Trap(TrapId(1)));
        assert_eq!(m.stats().translations, 3 + 5);
    }
}

/// An exit requested while a block is translated (a fetch through the machine that made an event due) ends the
/// run before the block runs; the block stays cached and runs on the next dispatch.
#[test]
fn an_exit_requested_by_a_translation_ends_the_run_before_the_block() {
    for mode in MODES {
        let mut m = Machine::new(in_mode(mode), RAM, &counting_loop());
        m.env.exit_on_translate = true;
        let r = m.run(RAM, 0);
        assert_eq!(
            (r.exit, r.pc, r.cycles),
            (Exit::Budget, RAM, 0),
            "a used-up budget first"
        );
        let r = m.run(RAM, 1_000);
        assert_eq!(
            (r.exit, r.pc, r.cycles),
            (Exit::ExitRequested, RAM + 4, 12),
            "the entry block (and one pass of the loop) from the cache, then the loop body translated"
        );
        m.env.exit_on_translate = false;
        let r = m.run(RAM + 4, 1_000);
        assert_eq!(
            (r.exit, r.cycles),
            (Exit::Trap(TrapId(1)), LOOP_CYCLES - 12)
        );
        assert_eq!(m.stats().translations, 3, "no block translated twice");
    }
}

#[test]
fn a_used_up_budget_ends_the_run_before_a_breakpoint_or_fetch_fault() {
    for mode in MODES {
        let code = [ins(ADDI, 1, 1, 1), ins(B, 1, 0, 0), ins(TRAP, 1, 0, 0)];
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        m.jit.set_breakpoint(RAM + 8, true);
        let r = m.run(RAM, 2 + 5);
        assert_eq!((r.exit, r.pc, r.cycles), (Exit::Budget, RAM + 8, 7));
        let r = m.run(RAM, 2 + 5 + 1);
        assert_eq!((r.exit, r.pc), (Exit::Breakpoint, RAM + 8), "budget left");
        let [h, l] = li(2, 0x1000_0000);
        let mut m = Machine::new(in_mode(mode), RAM, &[h, l, ins(JR, 2, 0, 0)]);
        let r = m.run(RAM, 10 + 10 + 7);
        assert_eq!((r.exit, r.pc), (Exit::Budget, 0x1000_0000));
        let r = m.run(r.pc, 1);
        assert_eq!(r.exit, Exit::Fault(0x1000_0000), "the next run meets it");
    }
}

#[test]
fn external_writes_invalidate_translated_code() {
    for mode in MODES {
        let mut m = Machine::new(
            in_mode(mode),
            RAM,
            &[ins(ADDI, 1, 1, 5), ins(TRAP, 2, 0, 0)],
        );
        assert_eq!(m.run(RAM, 100).exit, Exit::Trap(TrapId(2)));
        assert!(m.jit.write_memory(RAM + 4, &ins(TRAP, 3, 0, 0)));
        assert_eq!(m.run(RAM, 100).exit, Exit::Trap(TrapId(3)));
        assert_eq!(m.reg(1), 10);
        // A write next to the code (same page) keeps the block.
        let before = m.stats().translations;
        assert!(m.jit.write_memory(RAM + 0x100, &[0; 4]));
        m.run(RAM, 100);
        assert_eq!(m.stats().translations, before);
        assert!(!m.jit.write_memory(MMIO, &[0]));
    }
}

/// The code-write check skips pages without translated code (the page's code flag): a write there must
/// still invalidate a block translated after an earlier skipped write, in every mode.
#[test]
fn a_block_translated_after_a_skipped_write_is_invalidated() {
    for mode in MODES {
        let mut m = Machine::new(
            in_mode(mode),
            RAM,
            &[ins(ADDI, 1, 1, 5), ins(TRAP, 2, 0, 0)],
        );
        // The page of RAM + 0x2000 holds no code: skipped.
        assert!(m.jit.write_memory(RAM + 0x2000, &[0; 4]));
        assert_eq!(m.run(RAM, 100).exit, Exit::Trap(TrapId(2)));
        assert!(m.jit.write_memory(RAM + 4, &ins(TRAP, 3, 0, 0)));
        assert_eq!(m.run(RAM, 100).exit, Exit::Trap(TrapId(3)));
        // Its replacement is a registered block again: the flag is set once more.
        assert!(m.jit.write_memory(RAM + 4, &ins(TRAP, 4, 0, 0)));
        assert_eq!(m.run(RAM, 100).exit, Exit::Trap(TrapId(4)));
    }
}

/// One JIT page.
const PAGE: u32 = 1 << sim_engine::PAGE_BITS;

/// A code write invalidates the block of its page that it overlaps, and no block of the pages around it: blocks
/// at the last word before the page, at the page's first word, and at the first word after it.
#[test]
fn a_code_write_invalidates_the_blocks_of_its_page_and_no_other() {
    for mode in MODES {
        let page = RAM + 4 * PAGE;
        let blocks = [(page - 4, 2), (page, 3), (page + PAGE, 4)];
        let mut m = Machine::new(in_mode(mode), page - 4, &[ins(TRAP, 2, 0, 0)]);
        for (pc, trap) in blocks {
            assert!(m.jit.write_memory(pc, &ins(TRAP, trap, 0, 0)));
            assert_eq!(m.run(pc, 100).exit, Exit::Trap(TrapId(trap.into())));
        }
        let before = m.stats().translations;
        assert!(m.jit.write_memory(page, &ins(TRAP, 5, 0, 0)));
        let exits = blocks.map(|(pc, _)| m.run(pc, 100).exit);
        assert_eq!(exits, [2, 5, 4].map(|t| Exit::Trap(TrapId(t))), "{mode:?}");
        assert_eq!(
            m.stats().translations,
            before + 1,
            "{mode:?}: only the page's block"
        );
    }
}

/// A block spanning a page edge is invalidated by a write on either of its pages.
#[test]
fn a_block_spanning_a_page_edge_is_invalidated_from_both_pages() {
    for mode in MODES {
        for patched in [RAM + PAGE - 4, RAM + PAGE + 4] {
            let base = RAM + PAGE - 8;
            let mut m = Machine::new(
                in_mode(mode),
                base,
                &[
                    ins(ADDI, 1, 1, 1),
                    ins(ADDI, 1, 1, 1),
                    ins(ADDI, 1, 1, 1),
                    ins(ADDI, 1, 1, 1),
                    ins(TRAP, 2, 0, 0),
                ],
            );
            assert_eq!(m.run(base, 100).exit, Exit::Trap(TrapId(2)));
            assert_eq!(m.stats().translations, 1, "one block spans the edge");
            assert!(m.jit.write_memory(patched, &ins(TRAP, 3, 0, 0)));
            assert_eq!(m.run(base, 100).exit, Exit::Trap(TrapId(3)));
        }
    }
}

/// A write that starts on a page without code and reaches into a code page invalidates.
#[test]
fn a_write_reaching_into_a_code_page_is_invalidated() {
    for mode in MODES {
        let base = RAM + 0x4000;
        let mut m = Machine::new(in_mode(mode), base, &[ins(TRAP, 2, 0, 0)]);
        assert_eq!(m.run(base, 100).exit, Exit::Trap(TrapId(2)));
        let mut bytes = [0; 4];
        bytes[2..].copy_from_slice(&ins(TRAP, 3, 0, 0)[..2]);
        assert!(m.jit.write_memory(base - 2, &bytes));
        assert_ne!(m.run(base, 100).exit, Exit::Trap(TrapId(2)));
    }
}

/// Killing one of two blocks on a page leaves the page a code page: a write to the other block still
/// invalidates it (the flag goes with the page's last block only). The first block dies by a code write to it,
/// or by `SlowAccess` on the page its load is baked to.
#[test]
fn killing_one_block_of_a_code_page_keeps_the_other_invalidated_by_writes() {
    for mode in MODES {
        for by_slow_access in [false, true] {
            let (a, b, data) = (RAM + 0x5000, RAM + 0x5100, RAM + 0x8000);
            let [ah, al] = li(4, data);
            let mut m = Machine::new(
                in_mode(mode),
                a,
                &[ah, al, ins(LDW, 1, 4, 0), ins(TRAP, 1, 0, 0)],
            );
            assert!(m.jit.write_memory(b, &ins(TRAP, 2, 0, 0)));
            assert_eq!(m.run(a, 100).exit, Exit::Trap(TrapId(1)));
            assert_eq!(m.run(b, 100).exit, Exit::Trap(TrapId(2)));
            if by_slow_access {
                m.jit.set_page_bits(data, sim_engine::PageBits::SlowAccess);
            } else {
                assert!(m.jit.write_memory(a, &ins(TRAP, 5, 0, 0)));
            }
            // Block `a` is gone (or was never baked, in the interpreter); `b` shares its page.
            assert!(m.jit.write_memory(b, &ins(TRAP, 3, 0, 0)));
            assert_eq!(m.run(b, 100).exit, Exit::Trap(TrapId(3)));
        }
    }
}

/// A shortened variant (a prefix of a block, run for an exact budget) is invalidated by a write too.
#[test]
fn a_prefix_block_is_invalidated() {
    for mode in MODES {
        let code = [ins(ADDI, 1, 1, 5), ins(ADDI, 2, 2, 5), ins(TRAP, 2, 0, 0)];
        let mut m = Machine::new(in_mode(mode), RAM + 0x3000, &code);
        let r = m.run(RAM + 0x3000, 1);
        assert_eq!(m.reg(1), 5, "the prefix ran");
        assert_ne!(r.exit, Exit::Trap(TrapId(2)));
        m.set_reg(RegId(1), 0);
        assert!(m.jit.write_memory(RAM + 0x3000, &ins(ADDI, 1, 1, 9)));
        m.run(RAM + 0x3000, 1);
        assert_eq!(m.reg(1), 9);
    }
}

#[test]
fn flash_code_is_invalidated_explicitly() {
    for mode in MODES {
        let mut m = Machine::new(in_mode(mode), ROM, &[ins(TRAP, 2, 0, 0)]);
        assert_eq!(m.run(ROM, 100).exit, Exit::Trap(TrapId(2)));
        assert!(m.jit.write_memory(ROM, &ins(TRAP, 4, 0, 0)));
        assert_eq!(m.run(ROM, 100).exit, Exit::Trap(TrapId(4)));
        m.jit.invalidate(ROM, 4);
        assert_eq!(m.run(ROM, 100).exit, Exit::Trap(TrapId(4)));
        assert_eq!(m.stats().translations, 3);
    }
}

/// A store into a later block of the running program: the next visit runs the new code.
#[test]
fn self_modifying_code_in_another_block() {
    for mode in MODES {
        let [h, l] = li(3, u32::from_le_bytes(ins(TRAP, 9, 0, 0)));
        let [ah, al] = li(4, RAM + 0x20);
        let code = [
            h,
            l,
            ah,
            al,
            ins(B, 4, 0, 0),
            ins(0, 0, 0, 0),
            ins(0, 0, 0, 0),
            ins(0, 0, 0, 0),
        ]
        .into_iter()
        .chain([ins(TRAP, 1, 0, 0)]) // RAM + 0x20
        .collect::<Vec<_>>();
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        // First run: B jumps to RAM + 0x20 (TRAP 1), translating it.
        assert_eq!(m.run(RAM, 1000).exit, Exit::Trap(TrapId(1)));
        // Second program at RAM + 0x40 stores TRAP 9 over RAM + 0x20 and jumps there.
        let store = [ins(STW, 3, 4, 0), ins(JR, 4, 0, 0)];
        assert!(m.jit.write_memory(RAM + 0x40, &program(&store)));
        let r = m.run(RAM + 0x40, 1000);
        assert_eq!((r.exit, r.pc), (Exit::Trap(TrapId(9)), RAM + 0x20));
    }
}

/// A store into the running block after the current instruction: the block exits after the store and
/// the modified instruction runs.
#[test]
fn self_modifying_code_in_the_running_block() {
    for mode in MODES {
        let [h, l] = li(3, u32::from_le_bytes(ins(ADDI, 5, 5, 7)));
        let [ah, al] = li(4, RAM + 0x18);
        let code = [
            h,
            l,
            ah,
            al,
            ins(STW, 3, 4, 0),
            ins(ADDI, 6, 6, 1),
            ins(ADDI, 5, 5, 1),
            ins(TRAP, 1, 0, 0),
        ];
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        let r = m.run(RAM, 1000);
        assert_eq!(r.exit, Exit::Trap(TrapId(1)));
        assert_eq!((m.reg(5), m.reg(6)), (7, 1));
        assert_eq!(m.stats().translations, 2);
    }
}

#[test]
fn garbage_above_the_limit_flushes_the_cache() {
    for mode in MODES {
        let config = in_mode(mode).with_garbage_limit(0);
        let mut m = Machine::new(config, RAM, &[ins(ADDI, 1, 1, 1), ins(TRAP, 2, 0, 0)]);
        m.run(RAM, 100);
        m.jit.invalidate(RAM, 4);
        assert_eq!(m.stats().flushes, 0);
        assert_eq!(m.run(RAM, 100).exit, Exit::Trap(TrapId(2)));
        assert_eq!((m.stats().flushes, m.reg(1)), (1, 2));
    }
}

/// Indirect branches: repeated targets are chained to; exit targets leave the JIT (the environment's exit
/// targets are fixed for the JIT's lifetime, `Engine::with_exit_targets`, so the second program gets its own JIT).
#[test]
fn indirect_branches() {
    for mode in MODES {
        // r1 = 3; r4 = RAM + 0x20; loop at 0x10: r1 -= 1; JR r4  | 0x20: BNZ r1 -> 0x10 ; TRAP 1
        let [ah, al] = li(4, RAM + 0x20);
        let mut code = vec![ins(ADDI, 1, 1, 3), ah, al, ins(B, 1, 0, 0)];
        code.extend([
            ins(ADDI, 1, 1, 0xFF),
            ins(JR, 4, 0, 0),
            ins(0, 0, 0, 0),
            ins(0, 0, 0, 0),
        ]);
        code.extend([ins(BNZ, 1, 0xFC, 0), ins(TRAP, 1, 0, 0)]);
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        let r = m.run(RAM, 10_000);
        assert_eq!((r.exit, m.reg(1)), (Exit::Trap(TrapId(1)), 0));
        let mut m = Machine::with_exit_targets(in_mode(mode), RAM, &code, |pc| pc >= RAM + 0x20);
        let r = m.run(RAM, 10_000);
        assert_eq!((r.exit, r.pc), (Exit::IndirectBranch, RAM + 0x20));
    }
}

#[test]
fn mmio_exit_requests_end_the_run_after_the_instruction() {
    for mode in MODES {
        let [ah, al] = li(4, MMIO + 0xF0);
        let code = [
            ah,
            al,
            ins(LDW, 1, 4, 0),
            ins(ADDI, 2, 2, 1),
            ins(WFI, 0, 0, 0),
        ];
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        let r = m.run(RAM, 1000);
        assert_eq!((r.exit, r.pc, m.reg(2)), (Exit::ExitRequested, RAM + 12, 0));
        let r = m.run(r.pc, 1000);
        assert_eq!(
            (r.exit, r.pc, m.reg(2)),
            (Exit::Wait(WaitKind(0)), RAM + 16, 1)
        );
        // An exit request in the last instruction of a block ends the run at the next block.
        let code = [
            ah,
            al,
            ins(STW, 1, 4, 0),
            ins(B, 1, 0, 0),
            ins(TRAP, 1, 0, 0),
        ];
        let mut m = Machine::new(in_mode(mode).with_max_block_instrs(3), RAM, &code);
        let r = m.run(RAM, 1000);
        assert_eq!((r.exit, r.pc), (Exit::ExitRequested, RAM + 12));
    }
}

/// Tail-less Stop: an exit request whose instruction goes on (the load's register write) ends the run after
/// that instruction in every mode, also in a block that the hybrid mode compiled after interpreting it (it
/// resumes in the program the block kept): every run loads and stops after the load.
#[test]
fn exit_requests_with_a_rest_resume_in_the_kept_program() {
    const RUNS: u64 = 6;
    let [ah, al] = li(4, MMIO + 0xF0);
    let code = [
        ah,
        al,
        ins(LDW, 1, 4, 0),
        ins(ADDI, 2, 2, 1),
        ins(WFI, 0, 0, 0),
    ];
    let mut loaded = None;
    for mode in MODES {
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        for _ in 0..RUNS {
            let r = m.run(RAM, 1000);
            assert_eq!((r.exit, r.pc, m.reg(2)), (Exit::ExitRequested, RAM + 12, 0));
            assert_eq!(*loaded.get_or_insert(m.reg(1)), m.reg(1), "{mode:?}");
        }
    }
}

#[test]
fn faults_and_fetch_faults() {
    for mode in MODES {
        let mut m = Machine::new(
            in_mode(mode),
            RAM,
            &[ins(ADDI, 1, 1, 1), ins(LDW, 1, 2, 0), ins(TRAP, 1, 0, 0)],
        );
        let r = m.run(RAM, 1000);
        assert_eq!((r.exit, r.pc), (Exit::Fault(0), RAM + 4));
        let before = m.stats();
        let r = m.run(0x1000_0000, 1000);
        assert_eq!((r.exit, r.pc), (Exit::Fault(0x1000_0000), 0x1000_0000));
        // PROF1-6: a translation that ends in a fetch fault is none.
        assert_eq!(m.stats().since(&before).translations, 0, "{mode:?}");
    }
}

#[test]
fn odd_pcs_and_overlapping_regions() {
    for mode in MODES {
        let mut m = Machine::new(in_mode(mode), ROM + 0x101, &[ins(TRAP, 5, 0, 0)]);
        let r = m.run(ROM + 0x101, 100);
        assert_eq!((r.exit, r.pc), (Exit::Trap(TrapId(5)), ROM + 0x101));
        assert_eq!(m.run(ROM + 0x101, 100).exit, Exit::Trap(TrapId(5)));
        assert_eq!(m.stats().translations, 1);
        let e = m.jit.add_region(RAM, 0x1000, sim_engine::RegionKind::Ram);
        assert_eq!(e, Err(sim_engine::MapError::Overlap));
    }
}

/// Generated code works on the register block in place. A helper may replace the whole block, in place or
/// at a new address (as when a boxed core is reallocated): the next instructions read and write the new
/// block.
#[test]
fn helpers_may_replace_and_move_the_register_block() {
    for mode in MODES {
        // r1 = helper 0(r1) (the helper also sets r0); r2 = r0 + 5; r3 = r1; trap
        let code = [
            ins(HLP, 1, 0, 0),
            ins(ADDI, 2, 0, 5),
            ins(ADDI, 3, 1, 0),
            ins(TRAP, 1, 0, 0),
        ];
        let mut results = Vec::new();
        for relocate in [false, true] {
            let mut m = Machine::new(in_mode(mode), RAM, &code);
            m.env.relocate = relocate;
            m.set_reg(RegId(1), 7);
            m.set_reg(RegId(4), 9);
            let home = std::ptr::from_ref(&*m.env.core);
            assert_eq!(m.run(RAM, 100).exit, Exit::Trap(TrapId(1)));
            assert_eq!(std::ptr::from_ref(&*m.env.core) != home, relocate);
            let (r0, r1) = (m.reg(0), m.reg(1));
            assert_ne!((r0, r1), (0, 7), "the helper changed r0 and r1");
            assert_eq!(
                (m.reg(2), m.reg(3), m.reg(4)),
                ((r0 + 5) & 0xFFFF_FFFF, r1, 9)
            );
            results.push((r0, r1));
        }
        assert_eq!(results[0], results[1]);
    }
}

/// The same code entered in two entry states gives two cached blocks; switching back finds the first again.
/// Entry state changes never flush.
#[test]
fn blocks_are_cached_per_entry_state() {
    for mode in MODES {
        for base in [ROM, RAM] {
            let mut m = Machine::new(
                in_mode(mode),
                base,
                &[ins(ADDI, 1, 1, 1), ins(TRAP, 1, 0, 0)],
            );
            for entry in [0, 1, 0, 1] {
                m.set_reg(ENTRY_REG, entry);
                assert_eq!(m.run(base, 100).exit, Exit::Trap(TrapId(1)));
            }
            assert_eq!(m.env.translations, [(base, 0, 0), (base, 1, 0)]);
            assert_eq!((m.stats().flushes, m.reg(1)), (0, 4));
        }
    }
}

/// A block entered in a state other than the default (Thumb: inside an IT block, after an exception return
/// or a debugger stop there) is cached like any other: its next occurrence, in a run or a step, finds it
/// without translating.
#[test]
fn blocks_at_other_entry_states_are_cached_and_reused() {
    for mode in MODES {
        let mut m = Machine::new(in_mode(mode), ROM, &[ins(TRAP, 1, 0, 0)]);
        m.set_reg(ENTRY_REG, 2);
        for _ in 0..2 {
            assert_eq!(m.run(ROM, 100).exit, Exit::Trap(TrapId(1)));
            assert_eq!(m.step(ROM).exit, Exit::Trap(TrapId(1)));
        }
        assert_eq!(m.env.translations, [(ROM, 2, 0); 2]);
        assert_eq!(m.stats().translations, 2);
    }
}

/// A block that changes the entry state: its successor is looked up (and translated) for the new state
/// within the same run, which continues through every block; a second run finds every block cached.
#[test]
fn entry_state_changes_within_a_run_continue_without_flush() {
    for mode in MODES {
        let code = [
            ins(ENT, 1, 0, 0),
            ins(B, 1, 0, 0),
            ins(ENT, 0, 0, 0),
            ins(ADDI, 1, 1, 1),
            ins(B, 1, 0, 0),
            ins(TRAP, 1, 0, 0),
        ];
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        for _ in 0..2 {
            assert_eq!(m.run(RAM, 100).exit, Exit::Trap(TrapId(1)));
        }
        assert_eq!(
            m.env.translations,
            [(RAM, 0, 0), (RAM + 8, 1, 0), (RAM + 20, 0, 0)]
        );
        assert_eq!(m.reg(1), 2);
        assert_eq!((m.stats().flushes, m.stats().blocks), (0, 6));
    }
}

/// Flash regions added after blocks were cached get direct arrays too.
#[test]
fn flash_added_later_is_cached() {
    for mode in MODES {
        let mut m = Machine::new(in_mode(mode), RAM, &[ins(TRAP, 1, 0, 0)]);
        m.run(RAM, 100);
        m.step(RAM);
        let flash = ROM + 0x10_0000;
        m.jit
            .add_region(flash, 0x1000, sim_engine::RegionKind::Rom)
            .unwrap();
        assert!(m.jit.write_memory(flash, &ins(TRAP, 3, 0, 0)));
        for _ in 0..2 {
            assert_eq!(m.run(flash, 100).exit, Exit::Trap(TrapId(3)));
            assert_eq!(m.step(flash).exit, Exit::Trap(TrapId(3)));
        }
        assert_eq!(m.stats().translations, 4);
    }
}

/// A run or step under another translation configuration than the previous one flushes the code cache
/// and retranslates (whole blocks and single instructions); the same configuration again keeps the cache.
#[test]
fn config_changes_flush_and_retranslate() {
    for mode in MODES {
        let mut m = Machine::new(in_mode(mode), ROM, &[ins(TRAP, 1, 0, 0)]);
        for config in [0, 0, 1, 1, 0] {
            m.env.config = config;
            assert_eq!(m.run(ROM, 100).exit, Exit::Trap(TrapId(1)));
            assert_eq!(m.step(ROM).exit, Exit::Trap(TrapId(1)));
        }
        assert_eq!(m.stats().flushes, 2);
        assert_eq!(
            m.env.translations,
            [
                (ROM, 0, 0),
                (ROM, 0, 0),
                (ROM, 0, 1),
                (ROM, 0, 1),
                (ROM, 0, 0),
                (ROM, 0, 0)
            ]
        );
    }
}

/// A slow path that changes the configuration ends the run (environment contract); the next run starts
/// with a flush and translates under the new configuration.
#[test]
fn config_changes_inside_a_run_take_effect_at_the_next_run() {
    for mode in MODES {
        let code = [
            ins(HLP, 3, CONFIG_HELPER.0.to_le_bytes()[0], 0),
            ins(ADDI, 1, 1, 1),
            ins(TRAP, 1, 0, 0),
        ];
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        m.set_reg(RegId(3), 5);
        let r = m.run(RAM, 100);
        assert_eq!((r.exit, r.pc, m.reg(1)), (Exit::ExitRequested, RAM + 4, 0));
        assert_eq!(m.stats().flushes, 0);
        let r = m.run(r.pc, 100);
        assert_eq!((r.exit, m.reg(1)), (Exit::Trap(TrapId(1)), 1));
        assert_eq!(m.stats().flushes, 1);
        assert_eq!(m.env.translations, [(RAM, 0, 0), (RAM + 4, 0, 5)]);
    }
}

/// A block at another entry state that stores into itself: the store kills it, the block ends after the
/// store, and the run continues with the new code, translated for the same entry state.
#[test]
fn blocks_at_other_entry_states_may_modify_themselves() {
    for mode in MODES {
        let [ah, al] = li(4, RAM + 16);
        let code = [
            ah,
            al,
            ins(STW, 3, 4, 0),
            ins(ADDI, 1, 1, 1),
            ins(ADDI, 2, 2, 1),
            ins(TRAP, 1, 0, 0),
        ];
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        m.set_reg(ENTRY_REG, 1);
        m.set_reg(RegId(3), u64::from(u32::from_le_bytes(ins(ADDI, 2, 2, 7))));
        let r = m.run(RAM, 100);
        assert_eq!((r.exit, m.reg(1), m.reg(2)), (Exit::Trap(TrapId(1)), 1, 7));
        assert_eq!(m.env.translations, [(RAM, 1, 0), (RAM + 12, 1, 0)]);
    }
}

/// A slow path acting as a bus master writes over translated code of another block through the lent
/// memory: that block is invalidated and retranslated when it is reached.
#[test]
fn bus_master_writes_invalidate_other_blocks() {
    for mode in MODES {
        let [h, l] = li(3, u32::from_le_bytes(ins(TRAP, 9, 0, 0)));
        let code = [
            h,
            l,
            ins(HLP, 3, DMA_HELPER.0.to_le_bytes()[0], 0),
            ins(B, 5, 0, 0),
            ins(0, 0, 0, 0),
            ins(0, 0, 0, 0),
            ins(0, 0, 0, 0),
            ins(0, 0, 0, 0),
            ins(TRAP, 1, 0, 0), // RAM + 0x20
        ];
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        m.env.dma_target = RAM + 0x20;
        assert_eq!(m.run(RAM + 0x20, 100).exit, Exit::Trap(TrapId(1)));
        let r = m.run(RAM, 100);
        assert_eq!((r.exit, r.pc), (Exit::Trap(TrapId(9)), RAM + 0x20));
        // The helper returned the word it replaced.
        assert_eq!(m.reg(3), u64::from(u32::from_le_bytes(ins(TRAP, 1, 0, 0))));
        assert_eq!(
            m.env.translations,
            [(RAM + 0x20, 0, 0), (RAM, 0, 0), (RAM + 0x20, 0, 0)]
        );
    }
}

/// A bus-master write into the running block ends it after the current instruction with `ExitRequested`
/// (the old code completed that instruction); the next run executes the new code.
#[test]
fn bus_master_writes_into_the_running_block_end_it() {
    for mode in MODES {
        let [h, l] = li(3, u32::from_le_bytes(ins(ADDI, 5, 5, 7)));
        let code = [
            h,
            l,
            ins(HLP, 3, DMA_HELPER.0.to_le_bytes()[0], 0),
            ins(ADDI, 5, 5, 1), // RAM + 12, overwritten by the helper
            ins(TRAP, 1, 0, 0),
        ];
        let mut m = Machine::new(in_mode(mode), RAM, &code);
        m.env.dma_target = RAM + 12;
        let r = m.run(RAM, 100);
        assert_eq!((r.exit, r.pc, m.reg(5)), (Exit::ExitRequested, RAM + 12, 0));
        let r = m.run(r.pc, 100);
        assert_eq!((r.exit, m.reg(5)), (Exit::Trap(TrapId(1)), 7));
        assert_eq!(m.env.translations, [(RAM, 0, 0), (RAM + 12, 0, 0)]);
    }
}

/// A literal load from flash (a constant address on another page than the block) is folded into the block, which
/// then depends on the literal's bytes like on its instructions, and on the machine bits of the literal's page.
#[test]
fn a_folded_literal_follows_writes_to_flash_and_the_machine_bits() {
    let (pc, pool) = (ROM + 0x10, ROM + 0x1004);
    let mut b = Builder::new(pc);
    b.instr(pc, 1);
    let at = b.constant(Ty::I32, u64::from(pool));
    let value = b.load(Ty::I32, at, Size::Word, (AccessKind::Data, false));
    b.set_reg(RegId(1), value);
    let block = b.finish(Terminator::Jump(pc)).unwrap();
    for mode in MODES {
        let mut jit = jit(in_mode(mode));
        let mut env = TestEnv::new(OneBlock(block.clone()));
        let mut run = |jit: &mut Engine<u32, u8, u8, TestState>, word: Option<u32>| {
            if let Some(word) = word {
                assert!(jit.write_memory(pool, &word.to_le_bytes()));
            }
            jit.run(pc, &mut env, 1).unwrap();
            (env.reg(1), sim_engine::testing::tally().translations)
        };
        assert_eq!(run(&mut jit, Some(0x1111)), (0x1111, 1));
        assert_eq!(run(&mut jit, Some(0x2222)), (0x2222, 2), "{mode:?}");
        // A write elsewhere in flash does not touch the block.
        assert!(jit.write_memory(ROM + 0x3000, &[1; 4]));
        assert_eq!(run(&mut jit, None), (0x2222, 2));
        // The page gets `SLOW_ACCESS`: the block is translated again, without the folded literal.
        jit.set_page_bits(pool, PageBits::SlowAccess);
        assert_eq!(run(&mut jit, None), (0x2222, 3));
        assert_eq!(run(&mut jit, Some(0x3333)), (0x3333, 3));
    }
}

/// A literal in flash that points into RAM is folded and the load through it becomes a constant access to RAM: a
/// write to the literal word makes the block use the new pointer, and a `SLOW_ACCESS` page (a DMA grant) on the RAM
/// page invalidates the block, whose next translation reads the RAM through the slow path.
#[test]
fn a_folded_ram_pointer_follows_the_literal_and_the_ram_page_bits() {
    let (pc, pool) = (ROM + 0x10, ROM + 0x100);
    let mut b = Builder::new(pc);
    b.instr(pc, 1);
    let at = b.constant(Ty::I32, u64::from(pool));
    let pointer = b.load(Ty::I32, at, Size::Word, (AccessKind::Data, false));
    let value = b.load(Ty::I32, pointer, Size::Word, (AccessKind::Data, false));
    b.set_reg(RegId(1), value);
    let block = b.finish(Terminator::Jump(pc)).unwrap();
    for mode in MODES {
        let mut jit = jit(in_mode(mode));
        let mut env = TestEnv::new(OneBlock(block.clone()));
        let mut run = |jit: &mut Engine<u32, u8, u8, TestState>| {
            jit.run(pc, &mut env, 1).unwrap();
            (env.reg(1), sim_engine::testing::tally().translations)
        };
        let word = |jit: &mut Engine<u32, u8, u8, TestState>, addr: u32, v: u32| {
            assert!(jit.write_memory(addr, &v.to_le_bytes()));
        };
        word(&mut jit, pool, RAM + 0x10);
        word(&mut jit, RAM + 0x10, 0xAAAA);
        word(&mut jit, RAM + 0x20, 0xBBBB);
        assert_eq!(run(&mut jit), (0xAAAA, 1), "{mode:?}");
        // The pointer word changes: the block is translated again.
        word(&mut jit, pool, RAM + 0x20);
        assert_eq!(run(&mut jit), (0xBBBB, 2));
        // RAM contents change without translation: the load reads memory at run time.
        word(&mut jit, RAM + 0x20, 0xCCCC);
        assert_eq!(run(&mut jit), (0xCCCC, 2));
        // The RAM page gets `SLOW_ACCESS`: the baked load is invalidated.
        jit.set_page_bits(RAM + 0x20, PageBits::SlowAccess);
        assert_eq!(run(&mut jit), (0xCCCC, 3));
        word(&mut jit, RAM + 0x20, 0xDDDD);
        assert_eq!(run(&mut jit), (0xDDDD, 3));
    }
}

/// The run reports the cycles of the instruction it stopped at for the exits at an instruction that may not
/// complete (`Trap`, `Fault`, `IndirectBranch`; included in `cycles`), and 0 for the others. Costs are
/// opcode + 1.
#[test]
fn a_run_reports_the_cost_of_the_instruction_it_stopped_at() {
    let [ah, al] = li(4, 0x1000_0000);
    let [oh, ol] = li(4, 0x1000_0001);
    let [bh, bl] = li(4, RAM + 0x20);
    let const_faulting = [oh, ol, ins(ADDI, 1, 1, 1), ins(LDW, 2, 4, 0)];
    let faulting = [ah, al, ins(ADDI, 1, 1, 1), ins(LDW, 2, 4, 0)];
    let indirect = [bh, bl, ins(JR, 4, 0, 0)];
    let trapping = [ins(ADDI, 1, 1, 1), ins(TRAP, 1, 0, 0)];
    for mode in MODES {
        let mut m = Machine::new(in_mode(mode), RAM, &faulting);
        let r = m.run(RAM, 1000);
        assert_eq!(
            (r.exit, r.cycles, r.stop_cycles),
            (Exit::Fault(0x1000_0000), 10 + 10 + 2 + 3, 3),
            "{mode:?} fault"
        );
        // An odd unmapped constant address faults when the block is lowered (`ConstFault`), at the same cost.
        let mut m = Machine::new(in_mode(mode), RAM, &const_faulting);
        let r = m.run(RAM, 1000);
        assert_eq!(
            (r.exit, r.cycles, r.stop_cycles),
            (Exit::Fault(0x1000_0001), 10 + 10 + 2 + 3, 3),
            "{mode:?} constant fault"
        );
        let mut m =
            Machine::with_exit_targets(in_mode(mode), RAM, &indirect, |pc| pc >= RAM + 0x20);
        let r = m.run(RAM, 1000);
        assert_eq!(
            (r.exit, r.cycles, r.stop_cycles),
            (Exit::IndirectBranch, 10 + 10 + 7, 7),
            "{mode:?} indirect"
        );
        let mut m = Machine::new(in_mode(mode), RAM, &trapping);
        let r = m.run(RAM, 1000);
        assert_eq!(
            (r.exit, r.cycles, r.stop_cycles),
            (Exit::Trap(TrapId(1)), 2 + 8, 8),
            "{mode:?} trap"
        );
        let r = m.step(RAM + 4);
        assert_eq!(
            (r.exit, r.cycles, r.stop_cycles),
            (Exit::Trap(TrapId(1)), 8, 8),
            "{mode:?} a step onto the trap"
        );
        let r = m.step(RAM);
        assert_eq!(
            (r.exit, r.cycles, r.stop_cycles),
            (Exit::Stepped, 2, 0),
            "{mode:?} a step onto a normal instruction"
        );
        let mut m = Machine::new(in_mode(mode), RAM, &trapping);
        let r = m.run(RAM, 1);
        assert_eq!(
            (r.exit, r.stop_cycles),
            (Exit::Budget, 0),
            "{mode:?} a used-up budget"
        );
    }
}

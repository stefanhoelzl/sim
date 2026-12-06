//! Hand-written sequences, each run in one run and split at every cycle, both against the final state worked out
//! by hand from DDI0553 (armv8m-isa.md, "Tests that decide done"). Each ends with BKPT, which halts at its own
//! address. The cycles are the sums of the test's class costs: a conditional instruction that fails its condition
//! costs its class, a taken branch adds a refill.

use sim::RunEnd;
use sim_isa_armv8m::CostClass as C;

use crate::{CODE, Field, RAM, core, cycles, now, run, run_to_halt, set_word, word};

struct Sequence {
    code: &'static [u16],
    /// The state words other than 0 at the start; the pc is `CODE`, T 1, SP `STACK`.
    initial: &'static [(Field, u32)],
    /// Memory words at the start.
    memory: &'static [(u32, u32)],
    /// State words at the end; the pc is the BKPT's.
    last: &'static [(Field, u32)],
    bkpt: u32,
    /// Memory words at the end.
    written: &'static [(u32, u32)],
    /// The classes charged, each with its count.
    charged: &'static [(C, u64)],
}

impl Sequence {
    fn start(&self) -> sim_engine::Core<sim_isa_armv8m::Armv8m, sim::memory::Bus<crate::Memories>> {
        let mut core = core(self.code);
        for &(field, value) in self.initial {
            *field(&mut core.state) = value;
        }
        for &(addr, value) in self.memory {
            set_word(&mut core, addr, value);
        }
        core
    }

    fn cycles(&self) -> u64 {
        self.charged
            .iter()
            .map(|&(class, n)| n * cycles(class))
            .sum()
    }

    /// Runs the sequence in one run and split at every cycle; both give the expected final state.
    fn check(&self) {
        let mut one = self.start();
        run_to_halt(&mut one, [1_000_000]).expect("the sequence halts in one run");
        for (i, &(field, value)) in self.last.iter().enumerate() {
            assert_eq!(*field(&mut one.state), value, "entry {i} of `last`");
        }
        for &(addr, value) in self.written {
            assert_eq!(word(&one, addr), value, "{addr:#x}");
        }
        assert_eq!(one.state.pc, CODE + self.bkpt);
        assert_eq!(now(&one), self.cycles());
        let mut split = self.start();
        run_to_halt(&mut split, 1..=self.cycles())
            .expect("the sequence halts split at every cycle");
        assert_eq!(split.state, one.state);
        assert_eq!(split.bus(), one.bus());
        assert_eq!(now(&split), now(&one));
    }
}

/// An IT block whose last instruction is a branch:
/// ```text
///  0 movs r0, #3
///  2 cmp r0, #3       N 0, Z 1, C 1, V 0
///  4 itet eq          ITSTATE 0x0A [DDI0553 rB.z §C2.4.66 p.645]
///  6 addeq r1, #1     EQ holds: r1 11, no flags in an IT block [DDI0553 rB.z §C2.4.66 p.644]; ITSTATE 0x14
///  8 movne r2, #7     NE fails: skipped; ITSTATE 0x08 [DDI0553 rB.z §E2.1.268 p.2034]
///  a beq 0xe          EQ holds: taken, the last of the block; ITSTATE 0
///  c movs r3, #9      skipped by the branch
///  e movs r4, #1      N 0, Z 0, C stays 1
/// 10 bkpt
/// ```
const IT_BLOCK: Sequence = Sequence {
    code: &[
        0x2003, 0x2803, 0xBF0A, 0x3101, 0x2207, 0xE000, 0x2309, 0x2401, 0xBE00,
    ],
    initial: &[
        (access!(r[1]), 10),
        (access!(r[2]), 20),
        (access!(r[3]), 30),
        (access!(r[4]), 40),
    ],
    memory: &[],
    last: &[
        (access!(r[0]), 3),
        (access!(r[1]), 11),
        (access!(r[2]), 20),
        (access!(r[3]), 30),
        (access!(r[4]), 1),
        (access!(n), 0),
        (access!(z), 0),
        (access!(c), 1),
        (access!(v), 0),
        (access!(itstate), 0),
    ],
    bkpt: 0x10,
    written: &[],
    charged: &[
        (C::Alu, 5),
        (C::It, 1),
        (C::Branch, 1),
        (C::Refill, 1),
        (C::Exception, 1),
    ],
};

#[test]
fn an_it_block_ending_in_a_branch() {
    IT_BLOCK.check();
}

/// A run that ends between IT and the first instruction of its block resumes there under the ITSTATE it left
/// (armv8m-isa.md, "Units").
#[test]
fn a_split_between_it_and_its_first_instruction() {
    let mut core = IT_BLOCK.start();
    let to_it = 2 * cycles(C::Alu) + cycles(C::It);
    assert_eq!(run(&mut core, to_it), RunEnd::BudgetSpent);
    assert_eq!((core.state.pc, core.state.itstate), (CODE + 6, 0x0A));
    run_to_halt(&mut core, [1_000_000]).expect("the split run halts");
    let mut one = IT_BLOCK.start();
    run_to_halt(&mut one, [1_000_000]).expect("the one run halts");
    assert_eq!(core.state, one.state);
    assert_eq!(now(&core), now(&one));
}

/// A counted loop: r0 = 5 + 4 + 3 + 2 + 1.
/// ```text
///  0 movs r0, #0
///  2 movs r1, #5
///  4 adds r0, r0, r1
///  6 subs r1, #1      the last one: 1 - 1 = 0, so N 0, Z 1, C 1 (no borrow), V 0 [DDI0553 rB.z §E2.1.20 p.1933]
///  8 bne 4            taken 4 times, not taken once
///  a bkpt
/// ```
#[test]
fn a_counted_loop() {
    Sequence {
        code: &[0x2000, 0x2105, 0x1840, 0x3901, 0xD1FC, 0xBE00],
        initial: &[],
        memory: &[],
        last: &[
            (access!(r[0]), 15),
            (access!(r[1]), 0),
            (access!(n), 0),
            (access!(z), 1),
            (access!(c), 1),
            (access!(v), 0),
        ],
        bkpt: 0x0A,
        written: &[],
        charged: &[
            (C::Alu, 12),
            (C::Branch, 5),
            (C::Refill, 4),
            (C::Exception, 1),
        ],
    }
    .check();
}

/// LDREX and STREX in a retry loop; the first STREX fails because a CLREX opened the monitor.
/// ```text
///  0 movw r2, #0
///  4 movt r2, #0x2000     r2 = RAM
///  8 movs r3, #2
///  a ldrex r0, [r2]       r0 = 41, the monitor exclusive [DDI0553 rB.z §E2.1.373 p.2072]
///  e adds r0, #1
/// 10 subs r3, #1          first r3 1 (Z 0), then 0 (Z 1)
/// 12 it ne                ITSTATE 0x18
/// 14 clrexne              first: the monitor open; then skipped
/// 18 strex r1, r0, [r2]   first: fails, r1 1; then passes, r1 0, the word 42; the monitor open after both
///                         [DDI0553 rB.z §C2.4.230 p.925] [DDI0553 rB.z §E2.1.125 p.1976]
/// 1c cmp r1, #0           first Z 0, then Z 1, C 1
/// 1e bne a                taken once
/// 20 bkpt
/// ```
#[test]
fn ldrex_and_strex_in_a_retry_loop() {
    Sequence {
        code: &[
            0xF240, 0x0200, 0xF2C2, 0x0200, 0x2302, 0xE852, 0x0F00, 0x3001, 0x3B01, 0xBF18, 0xF3BF,
            0x8F2F, 0xE842, 0x0100, 0x2900, 0xD1F4, 0xBE00,
        ],
        initial: &[],
        memory: &[(RAM, 41)],
        last: &[
            (access!(r[0]), 42),
            (access!(r[1]), 0),
            (access!(r[2]), RAM),
            (access!(r[3]), 0),
            (access!(exclusive), 0),
            (access!(n), 0),
            (access!(z), 1),
            (access!(c), 1),
            (access!(v), 0),
        ],
        bkpt: 0x20,
        written: &[(RAM, 42)],
        charged: &[
            (C::Alu, 9),
            (C::LoadExclusive, 2),
            (C::It, 2),
            (C::Barrier, 2),
            (C::StoreExclusive, 2),
            (C::Branch, 2),
            (C::Refill, 1),
            (C::Exception, 1),
        ],
    }
    .check();
}

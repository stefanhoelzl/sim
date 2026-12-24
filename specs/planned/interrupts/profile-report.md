# Profiling the four interrupt kernels

Where the host's instructions go in `irqbench`'s four interrupt kernels on sim, and whether the indirect table should
name the boundaries of the stepping versions. Measured on 2026-12-24 at the end of the
[interrupts milestone](README.md)'s feature 5, by [the profiling
skill](../../../.claude/skills/profile-performance/SKILL.md). It counts instructions; the wall time against the other
simulators is `./x bench-reference`'s.

## The answer
- **The indirect table shouldn't name the versions' boundaries.** On the four kernels no return from an interrupt enters
  a stepping version. A return whose pc the table doesn't hold compiles a block from it, once: at a pc inside a version
  that is three times in 113 850 returns, about 10 000 host instructions each. Every later return to that pc hits the
  table, and costs less than a version would.
- **An interrupt's entry and return in generated code take 219 to 227 host instructions,** as an `SVC`'s do, 220 to 228.
- **The largest part of what a tick adds is Rust:** about 800 host instructions for a run's end and the next one's
  start.

## The words
- **Block**: the host code of guest instructions that run in sequence, with one check of the time left at its start.
- **Stepping version**: a block's second form, which checks the time at each instruction. The engine enters it where a
  run must end inside the block.
- **Boundary**: an instruction of a stepping version where a run may end, and where the engine's next run may enter.
- **Indirect table**: the generated code's own map from a guest pc to a block's host code. A return from an exception
  jumps through it. A pc that it doesn't hold goes to Rust, which finds or compiles the block there and fills the table.
- **Run**: one call of the engine. `SysTick`'s wrap ends one, since no instruction of a run may start after it.

## The kernels
| Kernel | An interrupt | Interrupts in the window |
|---|---|---:|
| `irqbench-pendsv-switch` | a thread's store pends `PendSV`, whose handler switches the threads | 108 800 |
| `irqbench-systick-poll` | a tick each 160 000 cycles, in a loop that polls a word in memory | 25 |
| `irqbench-systick-wfi` | a tick each 1 600 cycles, which wakes the core from `WFI` | 2 500 |
| `irqbench-systick-preempt` | a tick each 1 600 cycles, which preempts `PendSV`'s handler | 2 500, and 25 of `PendSV` |

## The host instructions per interrupt
| Part | switch | poll | wfi | preempt |
|---|---:|---:|---:|---:|
| the entry (the exception block) | 124 | 119 | 119 | 120 |
| the return (the return block) | 103 | 100 | 100 | 100 |
| the handler, its accesses to memory among them | 259 | 79 | 62 | 92 |
| the program between two interrupts, generated code | 143 | 388 588 | 44 | 4 122 |
| Rust and the engine's stubs | 884 | 8 695 | 1 457 | 955 |
| the whole window over its interrupts | 1 513 | 397 581 | 1 782 | 5 389 |

- **The handler's accesses** to memory run in place, in generated code. Its accesses to the core's own registers go to
  Rust: the last tick of each call stops the timer and clears its pending bit, 1 tick in 100 (1 in 5 of the poll
  kernel).
- **The poll kernel's Rust** is mostly compiling: 7 219 of the 8 695, since 25 ticks share the cost of the first blocks.

**Rust per tick of the preempt kernel,** whose tick is one run's end and one start:

| Part | Host instructions |
|---|---:|
| `CortexM::run_until`'s loop with the engine's run, inlined | 355 |
| the choice of the exception due | 170 |
| the chip's wake-ups, none due, and the run's end from the agenda | 120 |
| the lookup of the block to enter | 60 |
| the entry and the exit stub | 46 |
| the check of the code's key | 43 |
| compiling, over all ticks | 130 |
| the rest | 31 |

**The wfi kernel** takes 502 more, since a tick is three asks of the architecture and two entries of generated code. The
sleep ends the run; the next run finds the core awake under PRIMASK and enters the code; `CPSIE` leaves it, and the
engine asks again and enters the exception. The choice of the exception due is made three times, about 100 each.

**The PendSV switch** takes 1 513, 1 497 before this feature: its store of ICSR passes the cycle of its instruction, and
the ask that follows bounds the run by `SysTick`'s wrap.

## Where a return goes on
The engine's counts over each kernel's whole run:

| Count | switch | poll | wfi | preempt |
|---|---:|---:|---:|---:|
| runs | 3 | 28 | 2 503 | 2 503 |
| entries from Rust, by the lookup of the state's key | 108 894 | 106 | 5 146 | 2 651 |
| ... at a stepping version's boundary | 0 | 0 | 0 | 0 |
| ... at a block that is compiled | 108 890 | 100 | 5 138 | 2 645 |
| ... at a block compiled for the entry | 4 | 6 | 8 | 6 |
| returns and branches that the table missed | 16 | 13 | 11 | 14 |
| ... that compiled a block | 15 | 12 | 11 | 14 |
| ... at a pc inside a stepping version | 0 | 2 | 0 | 1 |

- **A return never enters a version.** It jumps through the table, which holds blocks alone; at a miss Rust looks for a
  block, and compiles one where none starts there.
- **What a miss costs:** a compiled block takes 10 083 host instructions on the average of the poll kernel's 66. It
  comes once per pc, since the block stays.
- **What a hit costs, in the preempt kernel.** The tick lands at one pc of the loop. The return enters the block
  compiled there and runs the loop's last two instructions in 12 host instructions. A loop's turn of 8 instructions
  takes 28.8 in its block, 3.6 per instruction. The version takes 40 for the 6 instructions before the wrap, 6.7 each.

**Why not name the boundaries.** A return to a boundary would save the compile, 10 083 once, and pay about 3 host
instructions more for each guest instruction to the block's end, at every return. With 2 to 20 instructions left that is
6 to 60 a return: the block pays off after about 170 to 1 700 returns to the same pc. On these kernels the most that
naming could save is the three compiles: 20 000 of the poll kernel's 9.9 million, and 10 000 of the preempt kernel's
13.5 million.

**What these kernels don't show.** Their ticks keep step with their loops, so they land at one pc or a few. In firmware
whose ticks drift against its code, a tick may land at any instruction, and each new pc compiles a block: at most one
per instruction of the interrupted code. A thousand such pcs cost about 10 million host instructions once, and their
bytes in the arena. A kernel with a drifting tick would measure it; no benchmark has one.

## What could make a tick cheaper
Findings, not proposals; none is needed for a target.
- **The choice of the exception due** is made twice at a wake-up, once for "does it wake" and once for "is it due":
  about 100 of the wfi kernel's 1 782.
- **A run's end and start** cost about 800, of which the agenda's walk, the clock's arithmetic, and the engine's setup
  run though a wrap changes nothing of the chip. A tick inside one run would save most of it, and would need the engine
  to go on past the core's own event.

## How the numbers were taken
- **The instructions:** `./x bench` runs each kernel's gate build under callgrind and leaves its file and the map of the
  compiled blocks in `target/bench/counts/<kernel>/`. A script summed the file's counts over each block's bytes, and the
  rest by Rust function, over the window's interrupts.
- **The entries:** counters in a scratch copy of the engine, not committed, at the lookup of the state's key
  (`Engine::code_of`) and at a miss of the table (`Engine::fill`), over the whole run of the runner `profile`.
- **A compiled block's cost:** callgrind over the poll kernel's whole run: 665 510 instructions in 66 calls of
  `Engine::compile`.
- The counts are the same under any machine load.

# Milestone: interrupts, the NVIC, the SCB, and SysTick

Status: in planning; drafted with the human, its six questions decided (2026-12-23); the milestone read done and
folded in with the human's answers ([The milestone read](#the-milestone-read)). Builds on main after the connections
milestone (53b89502d). Concept: [concept.md](concept.md). It takes the backlog's `A-nvic-scb-systick` and `irqbench`'s
four interrupt kernels of `A-irqbench-kernels` (the human, 2026-12-23).

## Goal
A core takes asynchronous exceptions. A peripheral's interrupt line, a write of ICSR, and SysTick's wrap each pend an
exception, and the core takes it at the first instruction boundary where it is pending, enabled, and of enough priority,
by the entry, the return, and the tail chain that the [exceptions milestone](../exceptions/README.md) built. The NVIC,
the SCB, and SysTick are the real Cortex-M blocks, at their addresses and with the architecture's rules, but only the
parts this milestone's benchmarks and tests need (the human, 2026-12-23): no simpler controller stands in for them, and
`soc-boot` adds registers to the same blocks. The code is split as the real world is
([Who holds what](concept.md#who-holds-what)): the blocks sit with the architecture that defines them, whose crate
takes the name `sim-arch-armv8m`. The blocks are tested against real hardware, as the instruction set is
([The board's cases](concept.md#the-boards-cases)). The framework gains registers that a core answers itself, whatever
its architecture; interrupt lines reach the core as its inputs, on the signals that the connections milestone built.

Done when:
- the crate of the Armv8-M architecture is `sim-arch-armv8m`; in rustdoc and `specs/architecture/`, "architecture" names
  what the engine is generic over, and "ISA" the instruction set alone;
- a model's interrupt line, wired to the core, pends its interrupt by the NVIC's rule; the core takes the interrupt at
  the first instruction boundary where it is pending, enabled, and of a higher priority than the execution priority
  ([targets](../targets.md#1-what-firmware-can-observe), O3), a handler of lower priority is preempted, and a return
  tail-chains into the next one;
- firmware enables an interrupt and sets its priority through NVIC_ISERn, NVIC_ICERn, and NVIC_IPRn, pends and clears
  one through NVIC_ISPRn and NVIC_ICPRn, pends PendSV and SysTick's exception through ICSR, and sets the system
  handlers' priorities through SHPR1 to SHPR3, each at its address in the System Control Space; an access to a register
  of the three blocks that isn't built is a bus fault ([The parts built](#the-parts-built));
- SysTick counts the processor clock, reloads, sets COUNTFLAG, and pends its exception at its wrap, and a read of one of
  its registers sees the value of the read's instant (O2, O5);
- a core asleep after `WFI` or `WFE` wakes as the architecture says, at the instant of the event (O3);
- the cases recorded on the STM32U575 replay with the board's outcomes: each built register's accesses, the due
  decision, preemption, the tail chain, the return, waking, and SysTick's wraps;
- `irqbench`'s four interrupt kernels ([Benchmarks](#benchmarks)) run in `./x bench` and on QEMU, QEMU with `-icount`,
  and Renode with the same checksums; sim is faster in wall time than each competitor it is compared with, all three
  for the PendSV kernel, QEMU with `-icount` and Renode for the three SysTick kernels; and a profiling run's report on
  them is with the human;
- a window of `sigbench` holds the same instructions on QEMU with `-icount` and on Renode as on sim
  ([sigbench-time-base.md](sigbench-time-base.md));
- `./x bench-reference` has measured the reference file's entries again, on a quiet machine, before the merge;
- the 65 benchmarks of `bench/numbers.toml` stay within 2 %; the ISA vectors, the benchmarks' self-checks, and slicing
  pass;
- `./x gate` passes on the tip.

Out of scope: what [The parts built](#the-parts-built) leaves for `soc-boot`; the bench peripherals' interrupt patterns
and the signal study's interrupt kernels, the rest of `A-irqbench-kernels`, which need an interrupt output of the
competitors' bench device; exclusive accesses to the PPB (backlog `A-ppb-exclusives`); the debug interface (backlog
`A-debug-interface`); host input to a core (backlog `A-host-input`); several cores.

## Features
Proposed; each design note may split or merge them. Feature 0 needs no code of sim and runs beside the others. Feature
1 comes first among the others: they add the SCB, the NVIC, and SysTick to the crate it renames, and the vector
generator depends on that crate (`crates/sim-vectors/Cargo.toml`). Feature 2's spike ran on the board beside feature
1. Feature 2 is two parts, since it is too large for one author: part 2a builds the programs' files, the mode of the
host tool, and the designed programs; part 2b the plan's tables and its generated cases, on 2a's files and beside it,
so that one session records everything and the board is free early (the human, 2026-12-23). Feature 3 is three parts.
Part 3a takes what is due where the engine asks; it has no register and needs nothing of the board. Part 3b, the
core's own registers, needs nothing of the board either, so it is built beside feature 2a. Part 3c replays feature 2's
cases of ICSR and the SHPRs: it builds on 3b and on 2a's format, and runs 2b's cases as they land. Feature 4's note
takes the rule for a frame's load and a vector's load at the core's own registers, which no frame reaches before
NVIC_IPRn is built. Feature 5 follows feature 4: a line wakes a sleeping core, and both change the state and the run
loop. Feature 6 changes the benchmarks' tools alone and runs beside the others; feature 5 corrects `irqbench`'s
reloads with its count of sim's instructions.

| # | Feature | Builds on | Status |
|---|---|---|---|
| 0 | `irqbench`'s interrupt kernels on the competitors: the four kernels of [Benchmarks](#benchmarks) as firmware, each pattern confirmed in open firmware's source and cited at its file and line, as [irqbench.md](../exceptions/irqbench.md#the-kernels) did for the SVC kernels; their lines agreed on QEMU, QEMU `-icount`, and Renode, which have SysTick and PendSV; the vector table's PendSV and SysTick entries weak aliases, so that every existing ELF keeps its bytes; out of `common.BENCHMARKS` until the feature that makes sim run each; nothing of sim ([irqbench-interrupts.md](irqbench-interrupts.md)) | | done |
| 1 | The architecture's crate takes its name ([Who holds what](concept.md#who-holds-what)): `sim-isa-armv8m` becomes `sim-arch-armv8m`, the package, its directory, and every import; in rustdoc and `specs/architecture/`, "architecture" names what the engine is generic over, `Translate`'s implementor with its value and its state, and "ISA" the instruction set alone (the ISA vectors, the ISA tests, `sim::desc::isa`); no code changes beyond names, and the crate isn't split; mechanical, by a script that a later rebase reuses; its note lists the files beyond the code that hold the name: `gamma.toml`, `specs/architecture/`, the backlog's three lines, `FAILED_APPROACHES.md`, and this milestone's files; the designs of built milestones under `specs/planned/` keep it ([architecture-crate.md](architecture-crate.md)) | connections | done |
| 2a | The programs on the board ([board-cases.md](board-cases.md#the-two-parts); [The board's cases](concept.md#the-boards-cases)), after a spike ([report](spikes/board-programs.md)): a case as an assembly file, the files' format, the rules of a program, the program mode of the oracle's host tool, in which the debugger alone runs a case to its BKPT, `inputs`, `record`, and `expect` for the programs, and the designed programs, recorded on the STM32U575; nothing of sim's product crates | 1 | done |
| 2b | What the plan covers ([board-cases.md](board-cases.md#what-the-plan-covers)): the registers' table with its sweep, the table of the manual's statements with its checks, and the generated families of the due decision and of waking, recorded on the STM32U575; nothing of sim's product crates | 2a | done |
| 3a | An asynchronous exception is taken where the engine asks ([asynchronous-exceptions.md](asynchronous-exceptions.md)): a pending exception taken where the engine asks `Translate::execution`, at a run's start and after each exit that changed the state, in place of the exit of a changed state's own call of the rare path; the decision made again at each ask; the entry's common case testing the pending word; the ask after a derived exception's entry ([Taking an asynchronous exception](concept.md#taking-an-asynchronous-exception)); no register: tested through the state's seam, by the pseudocode, and by split runs | 1 | done |
| 3b | The core's own registers, and PendSV ([own-registers.md](own-registers.md)): a load or store of the core at a register of the NVIC or the SCB reaches the architecture with its state ([The core's own registers](concept.md#the-cores-own-registers)); ICSR, its NMI bits apart, and SHPR1 to SHPR3 as views of the exception state, answering as the board did in the spike; `irqbench`'s PendSV kernel in `./x bench` | 3a, 0 | done |
| 3c | The replay of the board's cases ([own-registers.md](own-registers.md#the-replay-feature-3c)): a test binary of the core model that runs each recorded case whose blocks are built and compares its outcome, those of ICSR and the SHPRs passing; the measurement of what the replay alone reaches of 3b's code | 3b, 2a | done |
| 4 | The NVIC ([nvic.md](nvic.md)): exception numbers 16 and up in the exception state and in the entry's and the return's code, each interrupt with its pending, enable, and active bit and its priority; interrupt lines as inputs of the core in the chip's state, with the record of their changes that a line's reaction notes, handed to the pend rule before a run ([Interrupt lines](concept.md#interrupt-lines)); NVIC_ISERn, NVIC_ICERn, NVIC_ISPRn, NVIC_ICPRn, and NVIC_IPRn; the count of interrupts an item of `CortexMChip`, which the chip gives; its board's cases passing, and the lines tested on toy chips whose model drives a line, as the agenda is | 3c | done |
| 5 | SysTick and waking ([systick.md](systick.md)): SysTick with SYST_CSR, SYST_RVR, and SYST_CVR on the processor clock, its wrap pending exception 15 ([SysTick](concept.md#systick)); a core asleep after `WFI` or `WFE` wakes, by SysTick's exception and by a line ([Waking](concept.md#waking)); its board's cases passing; `irqbench`'s three SysTick kernels in `./x bench`, the comparison with the competitors, and the profiling run with its report | 4, 0, 6 | done |
| 6 | `sigbench`'s time base ([sigbench-time-base.md](sigbench-time-base.md)): on QEMU with `-icount` and on Renode the bench clock advances by sim's cycles per instruction of the ELF, measured, in place of one cycle per instruction, so that a window holds the same instructions on every simulator; an example of `sim-model-bench` counts a window's instructions; the rates in a table that the benchmark tests hold current; nothing of sim's product crates, and no ELF | | done |

## The parts built
A part is built whole or not at all: a register that is built answers every access as the architecture says.

| Block | Built | Left for `soc-boot` |
|---|---|---|
| NVIC | the interrupt lines and their pend rule; NVIC_ISERn and NVIC_ICERn; NVIC_ISPRn and NVIC_ICPRn; NVIC_IPRn | NVIC_IABRn, ICTR, STIR, NVIC_ITNSn |
| SCB | ICSR, its NMI bits apart; SHPR1 to SHPR3 | AIRCR, VTOR, CCR, SCR, SHCSR, the fault status and address registers, and the ID registers, as registers |
| SysTick | SYST_CSR, SYST_RVR, and SYST_CVR on the processor clock | SYST_CALIB, the reference clock, deep sleep |
| exception model | exception numbers 16 and up; PendSV and SysTick's exception; waking from `WFI` and `WFE` | priority grouping, the NMI, late arrival, SLEEPONEXIT and SEVONPEND, the Security Extension |

- **A register that isn't built is a bus fault.** An access to an address of the three blocks whose register isn't
  built is a bus fault, as at every address without a model, and so is a write of a built register that asks for a
  part not built, ICSR's PENDNMISET: firmware that needs the part fails at that access, and nothing answers as a stub
  (rule 2 of `AGENTS.md`). The chip answers a privileged access to an unimplemented register as RES0
  [DDI0553 rB.z §B8.2 p.267]; that rule comes with a block's last register. The rest of the PPB has no window, a bus
  fault as today.
- **NVIC_ISPRn and NVIC_ICPRn are built:** a program of the board's cases pends an external interrupt through them.
- **State without a register keeps its reset value:** the fault enables, PRIGROUP 0, and VTOR as the core's
  configuration gives it (`CortexMConfig`, `crates/sim-model-cortex-m/src/lib.rs:42`), as today.
- **No reference clock:** SYST_CSR.CLKSOURCE reads as 1, as the architecture says of a core without one
  [DDI0553 rB.z §D1.2.241 p.1855]. The STM32U585's reference clock, HCLK/8, LSI, or LSE, comes with its RCC
  ([u585-core-config.md](../../hardware/cortex-m33/ref/u585-core-config.md#2-systick-integration-on-the-stm32u585)).
- **The first chip** with the three blocks is the bench machine (`BenchMachine`,
  `crates/sim-model-bench/src/machine.rs`), on which every benchmark runs; no model of the STM32U585 exists yet.

## Measured
Feature 0 (2d091218d, `irqbench`'s interrupt kernels on the competitors): the four kernels print the same lines on
QEMU, QEMU `-icount`, and Renode, and each SysTick kernel in ten runs of ten on plain QEMU; the 359 existing ELFs keep
their bytes ([report](irqbench-interrupts-report.md)). A tick of the poll kernel is 91 400 instructions on both
competitors, against 91 415 estimated for sim, and one of the preempt kernel 1 150 and 1 100, against 1 143. Renode's
SysTick has a period of its reload, not of the reload plus 1. `./x gate` passes on the finished tree (518 s). Design
read twelve findings, with the human's two answers; the author's question on the switch kernel's registers answered by
the lead, ICSR and SHPR3 alone, since feature 3 runs it before SysTick's registers exist; diff read four small
findings, fixed; the diff read built and ran the kernels again. The poll and the wfi kernel's self-check can't tell a
tick lost or counted twice, so feature 5 takes the count of SysTick's exceptions from the board's cases.

Feature 1 (966efab53, the architecture's crate takes its name): the crate is `sim-arch-armv8m`, by a script over
187 files and words by hand in 71 ([report](architecture-crate-report.md)). `./x gate --full` passes on the finished
tree (346 s, 21 checks), and no number of `./x bench` moved. Design read twelve findings, with the human's two
answers; diff read two small findings, fixed; the diff read made the script's tree again and read the words. The
other authors' tests changed in names, in the order of their imports, in the words of comments and messages, and in
one expected output's underline, by the note's rule.

Feature 2a (243ffa5b0, the programs on the board): 29 designed programs in 13 groups are recorded on the STM32U575
by the debugger alone, twice with the same files, and each of the 28 claims holds, on the first record already
([report](board-cases-report.md)). A record with `--all --verify` takes 10 s for its 58 runs. The self-test's four
outcomes, worked by hand, are the board's. The case `frame` took the BusFault, STKERR with the registers unchanged.
Behind the barriers the M33 stacks a later return address than sim: the ISB's behind a store's DSB and ISB, and
the address behind the ISB after `CPSIE`, which is why no outcome holds the stack window. `./x gate` passes on the
finished tree (454 s). Design read 29 findings, none large; diff read ten, fixed; the diff read listed every write
of the mode, none of which reaches flash memory, and recorded once more, with the same expected files byte for
byte. The probe's lock doesn't keep two worktrees of one workspace apart: a second run fails to open the probe.

Feature 2b (b954b9f79, what the plan covers): 692 generated programs join 2a's 29, 721 in all, each recorded twice
with the same expected lines; each of the 689 with a whole claim held it on its first record, the claims committed
before it ([report](board-plan-report.md)). They are the registers' sweep over every word of the five arrays (241),
the due decision (73) and waking (72) with one and with two masks, every interrupt end to end (126), the sixteen
priority levels in 1 024 combinations (64), sequences three deep (54), SysTick's reloads (29), and what changes while
an exception is active (30). `rules.txt` has a line for each of the 81 rules and 52 information statements. A record
of everything with `--verify` takes 342 to 400 s; `results/` and `expected/` take 1.76 and 1.72 MB. The board showed
that a frame's load and an unprivileged access at the core's own registers are refused, and that BFAR keeps the first
fault's address. `./x gate` passes on the finished tree (502 s). Diff read eight findings, fixed, and what it found
uncovered added as programs; it recorded once more with the same expected files, and so did the lead from the
workspace, 721 programs in 379 s, before the board was released. The human asked for the plan to cover in full what
it sampled, which brought it from 220 programs to 721.

Feature 3a (27e7cd4a6, an asynchronous exception is taken where the engine asks): a pending exception that is due is
taken at a run's start and after each exit that changed the state, and the exit of a changed state has no compare,
branch, or call left ([report](asynchronous-exceptions-report.md)). An `SVC` costs one host instruction more: 220,
220, and 227.6 on the three SVC kernels, and 222.4 on their mix. The largest move of a window is
`irqbench-svc-number`'s, +0.29 %; no window outside `irqbench` moves more than 0.02 %, and no stored guest cycle
changed. 26 tests, 16 of which failed before the code. `./x gate` passes on the finished tree (318 s). Design read
nine findings; diff read four small ones, fixed, none in behavior. The diff read broke the code in six ways, and
pended PendSV and SysTick's exception at each of 23 boundaries of a program of its own, whole and cut at every cycle:
each run ended as the run without them. The code leaves the note in four places, each of which keeps the note's rules
([report](asynchronous-exceptions-report.md#where-the-code-leaves-the-note)). One rule has no test that fails without
it, that the exception word is written only where an exception is due: no run reaches a state that tells the two
apart, and the milestone's mutation run sorts it.

Feature 3b (8e4f8a41f, the core's own registers, and PendSV): a load or store of the core at the System Control
Space reaches the architecture; ICSR and SHPR1 to SHPR3 answer as the board did in the spike; a store that makes an
exception due is followed by its entry in the same run ([report](own-registers-report.md)). The turn alone moves no
window, not by one instruction; the finished feature moves one, `membench-registers-writes`, by +1.48 %, a `jmp` in
one write helper whose layout changed, and one try to get it back made two other windows worse and was taken out.
`irqbench-pendsv-switch` runs in `./x bench`: 1 966 host instructions per switch, 698 of them in the choice of the
exception due, made twice, which feature 4 replaces by walks of the set bits. `CODE_BYTES` is 256 KiB; the largest
block takes 159 808 bytes, and 322 752 with its version and the stubs, under three quarters of the smallest arena;
the ISA tests' arena grows by 5.9 %. `./x gate` passes on the finished tree (616 s). Design read eleven findings, two
large, with the human's answers; diff read five, none in behavior, fixed; the diff read tried seven more breakages,
each of which fails a test. The human chose the bound of three quarters after the lead had named one test where the
other way changes 13 places.

Feature 3c (4ce821fa8, the replay of the board's programs): of the 721 recorded cases, the 130 that need the SCB alone
run on the core model, each with the board's whole outcome; the others wait for the NVIC, SysTick, or sleep
([report](replay-report.md)). One difference came up, BFAR, which keeps the first fault's address on the board and
now in sim. The replay alone reaches 111 of 115 regions of the registers' code, 50 of 51 of the turn, and all 40 of
the unprivileged forms' fault. `./x gate` passes on the finished tree (458 s). Diff read six findings, fixed; it
changed 10 576 single expected values, each of which fails the replay by its case's name, and eight things of sim,
of which one passes: a narrow store that writes bits above its width, which waits for the board's next record. The
human confirmed the writable seam, `CortexM::state_mut` behind `testing`.

Feature 4 (89bb1f8c1, the NVIC): the interrupts with their bits and priorities, the lines as the core's inputs, and
the five registers; the replay runs 585 of the 721 recorded programs, the 455 of the NVIC and the line among them,
each with the board's outcome and with no change of the simulator for them ([report](nvic-report.md)). An `SVC`
costs what it did; a PendSV switch takes 1 497 host instructions, 1 966 before, the choice of the exception due 200
of them, 698 before; no window rises, and no stored guest cycle changes. The state takes 960 bytes, 204 before, with
no offset moved, and the first-level data cache's misses of CoreMark, the SVC kernels, and the PendSV kernel fall a
little (the human's question). A line's change takes about 3 090 host instructions to the end of its entry; a
hand-over with no change, 2. `./x gate` passes on the finished tree (397 s). Design read fifteen findings, with the
human's agreement to the public API's words; diff read six, all in docs and comments, fixed; it broke the simulator
in five ways, each of which fails recorded cases by name.

Feature 5 (a1cee68ca, SysTick and waking): SysTick's count from the core's cycles, its wrap as the core's own next
event by which the engine bounds each run, and waking from `WFI` and `WFE`; the replay runs all 721 recorded
programs, each with the board's outcome ([report](systick-report.md)). The three SysTick kernels are benchmarks: per
tick poll 397 581 host instructions, wfi 1 782, preempt 5 389. An `SVC` costs what it did; a PendSV switch takes
1 513 host instructions, 1 497 before, 13 over feature 4's target, which the human accepts as the cost of the
engine's bound and of the access's cycle. No stored guest cycle of an existing benchmark changes; no window is over
2 % against `main`, the largest `membench-registers-writes` at +1.48 %. The state takes 992 bytes. Renode's tick of
the preempt kernel is 3.8 % short of sim's, since its reload steps by 100 instructions (accepted). The profiling
run ([report](profile-report.md)): no return enters a block's stepping version, so the indirect table needn't name
the versions' boundaries; a run's end and next start take about 800 host instructions of a tick. `./x gate` passes
on the finished tree (416 s). Design read nineteen findings, two large; diff read nine, none large, fixed.

Feature 6 (`sigbench`'s time base): on QEMU `-icount` and on Renode the bench clock advances by sim's cycles per
instruction of each ELF, 1.249 to 1.859, and a window then holds sim's instructions within 0.013 % on both, where the
competitors ran 24.9 to 85.9 % more before ([report](sigbench-time-base-report.md)). The six ELFs print their
unchanged lines, and sim's count equals QEMU's and Renode's on CoreMark and `embench-crc32`; no ELF changed. `./x
gate` passes on the finished tree (248 s). Design read twelve findings; diff read four, fixed, two of them tests that
couldn't fail for a rule they cover. In the mix only the window is equal, at its one rate. Every entry of the
reference file but Unicorn's is stale until `./x bench-reference` runs on a quiet machine.

## Benchmarks
- **`irqbench`'s interrupt kernels** (the human, 2026-12-06, [exceptions](../exceptions/README.md#benchmarks)): a PendSV
  context switch between two threads; SysTick at 1 kHz with a `HAL_Delay` poll of a RAM tick, the pattern of the
  backlog's `A-membench-ram-flag-poll`; SysTick at 100 kHz with `WFI` between; SysTick preempting a lower-priority
  PendSV. Each is a benchmark of its own; whether they join the SVC kernels' mix is feature 0's note's. The PendSV
  kernel joins `./x bench` with feature 3b, the SysTick kernels with feature 5.
- **The competitors:** QEMU, QEMU with `-icount`, and Renode run the kernels on their own NVIC, SCB, and SysTick, so
  feature 0 changes nothing of the competitors' bench device. They agree by a self-check, handler counts and a checksum,
  not by guest cycles: the M33's entry timing isn't published, and plain QEMU's SysTick follows host time, so a kernel
  prints no value that depends on where a tick lands.
- **The same work per tick, and plain QEMU for the lines alone** (the human, 2026-12-23,
  [irqbench-interrupts.md](irqbench-interrupts.md#decisions)): each competitor's tick holds the instructions that sim
  executes in one, and plain QEMU, whose ticks are host time, confirms the three SysTick kernels' lines and isn't
  compared on them in wall time.
- **The target** has no number in advance, as for the SVC kernels (the human, 2026-12-08,
  [irqbench.md](../exceptions/irqbench.md#the-target)): sim faster in wall time than each competitor it is compared
  with, then a profiling run, whose report goes to the human. Measured per kernel: the host instructions per
  interrupt, its entry, its return, and its handler's accesses. For orientation only,
  [targets.md](../targets.md#2-the-cost-targets) guesses at most 7 k for a whole timer interrupt.
- **Costs nothing when unused:** the 65 benchmarks stay within 2 %. `irqbench`'s SVC kernels are the ones at risk: they
  run through the entry's and the return's code, 219 to 226.6 host instructions per SVC
  ([exceptions](../exceptions/README.md#measured), feature 5), which features 3a and 4 change: feature 3a adds the
  test of the pending word to the entry's common case, and feature 4 the exception numbers from 16 on. Feature 1 changes
  names alone; its note checks that `bench/numbers.toml` stays current.
- **A return to many pcs:** an interrupt returns to pcs inside blocks. The profiling run measures how often such a
  return enters a block's stepping version at its pc in place of a block compiled from it, and whether the indirect
  table should name the versions' boundaries (the human, 2026-12-08,
  [exceptions](../exceptions/README.md#taking-an-exception)).
- **No kernel takes an external interrupt** (the human, 2026-12-23): the NVIC's lines get their first benchmark from
  the `dma` milestone's interrupt kernels or the bench peripherals' interrupt patterns, with the interrupt output that
  the competitors' bench device needs for them. Until then no number says what an interrupt from a line costs: the
  SysTick kernels measure the entry, the return, and the waking, not the line's path.

## Oracle tests
What decides "done", by the layers of the [test concept](../../architecture/testing.md):
- **The registers, the due decision, and the sequences:** the cases recorded on the board, each a short program
  ([The board's cases](concept.md#the-boards-cases)). Their plan covers the three blocks from the manual's side (the
  human, 2026-12-23): every field of every built register at every width, lane, and privilege, by a sweep generated
  from a table of the registers; every labelled statement of the manual's sections that the milestone builds, its
  rules and its information statements, in a table that names for each the case that shows it, the author's test
  where the board can't record it, or the reason it isn't built; and the due decision's combinations of priorities,
  masks, and modes, by a generated family, with a second one for waking and further ones for every interrupt, all
  sixteen priority levels, and sequences three deep ([board-cases.md](board-cases.md#what-the-plan-covers)).
- **From sim's side:** features 3c, 4, and 5 each measure the code of the blocks that the replay alone reaches, and
  list each region it doesn't with its reason; the milestone's mutation run shows code that a case runs without
  checking it.
- **The exception model:** besides them, model tests against the architecture's pseudocode, which the rare path
  follows with its function names, as the exceptions features' tests do: `PendingExceptionDetails`,
  `ExceptionPriority`, `ExceptionEnabled`, `ExecutionPriority`, `ActivateException`, and `DeActivate`
  ([exception-model.md](../../hardware/cortex-m33/ref/exception-model.md#2-states-enables-priority-model)).
- **What no case records:** the author's tests from the reference notes, each rule at its citation, which the design
  read and the diff read check, each named at its rule in the table of the manual's rules: among them the value of
  SYST_CVR at a read against the time model's cycles, and a line that rises while the core sleeps
  ([the spike](spikes/board-programs.md#what-the-board-cant-record)).
- **Firmware:** the lines of `irqbench`'s kernels as the competitors agree on them (feature 0), checked by the
  benchmark tests' pattern: the verdict, the stored cycles, the fast path on and off, and slices
  ([benchmarks](../../architecture/benchmarks.md#the-benchmark-tests)).
- **Split runs:** a run cut at every cycle ends as one run, the whole state compared
  ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "Coarse run-split tests"): an interrupt is taken at the
  same instruction boundary wherever the runs split. Among them, a line's change and SysTick's wrap at the boundary
  after an `SVC`, after an exit of a changed state, and between a return and its tail chain; and after an access
  that faults and inside an entry that a fault left, where a run ends only as a bus ends it, on a toy chip
  ([Taking an asynchronous exception](concept.md#taking-an-asynchronous-exception)).

Changes of another author's tests, each drafted for the human's agreement (rule 3 of `AGENTS.md`), as the
[exceptions milestone](../exceptions/README.md#measured) did:
- **Feature 1:** the names in every test, the order of its imports, which `cargo fmt` sets anew, the words of its
  comments and messages, and one expected output's underline; no value, no assertion, and no test's name changes
  ([architecture-crate.md](architecture-crate.md#changes-of-another-authors-tests)).
- **Feature 3a:** none: the tests of a pending exception at a mask's change compare outcomes, which stay
  (`crates/sim-arch-armv8m/tests/exceptions/derived.rs:142`); its new test files join their binaries by one `mod`
  line each.
- **Feature 3b:** one comment of a test of the exclusive accesses, on what privilege changes
  (`crates/sim-arch-armv8m/src/translate/runs/exclusive.rs:183`); its values stay. The test of the largest block in
  the smallest arena takes three quarters of that arena as its bound, in place of half
  (`crates/sim-engine/tests/unit/main.rs:1027`). The engine's compile tests gain one line for a case that passes
  (`crates/sim-engine/tests/compile/main.rs:14-17`). The human agreed both
  ([own-registers.md](own-registers.md#decisions)).
- **Every field the state gains**, the implemented priority bits in feature 3b, the interrupts' in feature 4,
  SysTick's and the kind of sleep in feature 5, adds a line to the two literals of the test that names every field
  (`crates/sim-arch-armv8m/tests/unit/reset.rs:30`, `:82`).
- **Feature 4:** the count of interrupts changes no literal and no implementation: it is an item of `CortexMChip`
  with a default, and the state's `active` and `pending` keep their type ([nvic.md](nvic.md#public-api)). Its note
  lists what it does change: two constants of feature 3a's tests that mirror the state's markers, the lines of the
  test that names every field, three helpers that take the state by reference where they took it by value, and a
  new binary of compile tests in the core model's crate.
- **Feature 5:** no literal of `Progress` changes: it gains no field ([systick.md](systick.md#decisions)). The kind of
  sleep is a word of its own, so the tests that compare `ExecutionState::Sleeping` stay
  (`crates/sim-arch-armv8m/tests/unit/power.rs:19-40`, `crates/sim-engine/tests/unit/runs.rs:83`). What it does
  change, agreed by the human (2026-12-24): two tests where a sleeping core stayed asleep and now wakes, the address
  of the test of a register that isn't built, the replay without its waiting, and the mechanical ones
  ([systick.md](systick.md#changes-of-another-authors-tests)).
- **Features 4 and 5:** the replay of the board's cases, feature 3c's, runs the cases that wait for the blocks each
  builds; the replay's set of built blocks gains them.
- **Feature 2b:** two of feature 2a's tests of the plan, agreed one by one: the test of `programs list` counts
  every program of the plan, and the test of the recorded outcomes runs once for each group, its assertions as they
  were ([board-cases.md](board-cases.md#decisions)).
- **Features 3b and 5:** the tool tests that fix the benchmarks' list, its order, and the table of the build lists
  take the kernels each feature adds (`tools/bench/test_membench.py:106-108`, `:322-324`;
  `tools/bench/test_expected.py:16-18`), as they took `sigbench`'s; and feature 0's test that neither interrupt list
  holds a benchmark loses the list that joins (`tools/bench/test_membench.py:253-267`).

## Public API
What a chip's author writes against changes, each item agreed word for word in its feature's note
([process](../../process/README.md#public-api)):
- the name of the architecture's crate, `sim-arch-armv8m` (feature 1);
- a chip with a target over the core's own registers doesn't compile with that core (feature 3b);
- `CortexMChip` gives the core's count of interrupts and names the core's interrupt lines in the chip's state, each
  with a default; a chip wires a model's output to a line by the connection `Line<T>`, which carries the core's
  reaction, one connection for each interrupt's number (feature 4; agreed word for word,
  [nvic.md](nvic.md#public-api));
- none of feature 5: the cycles to the core's own next event are a crate interface, not a field of a run's
  `Progress`, which the milestone had planned (the human, 2026-12-24).

Crate interfaces: `Translate::execution` may take what is due, and a block's raise gains the exit of a changed state
at an address in a register (feature 3a); `Translate` gains the core's own registers (feature 3b). `Core` gains the
hand-over of the lines' record from the chip's state to the architecture, and `Translate` the item it calls (feature
4). `Translate` gains the cycles a run spent (feature 5). The programs' format and the program mode of the oracle's
host tool are the hardware oracle's (feature 2).

## Beside this milestone
- The `dma` milestone is planned on the same base, on the branch `dma`. Its feature 4 moves the bus out of `Core`, and
  its interrupt kernels wait for this milestone's interrupts on `main` (the human, 2026-12-19). Both milestones change
  `sim-engine`'s access helpers and `CortexM::run_until`; the one that lands second rebases, and feature 1's script
  renames what the other added.
- The `dma` branch's first feature moves the exceptions milestone's built design to `specs/architecture/exceptions.md`
  and its section on the NVIC to `specs/planned/interrupts.md`. This milestone's files take that section over at the
  rebase, and their links into `specs/planned/exceptions/` follow the move.

## The milestone read
On the draft, before its first commit (2026-12-23): nine findings, folded in.
- **Two changed mechanisms of the concept, with the human's answers** ([concept.md](concept.md#decisions)). A decision
  of what is due, or a raised cause, can sit in the state when a run ends, and nothing looked at an interrupt of
  higher priority that pended at that boundary: the decision is made again at each ask, a raised cause's block tests
  the pending word, and the engine asks after a derived exception's entry
  ([Taking an asynchronous exception](concept.md#taking-an-asynchronous-exception)). Nothing recorded which lines
  changed or rose, so the hand-over was a scan and lost a rise: a line's reaction notes a record of them
  ([Interrupt lines](concept.md#interrupt-lines)).
- **Seven others:** the order of features 2 and 3, and of 4 and 5; the tests of other authors that the features touch;
  the pending test of the changed state's exit, which goes with its call; NVIC_ICPRn under a high line; the cycle of
  SysTick's COUNTFLAG; the files of feature 1's rename.

## Files
- [concept.md](concept.md): the design the features share, and its decisions
- [irqbench-interrupts.md](irqbench-interrupts.md): feature 0, `irqbench`'s interrupt kernels on the competitors
- [irqbench-interrupts-report.md](irqbench-interrupts-report.md): feature 0's report, the patterns' sources, the
  kernels' disassembly, the reloads, and the runs
- [architecture-crate.md](architecture-crate.md): feature 1, the architecture's crate takes its name
- [architecture-crate-report.md](architecture-crate-report.md): feature 1's report
- [rename-arch.py](rename-arch.py): feature 1's script, which a rebase runs again
- [asynchronous-exceptions.md](asynchronous-exceptions.md): feature 3a, an asynchronous exception is taken where the
  engine asks
- [asynchronous-exceptions-report.md](asynchronous-exceptions-report.md): feature 3a's report
- [own-registers.md](own-registers.md): features 3b and 3c, the core's own registers with PendSV, and the replay of
  the board's cases
- [replay-report.md](replay-report.md): feature 3c's report
- [board-cases.md](board-cases.md): features 2a and 2b, the three blocks' cases on the board
- [nvic.md](nvic.md): feature 4, the NVIC
- [nvic-report.md](nvic-report.md): feature 4's report
- [systick.md](systick.md): feature 5, SysTick and waking
- [systick-report.md](systick-report.md): feature 5's report
- [mutants-report.md](mutants-report.md): the milestone's mutation run, its survivors sorted
- [profile-report.md](profile-report.md): the profiling run on the four interrupt kernels
- [board-cases-report.md](board-cases-report.md): feature 2a's report
- [board-plan-report.md](board-plan-report.md): feature 2b's report
- [sigbench-time-base.md](sigbench-time-base.md): feature 6, `sigbench`'s time base, the same work per event
- [sigbench-time-base-report.md](sigbench-time-base-report.md): feature 6's report
- [spikes/board-programs.md](spikes/board-programs.md): feature 2's spike, programs on the board that the debugger
  alone runs, with [its programs and its host tool](spikes/board-programs/README.md)
- [spikes/instructions/](spikes/instructions/README.md): the scripts that count a window's instructions on QEMU
  with `-icount` and on Renode, which features 0, 5, and 6 measure with

## Deferred
- The parts left for `soc-boot` ([The parts built](#the-parts-built)), the backlog's `A-scs-rest`.
- The bench peripherals' interrupt patterns T, C, T3, G, I, and J ([benchmarks.md](../benchmarks.md)) and the signal
  study's interrupt kernels (`specs/planned/connections/signal-report.md` at `caefe55d3`).
- The rule for a pulse on a line shorter than a processor clock cycle
  ([exception-model.md](../../hardware/cortex-m33/ref/exception-model.md#14-interrupt-lines-nvic-inputs), "Pulses";
  the old rule's text stands at 6633de41b, "Pulses, and which side an edge falls on").
- The late arrival of an asynchronous exception during an entry, until item 3 of the
  [capture queue](../../hardware/capture-queue.md) says what the M33 does.
- The instructions that the M33 executes between a write that makes an exception due and its entry: one to four where
  no barrier follows, and none behind a DSB and an ISB, for a write of the System Control Space and, with a read back
  before them, for TIM6's line ([the spike](spikes/board-programs.md#what-a-program-must-wait-for)). Sim takes the
  exception at the first boundary, which the architecture allows: it fixes the boundary only behind a context
  synchronization event [DDI0553 rB.z §B8.3 p.268, §B3.32 p.145]. The board's cases put the barriers there.
- What depends on the board's cycles: the value of SYST_CVR at a read against the M33's own timing, with item 2 of the
  [capture queue](../../hardware/capture-queue.md).
- SysTick's reference clock, a clock of the chip's: it needs instants beside the core's cycles.
- Exclusive accesses to the core's own registers (backlog `A-ppb-exclusives`): until then one behaves as any
  exclusive access.
- The cost classes of the entry and the return, the Cortex-M4's until a capture gives the M33's.

## Decisions
The human's, 2026-12-23; the concept's are in [concept.md](concept.md#decisions):
- The NVIC, the SCB, and SysTick are built as the real Cortex-M blocks, only the parts the milestone needs; no simpler
  interrupt controller stands in for them.
- The milestone takes `A-nvic-scb-systick` and `irqbench`'s four interrupt kernels of `A-irqbench-kernels`.
- NVIC_ISPRn and NVIC_ICPRn are built. Why: a program of the board's cases pends an external interrupt through them.
- An access to a register of the three blocks that isn't built is a bus fault, and so is a write of a built register
  that asks for a part not built. Not a read of zero with writes ignored, which would answer as a stub; not a stop of
  the simulation, which needs a stop reason that no core has.
- No benchmark of this milestone takes an external interrupt. Not pattern T, one bench timer at 100 kHz with `WFI`
  between, here: it needs an interrupt output and timed events in the competitors' bench device, which the `dma`
  milestone's interrupt kernels need too.
- On the three SysTick kernels, plain QEMU confirms the lines and isn't compared in wall time, and each competitor's
  tick holds the instructions that sim executes in one ([irqbench-interrupts.md](irqbench-interrupts.md#decisions)).
  Why: plain QEMU's ticks are host time, and a window is the same work on every simulator.
- `sigbench`'s events hold the same work on every simulator, as `irqbench`'s ticks do, and this milestone fixes it,
  feature 6. Not a backlog line. Why: a competitor executes 1.25 to 1.86 times sim's instructions in a window today.
- The reference file is measured again once, at the milestone's end and before its merge, not after each feature.
  Its entries are stale since feature 6 changed the competitors' bench device, and sim's go stale with every feature
  that changes sim's code.
- The board's cases cover the three blocks from two directions ([Oracle tests](#oracle-tests)): from the manual's
  side by the registers' sweep, the table of the manual's numbered rules, and the family of the due decision; from
  sim's side by the code that the replay alone reaches, measured in features 3c, 4, and 5, and by the milestone's
  mutation run. No check joins the gate. Why: hand-picked programs don't show that everything is covered.
- The backlog's lines say what this milestone takes and leaves: `A-nvic-scb-systick`, `A-irqbench-kernels`,
  `A-membench-ram-flag-poll`, and `A-hw-capture-design` each with its note, and `A-scs-rest` for the parts left.
  Feature 1 renames the crate in the three lines that hold its name.

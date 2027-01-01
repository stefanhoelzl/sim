# Milestone: DMA, masters beside the core

Status: building; the milestone read's findings decided by the human (2026-12-19). Builds on main (e72bc3187), rebased from a2689f746 when the floating-point milestone merged. Concept: [concept.md](concept.md); for what replaces features 6a, 6b, and 7, [interceptors.md](interceptors.md).

## Goal
The framework supports bus masters beside the core, and their transfers are exact against the time model at close to
copy cost: a transfer between plain memory runs no code per unit, and the framework moves its bytes when something
observes them or when it ends. An access has a master, a target, and any number of interceptors, models on its way that configure
at run time the ranges they act on ([interceptors.md](interceptors.md)); the milestone builds of them what a DMA
needs. The milestone is framework work; its users are `BenchDma` on the bench machine and the test DMA.

Done when:
- the machine owns the bus, and a DMA issues transfers on it beside the core;
- a lazy transfer's host instructions grow with its length only by the copy, and a CPU read of its output at any
  instant sees exactly the units written by then;
- an eager transfer runs each unit at its instant, with the effects of the callback it reaches;
- a DMA whose channels contend for its accesses, one per slot over the whole controller, is supported: a channel's
  pace changes where another starts or stops, eager and lazy, shown on a test DMA that contends;
- with lazy transfers off, every transfer eager, firmware makes the same observations;
- an interceptor configures its ranges at run time, and an access of any master to such a range first calls the
  interceptors of its address in the chip's order;
- a model with lazy state writes one catch-up and never calls it;
- while no interceptor has a range configured in a memory, the generated code serves that memory inline;
- a write by a DMA into translated code takes effect at the core's next instruction;
- `dmabench` runs in `./x bench` and on QEMU with `-icount` and Renode with the same checksums;
- `membench-registers` rises by at most 7.5 % against feature 4b's tree (3ed21a613), the base the limit was set on;
  every rise over 2 % against `main` is named at the merge, `membench-registers`' own about 11 % with its parts;
- `./x gate` passes on the tip.

## Features
Proposed; each design note may split or merge them.

| # | Feature | Builds on | Status |
|---|---|---|---|
| 1 | The earlier milestones' design out of `specs/planned/` ([note](docs-move.md)): memory-access, exceptions, ci, and mutants, as the process's milestone end asks and connections did; the built design to `specs/architecture/` and the crates' rustdoc, checked against the code, every citation moved, the evidence cited at the commit before the move; the human agrees the new `specs/architecture/` text | | done (2a9d47216) |
| 2 | The DMA patterns of open firmware: a study of their source ([note](dma-profile.md)), each pattern confirmed and cited at its file and line, with its counts: buffer accesses while a transfer runs (polls on the output, writes to the source ahead of the channel), transfer lengths, memory to memory against paced by a peripheral, how completion is observed (the TC interrupt, a poll, BNDT), circular and linked-list use, DMA buffers beside the stack and hot data, and DMA2D's fills, blends, and conversions in graphics libraries and STM32CubeU5's examples; its report agreed by the human; nothing of sim, so in parallel with 1, 4, and 6 | | done |
| 3a | Clock to clock ([note](clock-to-clock.md), [spike](spikes/clock-translation.md)): a model asks for its own clock's count at an access, and the framework translates the core's cycle to it by the two clocks' ratio and offset, computed once per pair and anew when a clock changes, with no instant formed; public API: `Access::instant` answers an `AccessInstant`, not computed yet, which `Edges::count` takes as it is, so a model's `edges.count(access.instant())` stays as written; wake-ups and the agenda stay on instants; its test: no result changes | 2 | done (14204768b) |
| 3t | The speed comparison per benchmark ([note](speed-comparison.md)): `./x bench REF` and the gate's speed line skip only the benchmarks whose ELF changed, report the rest, and list the skipped, a changed one's old and new numbers side by side; a tool change with its tests | | done |
| 3b | Guest time for `membench`'s peripherals ([note](membench-guest-time.md)): `BenchFlag`, `BenchCounter`, `BenchFifo`, and `BenchPort` read the board's clock, the guest's time, in the C model and in sim, in place of a count of accesses; the register kernels retuned to the same accesses per event; the poll counts out of the expected output, the checksums unchanged; `membench-registers` leaves plain QEMU and Unicorn; the mix's rise under 5 % by 3a's translation; every bench peripheral, built and planned, at its slot in one window; no file moves; each changed test the human's approval | 3a, 3t | done (0f777c49b) |
| 3c | One bench board ([note](bench-board-one.md)): one way to write a bench peripheral, for the C model and for sim: one interface, a file per peripheral on 3b's slots, one set of hand-worked cases each; `specs/architecture/bench-board.md` by peripheral; no expected value, stored cycle count, or ELF changes; `membench-registers`' rise under 5 % with 3b's | 3b | done |
| 3d | The bench DMA on the competitors ([note](dmabench-device.md)): `BenchDma` with eight channels, a line per channel, its 2D unit with the ninth, bursts, lists with an owner bit, and the FIFO's idle event with the tenth, on 3c's interface, from [the register specification](../../architecture/bench-dma.md) the human agrees; QEMU's device (the AN505's free interrupt inputs, a virtual-clock timer, the core's address space) and Renode's (virtual time, scheduled events, the guard of [its spike](spikes/renode-interrupts.md)); a counter of bytes moved; a probe firmware on both, which also measures the guard with a line held high; [what each needs](dmabench-competitors.md); nothing of sim's engine | 3c | done |
| 3e | `dmabench`'s kernels ([note](dmabench-kernels.md)): the ten kernels of [the study](dma-report.md) (`copy`, `message-irq`, `message-poll`, `ring-in`, `ring-out`, `periph`, `list`, `2d-poll`, `2d-irq`, `head`) and their mix, its shares the bytes moved, each in the form firmware has, the same output on QEMU with `-icount` and Renode at one bench cycle per instruction; the 2D buffers shrunk to Renode's RAM; outside the benchmark list until feature 5; the worst cases no firmware has are correctness tests of features 6 and 7, not kernels | 3d | done |
| 4a | The bus out of the core ([note](bus-owner.md)): `TrackedBus` owns a chip's bus and the tracking of the code translated from it, `CortexM` holds it, `Core` has no way to it, and `Translator::run` takes the core and the bus; two cores in turns on one bus; no behavior, expected value, stored cycle, or ELF changes; the windows within 2 %; public API: `Core::new`, `TrackedBus`, `Translator::run` | 1 | done |
| 4b | The masters ([note](masters.md)): a chip lists its masters (`Chip::MASTERS`), a master's wake-up returns one transfer at a time (`Step`), the bus makes it and hands the answer back, and a master's stores reach the core's code tracking through the wake-ups' record; a test master on a toy chip; public API: `Chip::MASTERS`, `Master`, `Step` | 3b, 4a | done |
| 4c | A faulted load patches no exit ([note](faulted-load.md)): a load that faults, or that completes after host code left an output pending, patched the exit an earlier store left, in an arena flushed since: a wild write, on `main` too, which no chip of the repository reaches until `BenchDma` stores into RAM; a faulted access patches no exit, and a flush forgets the exit | 4b | done |
| 5a1 | The cost of a unit in the bus ([note](eager.md)): a master's and a model's functions and connections as constants, deliveries only where an output was set, each store tested against the code, one wave form, one wake loop, one agenda descent per instant; a test DMA whose channels contend and take their requests through request lines | 4b, 4c | done |
| 5a2 | The cost of a unit in the engine ([note](eager-engine.md)): a sleeping core's wake-ups without the engine, the quick path for every watched target without bytes, and loads with no exit for a wake-up | 4c, 5a1 | done |
| 5b | `BenchDma` in Rust ([note](bench-dma-model.md)): the bench DMA on the bench machine to [its specification](../../architecture/bench-dma.md), every request through a request line, the bench machine's first interrupt lines into the core, the 2D unit eager, checked against the C model by seeded traces; `membench-registers`' mix may rise by 7.5 % | 3d, 5a2 | done |
| 5c | `dmabench` in the benchmark list ([note](dmabench-list.md)): `common.BENCHMARKS` and `./x bench`, the bench clock's rates measured without sleep and exception entries, sim's stored cycles and expected lines, the counts that data fixes compared with the competitors' | 3e, 5b | done |
| 5e | The outputs of a master's call ([note](master-outputs.md)): the bus finds out which outputs an operation set by a cold branch for each connection, so a unit of `BenchDma` costs under 2 000, 2 800, and 3 900 host instructions in `periph`, `message-irq`, and `message-poll`; the order of an output before the transfer its call returned stays | 5b | done |
| 5d | A stop wakes through its instant ([note](stop-wakes.md)): a run that ends by a stop first runs the wake-ups due up to the stop's instant and hands the lines over, as a run that ends at its deadline does and as hardware does; today a unit due during the stopping instruction is missing at the halt | 5a2 | done |
| 6a | Watches in the bus ([note](watches.md), [concept](concept.md#watches)): a range of plain bytes whose accesses first run a catch-up; the table of watches, the set and what it refuses, a range in a target with a callback, a model, or a connection to it, but for an input in a flash; the turn, which says how far a catch-up goes at an instant; a lazy master's whole target watched while it has a lazy transfer; every catch-up of the bus's own, before the lazy master's wake-up, a flash's write callback, another master's transfer, a delivery's reactions, and for host code; the conflicts of one master's transfers; tested by an enumeration of who acts at a unit's instant; its user a test master; no public API | 5d | stopped |
| 6b | Watches in the engine ([note](watches-engine.md)): the core's loads, stores, fetches, and exception frames meet the watches by the check that each access makes already, whose limit a chip with a lazy master reads from the context, 0 while a watch stands, so that every plain access takes the helper, which tests the watches; a chip with no lazy master keeps its immediates; a fetch from an output turns its transfer eager; the core's cells of the enumeration, and random programs against the eager run; public API: none for a peripheral's author, a field of `Layout` and `BlockOut::limit_at` for an architecture's | 6a | stopped |
| 7 | Lazy transfers: the transfer description, `Progress`, the catch-up, the buffer of units in flight, the transforms; translated code under an output discarded at the start; a fetch from an output turns its transfer eager ([watches](watches-engine.md)); the worst cases no firmware has, and NimBLE's CCM, as correctness tests; the schedule planned anew where a contending channel starts or stops, on the test DMA; `BenchDma` lazy where its endpoints are plain; public API: `Transfer`, `Progress`, `done`, `transform` | 5, 6b | stopped |
| 8 | The spike of the general path ([concept](interceptors.md#the-spike-before-the-design)): the ranges of a target as data of the bus, not constants of its code, and on each page the test of what an interceptor whose window is everything configured; measured on `membench-registers`, `sigbench`, and `irqbench`, in host instructions and host cycles; it reports, and the human sets the bound; no product code | 5e | done ([report](spikes/interceptors/general-path.md)) |
| 9 | Interceptors in the bus: a chip's list of interceptors, each with its place in the order; a range configured at run time, for reads, writes, or both, whose access by any master first calls the catch-up and passes; the page's mark in the route's entry and a bus's own table from its first change; a lazy model's catch-up, called before the model's own functions, before an access to a range it configured, and when control returns to host code, with the turn; its user a test DMA on a chip without a map, the core's accesses through the helper only until feature 10; a spike of the walk, a callback, and a range's set and release, before the interface is fixed; public API: the interceptor's interface ([note](interceptors-bus.md)) | 8 | done |
| 10 | Interceptors in the engine: on a chip that lists an interceptor each inline access compares with a limit read from the context, which a change of a configured range writes, so that an access above it takes the helper and the walk; a chip that lists none keeps its immediates ([the measured forms](spikes/watches/forms.md)); the exception frames' and the small ranges' routines' tests with them; public API: none for a peripheral's author, the limit's place for an architecture's ([note](interceptors-engine.md)); it also fixes what listing an interceptor costs the eager transfers | 9 | done |
| 11 | Lazy transfers ([note](lazy-transfers.md)), in the described form: a master hands the framework a plan of a transfer, its ranges, its units, and its clock; `Transfers` decides lazy or eager, sets the ranges, and moves the units due at a catch-up, a plain copy by itself and every other unit by the master's transform; the order of one instant with its enumeration ([watches.md](watches.md)); code fetched from a lazy transfer's output runs one instruction at a time while it stands; the worst cases no firmware has, and NimBLE's CCM, as correctness tests; the contending test DMA; `BenchDma` lazy where its endpoints are plain; feature 9's two slow cells split; `View::is_intercepted` deleted; public API: `TransferPlan`, `Transfers`, and `Bytes`' copies | 10 | done |
| 12 | Profiling for optimizations (the human, 2026-12-31): a profile of what the milestone added to the register path and to an eager unit, `membench-registers` about 11 % over `main` (guest time 3.5 points, the bench DMA and its lines 3.6, an interceptor listed 3.0, the lazy transfers 0.5), to find optimizations, each measured; the mutation run of the milestone's last feature ([note](optimizations.md)): the register offset by a mask, the agenda's nodes as numbers with a walk that ends early, a plain leaf for a master's transfer into a memory, a `cold_path` in place of the fragile mark in the signals, and the page table by a pointer in the engine's context | 11 | built; the mutation run open |

No chip's DMA model is part of the milestone, neither GPDMA1 nor DMA2D: no STM32 peripheral exists yet, and they
come with the chip's peripherals. The concept's examples of them shape its interfaces
([Transforms](concept.md#transforms)). The `Model` transform's user is `BenchDma`'s 2D unit; if the study drops the
2D phases, the `Model` transform leaves feature 11 with them.

## Measured
Feature 1 (2a9d47216): the built design of memory-access, exceptions, ci, and mutants in `specs/architecture/` and the
rustdoc, agreed by the human; `./x gate` passes (427 s), 0 of 65 benchmarks rising over 2 %, the firmware ELFs
unchanged. Design read thirteen findings with the human's four answers; diff read five findings, fixed, and one
citation the lead fixed at the squash. The QEMU and Renode entries of `bench/reference/reference.json` are stale with
their keyed files' comments and run again before the merge. Agents' time from 2026-12-19 13:00 UTC
(tools/session-timing.py, the milestone's design included): the lead 4.0 h, the reviews 2.5 h, the author 0.9 h,
other subagents 11.4 h of wall time.

Feature 3t (9dec51016): the speed comparison skips only benchmarks whose ELF changed; design read eleven findings,
diff read one, fixed. Feature 3a (14204768b): a model counts its clock from the core's cycle, the core's clock the
identity by its value; `sigbench`'s kernels -1.81 to -6.74 % in host instructions, its mix -5.92 %,
`irqbench-pendsv-switch` +0.33 %, `membench-registers` 0.00 %; no expected value, cycle, trace, or ELF changes;
`./x gate` passes (377 s) with 3t. Design read fourteen findings; two diff reads, seven and four findings, a wrong
count for a state moved to a core behind it among them, fixed.

Feature 3b (0f777c49b): every bench peripheral at its slot, `membench`'s on the guest's time; the move alone keeps the
14 ELFs' output and cycles; 12 of 13 checksums stay, `timebase`'s changes with its self-check; all 14 ELFs pass 5 of 5
runs on QEMU with `-icount` and Renode. Host instructions against 14204768b: the mix +3.80 %, `poll-short` +4.73 %,
`poll-long` +4.58 %, `status` +2.06 %, `timebase` +7.20 % (accepted), `sigbench` +0.91 %. Not taken: dropping the end
check of a callback range that ends at its window's size, which measured the mix -4.0 % and `timebase` -0.3 %, with
two gaps ([the note](membench-guest-time.md#risks)). The 16 reference entries of plain QEMU and Unicorn are gone,
306 are stale until the milestone's end. Design read ten findings; diff read six, all stale text, fixed.

Feature 4a: `TrackedBus` owns a chip's bus and the tracking of the code translated from it; no expected value, cycle,
trace, or ELF changes; the generated code is the same on every benchmark, and the one window over 0.25 % is
`irqbench-pendsv-switch`, +1.32 %, accepted; `./x gate` passes (402 s), memcheck 939 of 939. Design read seven
findings, the first of which put the tracking into the bus's owner; diff read five, among them a helper of the
engine that held references across a jump into another, older than the feature, fixed.

Feature 3c: one bench board, a file per peripheral in the C model and a module per peripheral in sim; no ELF (379
hashes in five builds), stored cycle, rate, expected line, or trace changes; the old models and the board agree
over 15 rates of 2 000 000 accesses, and all 14 ELFs pass 5 of 5 runs on QEMU with `-icount` and Renode. sim's mix
of `membench-registers` stands at +3.54 % against the state before 3b. On the competitors an access of `membench`'s
mix costs 6.51 ns against the old models' 4.57 in the driver, after the diff read's fix (15.73 as first built).
Design read eleven findings; diff read five, fixed. `./x gate` passes with 4a (1 785 s on a loaded machine): 0 of 55
rise over 2 % against `main`, 14 with another ELF.

Feature 4b: a chip lists its masters, and a master's wake-up returns one transfer at a time; no window moves by
more than 0.25 %, the generated code the same on every benchmark, so a chip that lists none pays nothing; a unit of
the test master costs 989 host instructions, the run's end included, feature 5's baseline. `./x gate` passes with 3c
(635 s), memcheck 941 of 941. Design read eleven findings; diff read six, a missing test of a master that its own
output arms among them, fixed.

Feature 3d: `BenchDma` and what `BenchFifo`, `BenchCounter`, and `BenchPort` gain, in the C model, on QEMU with
`-icount` and on Renode, with the probe; all 52 hand-worked cases are C tests, no ELF's loaded segments change (379
hashes), and the 14 ELFs pass 5 of 5 on both hosts. The probe: an interrupt reaches its handler 0 instructions late
on QEMU in every case; on Renode 0 awake or asleep, up to 19 where an unmasked sleep starts with it pending, up to
327 where the line rises in the start's own block. Renode's virtual time alone was behind at up to 0.1 % of the
accesses, by up to a quantum: the instant is the instruction count plus the time slept, 0 differences. The guard
only while the core sleeps: a line held high costs 1.06 times, where the first form cost 160; a core asleep between
interrupts every 1 000 instructions 1.70 times. Design read's findings in; diff read seven, fixed, a wrong time
after a machine reset on Renode among them. `./x gate` passes with 4b (516 s).

Feature 5's prototype (the notes of 5a1 to 5c, evidence in `spikes/eager/`): a beat of `BenchDma` paced by request
lines costs 1 912, 2 636, and 3 733 host instructions in stand-ins of `periph`, `message-irq`, and `message-poll`
after the cuts, where the first form on 4b cost 3 396, 4 330, and 5 843; targets 2 000, 2 800, and 3 900, estimates
until 3e's kernels exist. A request by reading another model's state cost 1 444, 1 320, and 2 423 and was dropped:
a model's state is internal. `sigbench`'s mix falls by 34.8 %; `membench-registers`' rises by 4.57 %.

Feature 4c: a faulted access patches no exit, and a flush forgets the exit a store left; of 68 cases, each in its own
process, 20 crashed before (on `main` too) and none does now; memcheck reported the invalid write in each and passes
1 012 of 1 012; the generated code of every benchmark is the same. A load that changes code by an output that host
code left pending is memory-safe but not exact, a stated limit with a backlog item. Design read six findings, a
third stale use among them; diff read three, wording. `./x gate` passes (500 s).

Feature 3e: the ten kernels and their mix as firmware, their lines computed without a DMA; each prints its line 5 of
5 on QEMU with `-icount` and on Renode. The mix is 1 711 320 bytes in 693.7 M bench cycles, 4.34 s, every share
within 0.57 points of the study's, 153.9 KB of RAM. Every call's checksum must equal the one before; the three tick
kernels have their ticks fixed by structure at rates from 1 to 2.5. What no check covers is in `benchmarks.md`, by
kernel in bytes. Awake instructions per call agree between the two hosts within 0.3 %. No existing ELF's loaded
segments change (379 hashes). Diff read eight findings, fixed. `./x gate` passes with 4c.

Feature 5a1: a unit of the test master costs 907 host instructions, where it cost 989, and a unit of the contending
test DMA 2 020, 1 827, and 1 786, where it cost 2 621, 2 366, and 2 309; the generated code of every benchmark is the
same and no window rises; `sigbench`'s mix falls by 14.40 %, `irqbench-systick-wfi` by 3.51 %. A target with more
than 64 connections from it commits a few that change nothing: a limit on cost, the human's (2026-12-27). Design
read thirteen findings with 5a2's; diff read four, fixed. `./x gate` passes with 3e (1 295 s on a loaded machine).

Feature 5a2: a unit of the test master costs 941 host instructions (limit 950), the contending DMA's 2 008, 1 812,
and 1 771; the generated code of every benchmark is the same and no window rises; `sigbench`'s mix falls by 24.1 %,
35.1 % since 4b; `irqbench-systick-wfi` by 0.06 %. A watched counter's write costs 143 to 234 host instructions a
loop's turn, where it cost 211 to 300. Memcheck 1 388 of 1 388. Design read fourteen findings; diff read six, fixed.
`./x gate` passes with 5a1. `agenda.md`, at 458 lines, is split at the milestone's docs move (the masters and the
loop of wake-ups as its second file), the human's decision (2026-12-28).

Feature 5d: a run that ends by a stop wakes through the stop's instant; on 32 random chips with halts and line drives
26 differed in slices before; a line that host code lowers at a halt stays low, where an earlier change was delivered
after a later one. The generated code of every benchmark is the same, the largest rise of a window 40 host
instructions; a halt with its resume costs 633 host instructions, where it cost 551. Design read five findings;
diff read two, wording. Its author's `./x gate` passed; on the squashed tree, the same code with the notes, five runs
failed in the 300 ms watchdog alone, in tests of crates it doesn't touch.

The watchdog's timeouts (2026-12-28): under the gate's own load this machine's processor reaches its thermal limit
within seconds; with two tests on a core and the clock lowered, a test of `stops::flags` that takes 0.08 s of CPU
alone takes 0.20 s after 73 s of 16 at once, and rising, 0.13 s at 8 at once; it takes 0.081 s on `main` and 0.093 s
here. The human accepts a gate run whose only failures are these timeouts in tests the feature doesn't touch.

Feature 5b: `BenchDma` in Rust with the 2D unit, the ten lines, and every request through a request line; 62 new
hand-worked cases with the specification's values; 128 seeded traces of 38 783 operations made by the C model replay
with no difference, and 4 500 of a wider driver in the diff read; `dmabench`'s eleven ELFs print their lines on sim.
`membench-registers`' mix rises by 3.61 % (limit 7.5 %), `-items` by 40.8 %, `-timebase` by 6.4 %; the generated
code of every benchmark is the same. A unit costs 2 067, 2 885, and 4 005 host instructions in `periph`,
`message-irq`, and `message-poll`, 3 % over their targets of 2 000, 2 800, and 3 900: feature 5e. Design read twelve
findings; diff read six, fixed. Its author's gate passed at 8 test threads; on the squashed tree the gate's failures
were the watchdog's and six links of a note in progress.

Feature 5c: `dmabench` in the benchmark list and `./x bench`, 80 ELFs in the gate's build; the bench clock's rates
over the awake cycles, 1.397 to 1.995 for its eleven ELFs; each ELF prints its line on sim, whole and sliced, and 5
of 5 on QEMU with `-icount` and on Renode; the counts that data fixes equal the C model's. Six ELFs miss the 1 %
between a competitor's awake instructions and sim's, in sim's favor: `message-poll` 5.3 %, `message-irq` 4.0 %, the
mix 2.0 %, `copy` 1.7 %, `head` 1.6 %, `2d-poll` 1.4 %: one averaged rate can't fit a kernel's spin and its
computing; the human accepted it as a stated limit (2026-12-28), named beside the reference numbers. `./x bench`
takes 78 s, where it took 75. The reference file lacks 33 entries (the eleven ELFs on sim, QEMU with `-icount`, and
Renode), and every entry it holds is stale: one `./x bench-reference` at the milestone's end. Design read ten
findings; diff read six, fixed. Its gate's only failures were the watchdog's.

Feature 5e: the bus finds the outputs an operation set by a cold branch for each connection; a unit costs 1 958,
2 732, and 3 853 host instructions in `periph`, `message-irq`, and `message-poll`, under the targets of 2 000,
2 800, and 3 900, where it cost 2 067, 2 885, and 4 007; the ten kernels' windows fall by 2.0 to 6.4 %. The
generated code of every benchmark is the same; eight `membench` windows rise by 8 to 24 host instructions, by where
the linker puts the data. Design read five findings, a simpler form among them, which the human took; diff read
three, wording.

Features 6a, 6b, and 7 are stopped (the human, 2026-12-30). The caches' work found that a cache needs to watch ranges
too, in another form, and the human wants one general form: models that hook into memory accesses, where a DMA
catches up, a cache adds stall cycles, and another model changes an access's attributes or refuses it. Features 6
and 7 are what such a form replaces, so they aren't built here. Their notes, prototypes, and reads stay as its
evidence, replaced as designs by features 8 to 11: the order of one instant and its 22 968 cells ([watches.md](watches.md)); every way a core's inline access
reaches the general path, measured ([forms.md](spikes/watches/forms.md)): a limit read from the context costs 3.9 %
of CoreMark's host cycles on a chip that has it, a flush per change 25 times `copy`'s cost, a slow version of each
block under 0.4 %; [watches-engine.md](watches-engine.md). 6a's author was stopped while building: its tests and a
part of its code are on the branch `worktree-agent-a764c9792844123d3`, unreviewed. Feature 7 has no note.

Feature 9: a chip lists its interceptors, masters with lazy state, whose catch-up the bus calls; the test DMA is lazy
against eager on 13 860 cells of the enumeration and 2 352 of the design read's rules. A chip that lists none keeps
its code: no window moves by more than 0.02 %. One that lists an interceptor pays 3 host instructions an access by
the helper, the mark's test and the compare of its own table's length, `membench-registers` 2.97 % by the author's
spike; an access in a range costs 145 more a read and 173 a write, `copy`'s two ranges 352 to set and 367 to
release. The eager kernels fall by 0.9 to 2.2 %. Design read twelve findings, one large: `bytemuck` writes the table
it was chosen not to write; the author's first spike found that an owned mapping needs its length compared, which
the human accepted. Diff read eight findings, none large. Gate on the combined tree 683 s.

Feature 10: on a chip that lists an interceptor each inline access compares with a limit read from the context, the
start of the lowest range in its memory; the translator of such a chip has its map again. A chip that lists none
keeps its generated code, its worst window +0.16 %. With one listed and no range, CoreMark and Embench take no more
host instructions and about 4 % and 3.4 % more host cycles, as accepted; `2d-irq` takes 7.05 % more while ranges
stand. The feature also puts a master's transfer inline in its wake-up again: an interceptor listed costs an eager
kernel of `dmabench` at most 1.54 %, where feature 9's code cost up to 8.22 %; `membench-registers` keeps its 2.98 %,
the helper's three instructions. Lazy as eager beside a core on 134 880 runs. Design read nine findings, diff read
seven, none large. Gate on the combined tree 2026-12-31, after the numbers' file was written anew.

Feature 11: a master describes each transfer by a plan, and `Transfers` decides lazy or eager and moves the units due;
`BenchDma` is lazy for a block by software and for a forward 2D operation in plain bytes. `copy` takes 8.5 M host
instructions where it took 1 176 M, `2d-poll` 530 M of 2 054 M, `2d-irq` 49 M of 1 225 M; each kernel that stays
eager at most 1.87 % more than with `BenchDma` listed, under the 2 % the human set, where the prototype had up to
3.91 %. `membench-registers` stands at +6.71 % against feature 4b's tree, under its 7.5 %, and at +10.49 % against
`main`. Against `main` 8 of 55 rise over 2 %: `membench-code` and seven of its kernels, the worst `-calls` at 3.56 %,
the helper's three instructions an access on a chip that lists an interceptor. With none listed, `dmabench`'s own
windows rise by 0.28 to 1.71 %, since `BenchDma` itself changed; every other window by at most 0.20 %. The design read
found two rules that failed on the prototype, a list's next descriptor and a catch-up past the master's own wake-up;
the diff read two defects, a pending list load lost and an eager 2D operation never ended. Gate on the combined tree
1 807 s.

Feature 12: a profile of what the milestone added, and five changes: the offset by a mask, the agenda's nodes as
numbers with a walk that ends early, a plain leaf for a master's transfer into a memory, a hint in place of the
fragile mark in the signals, and the page table by a pointer in the engine's context. `membench-registers` takes
9.68 % fewer host instructions and stands at -0.20 % against `main`'s number, of another ELF, where it stood at
+10.49 %; `membench-code` takes 2.76 % fewer; a unit costs 1 683, 2 475, and 3 597 in `periph`, `message-irq`, and
`message-poll`, under feature 5's targets again. Against `main` 0 of 55 rise over 2 %, the worst
`irqbench-pendsv-switch` at 1.26 %; no generated code changes. The design read found the prototype's pointer unsound
after a change of the table inside a run; taken anew after the slow paths' accesses, it also fixes an `STM` whose
first word sets a bus's first range. Diff read five findings, small. Gate on the combined tree 463 s. The mutation
run is open: `./x mutants` counted as kills the runs of two of the milestone's tests that the watchdog aborts in the
instrumented build, 630 of 4 427; the author's rerun with one test thread finds 315 survivors in the code of features
3b to 11, unsorted ([its sorting](spikes/optimizations/author-sorting.txt)).

What replaces them is general memory access (the human, 2026-12-30): every access has a master, a target, and any
number of interceptors, models with a static window, a default result, and ranges configured at run time;
[interceptors.md](interceptors.md) has the concept and its open questions. The features 8 to 11 build it (the human, 2026-12-30). A milestone read of the new design follows feature 8's report.

## Decisions
The human's, 2027-01-01, at the rebase onto the floating-point milestone (e72bc3187).
- The floating-point milestone's tool test finds its benchmarks by name and checks them behind sigbench's, not last in
  the list, since `dmabench` follows them. Why: nothing uses the list's order, and the test's guards stay.
- A floating-point context's 17 words compare their last word with the word's limit on a chip that lists an
  interceptor, 4 host instructions a move, and get no limit word of their own. Why: no mechanism more, and the cost
  falls only where a context moves.

The human's, 2026-12-19.
- DMA is a milestone of its own, in place of the backlog item `A-dma-transfers`. Why: it changes the bus's owner, the
  fast path's map, and the model API.
- The benchmark first, before the mechanism. Why: a baseline for each phase, and the worst cases of the lazy design
  measured from the start.
- A study of open firmware's DMA patterns before the benchmark's phases, as `sigbench` and `irqbench` had. Why: the
  lazy design's costs depend on how firmware touches buffers while transfers run, which no study has counted.
- No chip's DMA model, GPDMA1 included, in this milestone. Why: it is framework work, and no STM32 peripheral exists
  yet.
- Feature 4 stays: the bus leaves the core. Why: the cleaner design, the bus the chip's and the core one master
  among several.
- The earlier milestones' design moves out of `specs/planned/` as this milestone's first feature. Why: the docs
  this milestone builds on must match the code; `fast-path.md` (at `53b89502d`) stated limits in the context that
  feature 18 of memory-access had removed.
- Direction (a) after the study: the eager path is the main speed target; lazy stays for copies and 2D operations,
  without a break-even switch; the worst cases no firmware has are correctness tests; `BenchDma` gets eight channels.
  Why: about 85 % of firmware's DMA is eager, and no firmware touches a lazy transfer while it runs.
- `dmabench` takes firmware's interrupt forms (the human, 2026-12-25): each phase waits by interrupt where its
  sources do, with a kernel per form at a quarter of one program's vote; `radio-frame` is the phase `head`; NimBLE's
  CCM is a correctness test; `BenchDma` gets a line per channel and one for its 2D unit, and `BenchFifo` one for its
  idle event; LVGL's vote is the mean of its two builds; a spike measures Renode before feature 3's note. Nothing
  goes to the backlog. Why: about 82 % of firmware's DMA votes wait by interrupt, and `main` has the interrupts
  milestone.
- The bench board is one (the human, 2026-12-25): bench peripherals are written one way and aren't divided by the
  benchmark they serve, so that one peripheral can serve several; its clock is the guest's time, so
  `membench-registers` runs on QEMU with `-icount` and Renode only; an event at an instant is visible to a core
  access at that instant, as sim's agenda has it and as hardware does where an access's instant is the edge at which
  its instruction starts (the flop rule, decided first, is reversed). Why: a peripheral that counts accesses can't
  raise an interrupt or move memory at its own instant.
- The unification is two features (the human, 2026-12-25): guest time for `membench`'s peripherals, a change of
  behavior tested by unchanged checksums, then one bench board, a change of structure tested by unchanged values,
  cycles, and ELFs; the register kernels are retuned to today's accesses per event, and their poll counts leave the
  expected output. Why: a moved line and a changed one can't be told apart in one diff.
- A clock conversion per access is general to the framework (the human, 2026-12-25): a model translates directly
  from the core's clock to its own, a feature of its own before the peripherals move to guest time, with 5 % as the
  rise of `membench-registers` allowed there, the check for a changed clock included. Why: through the instant the
  mix rose by 27 %, a stored reciprocal left 26 %, and the direct way 4.4 %
  ([the spike](spikes/clock-translation.md)). The peripherals move to contiguous slots in one
  window, with the guest time, laid out for the planned peripherals too, so that the one board changes no ELF.
- From the design reads of 3a to 3c (the human, 2026-12-25): `AccessInstant` and `Instant` are two types, the one
  an access's instant not computed yet and valid in the callback, the other the picoseconds a model keeps;
  `AccessInstant` is made from an `Instant` and compared for equality, with no ordering and no automatic conversion;
  the translation stores the reciprocal of a pair's divisor, which `sigbench`'s timers use; no list of peripherals
  per benchmark, since every benchmark runs on the one machine; the 5 % covers 3b and 3c together; the speed
  comparison skips only benchmarks whose ELF changed (3t). Why for the last: 3b changes 14 ELFs, and the comparison
  refused all 69 from then to the merge.
- From the design reads of the device and the kernels (the human, 2026-12-25): the kernels run at one bench cycle
  per instruction until feature 5 measures the rates; `./x bench-reference` runs once, at the milestone's end; the
  mix's shares are bytes moved, counted by the C model; the 2D buffers shrink to Renode's RAM at the study's bytes
  per second; Renode's guard stays, its cost with a line held high measured by the probe; built bench peripherals
  are described in `specs/architecture/bench-peripherals.md`, a section per peripheral, and the bench DMA in
  `bench-dma.md` beside it.
- `BenchDma`'s channels don't contend, and the framework supports DMAs whose channels do (the human, 2026-12-25):
  a test DMA that contends shows it in features 5 and 11. Why: firmware's patterns are paced by peripherals, so the
  benchmark needs no contention, while a chip's DMA, the U585's GPDMA, has one access per slot over all channels.
- Feature 4 is two features (the human, 2026-12-25): 4a moves the bus out of the core and changes no behavior, 4b
  adds the masters. The code tracking moves with the bus into its owner, `TrackedBus`, from 4a's design read: one
  place says whether translated code is current, a host write shows at once, and two cores on one bus are two
  translators on one tracking. Its cost on a prototype is `irqbench-pendsv-switch` +1.32 % and nothing else over
  0.01 %; the limit stays 2 % a window. Why two features: a wide mechanical change is read apart from a small
  delicate one.
- From 4b's design read (the human, 2026-12-25): a callback of a master's target may set the master's wake-up at
  the current instant, so a DMA acts at the instant of the write that starts it; `Master`'s and `Model`'s targets
  are required; a refused write leaves the read's effect, as on hardware; the limit of models stays its own
  assertion, with a second for models and masters together.
- The concept's decisions are in [concept.md](concept.md#decisions).

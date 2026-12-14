# Milestone: memory access, one path for load, store, and fetch

Status: done. Features 1 to 18 merged into `main` (the human, 2026-12-08); features 19 and 20, `./x memcheck`,
`./x bench-reference` under gates, and the exceptions milestone rebased onto main 1a83a802c with `./x gate --full`
passing; the reference numbers measured on it (2026-12-13); merged into `main` (983c36404, 2026-12-13). Builds on
handler-tier and vectors-and-speed (`specs/planned/handler-tier/README.md` and
`specs/planned/vectors-and-speed/README.md` at `983c36404`). Concept: [concept.md](concept.md).

## Goal
Every load, store, and fetch of the core takes one path: a master, a route, a target. RAM, flash, and peripherals are
targets of one interface, and the translator knows none of them. The path is measured on memory benchmarks of our own,
compiled from the patterns of open firmware and run on the competitors too, and the human decides the fast path from
the results.

Done when:
- the core's loads, stores, and fetches go through one path to targets described by constant data;
- peripherals are written against the agreed public API, to which stages can be added without changing a peripheral;
- code runs from RAM, and a write into translated code takes effect at the next instruction;
- one access helper replaces `slow_load` and `slow_store`, and an access carries the exact world instant at which it
  reaches its target;
- the translator holds no code for a particular kind of target;
- bench peripherals answer accesses from compiled code, and an access to one doesn't end the block;
- the [benchmarks](workloads.md) `membench-system`, `membench-arrays`, `membench-code`, and `membench-registers` run
  in `./x bench` and in `./x bench-reference` against the competitors;
- the report of feature 7 is in this directory, the human has decided the fast path, and its features are built; with it
  off every benchmark gives the same observations;
- CoreMark, the 19 Embench kernels, and the membench benchmarks keep their guest cycles, and the ISA vectors and
  slicing still pass;
- `./x gate` passes on the tip;
- a quiet `./x bench-reference` run at the milestone's end measures sim's wall time and realtime factor against the
  competitors; until then they are estimates scaled by instructions (the human, 2026-12-06); done,
  977cd1006, after a run the busy machine flagged was repeated;
- before the merge into `main`, `common.RENAMED` and its uses are deleted: the Embench kernels' old names serve only
  the comparisons with `main` and `865aa8648` until then (the human, 2026-12-03); deleted, with the
  reference file now under the new names.

The target for the fast path is within 2 % of each benchmark's baseline, on the 20 benchmarks and every membench
benchmark; the human decides on the measurements. The baseline is `main`'s translator where it runs the benchmark (the
20 benchmarks, `membench-system`, `membench-arrays`; the human, 2026-12-03, in place of 865aa8648, whose numbers
`./x bench` no longer compares; `main`'s file holds the 20, and the membench ones are counted on its translator
before they're judged), and otherwise the first slow-path implementation that runs it
(`membench-code` from feature 5, `membench-registers` from feature 13's first step, the realistic bench machine on
feature 12's route, in place of feature 6's; the human, 2026-12-05). Within 2 % holds for the window's
instructions, as the gate's speed check judges (the human, 2026-12-03).

Out of scope: boards and environments; access attributes; any stage; invalidation finer than the whole translation
cache; latency, wait states, and fetch timing; exceptions and interrupts, and any event that moves a run's deadline;
dependency tracking, timelines, triggers, and any model API beyond the peripheral API; the public API for building
machines; DMA, caches, and the MPU (soc-boot backlog, topic memory-access: `A-dma-transfers`, `A-caches-fetch-timing`,
`A-mpu-enforce`); any STM32U585 peripheral; aarch64 hosts (R76.3).

## Features
Proposed; each design note may split or merge them.

| # | Feature | Oracle tests | Status |
|---|---|---|---|
| 1 | The memory patterns of open firmware: a study of their source, and the benchmarks' kernels ([firmware-profile.md](firmware-profile.md)) | none; a study | done ([report](study/report.md)) |
| 2 | `membench-system` and `membench-arrays`, each its kernels and their mix, from feature 1's report, in `./x bench` on today's translator and in `./x bench-reference` | their checksums | done ([report](membench-data-report.md)) |
| 3 | Models in place of the address space: the public types, `MemoryMapped` and `ExecutableMemory`, RAM and flash as models, the SoC's description and state struct; the ELF loader, the harnesses, and the existing slow paths on them, each access at its exact instant; the translator unchanged but the access word's immediate ([models.md](models.md)) | the ISA vectors, the benchmarks' self-checks and cycles, slicing | done ([note](models.md)) |
| 4 | The translator on the path: every inline access deleted, the one helper, with feature 3's instant, the core's alignment and execute-never; `bench/numbers.toml` written anew | as 3 | done ([note](helper.md)) |
| 5a | `membench-code` and the test firmware of code in RAM, on the competitors: `membench-system`'s eight kernels and its mix linked to RAM, their builds and expected checksums from QEMU, Renode, and Unicorn; RAM-loaded and self-modifying test firmware checked on them; nothing of sim, so in parallel with feature 4 | their checksums on the competitors | done ([report](code-in-ram-firmware-report.md)) |
| 5b | Code in RAM in sim: RAM as `ExecutableMemory`, the marks, "code changed"; the `Code` trait deleted for `ExecutableMemory::peek` and `FaultKind::NotExecutable` with it ([feature 4, Decision 3](helper.md#decisions)); `membench-code` in `./x bench`; after features 4 and 5a | 5a's firmware, at every slicing; its checksum | done ([note](code-in-ram.md)) |
| 6a | Bench peripherals on the competitors and `membench-registers`: one C model at one fixed base on every competitor (the QEMU device in the pinned build, Renode's C# calling it as a native library, Unicorn's callbacks, from [the spike](spikes/bench-peripherals.md)), time as the peripherals' access count, the kernels and the mix with their expected checksums; run 1 of the study's report ([its weights that need runs](study/report.md#weights-that-need-runs)); nothing of sim, so in parallel with feature 4 | the benchmark's checksums on the competitors | done ([report](bench-peripherals-competitors-report.md)) |
| 6b | Bench peripherals as targets in sim: their models in `sim-model-bench`, on a bench machine of their own beside the CPU-only machine, `membench-registers` on it in `./x bench`; after features 4 and 6a | 6a's checksums, slicing | done ([note](bench-peripherals.md)) |
| 7 | Measurement of the path on every benchmark: a report from study code that isn't merged, with probes where the benchmarks don't explain a cost ([workloads.md](workloads.md#the-report)) | none | done ([report](measurement-report.md); on feature 8's code, [report 2](measurement-report-2.md)) |
| 8a | Cheaper tests, before feature 8 (the human, 2026-12-03): the translation cache's memory, so that a new translator costs only the pages it uses; the filler tests, the tests that retranslate per clone, the full-arena test's check back ([note](test-cpu.md)) | none; each test within fast-tests' 300 ms of CPU, checked before the merge ([Decision 7](test-cpu.md#decisions)) | done ([note](test-cpu.md)) |
| 8 | A cheaper slow path, before the fast path (the human, 2026-12-03, from the profile of feature 7's tip): `BlockOut` boxed so no run copies it, fat LTO in the release profile, then the candidates fat LTO doesn't cover (fixed-size copies, an aligned access as one piece, a coarse route table, a helper per access kind, cold unaligned and fault paths, `write_one` inlined); no `unsafe` in `sim`; after the rebase onto main ([note](slow-path.md)) | as 3 to 6 | done ([note](slow-path.md)) |
| 9 | The instant of an access, exact, in fewer instructions (the human, 2026-12-03, from the studies on feature 8): one value made at the run's start, no budget store in the helper, the access word as 64 bits; the overflow check stays, so nothing new in `sim::time` | as 3 to 6 | done ([note](instant.md)) |
| 10 | The chip as a type, `CortexM<MyChip>`, in place of `models.md`'s "no SoC type parameter": no run-time SoC, the target's code built into the path, the time computed where a target asks for it (the human, 2026-12-03); the rare paths leave the helper for good, sharing one implementation; a limit for the register benchmarks | as 3 to 6 | done ([note](chip-type.md)) |
| 11 | The repeated bounds checks, without a new crate interface type, measured on 10; first the test the study found missing (one past the end of the address space; its other, a window based at 2 modulo 4, is settled by every window's base being a multiple of 4, the human, 2026-12-04) | as 3 to 6 | done ([note](bounds.md)) |
| 12 | The bus and its master (the human, 2026-12-05): a chip's bus leads one naturally aligned transfer by address to a target, one `read` and one `write`, and `peek`; the core, the only master, keeps the alignment, the split into transfers, and the code tracking, its marks and key moved out of the bus into sim-engine; no debug port, host code through the one splitting function ([note](bus.md)) | as 3 to 6 | done |
| 13 | The bus's route and the frameless helper (the human, 2026-12-05): the realistic bench machine and its baseline, then one comparison tree over all windows built at compile time from the description, for `read`, `write`, and `peek`, the slot table and every 16 MB structure of the bus deleted, then the helper without a frame (`A-frameless-helper`, [ideas](../../backlog/ideas.md)) ([note](route.md)) | as 3 to 6 | done |
| 14 | Code tracking by the target's answer (the human, 2026-12-05): `WriteResponse` accepted or ignored, a translated range per target discarded by an accepted write into it, `TargetId`, `ExecutableMemory` renamed `Peek`, executability the ISA's by region; the core's marks and their 16 MB flag deleted; after 13 ([note](code-tracking.md)) | as 3 to 6 | done |
| 15 | Models inlined into the access: the public API text of `MemoryMapped`'s speed section agreed (the human, 2026-12-05); after 13 ([note](inline-models.md)) | as 3 to 6 | done |
| 16 | Every target's view (the human, 2026-12-06): `MemoryView` in place of `MemoryMapped`, one mechanism; every view's bytes in one region the bus owns, the ranges constants of the model's type, the callbacks before the access, changing the bytes only through a view handle whose record keeps code tracking exact; RAM, flash, the bench blocks, and every test chip as views; after 15 ([note](views.md)) | as 3 to 6 | done |
| 17 | The fast path from the memory map (the human, 2026-12-06): the chip's plain ranges with their access handed to the translator, the memories (64 KiB and more) at the site, the first inline at main's shape, the small ranges through one shared routine per direction and width, a tree over windows, then the helper; a write limit per range below its translated code; a store that changes code patches its instruction's exit; after 16 ([note](fast-path.md)) | as 3 to 6; the same observations with the map empty | done |
| 18 | The fast path's site at main's wall time (the human, 2026-12-07, from feature 17's wall-time profile): the site's context words before the indirect table at 8-bit displacements, a read against its range's end as an immediate, one base word per memory; the instruction counts as before and wall time within the tool's precision of main ([note](site-layout.md)) | as 3 to 6; the same observations with the map empty | done |
| 19 | An unchained exit's patch site a 5-byte NOP, so the chain writes `jmp rel32` where the host never ran a branch (the profile of 2026-12-09: a stale prediction of the cold target keeps 10 to 30 M decoder redirects in the window of the benchmarks that translate there) ([note](nop-exit.md)) | as 3 to 6 | done |
| 20 | The engine tells valgrind when it rewrites code (the human, 2026-12-09, from the memcheck triage): `VALGRIND_DISCARD_TRANSLATIONS` for every range written to the arena, through one writer; `--smc-check=all` stays as the backstop ([note](valgrind-discard.md)) | the 12 `xtab`/`xtah` ISA vectors under `./x memcheck` | done |
| 21 and on | Open: the study's assembly stub per access form, the register map of the call site (the studies' 4a), the per-site cache, and the ideas of feature 7's reports, if a measurement after 17 asks for them | | open |

Feature 1 may reshuffle the benchmarks' parts, and features 2, 5, and 6 follow it. Features 5a and 6a need no code of
sim and run beside feature 4; 5b and 6b build on 4 and on them (the human, 2026-12-02,
[process](../../process/README.md) principle 8). Features 1 and 2 come before the access path because only today's
translator gives `membench-system` and `membench-arrays` a baseline. A benchmark joins `./x bench` and
`bench/numbers.toml` in the feature that adds it; feature 7 compares with the earlier numbers through `./x bench REF`.

## Files
- [concept.md](concept.md): the milestone's concept
- [workloads.md](workloads.md): the memory benchmarks, the competitors, and the report
- [firmware-profile.md](firmware-profile.md): feature 1's design note; [study/](study/): its report and notes
- [membench-data.md](membench-data.md): feature 2's design note; [membench-data-report.md](membench-data-report.md):
  its report
- [models.md](models.md): feature 3's design note, models in place of the address space
- [helper.md](helper.md): feature 4's design note, the translator on the path
- [code-in-ram-firmware.md](code-in-ram-firmware.md): feature 5a's design note, the firmware of code in RAM on the
  competitors
- [code-in-ram.md](code-in-ram.md): feature 5b's design note, code in RAM in sim
- [bench-peripherals-competitors.md](bench-peripherals-competitors.md): feature 6a's design note, the bench
  peripherals on the competitors and `membench-registers`
- [bench-peripherals.md](bench-peripherals.md): feature 6b's design note, the bench peripherals as targets in sim
- [measurement.md](measurement.md): feature 7's design note, the measurement of the path;
  [measurement-report.md](measurement-report.md): its report, with its scripts in `measurement/`;
  [measurement-report-2.md](measurement-report-2.md): the measurement on feature 8's code, against main's translator
- [test-cpu.md](test-cpu.md): feature 8a's design note, the cache's mapping and cheaper tests
- [slow-path.md](slow-path.md): feature 8's design note, a cheaper slow path
- [instant.md](instant.md): feature 9's design note, the instant of an access
- [chip-type.md](chip-type.md): feature 10's design note, the chip as a type
- [bounds.md](bounds.md): feature 11's design note, the repeated bounds checks
- [bus.md](bus.md): feature 12's design note, the bus and its master
- [route.md](route.md): feature 13's design note, the bus's route and the frameless helper; it supersedes the draft
  `frameless-helper.md` on branch `feature-13-draft`, which wasn't kept
- [code-tracking.md](code-tracking.md): feature 14's design note, code tracking by the target's answer
- [inline-models.md](inline-models.md): feature 15's design note, models inlined into the access
- [views.md](views.md): feature 16's design note, every target's view
- [fast-path.md](fast-path.md): feature 17's design note, the fast path from the memory map
- [site-layout.md](site-layout.md): feature 18's design note, the fast path's site at main's wall time
- [nop-exit.md](nop-exit.md): feature 19's design note, an unchained exit's patch site as a NOP
- [valgrind-discard.md](valgrind-discard.md): feature 20's design note, the engine tells valgrind when it rewrites code
- [bench-board.md](bench-board.md): the bench peripherals' behavior and their firmware
- [later.md](later.md): the access shapes, stages, and expiry, from the milestone's earlier scope; evidence
- [pipeline.md](pipeline.md), [now.md](now.md), [advance.md](advance.md), [dependencies.md](dependencies.md),
  [model-api.md](model-api.md): earlier designs, from before the direct translator; evidence
- [spikes/](spikes/): the spikes' reports, on earlier engines

## Decisions
The milestone's are in [concept.md](concept.md#decisions); those for what it leaves out are in
[later.md](later.md#decisions).

## Commits not kept
The commits this note names that neither main nor memory-access holds (b754bebb8, b547b9de7, 977cd1006 and 865aa8648)
were prototypes, spikes, baselines, or states before a rebase; they weren't kept, and the numbers here stand.

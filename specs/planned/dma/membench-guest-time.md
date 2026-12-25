# Feature 3b: `membench`'s peripherals on the guest's time

Status: design note; design read done, its findings and the human's answers in (2026-12-25). Milestone:
[dma](README.md). Builds on [feature 3a](clock-to-clock.md), by which the peripherals count, and on the milestone's
feature 3t, the speed comparison per benchmark. No public API: the C model, its adapters, `tools/`, `sim-model-bench`,
and the bus are crate interfaces. The peripherals' addresses move, no file does; [feature 3c](bench-board-one.md)
builds the one board after it. **[M]** marks what was measured on sim in a throwaway copy, **[U]** what nobody
verified. The evidence of the move and of the kernels' constants is in [spikes/slots/](spikes/slots/), `results.txt`
with the patches and the script that gave it.

## Goal
`BenchFlag` and `BenchCounter` count accesses today, so they can't act at an instant of their own. This feature puts
them on the bench clock, which `sigbench`'s blocks already use, and gives every bench peripheral, built and planned, its
slot in one window. Done when:
- in the C model and in sim, every access to `membench`'s peripherals takes its instant from the guest's time, and
  `AccessCount` and the C model's count are gone;
- the four kernels that wait make the same accesses per event as today, `status` one fewer of 480 a call;
- 12 of the 13 checksums of `membench-registers` stay, and its 7 polls lines are gone from the kernels and
  `expected.txt`; `timebase`'s checksum changes on purpose, with its self-check: it fails where a wrap between two
  reads is lost, shown by a run at a `RELOAD_VALUE` below the time between two reads, which fails;
- its 8 ELFs run on sim, QEMU with `-icount`, and Renode, not on plain QEMU or Unicorn;
- against the commit before this feature, after 3a and 3t, `./x bench <that commit>` shows `membench-registers`' mix
  under 5 % in host instructions, `generated` and `rust` together. The 5 % is this feature's and 3c's together, over
  all 14 ELFs that use the board; the report gives each one's rise, the changed ELFs' old and new numbers side by
  side, not like for like. Where one passes 5 %, the author reports before going on;
- the 11 built peripherals sit in slots 0 to 10 and the four planned for the bench DMA have theirs ([the
  window](#the-window));
- `sigbench`'s expected lines, its models' values, its events, and its stored cycles are unchanged, and `./x gate`
  passes.

Out: the interface and the files (3c); the next event to the host, interrupt lines, bus accesses, and
Renode's `SyncTime` (the bench DMA on the competitors, [dmabench-device.md](dmabench-device.md)).

## How it works
```text
 today:  access ──► count t, then t + 1 ───────────────► BenchFlag, BenchCounter
 then:   access ──► instant ──► bench cycle t ─────────► BenchFlag, BenchCounter
                    C: instructions x the ELF's rate       BenchFifo, BenchPort: no time
                    sim: Edges::count(access.instant())
```
- **The unit** of `DELAY`, `VALUE`, `RELOAD`, and `UP` becomes a bench cycle, 6.25 ns. Every rule keeps its words with t
  read as the cycle since reset: `F` sets at `START` + `DELAY`, and a read at exactly that t sees it.
- **The rule at an instant** is the board's of today: a model's event at t is visible to an access at t
  (`bench-board.md:236`), as the agenda guarantees (`agenda.md:186-187`). Accesses at one instant act in their order.
  A model that samples another's signal still sees the value from before the instant (`signals.md:47-48`).
- **C:** `bp_read` and `bp_write` take the bench cycle, and refuse an earlier one than the last with `BP_TIME`, as
  `SP_TIME`. The one conversion stays `sigbench`'s (`sig_peripherals.c:131-134`): `sp_cycle` exports it, and the
  adapters pass its result. `count` (`bench_peripherals.c:185`, `:199`) and `bp_create_at` go.
- **sim:** `BenchFlag` and `BenchCounter` each hold an `Edges` of the bench clock from reset and count by it,
  `edges.count(access.instant())`, in place of `tick()` (`peripherals.rs:147`); [3a](clock-to-clock.md) answers that
  from the core's cycle. `BenchFlag` keeps the count its flags set at. No block gets a slot, so all five stay targets
  without a model. `Chip::COUNTS` lists the two counts.
- **QEMU:** without `-icount` the device answers the whole window with a bus error, not only `sigbench`'s half
  (`qemu-bench-peripherals.c:60-66`), and the region is the 32 slots. Its reset calls `bp_reset` too, as Renode's does:
  today it resets only `sigbench`'s model (`:94-99`), and with a last cycle kept in `bp`, every access after a reset of
  the machine would be `BP_TIME` until the old cycle. The guard of `./x bench-reference`
  (`reference.py:495`) stays as it is.
- **Renode:** the adapter passes `Instant()` to both models (`BenchPeripherals.cs:78-86`), `SigBase` becomes 0x5000,
  and the size in `renode.py:32` 0x20000. Accesses of one translation block share its start's instant, which the rule
  allows.
- **Unicorn:** the runner drops its window and its link to the C model (`run.c:129`, `bench_unicorn.py:35`), so an
  access there is unmapped and ends the run.
- **The lists:** `reference.simulators_of` (`reference.py:55-62`) treats `membench-registers` as `sigbench`, and
  `rates.py` counts its 8 ELFs too.

### The quick path
A target without a model and without a connection answers inside the engine's helper, with no register frame, and a
call on that path, even one not taken, brings the frame back. `BenchFlag` and `BenchCounter` are the first such
targets with a clock. So this feature adds 3a's check to the plain leaf, for reads and writes, before the callback:
where the listed count isn't 1 to 1 with the core's clock, the access leaves by the way that watched targets take
today, with nothing done (`General`, `memory.rs`), and is made again out of line. After the check the compiler drops
the call in `count`.

| Host instructions, against the access count **[M]** | the mix | `poll-short` | `poll-long` | `timebase` | `status` |
|---|---:|---:|---:|---:|---:|
| through the instant (spike, variant b) | 27 % | 30 % | 31 % | 49 % | 24 % |
| 3a's count, the check, both counts listed | 3.2 % | 4.3 % | 4.6 % | 3.1 % | 1.7 % |
| the same, not listed | 62 % | 75 % | | 62 % | 60 % |

- **The prototype** (`x-lazy-instant.txt` in [spikes/clock-translation/](spikes/clock-translation/)) had one `Edges`
  for both peripherals, listed for both targets, and the list as a function. One each, as here, is **[U]**; step 2
  measures it before the kernels change.
- **Another clock than the core's** on such a target costs 109 % **[M]**, the access started twice. No peripheral
  needs it.
- `items`, `writes`, and `config` use no time and don't rise.

### The window
One window of 32 slots of 4 KB, `0x4040_0000` to `0x4041_FFFF`; an empty slot is a bus error. The built peripherals
fill it from slot 0 in today's order of bases, so sim's targets and connections keep theirs (`machine.rs:396-442`,
`:545-567`).

| Slot | Peripheral | Offset today | Then |
|---|---|---|---|
| 0 | `BenchFlag` | +0x1000 | +0x0000 |
| 1 | `BenchCounter` | +0x2000 | +0x1000 |
| 2 | `BenchFifo` | +0x3000 | +0x2000 |
| 3, 4 | `BenchPort`, twice | +0x4000, +0xD000 | +0x3000, +0x4000 |
| 5 to 8 | `TIM0` to `TIM3` | +0x10000 to +0x13000 | +0x5000 to +0x8000 |
| 9 | the converter | +0x16000 | +0x9000 |
| 10 | the clock block | +0x18000 | +0xA000 |
| 11 | `BenchDma`, planned: eight channels and the 2D unit | none | +0xB000 |
| 12 | a second `BenchFifo`, planned | none | +0xC000 |
| 13, 14 | a second and a third `BenchCounter`, planned: `periph` paces three transfers at once | none | +0xD000, +0xE000 |
| 15 to 31 | empty | none | +0xF000 to +0x1F000 |

- **Inside a slot:** the burst register is `BenchPort`'s own, past `CFG5` at +0x1C, so it needs no slot. If the bench
  DMA paces by the timers' updates instead of counters, slots 13 and 14 stay empty.
- **Not placed:** `BenchMarker` and the other planned peripherals outside this milestone take an empty slot when they
  are built.
- **In this feature** the two C models stay two: `BP_SIZE` is 5 slots, `SP_BASE` `0x4040_5000`, and the converter and
  the clock block are +0x4000 and +0x5000 from it.
- **Free:** QEMU 11.1.2's AN505 has nothing from `0x4030_3000` to `0x40FF_FFFF` (`hw/arm/mps2-tz.c:945-988`), Renode
  1.17.0's `stm32l552.repl` nothing between its EXTI at `0x4002_F400` and its GPIO at `0x4202_0000`, and sim's last
  dummy ends at `0x4003_37FF` (`machine.rs:274-277`).
- **The 14 ELFs change,** `membench-registers`' 8 and `sigbench`'s 6, and no other: `plainregs` reads the U585's
  registers, none in the window (`plainregs.c:19-35`), on a chip of its own (`u585p.rs`).
- **The test of a move:** an ELF's lines, checksums, and guest cycles stay. That doesn't follow from the code, since a
  constant's encoding changes instructions, so it is measured: all 14 have the same cycles at all three triggers
  **[M]**. Only `deadline` and `sigbench`'s mix execute 5 and 140 more instructions, which the waits absorb. The
  competitors' builds are unmeasured **[U]**.

## The kernels
A poll takes 8 cycles, `timebase`'s wait 16 per read. So today's constants would shrink the waits to 5, 272, 2, and 5
reads **[M]**, and the constants change. All of it is measured on sim, the ELFs built from the changed sources
(`spikes/slots/results.txt`) **[M]**, but the windows of `timebase` and the mix, which are the built kernels', with
`timebase`'s new self-check:

| Kernel | Constant | Today | Then | Accesses per call | Window, cycles |
|---|---|---|---|---|---|
| `poll-short` | `DELAY_CYCLES` | 32 | 248 | 578, then 578 | 7 896 502, then 7 804 702 |
| `poll-long` | `DELAY_CYCLES` | 2 170 | 17 352 | 34 786, then 34 786 | 8 070 963, then 8 069 397 |
| `status` | `DELAY_CYCLES` | 16 | 128 | 480, then 479 | 12 886 002, then 12 584 002 |
| `timebase` | `WAIT_CYCLES` | 64 | 1 024 | 329, then 329 | 16 716 002, then 16 566 002 |
| | `RELOAD_VALUE` | 127 | 2 047 | | |
| the mix | none | | | 999 968, then 999 653 a window | 10 090 190, then 9 968 183 |
| `items`, `writes`, `config` | none | | | unchanged | unchanged |

- **How exact:** the counts hold for a `DELAY` of 246 to 252 and of 17 350 to 17 356, and a wait of 1 016 to 1 024. No
  value gives `status` its 480: 129 gives 479, 130 gives 494. 17 352 keeps `poll-long`'s 2 170 reads; it is 108 µs, no
  longer the byte at 115 200 baud that its comment names.
- **`RELOAD_VALUE`** must exceed the time between two `counter_now` calls, about 1 160 cycles with the wait and a
  round, else reloads are lost, and stay below a call's 5 522, so that every call reloads. **The self-check before this
  feature doesn't show it:** it passes from 127 to 5 375 **[M]**, since each call counts one reload where it sees `WRAP`, and the
  composed time falls behind and never goes back. 2 047 rests on the two lengths alone.
- **The comments** that name the access count, `PCLK` in accesses, the byte, or the polls lines are rewritten: the
  four kernels' (`registers_poll.h`, `_long.c`, `_short.c`, `_status.c`, `_timebase.c`), `bench_regs.h`,
  `membench_mix.h`, `membench.h`, and `main_registers.c`.
- **The polls lines** go with the counters and the tests `polls % calls` (`registers_poll.h:81-82`,
  `registers_status.c:94-95`, `registers_timebase.c:95-96`). Why: the reads of a wait now follow the firmware's
  timing, and a kernel [prints no such value](../../architecture/benchmarks.md#what-a-kernel-prints). `timeouts` and
  the checksum stay the self-check.
- **Version 2** of the mix, as a changed kernel asks (`benchmarks.md:101-102`), with the same repeat counts: they count
  events, and a wait is one event.

## Tests and stored values that change
| File | What changes |
|---|---|
| `test_bench_peripherals.c` | the five slots' offsets; the refused ones, +0x0000 and +0x5000 in "faults and offsets with no register", become +0xF000 and +0x1F000; each access gets its cycle, the k-th counted one cycle k: none of the 17 cases' values changes. `UP`'s case starts at the instant 2^32 - 1. New: time that passes without an access, two accesses at one instant, time backwards |
| `test_sig_peripherals.c`, `sig/tests.rs` | the offsets of the converter and the clock block; the case of the removed blocks takes slots 15, 16, 18, and 31, since blocks sit at its offsets now. No value changes **[M]** |
| `sig_traces.c`, `sig-traces.txt` | the converter's and the clock block's offsets: 2 381 of 9 724 lines, none in its cycle or value **[M]** |
| `peripherals/tests.rs`, 27 tests | the refused offsets, in slots 15 to 31: `gap()` goes through the whole machine's bus, where slots 5 to 10 answer, and slots 11 to 14 fill later; the harness sets the instant to the asserted t; with that 26 pass unchanged **[M]**. `reset_is_the_count_zero` goes; `time_is_the_count_not_the_instant` turns around; `one_count_for_the_five` and the two tests of accesses that count lose the count |
| `tests/unit/path.rs` | 100 reads of `UP`: 5, 13, 21, and on by the loop's 8 cycles, not 0 to 99 **[M]** |
| `tests/unit/main.rs` | the 11 bases, which `answers.rs` uses too; `the_bench_peripherals_answer_the_path` expects a bus fault at +0x0000, now `BenchFlag.CTRL`, and takes +0xF000; two tests read `UP` as a count, 3 and 10: they read it at chosen instants |
| `tests/benchmarks/cycles.rs` | 5 of 69 rows: the four kernels and the mix |
| `tests/benchmarks/rates.rs` | the filter `sigbench` (line 74) takes `membench-registers` too |
| `membench/expected.txt` | 7 polls lines go, 12 checksums stay, `timebase`'s and the mix's line of it change with its self-check; the comment above them |
| `test_membench.py`, `MembenchRegistersTest` | `test_the_mix_prints_its_kernels_polls_lines_then_their_checksums` checks the checksums alone, under a name without polls; the decimal branch of `test_each_line_changed_by_one_bit_fails` goes, with the polls lines in the docstrings and in the comment at `if mix not in build.MEMBENCH` |
| `test_rates.py` | `membench-registers` leaves `UNRATED` (line 23); the test of the rates covers both lists |
| `test_peripherals.py`, approved after the design read | its docstring: Unicorn's runner no caller of the C model |
| `test_sig_peripherals.py`, approved after the design read | the guard's asserted message and its test's docstring: "the bench window", not `sigbench`'s |

- **New:** 3a's toy chip with a listed and an unlisted count on the plain leaf, read and written, across a change of
  the core's clock.
- **Unchanged:** `events.rs`, `u585p.rs`, and `sigbench/expected.txt`. In the copy, with the move, the 5 rows, and the
  7 lines changed, all 12 benchmark tests pass, the runs in slices and with the fast path off among them **[M]**.
- **Rates:** `bench/sigbench-rates.toml` gains 8 entries, 1.32 to 1.69 cycles per instruction **[M]**. Its 6 entries
  take new hashes, their cycles stay, and two take new instructions, `deadline` 2 409 237 and the mix 373 305 665
  **[M]**.
- **`bench/numbers.toml`:** 14 ELF hashes, and the numbers of the 14 ELFs.
- **`bench/reference/reference.json`,** 322 entries: 16 go (8 ELFs on plain QEMU and Unicorn), by hand,
  since `reference.write` keeps every entry it holds (`reference.py:252-265`); the other 306 are
  stale, since sim's runner, QEMU's tree, Renode's library, and Unicorn's runner change. They run once, at the
  milestone's end.

## Risks
- **sim's speed** rests on the compiler dropping the call after the check ([the quick path](#the-quick-path)). An
  entry missing in the list costs 62 % on the mix **[M]**.
- **The competitors** ran none of it. On their ELF's average rate a kernel's reads per wait differ from sim's by its own
  rate against the average, most in the mix; no line depends on it. **[U]**
- **A speedup not taken,** for the record: dropping the end check of a callback range that ends at the window's size, in
  `sim::memory`'s `range` (`offset < range.end || range.end == M::SIZE`), measured against 14204768b `timebase` -0.3 %,
  the mix -4.0 %, `poll-short` -4.1 %, and `sigbench` -0.6 %. The diff read named two gaps: it holds only where a
  target's shape is its model's, on which the callback path doesn't depend by `memory.md`, and `sim::memory::read` and
  `write` are public and take any offset.

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| the bench cycle in `bp_read` and `bp_write` | the count, `bp_create_at` |
| `Edges::count` at the access in `membench`'s blocks | `AccessCount`, `BenchPeripherals::at`, `tick` |
| the check of a listed count on the plain leaf | nothing: no plain target had a clock |
| rates for `membench-registers` | the 1 to 1 rate it runs at |
| one window of slots | the two windows, `0x4040_0000` and `0x4041_0000`, and their gaps |

**What the docs lose or change,** the human agreeing the text at the diff read:
- `bench-board.md`: the section on the access count, the two windows, and "The competitors"; under "Limits" the polls
  lines as a check (`:413-416`); under "Decisions" Unicorn's half of the window (`:428`), the QEMU device's two
  windows of which one refuses (`:434`), time as the access count, one count for the five, `membench`'s access count
  beside guest time, and "nothing of `membench` changes" (`:457`).
- `benchmarks.md`: the waits' access count (`:91`), the polls lines and the scales' agreement with Unicorn
  (`:100-111`, whose link to the access count breaks), and which simulators run `membench-registers` (`:302-305`,
  `:354-356`).
- `specs/planned/bench-board.md` stays as it is until [3c](bench-board-one.md) rewrites it.

## Steps
Each passes `./x check`:
1. The move, a commit of its own for the diff read: both headers, sim's bases, the C models' offsets, the hosts, the
   tests' and the traces' offsets. Its check: the lines and the guest cycles of the 14 ELFs are unchanged; only their
   hashes and `rates.py`'s instructions move.
2. Guest time: sim's blocks and the check on the plain leaf with their tests, measured on the unchanged kernels; the C
   model and its cases, the adapters, and the lists.
3. The kernels, `expected.txt`, the cycles, rates, and numbers, and `./x bench` against the commit before.
4. `bench-board.md` and `benchmarks.md`, as listed above.

**Tests that decide "done":** the cases on both models, the benchmark tests, and the 14 ELFs' lines on QEMU with
`-icount` and Renode, 5 of 5 runs each.

## Decisions
The human's, 2026-12-25.
- The register kernels are retuned to today's accesses per event, and their poll counts leave the expected output.
  Why: on guest time a poll count depends on each simulator's timing; the checksums don't.
- Every peripheral moves to contiguous slots in one window, laid out for the planned ones too. Why: the binaries and the
  numbers change here anyway, so that 3c changes none. It is this feature's first step, checked on its own.
- The mix's rise stays under 5 %, for this feature and 3c together, against the commit before this one, on all 14
  ELFs. Why: 3c changes the same targets, and two allowances would add up.
- `timebase`'s rise of 7.20 % is accepted: the 5 % is the mix's, which rose by 3.80 %. That leaves feature 3c about 1.2
  points on the mix.
- The speed comparison skips only the benchmarks whose ELF changed, by a feature of its own before this one (3t). Why:
  14 ELFs change here, and today's comparison then refuses all 69.
- One feature, not two: the move, then guest time and the retuned kernels. Why: both change the same ELFs and stored
  numbers.

### The conversion in `sim::time`
Dropped: a stored reciprocal of a clock's period, by which `Clock::edges_through` would multiply where it divides today,
is the spike's variant c. It left the mix's rise at 26 %, since a poll's cost is forming the instant, not converting it.
- `timebase`'s self-check is strengthened here so that a lost wrap fails it, and its checksum changes on purpose
  (the human, 2026-12-25). Why: it passes at every `RELOAD_VALUE` from 127 to 5 375, though wraps are lost below
  about 1 150 ([spikes/slots/](spikes/slots/)), a check that can't fail; on guest time the value depends on the
  kernel's timing.

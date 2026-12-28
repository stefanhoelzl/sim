# Feature 5c: `dmabench` in the benchmark list

Status: built, [As built](#as-built) what differs; the design read's ten findings decided by the human (2026-12-26).
Milestone: [dma](README.md).
Builds on [feature 5b](bench-dma-model.md) and on [feature 3e](dmabench-kernels.md)'s ELFs. No public API: tools,
tables, and tests. Every `file:line` is at 3ed21a613, whose code is also 16044720f's. **[M]** marks what the prototype
showed ([its results](spikes/eager/results.txt)), **[E]** an estimate, **[U]** what nobody verified.

## Goal
The eleven ELFs of `dmabench` run on sim in `./x bench`, in the benchmark tests, and in `./x bench-reference`, and the
competitors run them at sim's work per event. Done when:
- `common.BENCHMARKS` holds `build.DMABENCH`, and sim prints each line of 3e's `expected.txt`, written before sim ran
  a kernel;
- sim's counts per call equal the C model's for every count [that the data fixes](#the-counts);
- `bench/rates.toml` holds the eleven rates, without the cycles asleep and in exception entries and returns;
- QEMU with `-icount` and Renode still print the lines, 5 of 5 runs, at those rates;
- each ELF's awake instructions per call on QEMU and on Renode, at the new rates, lie within 1 % of sim's ([the
  test](#the-test-of-the-rates)); the author reports a kernel that can't meet it;
- the report gives the host instructions per unit of `periph`, `message-irq`, and `message-poll` as they are; the
  [targets](eager.md#goal-and-split) on the three are feature 5e's;
- `./x bench` and the class `bench` take no longer than [estimated](#what-it-costs), or the report says why;
- `./x gate` passes. `./x bench-reference` waits for the milestone's end.

## The rates
A competitor's bench clock advances by an ELF's rate, sim's cycles per instruction ([the guest's
time](../../architecture/bench-board.md#the-guests-time)). Asleep, the core executes nothing, and the competitor's
clock jumps by itself. An entry or a return is no instruction there either. So the rate is over the cycles in which
sim's core executes instructions. The prototype's kernels **[M]**:

| Kernel | Window, cycles | Asleep | Entries and returns | Instructions | Rate | Without leaving out |
|---|---:|---:|---:|---:|---:|---:|
| `periph` | 978 569 | 876 060 | 5 280 | 58 916 | 1.650 | 16.61 |
| `message-irq` | 1 382 810 | 1 272 367 | 9 680 | 53 477 | 1.884 | 25.86 |
| `message-poll` | 2 538 500 | 0 | 0 | 1 269 881 | 1.999 | 1.999 |

- **The count** stays the example `instructions` (`crates/sim-model-bench/examples/instructions.rs`), one run per
  clock period. It sorts each run by the core's state around it, through the `testing` seam that the examples have:
  asleep before and after; else IPSR moved, an entry or a return; else an instruction. It prints `cycles C idle I
  instructions N`, `I` the cycles of the first two kinds.
- **A tail chain into the same handler** leaves IPSR as it was, so IPSR alone would count it as an instruction. The
  author sorts by the pc too, a return's being the `EXC_RETURN` value, and by the state's word `exception`, and shows
  it on a line that stays high over its handler's return **[U]**. The prototype went by IPSR alone, and none of its
  kernels has one.
- **The table** gets a line `idle` per entry, 0 for `membench-registers` and `sigbench`. `cycles` stays the window, so
  the check against the stored cycles (`tests/benchmarks/rates.rs:84`) holds as it is, and the check beside it (`:85`)
  becomes `instructions` at most `cycles - idle`, since every instruction costs a cycle at least. `build.bench_rate`
  (`tools/bench/build.py:266`) answers `(cycles - idle, instructions)`, so the adapters stay as they are, and a
  reference entry's key holds the new pair by itself. The key of a competitor's build doesn't: [the
  reloads](#systicks-reloads).
- **The mix** counts for a minute or two, a run per cycle of 692 M, most of them asleep **[E]**; `rates.py` allows 30
  minutes.

### SysTick's reloads
A tick is a length in bench cycles, and a competitor's SysTick counts instructions, 50 a count on QEMU and 100 on
Renode. `message-irq`, `periph`, and `head` have one ([3e's table](dmabench-kernels.md#ticks-and-pauses)). At the
rates, a reload is the tick's cycles, over the rate, over the instructions of a count, rounded, less what a period has
over the reload.
- **The rate is that of the ELF being built,** not the kernel's: the bench clock of a mix runs at the mix's one rate.
  So a kernel's reload in its own ELF and its reload in the mix differ, and the function takes both names,
  `systick_reload(name, elf, target)`. The mix gets a reload per kernel.
- **The reloads go into `sizes(target)`** (`build.py:244`), per ELF and kernel, and with it into the cache's key.
  Today `cache_key` (`:196-198`) hashes the firmware, `build.py`, the sources, the compiler, and the sizes, but not
  `bench/rates.toml`: after `rates.py --write` a competitor's build would come from the cache with the old tick, in
  silence.
- **No loop:** sim counts cycles, so its layer's reload is the tick's cycles less 1, and the gate's build, from which
  the rates come, reads no rate. A competitor's build without a rate for an ELF with a tick is a `BuildError`.
- **What of 3e this changes.** Its note says that every tick is a multiple of both counts, "so both competitors have
  the same one". That holds at one cycle per instruction alone: 8 000 cycles at 1.650 are 97 counts on QEMU and 48.5
  on Renode, so 48. From here on a tick is right to half a count, 25 instructions on QEMU and 50 on Renode, about 1 %
  of the shortest tick on Renode. 3e's code may rely on a tick's length only for its budgets, and its lines on none;
  the sentence goes with this feature.
- **The budgets,** which 3e has in instructions per event ([its
  table](dmabench-kernels.md#the-budget-of-each-interrupt)), are checked again at each kernel's own rate and at the
  mix's: a rate above 1 leaves fewer instructions per bench cycle, so `head`, the tightest, gets about half of what it
  had. A kernel that no longer fits goes to the human with its number.

### The test of the rates
The lines are the same at any rate, so they show no wrong one. What a rate is for is like work: a window holds sim's
instructions on each competitor, within 1 % ([the guest's time](../../architecture/bench-board.md#the-guests-time)).
So the author measures that, once, at the new rates, for all eleven ELFs: the instructions that the core executes
awake between the triggers, per call, against sim's `instructions` per call.
- **Renode:** `cpu.ExecutedInstructions`, which stands still while the core sleeps ([the
  spike](spikes/renode-interrupts.md#time-across-sleep)).
- **QEMU:** `icount_get_raw`, the instructions without the jumps of the virtual clock, which QEMU adds apart from them
  (`accel/tcg/icount-common.c:122-141`, read, not run). How it is read at the triggers is the author's **[U]**.
- **It also settles** whether an entry and a return take an instruction there. On Renode an event's handler starts 0
  instructions late ([the spike](spikes/renode-interrupts.md#short-answer)), which speaks for an entry; its return,
  and both on QEMU, are open until measured **[U]**.
- **A kernel over 1 %** is reported with its number and its reason, and the human decides. Its rate isn't tuned.

### The counts
Both models count beats, over all channels and per channel, and their bytes, pixels and their output's bytes, blocks,
halves, marks, and idle events (`bench_board_events`, `BenchMachine::dma_events`,
[5b](bench-dma-model.md#the-counts)). A count is fixed by the data where a kernel stops each channel before its next
beat. Where a channel runs on until `main` looks, it depends on the instant.

| Kernels | Compared per call | Left out |
|---|---|---|
| `copy`, both `message` kernels, `ring-in`, `ring-out`, both `2d` kernels, `head` | every kind | |
| `list` | blocks, marks, idle events, pixels | beats, bytes, and halves: `main` stops the channel after a call's last block, by when it may run in the next one |
| `periph` | the beats of the frame's channel; marks, idle events, pixels, all 0 | the other beats, bytes, blocks, and halves: the two endless tables run until `main` stops them |

- **`periph`'s frames** are checked by the beats of the frame's channel, which the data fixes, and by its lines, the
  values that each frame left in `CFG0` to `CFG3` and the count of frames. Its blocks aren't compared, since blocks are
  counted over all channels.
- **A count is fixed only if it shows it:** the author takes the C model's counts on QEMU and on Renode, at one cycle
  per instruction, from 3e's report, and at the new rates. One that differs between any two of them joins the third
  column, with its kernel.
- **`events.rs` stores** the C model's compared counts per call, never a number from sim's own run, and a count left
  out isn't stored.

## The files
| File | What |
|---|---|
| `tools/bench/build.py` | `DMABENCH` joins `BENCH_BOARD` (`:133`), which gives its simulators, sim, QEMU with `-icount`, and Renode, through `reference.simulators_of` (`reference.py:60`) with no change there; `bench_rate`; the reloads, in `sizes` |
| `tools/bench/common.py` | `BENCHMARKS` (`:16`), last; `DMABENCH_EXPECTED`; `expected_file` (`:127`) |
| `tools/bench/rates.py` | `PARTS` (`:24`), `count` (`:57`), the text |
| `bench/rates.toml`, `bench/numbers.toml` | eleven entries each; `idle = 0` in the fourteen old rates |
| `crates/sim-model-bench/tests/benchmarks/` | `cycles.rs`, eleven stored windows from the first run whose lines pass; `list.rs`, the fifth expected file; `rates.rs`; `events.rs`, [the C model's fixed counts](#the-counts) per call |

**The stored cycles** are a baseline, as `membench`'s were: their oracle is the lines, the fixed counts of the C
model, and the cost table. **The expected lines** are 3e's, unchanged. A kernel whose line differs on sim is a finding
against the kernel, the C model, or 5b, and never a new line.

## What it costs
| | Host instructions | Time |
|---|---:|---:|
| `sigbench`'s mix, for scale, after 5a2 | 7.8 G **[M]** | 37 s under callgrind **[E]**, from 48 s for 10.2 G **[M]** |
| `dmabench`'s mix, 4.3 s of guest time | 3 G **[E]** | 15 s **[E]** |
| its ten kernels together | 5 G **[E]** | 23 s **[E]** |

- **The mix** is cheaper than `sigbench`'s, since its core sleeps through most of it: 0.95 M beats at the prototype's
  costs and 76 000 pixels, with `ring-out`'s spin.
- **`2d-poll` and `copy`** keep 3e's calls while they are eager: 3.2 G of the 5, 15 s under callgrind **[E]**.
  **`2d-irq`** copies plain memory to plain memory too: 50 calls of 13 056 pixels at 1 797 are 1.17 G. Feature 7 makes
  all three lazy: their units then cost a copy, their numbers in `bench/numbers.toml` fall, and the sum goes to about
  0.9 G **[E]**.
- **The gate's speed check** ran 110 s and the class `bench` 57 s in the last gate summary of the lead's worktree. The
  new ELFs run beside `sigbench`'s mix, which stays the longest, so the check grows by about the sum over the jobs.
  The class runs each ELF whole and in slices without callgrind, a few seconds more **[E]**.
- **The reference file** has no entry for the eleven ELFs on sim, QEMU with `-icount`, or Renode, 33 in all, until
  `./x bench-reference` runs at the milestone's end. Until then `./x bench` prints `-` as their approximate real-time
  factor, and `./x bench-reference`'s report `not measured`. The entries stale since 3b stay stale.

## Tests of others that change
Approved by the human, 2026-12-26, each no further than it says:

| File | What |
|---|---|
| `tools/bench/test_rates.py:47`, `test_an_elf_of_the_bench_peripherals_runs_at_its_own_rate` | the table's names (`:49`) gain `*build.DMABENCH`. The expected cycles (`:51`) become the table's `cycles` less its `idle`, computed in the test. Not `build.bench_rate`'s answer: the adapters' `rate` is that function (`sims/qemu.py:15`, `sims/renode.py:30`), and the test would compare it with itself |
| `tools/bench/test_rates.py:96-97`, `:125` | the two counted entries gain `idle`; the outputs that must fail take the form `cycles C idle I instructions N`. `:109`, the altered tables, stays |
| `tools/bench/test_expected.py:16` | `LISTS` gains `"dmabench": list(build.DMABENCH)` |
| `tools/bench/test_membench.py:107-109` | the exact `BENCHMARKS` gains `*build.DMABENCH` at its end |
| `tools/bench/test_membench.py:320`, `:322` | `sigbench` is the last list but `dmabench`, and `irqbench`'s stand right before it: both slices end before `build.DMABENCH`; the class's text says so |
| `crates/sim-model-bench/tests/benchmarks/rates.rs:35`, `:44`, `:74`, `:85` | five lines per entry, with `idle`; the names that begin `dmabench`, too; `instructions` at most `cycles - idle` |
| `crates/sim-model-bench/tests/benchmarks/list.rs:19` | `EXPECTED` has 5 entries for 4, the fifth `dmabench`'s file |
| `crates/sim-model-bench/tests/benchmarks/cycles.rs:23` | `STORED` has 80 entries for 69 |
| `crates/sim-model-bench/tests/benchmarks/events.rs` | a second table, [the fixed counts](#the-counts) of `dmabench`'s kernels, and its check beside the first, which stays |
| `crates/sim-model-bench/tests/benchmarks/harness.rs:113` | the one caller of the check in `events.rs`, which passes the board's events alone, gains one line: it passes the DMA's counts at the window's end to the second check |
| 3e's `test_dmabench.py` | "`build.DMABENCH` and `common.BENCHMARKS` share nothing" goes; its test of the reloads per target, where it holds the values at one cycle per instruction, takes a rate |

## Tests that decide "done"
- The benchmark tests over the longer list, and `rates.py` without `--write`.
- **New tool tests:** a table with another `idle`, and an output without one, each a failure; a window that sleeps,
  whose rate changes if its `idle` is dropped; a changed rate changes `sizes(target)`, and so the key, of each
  competitor's build and not of the gate's; a kernel's reload in the mix goes by the mix's rate.
- [The test of the rates](#the-test-of-the-rates), and both competitors' lines, 5 of 5.
- The costs per unit, read from `./x bench`.

## As built
The runs are in [results-rates.txt](spikes/dmabench/results-rates.txt), by [run.py](spikes/dmabench/run.py).

**Six ELFs miss the 1 %.** The awake instructions per call, the mix's per sequence:

| ELF | Rate | sim | QEMU | Renode | Over sim's, % |
|---|---:|---:|---:|---:|---:|
| `copy` | 1.486 | 1 473 | 1 497 | 1 495 | +1.7, +1.5 |
| `message-irq` | 1.473 | 43 674 | 45 396 | 45 400 | +3.9, +4.0 |
| `message-poll` | 1.875 | 78 758 | 82 963 | 82 955 | +5.3, +5.3 |
| `ring-in` | 1.512 | 15 482 | 15 536 | 15 494 | +0.3, +0.1 |
| `ring-out` | 1.995 | 7 508 192 | 7 522 303 | 7 522 258 | +0.2, +0.2 |
| `periph` | 1.508 | 6 962 | 6 963 | 6 962 | 0.0, 0.0 |
| `list` | 1.397 | 22 933 | 22 939 | 22 934 | 0.0, 0.0 |
| `2d-poll` | 1.971 | 39 786 | 40 342 | 40 341 | +1.4, +1.4 |
| `2d-irq` | 1.569 | 87 731 | 87 732 | 87 731 | 0.0, 0.0 |
| `head` | 1.646 | 4 511 | 4 568 | 4 583 | +1.3, +1.6 |
| the mix | 1.945 | 70 076 150 | 71 443 903 | 71 443 509 | +2.0, +2.0 |

- **The reason isn't an entry or a return:** the kernels that only sleep, with up to 70 exceptions a call, are within
  0.4 %, so neither takes an instruction on a competitor. It's one rate over two phases. A spin through a transfer's
  fixed time holds that time over the rate, and the kernel's own computing the same instructions at any rate. From the
  counts at one cycle per instruction and at the ELF's rate, `message-poll` spins for 125 718 cycles a call and
  computes 15 898 instructions; on sim the spin costs 2.00 cycles an instruction and the computing 1.38. At their
  average, 1.875, the spin holds 6.7 % more instructions than on sim. The same split gives `message-irq` 9 274 cycles
  of spin, the sector and the flags, `2d-poll` 75 396, `head` 5 118, its handler's, and `copy` 128, its last block,
  each at 1.68 to 2.06.
- **No rate is tuned,** and the human accepts the six as a limit ([decisions](#decisions)). `run.py counts` runs again
  when a rate changes, since the percents in [the limits](../../architecture/bench-board.md#limits) come from it.
- **Not taken: the spin's own rate.** Only the spin depends on the rate, so it would bring each of the six to sim's
  count, but the computing's guest time would then be off, by the diff read's numbers: +6.7 % in `message-poll`, +4.5
  % in `message-irq`, +1.5 % in `2d-poll`, about +2.5 % in `copy`, and under 0.1 % in `head`.
- **Not taken: a rate per phase.** It needs a word that the firmware writes to the board at each change of phase, on sim
  too, as [a rate per kernel in a mix](../../architecture/bench-board.md#decisions) does.

**Where the note and the code differ:**
- The count needs the pc alone beside IPSR and the sleep: an entry that a return chains into starts, as the return
  does, at the `EXC_RETURN` value. The word `exception` shows nothing more, so the count doesn't read it. Unit
  tests count by hand a line that stays high over its handler's returns, a masked sleep, and a masked `WFI` that wakes
  into a second one (`tests/unit/count.rs`, over `examples/shared/count.rs`).
- The count had a test of the pc between two sleeps, for an instruction that runs from one sleep into another. It's
  gone: a `WFI` with the waking interrupt still pending doesn't sleep, and a masked `WFE` there sleeps forever, so no
  window that ends holds the case. All 25 rates are the same without it.
- Of other authors' files, beside the [listed ones](#tests-of-others-that-change): `crates/sim-model-bench`'s
  `tests/unit/main.rs` gained `mod count;`, the line that registers the new test file, which the human approved. In
  `test_expected.py`, `LISTS` gained its one entry, as listed. The test of `test_dmabench.py` that `dmabench` is
  outside the benchmarks is deleted, since `test_membench.py` holds the exact list with `dmabench` at its end.
- `irqbench`'s reloads are in the sizes too, one mechanism, and `build.DMABENCH_TICKS` holds bench cycles alone.
- The ticks are 3e's as built, fixed per call, so the verdict checks them. A call on sim takes 544 200, 96 328, and
  192 234 bench cycles in `message-irq`, `periph`, and `head`, its 68, 12, and 4 ticks and what stands around them.
- The counts hold at one cycle per instruction and at the new rates, on both hosts; no other count left the comparison.
- The mix's rates count for two minutes on a machine in use, every other ELF's in seconds.

**The budgets:** the longest handlers, now in bench cycles, at each kernel's rate and at the mix's: `head` 1 325 of
2 560, `message-irq` 49 of 4 096, `ring-in` 269 of 3 678, `ring-out`'s refill 5 205 of 853 000, `periph` 49 of 2 400,
`list` 37 of 2 800. All fit.

**The costs per unit,** in host instructions, the core's work in them: 2 067 in `periph`, 2 885 in `message-irq`, and
4 007 in `message-poll`, where [feature 5e](#decisions) has the targets 2 000, 2 800, and 3 900; 1 369 in `copy`, 1
744 a pixel in `2d-poll`, and 1 993 in `2d-irq`.

**The cost:** the eleven windows are 9.27 G host instructions, 3.53 G of them the mix's, 2.18 G `2d-poll`'s, and 1.28
G `copy`'s, over the 10.57 G of the other 69; the estimate was 8 G. `./x bench` took 78 s after 75 s without them, one
pair of runs back to back on a machine in use, and the tests of the class `bench` 4.0 to 7.1 s after 3.1 to 3.3 s. In
the gate, the speed check took 83 s and the class 66 s, its build included.

## Risks
- **An entry or a return that takes instructions on a competitor** moves the work per event by its part, 5 and 9 %
  of the cycles not asleep in the two interrupt kernels measured. That is over the 1 %, so [the
  test](#the-test-of-the-rates) shows it.
- **A stale rate that no test shows** is the normal case from here on. In a window that sleeps, changed awake work
  moves `idle` and leaves the window's cycles, against which the table is checked. So `rates.py` runs, without
  `--write`, after each change of the cost table, of an exception's cost, of the instants at which a bench
  peripheral acts, or of when a sleeping core wakes, and `--write` where it differs. A changed ELF fails the hash as
  before.
- **A mix at one rate** holds kernels of several, as `sigbench`'s does
  ([limits](../../architecture/bench-board.md#limits)).

## Mechanisms, and what goes
`idle` in the rates is added and replaces nothing. What goes: the separate list outside `BENCHMARKS`; the rule of one
bench cycle per instruction for `dmabench`, with 3e's sentence on equal ticks.

**The docs,** by heading, since feature 3d splits `bench-board.md`:

| Doc | What |
|---|---|
| the bench board, "The guest's time" | the rate is over the cycles awake; its range, 1.25 to 1.86, ends at about 2.0 (`message-poll` 1.999 **[M]**), there and in the error of Renode's instant; the table's lines with `idle`; the count, which sorts its runs; what keeps the table current |
| the same, "Limits" | the kernels' own rates in a mix, `dmabench`'s too; a changed cost that moves no cycle of a window: now the normal case, and when `rates.py` runs |
| the same, "Decisions" | the range again, in the reason for the rates |
| `benchmarks.md`, "The benchmark firmware", "The list", "Entries and keys", "Decisions" | the words that name a list, with `dmabench-`; the ELFs that run at a rate; no more that no benchmark takes an interrupt from a line |
| `benchmarks.md`, 3e's section on `dmabench` | in the list, at its rates, with its counts and what they leave out |
| `interrupts.md`, "Limits" | the same statement on a line |
| the headers of `tools/bench/rates.py` and `examples/instructions.rs` | `idle`, a window that holds sleep and exceptions, and when to run the first |

## Steps
1. The count and the table with `idle`, the fourteen old rates otherwise unchanged; the reloads in `sizes`.
2. The list, the lines, the stored cycles, the fixed counts; `./x bench --write`.
3. Both competitors at the new rates: the lines, the test of the rates, the budgets of each kernel and of the mix.
4. The report of the costs per unit; the docs of the table above.

## Decisions
The human's, 2026-12-26 but where a date says otherwise.
- 5c is a part of its own, after 5b and 3e. Why: it needs the ELFs and the model, and its tests are the tools'.
- Each entry of the rates' table has a field `idle`. Why: `cycles` stays the stored window, against which a test
  checks the table.
- `2d-poll` and `copy` keep 3e's calls while they are eager. Why: the ELFs then stay the same when feature 7 makes
  them lazy, so its gain shows in one comparison.
- `dmabench` runs at one bench cycle per instruction until here; the rates leave out sleep, entries, and returns; the
  mix's shares are bytes; `./x bench-reference` runs once, at the milestone's end (2026-12-25). Why: [the milestone's
  decisions](README.md#decisions).
- The work on a competitor is within 1 % of sim's, measured per ELF, and the author reports a kernel that can't meet
  it. Why: it is what a rate is for and what the bench board claims, and no line shows a wrong rate.
- The six ELFs over 1 %, `copy`, `message-irq`, `message-poll`, `2d-poll`, `head`, and the mix, are accepted as a
  stated limit (2026-12-28). Why: one averaged rate can't fit a kernel's spin and its computing. The error is in sim's
  favor, by about each ELF's percent, and a report of their wall times says so.
- `crates/sim-model-bench/tests/unit/main.rs` gains `mod count;` (2026-12-28). Why: it registers the count's test.
- The text in `specs/architecture/` is agreed, with the diff read's correction of the bench board's decision on the rate
  (2026-12-28).
- "Deferred" of [interrupts.md](../interrupts.md#deferred) names what is left of a benchmark's interrupts from lines
  (2026-12-28). Why: `dmabench` takes ten of them, and the competitors' device has the outputs.
- The targets per unit on `periph`, `message-irq`, and `message-poll` move to feature 5e, and 5c reports the costs as
  they are (2026-12-28). Why: they can't be met without a cut in the bus, which 5e builds.
- The tests of others change as [listed](#tests-of-others-that-change). Why: each states the old list, the old entry,
  or an equality that the longer list ends.

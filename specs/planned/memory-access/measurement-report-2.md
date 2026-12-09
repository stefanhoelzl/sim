# Report: the measurement of the path on feature 8's code

Status: feature 7 of [memory-access](README.md), run again on feature 8's code (the human, 2026-12-03: the measurement
first, then the discussion of the fast path). Design note [measurement.md](measurement.md); the first report,
[measurement-report.md](measurement-report.md), keeps feature 7's numbers. Every number comes from deterministic
counts; no run took wall time. The report recommends no design.

## Summary
- **An access costs 99 to 121 host instructions** on 54 of the 55 benchmarks (CoreMark 104.7), and 140 on
  `membench-arrays-dot`, against 264 to 317 at feature 7. The lookup is the largest part (36 to 39, `dot` 46), then
  the register saves (22 to 24, 12 of them generated), the call (16 to 20, `dot` 27), and the target's function (12 to
  16 for RAM and flash, up to 33 on the bench machine). The unattributed share is 1.5 to 2.3 %.
- **The baseline is main's translator at d17d639ff.** The tip runs the 38 benchmarks that main runs in 4.92 times its
  instructions: 1.50 (`membench-arrays-biquad`) to 10.8 times (`embench-statemate`), CoreMark 5.61 times.
- **The bound** stays below every baseline: with every access free, 2.9 % (`membench-arrays-biquad`) to 58.0 %
  (`embench-statemate`) below main's, 26.0 % in the sum of the 38 windows.
- **The generated code is 77.4 % above main's** over the 20 shared benchmarks, 161.6 % on `embench-statemate`, and the
  call sites are all of it: 15.0 instructions per access more than main's inline path. Outside the call sites the two
  translators' generated code is equal. An inline access at main's cost leaves 0.06 of the 15.0: the code test's 0.52
  less main's flash path's 0.46 ([The generated code](#the-generated-code-against-mains)).
- **The room is 0.26 to 3.95 instructions** per access above main's inline path. One idea at main's cost per access,
  with the unaligned accesses served and the code test off the served path, puts all 38 inside 2 %; one instruction
  more per access leaves 13 of 38, two leave 6, and four none ([The room](#the-room-of-a-served-access)).
- **Two things decide more than the idea:** the code test after a store instruction, which alone keeps 9 of the 38
  above 2 % at main's cost (`embench-statemate` by 11 %), and the unaligned accesses, which keep 6 more above it.
- **The bench registers' time is their own access count,** so an access served inline without counting changes what
  the firmware reads. The numbers of register descriptions, events, and expiry on `membench-registers` assume
  registers whose time is the instant ([What the bench peripherals can't
  show](#what-the-bench-peripherals-cant-show)).

### The ranking
By the windows' sum over the 55 benchmarks against the baselines' (8 859 791 197 instructions; estimate 442 330 894),
beside the sums over the 38 with main's baseline (869 073 962). "Inside" counts the benchmarks with the larger rise of
the window and the estimate at most 2 % ([Decisions](measurement.md#decisions), 6). "Removed per served" is the tip's
window less the idea's, per served access, its own cost included. Source: `rank.json`, printed by `tables.py`. The
first table has the extra instructions the estimates assume (a grant's slot 1, a page table's entry 2 more); the
second sets both to 0 (`rank.py --today-cost`).

| Idea | Served | Removed per served | Window, 55 | Estimate, 55 | Window, 38 | Estimate, 38 | Inside, of 55 | Inside, of 38 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Bound | 60 683 308 | 109.5 | -88.8 % | -45.8 % | -26.0 % | -27.0 % | 55 | 38 |
| Combined | 55 949 122 | 102.4 | -78.5 % | -19.3 % | -2.1 % | -1.9 % | 54 | 38 |
| Mapped | 52 669 146 | 105.1 | -76.3 % | -27.5 % | -15.6 % | -16.2 % | 54 | 38 |
| Expiry | 54 437 491 | 100.8 | -75.8 % | -12.7 % | +4.0 % | +4.4 % | 23 | 6 |
| Register descriptions, unaligned | 54 692 830 | 98.5 | -74.6 % | -7.3 % | +11.6 % | +12.5 % | 17 | 1 |
| Events | 54 768 860 | 97.8 | -74.3 % | -6.9 % | +19.4 % | +12.8 % | 17 | 1 |
| Register descriptions | 54 491 515 | 97.6 | -73.9 % | -7.2 % | +19.4 % | +12.8 % | 17 | 1 |
| Pages, unaligned | 52 668 608 | 98.0 | -72.1 % | -5.9 % | +11.6 % | +12.5 % | 17 | 1 |
| Pages, 4 KB | 52 467 293 | 97.1 | -71.4 % | -5.8 % | +19.4 % | +12.8 % | 17 | 1 |
| Pages, 1 KB | 52 467 293 | 97.1 | -71.4 % | -5.8 % | +19.4 % | +12.8 % | 17 | 1 |
| Grants, unaligned | 49 199 145 | 99.8 | -69.2 % | -9.3 % | +4.0 % | +4.4 % | 22 | 6 |
| Grants | 48 999 974 | 98.8 | -68.5 % | -9.1 % | +11.8 % | +4.7 % | 21 | 5 |

At main's cost per served access:

| Idea | Served | Removed per served | Window, 55 | Estimate, 55 | Window, 38 | Estimate, 38 | Inside, of 55 | Inside, of 38 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Bound | 60 683 308 | 109.5 | -88.8 % | -45.8 % | -26.0 % | -27.0 % | 55 | 38 |
| Combined | 55 949 122 | 102.4 | -78.5 % | -19.3 % | -2.1 % | -1.9 % | 54 | 38 |
| Register descriptions, unaligned | 54 692 830 | 101.5 | -76.5 % | -16.9 % | -0.1 % | +0.2 % | 45 | 29 |
| Expiry | 54 437 491 | 101.8 | -76.4 % | -15.9 % | +0.2 % | +0.3 % | 46 | 29 |
| Mapped | 52 669 146 | 105.1 | -76.3 % | -27.5 % | -15.6 % | -16.2 % | 54 | 38 |
| Events | 54 768 860 | 100.8 | -76.2 % | -16.5 % | +7.8 % | +0.6 % | 39 | 23 |
| Register descriptions | 54 491 515 | 100.6 | -75.7 % | -16.7 % | +7.8 % | +0.6 % | 39 | 23 |
| Pages, unaligned | 52 668 608 | 101.0 | -73.9 % | -15.2 % | -0.1 % | +0.2 % | 45 | 29 |
| Pages, 4 KB | 52 467 293 | 100.1 | -73.1 % | -15.0 % | +7.8 % | +0.6 % | 39 | 23 |
| Pages, 1 KB | 52 467 293 | 100.1 | -73.1 % | -15.0 % | +7.8 % | +0.6 % | 39 | 23 |
| Grants, unaligned | 49 199 145 | 100.8 | -69.8 % | -12.2 % | +0.2 % | +0.3 % | 45 | 29 |
| Grants | 48 999 974 | 99.8 | -69.0 % | -12.0 % | +8.0 % | +0.6 % | 39 | 23 |

Grants, pages, register descriptions, and events are the note's [ideas](#the-ideas); "unaligned", "Expiry", "Mapped"
(SAFIREFUZZ's), and "Combined" are added here, to show what the gaps and the assumptions decide. "Combined" is no idea
but the sum of what the gaps ask for: every aligned access to RAM and flash, unaligned ones inside a 1 KB page, the
storage registers, and the registers' writes as events, at main's cost and without the code test.

### What stays above 2 %
At main's cost per served access (`tables.py`, "Over 2 %, at today's cost"; the larger rise, in %):

| Idea | Benchmarks above 2 % |
|---|---|
| Grants | `membench-arrays-dot` +64.5, `membench-arrays-hash` +21.4, `membench-arrays` +19.5, `embench-statemate` +11.6, `membench-arrays-cipher` +5.9, `embench-matmult-int` +5.6, `membench-system-queue` +4.1, `membench-system-packets` +4.0, `embench-huffbench` +3.9, `membench-arrays-bignum` +3.7, `membench-system-stream` +3.7, `embench-wikisort` +2.8, `membench-system-copies` +2.8, `membench-registers-poll-long` +2.6, `embench-picojpeg` +2.5, `embench-ud` +2.5 |
| Page table, register descriptions, events | `membench-arrays-dot` +64.1, `membench-arrays-hash` +20.7, `membench-arrays` +19.2, `embench-statemate` +11.4, `membench-arrays-cipher` +6.3, `embench-matmult-int` +5.6, `membench-system-queue` +4.1, `embench-huffbench` +3.9, `membench-system-packets` +3.8, `membench-arrays-bignum` +3.7, `membench-system-stream` +3.6, `membench-system-copies` +2.7, `embench-wikisort` +2.6, `membench-registers-poll-long` +2.5 to +2.6, `embench-ud` +2.5, `embench-picojpeg` +2.4 |
| Grants, page table, or register descriptions with the unaligned accesses | `embench-statemate` +11.4 to +11.6, `embench-matmult-int` +5.6, `membench-system-queue` +4.1, `embench-huffbench` +3.9, `membench-arrays-bignum` +3.7, `embench-wikisort` +2.6 to +2.8, `membench-system-copies` +2.7 to +2.8, `membench-registers-poll-long` +2.5 to +2.6, `embench-picojpeg` +2.4 to +2.5, `embench-ud` +2.5 |
| Expiry | as grants with the unaligned accesses, without `membench-registers-poll-long` |
| Mapped, combined | `membench-registers-poll-long` +2.6, +2.5 |

With the estimated extra instructions, 33 of the 38 stay above 2 % under grants (+2.1 to +65.6), 32 with the unaligned
accesses (at most +21.2, `embench-statemate`), and 37 under the page table, the register descriptions, and the events
(+3.1 to +67.2; with the unaligned accesses +2.2 to +40.4); the [rises](#per-benchmark) give each.

### What a combination needs
- **The unaligned accesses inline.** 6 of the 38 are above 2 % at main's cost by them alone; main serves them inline,
  since its region check tests the access's last byte only.
- **No code test on a served access.** 9 more are above 2 % by it.
- **At most 0.26 extra instructions per access** on `embench-nsichneu`, the tightest, and 0.27 on
  `embench-matmult-int` and `embench-statemate`. A slot's load costs 1, so it breaks 25 of the 38; a page table's
  entry costs 3 in all, which breaks 37.
- **The polled registers.** `BenchFlag.STATUS` is 86 % of `membench-registers-poll-long`'s window; its reads are the
  only ones that decide that benchmark.

## How the numbers were taken
From the repository root, on ae0040d2f (feature 8) with a docs commit above it, 5de55440d; `S` is `target/scratch/f9`,
`M` is `specs/planned/memory-access/measurement`, `E` the gate's ELFs (`build.elf_dir()`), `R` the line-table build's
examples. Each callgrind run is counts.py's command (counts.py:301-302); load changes no number. Of this run's `S`,
the tables are kept as [spikes/data/f9/tables.md](spikes/data/f9/tables.md); its per-benchmark runs, splits, and
counts, `sites.json`, `rank.json`, the scripts, and the callgrind outputs weren't kept, and the numbers here stand.

```sh
# the baseline: main's tree and its runner, as `./x bench` builds it there
git archive d17d639ff | tar -x -C $S/main
(cd $S/main && CARGO_TARGET_DIR=$PWD/../t-main ./x cargo build --release -p sim-model-cortex-m \
    --example profile --features testing)
uv run --no-project python -I $M/baseline.py $S/main $S/t-main/release/examples/profile $S/base-runs $M/numbers-main.toml
for B in $S/base-runs/*/; do uv run --no-project python -I $M/split.py $B --today; done
# the split: the product's runners with line tables, built in a target directory of their own; per benchmark B, under
# counts.py's callgrind command in $S/split/B, with the runner of its machine (the first report's command)
uv run --no-project python -I $M/split.py $S/split/B $R/profile
# the counts: the study branch's runners, run twice, without callgrind
$S/t-study/release/examples/profile $E/B.elf map        # in $S/counts/B and in $S/counts2/B
uv run --no-project python -I $M/sites.py $S/counts $S/sites.json --twice $S/counts2 --split $S/split
# the ranking; 741e5e2e3's and 3ac6d5b3b's bench/numbers.toml are in $S/numbers-741.toml and $S/numbers-6b.toml
uv run --no-project python -I $M/rank.py bench/numbers.toml $M/numbers-main.toml $S/numbers-741.toml \
    $S/numbers-6b.toml $S/split $S/base-runs $S/sites.json $S/rank.json        # and rank-today.json --today-cost
uv run --no-project python -I $M/tables.py bench/numbers.toml $M/numbers-main.toml $S/split $S/base-runs \
    $S/sites.json $S/rank.json $S/rank-today.json
```

### The baseline
`baseline.py` runs main's profile runner under callgrind on the tip's ELFs and writes `measurement/numbers-main.toml`,
which `rank.py` and `tables.py` read; `bench/numbers.toml` doesn't change. Its checks hold:
- main's `counts.py` and the tip's are the same bytes; the tools are those of main's file;
- the 20 shared benchmarks equal main's `bench/numbers.toml` in every number, and their ELFs have the hashes of main's
  file under its old names;
- the 18 others (`membench-system`, `membench-arrays`, and their 16 kernels) ran to their stops `120`, with the output
  of `bench/firmware/membench/expected.txt` and `r0` 1, which the tip's `common.verdict` checks; main's own verdict
  knows no membench.

Main runs them unchanged: its CPU-only machine has the same flash, RAM, and loader. What main lacks stays with its
slow-path baselines, as the [README](README.md#goal) says: the marks and "code changed" of code in RAM, so
`membench-code` is judged against 741e5e2e3; the bench machine, so `membench-registers` against 3ac6d5b3b (6b). Both
predate the budget's register (`mov r8, r15` in each call site): the tip's generated code rises by up to 3.3 % over
741e5e2e3's (`membench-code-calls`) and 2.6 % over 3ac6d5b3b's (`membench-registers-poll-long`) with no idea built,
and the estimate with it (`bench/numbers.toml` against `numbers-741.toml` and `numbers-6b.toml`). So five
`membench-registers` kernels (`poll-short`, `poll-long`, `timebase`, `writes`, `config`) and `membench-code` with six
of its kernels start 2.1 to 3.3 % above their baseline's estimate, and only a served access brings them back.

### The scripts
- `split.py`: `--today` reads main's inline path, whose context is at `rsp`; it writes each function's entries and own
  instructions, and the split accesses' cold cost. One match is corrected: an `lea` before a load counted as the
  stage's word address whenever a store to `[rsp + N]` stood within 12 instructions, which at feature 8's code is also
  an exit's `mov [rsp + N]`, where the context lies. CoreMark's stage is 0.22 per access, not 0.37, and
  `membench-registers-poll-short`'s 0.04, not 0.89; the difference is code outside the accesses.
- `rank.py`: an access left on the path, or removed from it, costs its own kind's measured cost: the direction's
  helpers per aligned access, and a split access's `42` instructions of the helper plus the cold functions under it.
  The first report's average over all accesses priced an unaligned access like an aligned one.
- `sites.py` reads the added columns; `baseline.py` and `tables.py` are added. `quiet.py` is unchanged and unused.
- **The study branch** is `memory-access-f9-study`, tip 129df7c31, local, unmerged, and unpushed. Its one commit ports
  the probe of 70fa52b63 to feature 8: the site is a sixth argument of the helper, in `r9`; `begin` takes the `Parts`;
  `Soc::read_piece` and `::write_piece` record the pieces. It also counts the unaligned accesses' writes, words, and
  crossings, and a register's reads that gave its last value again.

### The checks
- **The same code:** the line-table window equals `bench/numbers.toml` on all 55 (`rank.py` lists a difference; it
  lists none).
- **The split adds up:** the parts and the unattributed sum to the helper's inclusive cost within 20 instructions on
  every benchmark; the unattributed share is at most 2.27 % (`embench-aha-mont64`).
- **The counts are the product's:** the study's calls equal the executions of `call rax` on all 55; the split accesses
  that callgrind saw equal the probe's unaligned ones; two runs give byte-identical `counts.tsv` on all 56; class
  `bench` passes with the stored cycles (58 of 58); the bench registers' accesses equal 6a's. Every row of the first
  report's table ["The counts"](measurement-report.md#the-counts) is unchanged, so this report doesn't repeat it.
- **The gap adds up:** on each of the 38 the tip's generated code without its call sites and code tests equals main's
  without its inline path, within 0.1 instructions per access (`tables.py` ends with 1 otherwise; the stage is in
  both).

## The split
Host instructions per access, generated and Rust together; the parts as in the [first
report](measurement-report.md#the-split), with feature 8's lines in `split.py`. Source: `split.json`.

| Benchmark | Accesses | Per access | Saves | Call | Flags | Instant | Alignment | Lookup | Target | Code test | Stage | Unattributed |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `coremark` | 807 554 | 104.7 | 22.5 | 16.6 | 0.0 | 9.0 | 1.7 | 37.4 | 13.9 | 1.3 | 0.2 | 2.1 |
| `embench-aha-mont64` | 90 559 | 111.1 | 23.1 | 18.1 | 0.0 | 9.0 | 2.0 | 38.1 | 14.5 | 2.9 | 0.9 | 2.5 |
| `embench-crc32` | 870 754 | 104.8 | 22.4 | 17.0 | 0.0 | 9.0 | 2.0 | 36.8 | 14.2 | 1.2 | 0.0 | 2.2 |
| `embench-cubic` | 424 424 | 110.2 | 22.9 | 17.8 | 0.0 | 9.0 | 2.0 | 37.8 | 14.4 | 2.1 | 1.7 | 2.4 |
| `embench-edn` | 1 123 627 | 103.4 | 22.3 | 15.5 | 0.0 | 9.0 | 1.8 | 38.0 | 13.9 | 0.9 | 0.0 | 2.0 |
| `embench-huffbench` | 672 377 | 105.3 | 22.8 | 18.0 | 0.0 | 9.0 | 1.0 | 37.0 | 13.2 | 2.3 | 0.0 | 1.9 |
| `embench-matmult-int` | 1 418 147 | 106.6 | 22.8 | 17.6 | 0.0 | 9.0 | 1.6 | 37.3 | 13.9 | 2.3 | 0.0 | 2.2 |
| `embench-minver` | 477 880 | 108.2 | 22.9 | 18.0 | 0.0 | 9.0 | 1.5 | 37.6 | 13.8 | 2.5 | 0.5 | 2.2 |
| `embench-nbody` | 232 379 | 109.9 | 22.8 | 17.7 | 0.0 | 9.0 | 2.0 | 37.7 | 14.4 | 2.0 | 1.8 | 2.4 |
| `embench-nettle-aes` | 950 453 | 102.2 | 22.2 | 16.3 | 0.0 | 9.0 | 1.9 | 36.3 | 13.9 | 0.5 | 0.1 | 2.0 |
| `embench-nettle-sha256` | 668 815 | 106.1 | 22.7 | 17.8 | 0.0 | 9.0 | 1.5 | 37.1 | 13.8 | 2.1 | 0.1 | 2.1 |
| `embench-nsichneu` | 1 229 786 | 101.1 | 22.0 | 16.0 | 0.0 | 9.0 | 2.0 | 36.0 | 14.0 | 0.0 | 0.0 | 2.0 |
| `embench-picojpeg` | 1 027 452 | 107.8 | 22.9 | 18.0 | 0.0 | 9.0 | 1.3 | 37.9 | 13.7 | 2.6 | 0.2 | 2.1 |
| `embench-qrduino` | 696 984 | 99.2 | 22.3 | 16.2 | 0.0 | 9.0 | 0.7 | 36.3 | 12.3 | 0.8 | 0.1 | 1.5 |
| `embench-sglib-combined` | 937 739 | 106.2 | 22.6 | 17.2 | 0.0 | 9.0 | 1.8 | 37.2 | 14.0 | 1.7 | 0.5 | 2.2 |
| `embench-slre` | 738 449 | 107.0 | 22.7 | 17.3 | 0.1 | 9.0 | 1.6 | 37.5 | 13.8 | 1.8 | 0.8 | 2.2 |
| `embench-st` | 256 164 | 110.3 | 22.9 | 17.8 | 0.0 | 9.0 | 2.0 | 37.8 | 14.5 | 2.1 | 1.8 | 2.5 |
| `embench-statemate` | 954 517 | 108.3 | 23.3 | 19.5 | 0.0 | 9.0 | 0.4 | 37.5 | 12.8 | 3.8 | 0.1 | 1.9 |
| `embench-ud` | 768 584 | 107.4 | 22.7 | 17.4 | 0.1 | 9.0 | 2.0 | 37.4 | 14.3 | 1.9 | 0.3 | 2.3 |
| `embench-wikisort` | 489 064 | 109.6 | 23.0 | 18.1 | 0.0 | 9.0 | 1.6 | 37.8 | 13.9 | 2.6 | 1.3 | 2.3 |
| `membench-system-queue` | 781 561 | 107.8 | 22.8 | 17.5 | 0.1 | 9.0 | 1.9 | 37.5 | 14.3 | 2.2 | 0.2 | 2.4 |
| `membench-system-stream` | 676 838 | 105.5 | 22.8 | 17.7 | 0.0 | 9.0 | 1.1 | 37.3 | 13.1 | 2.2 | 0.4 | 1.8 |
| `membench-system-lists` | 925 617 | 106.8 | 22.6 | 16.9 | 0.0 | 9.0 | 2.0 | 37.4 | 14.3 | 1.5 | 0.9 | 2.3 |
| `membench-system-alloc` | 607 881 | 106.6 | 22.7 | 17.3 | 0.0 | 9.0 | 1.6 | 37.6 | 13.9 | 2.1 | 0.3 | 2.1 |
| `membench-system-packets` | 782 188 | 104.7 | 22.7 | 17.4 | 0.0 | 9.0 | 1.2 | 37.3 | 13.0 | 2.0 | 0.3 | 1.8 |
| `membench-system-calls` | 1 299 961 | 109.1 | 22.8 | 17.7 | 0.0 | 9.0 | 2.0 | 37.7 | 14.4 | 2.0 | 1.0 | 2.4 |
| `membench-system-copies` | 789 922 | 106.6 | 22.8 | 17.7 | 0.0 | 9.0 | 1.4 | 37.3 | 13.7 | 2.1 | 0.5 | 2.1 |
| `membench-system-interpreter` | 530 361 | 102.6 | 22.4 | 16.5 | 0.2 | 9.0 | 1.2 | 36.8 | 13.1 | 1.2 | 0.3 | 1.8 |
| `membench-arrays-dot` | 215 249 | 139.9 | 22.2 | 26.5 | 0.0 | 9.0 | 17.5 | 45.8 | 16.2 | 0.5 | 0.1 | 2.1 |
| `membench-arrays-biquad` | 67 231 | 106.3 | 22.6 | 17.1 | 0.0 | 9.0 | 2.0 | 37.3 | 14.3 | 1.6 | 0.1 | 2.3 |
| `membench-arrays-fft` | 1 014 343 | 106.8 | 22.6 | 17.2 | 0.0 | 9.0 | 2.0 | 37.3 | 14.3 | 1.8 | 0.2 | 2.3 |
| `membench-arrays-strided` | 178 377 | 108.9 | 22.9 | 17.8 | 0.0 | 9.0 | 1.9 | 37.9 | 14.4 | 2.7 | 0.0 | 2.4 |
| `membench-arrays-cipher` | 895 359 | 104.3 | 22.3 | 16.9 | 0.0 | 9.0 | 2.0 | 37.0 | 13.5 | 1.0 | 0.6 | 1.9 |
| `membench-arrays-hash` | 585 092 | 111.0 | 22.7 | 18.3 | 0.0 | 9.0 | 3.3 | 38.5 | 14.5 | 2.1 | 0.1 | 2.3 |
| `membench-arrays-bignum` | 903 526 | 107.4 | 22.7 | 17.4 | 0.0 | 9.0 | 2.0 | 37.4 | 14.4 | 2.0 | 0.1 | 2.4 |
| `membench-arrays-pixels` | 478 309 | 108.0 | 23.0 | 18.0 | 0.0 | 9.0 | 1.3 | 38.0 | 13.7 | 2.8 | 0.1 | 2.1 |
| `membench-system` | 3 129 581 | 106.9 | 22.8 | 17.5 | 0.0 | 9.0 | 1.6 | 37.4 | 13.8 | 2.0 | 0.6 | 2.1 |
| `membench-arrays` | 5 137 963 | 113.0 | 22.6 | 19.0 | 0.0 | 9.0 | 4.7 | 39.0 | 14.5 | 1.8 | 0.2 | 2.2 |
| `membench-code-queue` | 781 561 | 113.5 | 22.8 | 18.3 | 0.1 | 9.0 | 1.9 | 37.5 | 14.3 | 7.1 | 0.2 | 2.4 |
| `membench-code-stream` | 676 838 | 110.2 | 22.8 | 18.2 | 0.0 | 9.0 | 1.1 | 37.3 | 13.1 | 6.5 | 0.4 | 1.8 |
| `membench-code-lists` | 925 617 | 111.1 | 22.6 | 17.5 | 0.0 | 9.0 | 2.0 | 37.4 | 14.3 | 5.2 | 0.9 | 2.3 |
| `membench-code-alloc` | 607 881 | 111.4 | 22.7 | 17.9 | 0.0 | 9.0 | 1.6 | 37.6 | 13.9 | 6.3 | 0.3 | 2.1 |
| `membench-code-packets` | 782 188 | 108.9 | 22.7 | 17.9 | 0.0 | 9.0 | 1.2 | 37.3 | 13.0 | 5.8 | 0.3 | 1.8 |
| `membench-code-calls` | 1 299 961 | 115.4 | 22.8 | 18.5 | 0.0 | 9.0 | 2.0 | 37.7 | 14.4 | 7.5 | 1.0 | 2.4 |
| `membench-code-copies` | 789 922 | 112.0 | 22.8 | 18.4 | 0.0 | 9.0 | 1.4 | 37.3 | 13.7 | 6.8 | 0.5 | 2.1 |
| `membench-code-interpreter` | 530 361 | 105.7 | 22.4 | 16.9 | 0.2 | 9.0 | 1.2 | 36.8 | 13.1 | 3.9 | 0.3 | 1.8 |
| `membench-code` | 3 129 581 | 112.2 | 22.8 | 18.2 | 0.0 | 9.0 | 1.6 | 37.4 | 13.8 | 6.6 | 0.6 | 2.1 |
| `membench-registers-poll-short` | 1 060 801 | 119.8 | 22.2 | 16.4 | 0.0 | 9.0 | 2.0 | 36.4 | 31.1 | 0.6 | 0.0 | 2.1 |
| `membench-registers-timebase` | 1 680 001 | 111.8 | 22.4 | 16.7 | 0.0 | 9.0 | 2.0 | 36.7 | 21.7 | 1.0 | 0.2 | 2.2 |
| `membench-registers-status` | 2 000 001 | 115.1 | 22.5 | 17.1 | 0.1 | 9.0 | 2.0 | 37.1 | 23.2 | 1.5 | 0.4 | 2.3 |
| `membench-registers-items` | 5 710 001 | 106.4 | 22.6 | 16.9 | 0.0 | 9.0 | 1.5 | 37.2 | 15.6 | 1.7 | 0.0 | 2.0 |
| `membench-registers-writes` | 1 370 201 | 120.6 | 23.5 | 18.7 | 0.0 | 9.0 | 1.5 | 39.0 | 22.0 | 4.4 | 0.0 | 2.5 |
| `membench-registers-config` | 3 003 901 | 110.1 | 22.7 | 17.3 | 0.0 | 9.0 | 1.7 | 37.5 | 17.2 | 2.0 | 0.5 | 2.2 |
| `membench-registers-poll-long` | 1 010 129 | 120.0 | 22.0 | 16.0 | 0.0 | 9.0 | 2.0 | 36.0 | 33.0 | 0.0 | 0.0 | 2.0 |
| `membench-registers` | 1 489 296 | 115.9 | 22.4 | 16.7 | 0.0 | 9.0 | 1.9 | 36.8 | 25.7 | 1.1 | 0.1 | 2.1 |

- **The helpers are constant per form.** An aligned byte read runs 55 instructions of the helper, a halfword or word
  read 59, a write 68 (byte), 72 (halfword), or 71 (word), in a target without marks (79 to 86 with them); behind them
  the description's read runs 8 and its write 9 (`tables.py`, "Functions"). RAM's and flash's functions run 12 to 15.
- **The code test in Rust** is 4 instructions on a write to a target without code and 11 to 15 more on one with code
  (`membench-code`).

## The generated code against main's
Main's numbers from `numbers-main.toml` and `today.json`, the tip's from `split.json`. "Call, fixed" is `mov esi`,
`mov edx`, the context's address, `mov r8`, `mov rax`, `call rax`, `bt`, and `jb`; "Call, moves" is a store's operand
moves and a load's sign extension, which main has too; main's inline path is its flag stores, operand moves, alignment
test, `lea`, `cmp`, `ja`, base load, and access; main's flash path is 4 per flash access (the second check and the
jump back). The rise per access is the two sites' difference; 0.00 to 0.02 is rounding.

| Benchmark | Main's | Tip's | Rise | Accesses per 100 of main's | Saves | Call, fixed | Call, moves | Flags | Code test | Main's inline path | Main's flash path | Rise per access |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `coremark` | 14 407 989 | 26 817 372 | +86.1 % | 5.6 | 12.00 | 8.00 | 0.69 | 0.03 | 0.38 | 5.62 | 0.11 | 15.37 |
| `embench-aha-mont64` | 10 850 048 | 12 236 767 | +12.8 % | 0.8 | 12.00 | 8.00 | 1.07 | 0.02 | 0.74 | 6.50 | 0.00 | 15.31 |
| `embench-crc32` | 16 372 925 | 27 867 328 | +70.2 % | 5.3 | 12.00 | 8.00 | 0.60 | 0.00 | 0.40 | 5.40 | 2.40 | 13.20 |
| `embench-cubic` | 17 601 496 | 23 307 343 | +32.4 % | 2.4 | 12.00 | 8.00 | 0.92 | 0.03 | 0.29 | 7.35 | 0.44 | 13.44 |
| `embench-edn` | 17 932 341 | 35 336 907 | +97.1 % | 6.3 | 12.00 | 8.00 | 0.62 | 0.01 | 0.29 | 5.19 | 0.25 | 15.49 |
| `embench-huffbench` | 12 493 108 | 23 287 757 | +86.4 % | 5.4 | 12.00 | 8.00 | 0.92 | 0.03 | 0.75 | 5.61 | 0.03 | 16.05 |
| `embench-matmult-int` | 19 133 748 | 42 004 442 | +119.5 % | 7.4 | 12.00 | 8.00 | 0.75 | 0.03 | 0.75 | 5.40 | 0.00 | 16.13 |
| `embench-minver` | 15 760 696 | 23 059 294 | +46.3 % | 3.0 | 12.00 | 8.00 | 0.97 | 0.03 | 0.67 | 6.17 | 0.21 | 15.27 |
| `embench-nbody` | 11 155 251 | 14 307 113 | +28.3 % | 2.1 | 12.00 | 8.00 | 0.85 | 0.01 | 0.30 | 7.28 | 0.30 | 13.56 |
| `embench-nettle-aes` | 15 606 044 | 27 686 062 | +77.4 % | 6.1 | 12.00 | 8.00 | 0.20 | 0.00 | 0.15 | 5.17 | 2.47 | 12.71 |
| `embench-nettle-sha256` | 11 386 007 | 21 591 118 | +89.6 % | 5.9 | 12.00 | 8.00 | 0.79 | 0.01 | 0.65 | 5.62 | 0.57 | 15.26 |
| `embench-nsichneu` | 15 993 430 | 34 451 277 | +115.4 % | 7.7 | 12.00 | 8.00 | 0.01 | 0.00 | 0.01 | 5.01 | 0.00 | 15.01 |
| `embench-picojpeg` | 16 814 126 | 32 995 883 | +96.2 % | 6.1 | 12.00 | 8.00 | 1.23 | 0.01 | 0.81 | 5.88 | 0.42 | 15.75 |
| `embench-qrduino` | 13 621 278 | 24 050 488 | +76.6 % | 5.1 | 12.00 | 8.00 | 0.27 | 0.01 | 0.25 | 5.22 | 0.36 | 14.96 |
| `embench-sglib-combined` | 14 566 309 | 28 771 889 | +97.5 % | 6.4 | 12.00 | 8.00 | 0.67 | 0.02 | 0.48 | 5.80 | 0.21 | 15.15 |
| `embench-slre` | 14 322 941 | 24 762 643 | +72.9 % | 5.2 | 12.00 | 8.00 | 0.76 | 0.06 | 0.35 | 6.42 | 0.61 | 14.14 |
| `embench-st` | 14 517 888 | 18 012 357 | +24.1 % | 1.8 | 12.00 | 8.00 | 0.91 | 0.01 | 0.29 | 7.43 | 0.14 | 13.64 |
| `embench-statemate` | 9 885 040 | 25 856 472 | +161.6 % | 9.7 | 12.00 | 8.00 | 1.42 | 0.02 | 1.25 | 5.89 | 0.07 | 16.73 |
| `embench-ud` | 15 163 125 | 27 030 321 | +78.3 % | 5.1 | 12.00 | 8.00 | 0.69 | 0.11 | 0.54 | 5.85 | 0.05 | 15.44 |
| `embench-wikisort` | 10 599 110 | 17 750 263 | +67.5 % | 4.6 | 12.00 | 8.00 | 1.03 | 0.01 | 0.65 | 6.99 | 0.07 | 14.62 |
| `membench-system-queue` | 13 508 585 | 25 902 983 | +91.8 % | 5.8 | 12.00 | 8.00 | 0.76 | 0.05 | 0.72 | 5.66 | 0.02 | 15.86 |
| `membench-system-stream` | 13 634 266 | 23 944 227 | +75.6 % | 5.0 | 12.00 | 8.00 | 0.76 | 0.01 | 0.68 | 5.75 | 0.46 | 15.23 |
| `membench-system-lists` | 15 089 971 | 28 565 141 | +89.3 % | 6.1 | 12.00 | 8.00 | 0.61 | 0.03 | 0.35 | 6.16 | 0.26 | 14.56 |
| `membench-system-alloc` | 14 082 623 | 23 401 431 | +66.2 % | 4.3 | 12.00 | 8.00 | 0.75 | 0.03 | 0.59 | 5.81 | 0.23 | 15.33 |
| `membench-system-packets` | 14 021 723 | 26 029 283 | +85.6 % | 5.6 | 12.00 | 8.00 | 0.70 | 0.05 | 0.61 | 5.70 | 0.30 | 15.35 |
| `membench-system-calls` | 18 719 630 | 36 936 818 | +97.3 % | 6.9 | 12.00 | 8.00 | 0.85 | 0.04 | 0.35 | 6.76 | 0.47 | 14.01 |
| `membench-system-copies` | 13 188 403 | 25 148 389 | +90.7 % | 6.0 | 12.00 | 8.00 | 0.81 | 0.01 | 0.55 | 6.13 | 0.10 | 15.14 |
| `membench-system-interpreter` | 15 041 897 | 22 324 755 | +48.4 % | 3.5 | 12.00 | 8.00 | 0.43 | 0.18 | 0.35 | 5.69 | 1.54 | 13.73 |
| `membench-arrays-dot` | 15 732 269 | 18 685 311 | +18.8 % | 1.4 | 12.00 | 8.00 | 0.31 | 0.02 | 0.14 | 5.23 | 1.52 | 13.72 |
| `membench-arrays-biquad` | 12 864 917 | 13 915 850 | +8.2 % | 0.5 | 12.00 | 8.00 | 0.64 | 0.00 | 0.52 | 5.41 | 0.12 | 15.63 |
| `membench-arrays-fft` | 16 447 169 | 31 753 016 | +93.1 % | 6.2 | 12.00 | 8.00 | 0.63 | 0.00 | 0.58 | 5.54 | 0.58 | 15.09 |
| `membench-arrays-strided` | 13 496 520 | 16 408 450 | +21.6 % | 1.3 | 12.00 | 8.00 | 0.94 | 0.03 | 0.88 | 5.51 | 0.02 | 16.32 |
| `membench-arrays-cipher` | 15 062 339 | 28 092 445 | +86.5 % | 5.9 | 12.00 | 8.00 | 0.38 | 0.01 | 0.28 | 5.60 | 0.52 | 14.55 |
| `membench-arrays-hash` | 11 234 172 | 20 034 631 | +78.3 % | 5.2 | 12.00 | 8.00 | 0.84 | 0.00 | 0.68 | 5.63 | 0.85 | 15.04 |
| `membench-arrays-bignum` | 15 201 650 | 29 472 693 | +93.9 % | 5.9 | 12.00 | 8.00 | 0.70 | 0.00 | 0.63 | 5.53 | 0.00 | 15.79 |
| `membench-arrays-pixels` | 12 947 576 | 20 321 558 | +57.0 % | 3.7 | 12.00 | 8.00 | 1.04 | 0.00 | 0.82 | 5.95 | 0.50 | 15.42 |
| `membench-system` | 54 664 670 | 100 895 687 | +84.6 % | 5.7 | 12.00 | 8.00 | 0.76 | 0.04 | 0.50 | 6.16 | 0.38 | 14.77 |
| `membench-arrays` | 252 488 905 | 330 406 236 | +30.9 % | 2.0 | 12.00 | 8.00 | 0.66 | 0.01 | 0.55 | 5.54 | 0.52 | 15.17 |
| the shared | 288 182 900 | 511 183 096 | +77.4 % | 5.1 | 12.00 | 8.00 | 0.72 | 0.02 | 0.50 | 5.73 | 0.48 | 15.03 |
| the all | 825 610 185 | 1 333 422 000 | +61.5 % | 4.1 | 12.00 | 8.00 | 0.71 | 0.02 | 0.52 | 5.78 | 0.46 | 15.01 |
| the membench | 537 427 285 | 822 238 904 | +53.0 % | 3.5 | 12.00 | 8.00 | 0.70 | 0.03 | 0.53 | 5.82 | 0.44 | 14.99 |

What the rise per access consists of, on the mean of the 38 (15.01), and what each idea keeps of it:

| Piece of the call site | Per access | Who needs it | Under an inline fast path |
|---|---:|---|---|
| the saves | 12.00 | the 6 map registers a call clobbers, all pushed at every access, live or not; main's inline path clobbers rax, rcx, rdx only | gone from the served path; on the path's cold code |
| the call, fixed | 8.00 | the helper's arguments (the address, the word, the context, the budget: 4), the target and the call (2), the fault's test (2) | gone with the call |
| of which the depth | 1.00 | the context's `lea rdi, [rsp + N]`, the one instruction that knows the stack depth | gone; main's base load reads `[rsp + N]` at no extra instruction |
| of which the budget | 1.00 | `mov r8, r15`, for the instant | gone: RAM, flash, and a storage register read no instant |
| the moves | 0.71 | a store's value and address, a load's sign extension | stays; main's path has them too |
| the flag stores | 0.02 | the state words exact at each access | stays, as in main |
| the code test | 0.52 | `cmp`, `jne` after each store instruction | stays, unless a served store skips it ([What the new base changes](#the-new-base-and-the-ideas)) |
| the same from main | 5.78 + 0.46 | main's inline path and flash path | what replaces the above |

So of the 21.25 instructions of a call site and its code test, an inline path at main's cost (5.78, with the moves and
the flags in it) removes 14.95, and 0.52 more without the code test. An idea's own cost is in the 5: `lea`, `cmp`,
`ja`, the base load, and the access.

**The forms' table call** has the same shape with less of it removable. A call site loads its form's address from
`AccessTable` at translation (`mov rax, imm64; call rax`), so the form costs no instruction at run time. What each
call still runs, per access: 20.7 generated (12 saves, 8 call, 0.7 moves), and 55 to 72 of the helper, of which the
saves are 10 to 11.3, the instant 9, and the lookup 36 to 39 with the description's 8 or 9. An idea that keeps the
call and drops parts of it removes at most: the instant and the budget, 10 and 1 (for a target that reads no instant);
the generated saves, 12 minus the live registers; the helper's own saves, 10 to 11 (a leaf helper); the lookup, 36 (a
target known to the site). The generated part left is 8 of the call and the moves, against main's 5.8: no table call
reaches the 2 % target, since the fixed call alone is 2.2 above main's whole path.

## The bound
Per benchmark, the baseline, the tip, and the window and estimate if every access were free (the split's stage and
code test count as accesses there; 0.0 to 1.8 per access). The forwardings are 0 on every benchmark, as are the
baselines'. Source: `rank.json`.

| Benchmark | Baseline | Its window | Its estimate | Tip's window | Tip's rise | Outside the accesses | Its generated | Bound, window | Bound, estimate |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `coremark` | d17d639ff | 17 282 216 | 3 731 669 | 96 906 047 | +460.7 % | 12 346 701 | 9 603 026 | -28.6 % | -33.3 % |
| `embench-aha-mont64` | d17d639ff | 10 894 894 | 2 810 162 | 20 283 926 | +86.2 % | 10 219 609 | 10 177 181 | -6.2 % | -6.2 % |
| `embench-crc32` | d17d639ff | 16 394 839 | 4 240 588 | 100 859 917 | +515.2 % | 9 602 878 | 9 580 961 | -41.4 % | -41.5 % |
| `embench-cubic` | d17d639ff | 17 638 314 | 4 558 787 | 60 388 932 | +242.4 % | 13 617 447 | 13 582 404 | -22.8 % | -22.8 % |
| `embench-edn` | d17d639ff | 17 970 598 | 4 644 476 | 127 957 154 | +612.0 % | 11 828 336 | 11 792 554 | -34.2 % | -34.2 % |
| `embench-huffbench` | d17d639ff | 12 530 445 | 3 235 715 | 79 517 991 | +534.6 % | 8 703 070 | 8 668 279 | -30.5 % | -30.6 % |
| `embench-matmult-int` | d17d639ff | 19 172 909 | 4 955 641 | 162 622 929 | +748.2 % | 11 503 932 | 11 467 178 | -40.0 % | -40.1 % |
| `embench-minver` | d17d639ff | 15 800 797 | 4 082 020 | 64 185 137 | +306.2 % | 12 498 539 | 12 462 108 | -20.9 % | -20.9 % |
| `embench-nbody` | d17d639ff | 11 173 356 | 2 889 210 | 34 522 695 | +209.0 % | 8 984 159 | 8 966 286 | -19.6 % | -19.6 % |
| `embench-nettle-aes` | d17d639ff | 15 649 618 | 4 041 965 | 105 414 711 | +573.6 % | 8 316 212 | 8 275 474 | -46.9 % | -47.0 % |
| `embench-nettle-sha256` | d17d639ff | 11 424 374 | 2 948 976 | 78 177 786 | +584.3 % | 7 192 589 | 7 156 948 | -37.0 % | -37.1 % |
| `embench-nsichneu` | d17d639ff | 16 038 529 | 4 142 298 | 134 158 498 | +736.5 % | 9 881 015 | 9 838 274 | -38.4 % | -38.5 % |
| `embench-picojpeg` | d17d639ff | 16 857 142 | 4 354 859 | 120 927 252 | +617.4 % | 10 146 056 | 10 106 191 | -39.8 % | -39.9 % |
| `embench-qrduino` | d17d639ff | 13 662 945 | 3 527 911 | 78 890 827 | +477.4 % | 9 739 792 | 9 701 136 | -28.7 % | -28.8 % |
| `embench-sglib-combined` | d17d639ff | 14 593 436 | 3 772 674 | 108 104 206 | +640.8 % | 8 504 183 | 8 478 277 | -41.7 % | -41.8 % |
| `embench-slre` | d17d639ff | 14 346 524 | 3 709 642 | 87 526 791 | +510.1 % | 8 536 337 | 8 513 454 | -40.5 % | -40.6 % |
| `embench-st` | d17d639ff | 14 571 250 | 3 760 133 | 40 427 886 | +177.4 % | 12 167 614 | 12 116 451 | -16.5 % | -16.5 % |
| `embench-statemate` | d17d639ff | 9 924 262 | 2 560 225 | 107 537 668 | +983.6 % | 4 165 005 | 4 128 440 | -58.0 % | -58.2 % |
| `embench-ud` | d17d639ff | 15 196 802 | 3 927 249 | 92 981 070 | +511.8 % | 10 432 120 | 10 399 327 | -31.4 % | -31.4 % |
| `embench-wikisort` | d17d639ff | 10 629 985 | 2 745 169 | 60 119 372 | +465.6 % | 6 521 824 | 6 493 133 | -38.6 % | -38.7 % |
| `membench-system-queue` | d17d639ff | 14 153 431 | 3 498 724 | 93 834 259 | +563.0 % | 9 545 840 | 8 936 579 | -32.6 % | -33.8 % |
| `membench-system-stream` | d17d639ff | 15 122 860 | 3 531 275 | 81 952 379 | +441.9 % | 10 578 860 | 9 169 576 | -30.0 % | -32.7 % |
| `membench-system-lists` | d17d639ff | 16 145 851 | 3 908 302 | 108 200 856 | +570.1 % | 9 321 121 | 8 337 497 | -42.3 % | -44.7 % |
| `membench-system-alloc` | d17d639ff | 15 313 031 | 3 647 399 | 76 223 421 | +397.8 % | 11 392 952 | 10 225 777 | -25.6 % | -27.4 % |
| `membench-system-packets` | d17d639ff | 16 964 426 | 3 631 626 | 93 783 159 | +452.8 % | 11 872 603 | 9 088 436 | -30.0 % | -35.2 % |
| `membench-system-calls` | d17d639ff | 19 872 758 | 4 848 384 | 150 874 756 | +659.2 % | 9 082 697 | 8 018 534 | -54.3 % | -57.2 % |
| `membench-system-copies` | d17d639ff | 14 003 889 | 3 415 796 | 92 898 336 | +563.4 % | 8 660 517 | 7 893 975 | -38.2 % | -40.1 % |
| `membench-system-interpreter` | d17d639ff | 16 779 064 | 3 895 851 | 67 119 732 | +300.0 % | 12 710 893 | 11 046 811 | -24.2 % | -26.6 % |
| `membench-arrays-dot` | d17d639ff | 17 278 114 | 4 074 658 | 45 827 815 | +165.2 % | 15 703 936 | 14 255 287 | -9.1 % | -9.4 % |
| `membench-arrays-biquad` | d17d639ff | 13 483 077 | 3 332 014 | 20 188 559 | +49.7 % | 13 043 865 | 12 486 491 | -3.3 % | -2.9 % |
| `membench-arrays-fft` | d17d639ff | 17 390 386 | 4 259 817 | 119 249 822 | +585.7 % | 10 909 317 | 10 015 766 | -37.3 % | -39.1 % |
| `membench-arrays-strided` | d17d639ff | 14 371 691 | 3 495 599 | 32 772 981 | +128.0 % | 13 344 534 | 12 506 826 | -7.1 % | -7.3 % |
| `membench-arrays-cipher` | d17d639ff | 18 006 834 | 3 901 146 | 105 195 079 | +484.2 % | 11 810 853 | 9 077 135 | -34.4 % | -39.7 % |
| `membench-arrays-hash` | d17d639ff | 12 111 099 | 2 909 651 | 73 104 378 | +503.6 % | 8 163 565 | 7 361 232 | -32.6 % | -34.5 % |
| `membench-arrays-bignum` | d17d639ff | 15 678 635 | 3 937 227 | 107 537 915 | +585.9 % | 10 511 121 | 10 074 419 | -33.0 % | -33.7 % |
| `membench-arrays-pixels` | d17d639ff | 13 898 514 | 3 353 422 | 62 407 454 | +349.0 % | 10 730 655 | 9 828 842 | -22.8 % | -24.1 % |
| `membench-system` | d17d639ff | 65 397 578 | 14 158 150 | 377 064 329 | +476.6 % | 42 451 604 | 32 326 998 | -35.1 % | -40.9 % |
| `membench-arrays` | d17d639ff | 261 349 489 | 65 394 626 | 809 082 965 | +209.6 % | 228 677 547 | 220 427 013 | -12.5 % | -12.7 % |
| `membench-code-queue` | 741e5e2e3 | 237 086 478 | 6 550 784 | 98 219 374 | -58.6 % | 9 545 840 | 8 936 579 | -96.0 % | -64.7 % |
| `membench-code-stream` | 741e5e2e3 | 208 856 175 | 6 036 292 | 85 179 436 | -59.2 % | 10 578 860 | 9 169 576 | -94.9 % | -60.7 % |
| `membench-code-lists` | 741e5e2e3 | 275 596 609 | 7 187 925 | 112 156 451 | -59.3 % | 9 321 141 | 8 337 497 | -96.6 % | -70.0 % |
| `membench-code-alloc` | 741e5e2e3 | 189 852 717 | 6 042 401 | 79 112 686 | -58.3 % | 11 392 952 | 10 225 777 | -94.0 % | -56.2 % |
| `membench-code-packets` | 741e5e2e3 | 239 815 919 | 6 560 475 | 97 075 418 | -59.5 % | 11 872 593 | 9 088 436 | -95.0 % | -64.1 % |
| `membench-code-calls` | 741e5e2e3 | 390 772 603 | 9 257 801 | 159 084 663 | -59.3 % | 9 082 699 | 8 018 534 | -97.7 % | -77.6 % |
| `membench-code-copies` | 741e5e2e3 | 239 507 173 | 6 360 548 | 97 103 128 | -59.5 % | 8 660 519 | 7 893 975 | -96.4 % | -67.9 % |
| `membench-code-interpreter` | 741e5e2e3 | 163 223 803 | 5 772 912 | 68 770 169 | -57.9 % | 12 710 915 | 11 046 811 | -92.2 % | -50.4 % |
| `membench-code` | 741e5e2e3 | 956 533 386 | 25 476 222 | 393 447 088 | -58.9 % | 42 451 590 | 32 326 998 | -95.6 % | -67.1 % |
| `membench-registers-poll-short` | 3ac6d5b3b | 302 564 431 | 10 041 071 | 145 341 880 | -52.0 % | 18 263 361 | 18 105 090 | -94.0 % | -53.3 % |
| `membench-registers-timebase` | 3ac6d5b3b | 494 570 395 | 18 108 809 | 224 451 233 | -54.6 % | 36 633 114 | 36 363 159 | -92.6 % | -48.0 % |
| `membench-registers-status` | 3ac6d5b3b | 594 979 190 | 18 965 107 | 260 854 929 | -56.2 % | 30 696 810 | 30 264 330 | -94.8 % | -58.7 % |
| `membench-registers-items` | 3ac6d5b3b | 1 689 789 687 | 44 260 553 | 660 677 389 | -60.9 % | 53 251 270 | 52 978 144 | -96.8 % | -69.0 % |
| `membench-registers-writes` | 3ac6d5b3b | 405 893 987 | 10 511 794 | 175 538 338 | -56.8 % | 10 258 819 | 10 155 654 | -97.5 % | -75.0 % |
| `membench-registers-config` | 3ac6d5b3b | 881 553 503 | 23 735 989 | 359 826 927 | -59.2 % | 29 015 908 | 28 648 323 | -96.7 % | -68.7 % |
| `membench-registers-poll-long` | 3ac6d5b3b | 286 065 527 | 9 934 897 | 140 527 727 | -50.9 % | 19 315 960 | 19 157 550 | -93.2 % | -50.1 % |
| `membench-registers` | 3ac6d5b3b | 434 055 652 | 13 694 278 | 196 928 924 | -54.6 % | 24 299 751 | 22 745 402 | -94.4 % | -57.0 % |

## The gaps measured again
### Unaligned accesses
A split access costs 341 (`dot`, two pieces and three) to 473 host instructions (`cipher`, stores of three pieces),
against 98 to 102 for an aligned read and 112 to 116 for a write without marks: the site 20 to 21, the helper 42, the
cold alignment 51 to 63, `split` 26, `reach_pieces` 152 to 254, and the targets. It is 3.4 to 4.5 times an aligned
one.

| Benchmark | Unaligned | Writes | Words | Across 1 KB | Across 4 KB | Across targets | Per unaligned access | Their cost | Of the baseline's window | Aligned read, write |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `membench-system-stream` | 1 176 | 588 | 1 176 | 0 | 0 | 0 | 408.9 | 480 907 | 3.2 % | 98.2, 113.2 |
| `membench-system-packets` | 1 632 | 1 071 | 1 530 | 0 | 0 | 0 | 357.5 | 583 483 | 3.4 % | 98.5, 112.7 |
| `membench-arrays-dot` | 34 128 | 256 | 34 128 | 64 | 64 | 0 | 341.0 | 11 636 224 | 67.3 % | 100.7, 114.0 |
| `membench-arrays-cipher` | 3 355 | 3 355 | 3 294 | 0 | 0 | 0 | 473.4 | 1 588 178 | 8.8 % | 100.0, 112.7 |
| `membench-arrays-hash` | 6 682 | 26 | 6 682 | 26 | 13 | 0 | 401.1 | 2 680 368 | 22.1 % | 101.6, 115.6 |
| `membench-system` | 1 776 | 1 023 | 1 722 | 76 | 0 | 0 | 384.0 | 681 931 | 1.0 % | 100.2, 114.7 |
| `membench-arrays` | 148 520 | 4 702 | 148 454 | 296 | 264 | 0 | 346.2 | 51 416 509 | 19.7 % | 100.9, 115.2 |
| `membench-code-stream` | 1 176 | 588 | 1 176 | 0 | 0 | 0 | 438.3 | 515 403 | 0.2 % | 98.1, 125.7 |
| `membench-code-packets` | 1 632 | 1 071 | 1 530 | 0 | 0 | 0 | 386.4 | 630 607 | 0.3 % | 98.4, 124.9 |
| `membench-code` | 1 776 | 1 023 | 1 722 | 76 | 0 | 0 | 413.1 | 733 631 | 0.1 % | 100.2, 128.6 |

- No unaligned access crosses a target, so grants serve all of them where a target holds no code; 64 of `dot`'s and
  264 of `membench-arrays`' cross a 4 KB page. Nearly all are words.
- They are 67 % of main's whole window on `dot`, 22 % on `hash`, 20 % on `membench-arrays`, and 9 % on `cipher`; at
  main's cost per access the ideas that don't serve them stay 5.9 to 64.5 % above the baseline there.
- Main's inline path serves an unaligned word for the same 5 instructions as an aligned one, since the host takes it.
  The same holds for a grant or a page: the range check tests the last byte, all pieces share the access's instant,
  and a fault of one piece can't happen inside one granted range. Device memory needs the check that no grant covers
  it.

### Polled registers
Per benchmark and register with over 100 000 accesses; "Again" counts the reads that gave the register's last value,
with no bound on what came between; "Path per access" is the mean over the register's accesses. Source: `sites.json`,
`rank.json`.

| Benchmark | Register | Read class | Write class | Reads | Again | Writes | Path per access | Their share of the window |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `membench-registers-poll-short` | `BenchFlag.STATUS` | effect | effect | 870 400 | 816 000 | 0 | 120.0 | 71.9 % |
| `membench-registers-timebase` | `BenchCounter.VALUE` | effect | ignored | 102 000 | 0 | 0 | 114.1 | 5.2 % |
| `membench-registers-timebase` | `BenchCounter.UP` | effect | ignored | 831 000 | 0 | 0 | 114.1 | 42.2 % |
| `membench-registers-status` | `BenchFlag.STATUS` | effect | effect | 800 000 | 660 000 | 124 000 | 122.0 | 43.2 % |
| `membench-registers-items` | `BenchFifo.RX` | effect | ignored | 256 000 | 0 | 0 | 113.7 | 4.4 % |
| `membench-registers-items` | `BenchFifo.STATUS` | storage | ignored | 512 000 | 511 999 | 0 | 113.7 | 8.8 % |
| `membench-registers-items` | `BenchFifo.TX` | storage | ignored | 0 | 0 | 256 000 | 119.4 | 4.6 % |
| `membench-registers-writes` | `BenchPort.SETCLR` | storage | effect | 0 | 0 | 998 400 | 127.5 | 72.5 % |
| `membench-registers-config` | `BenchPort.CFG2` | storage | storage | 39 900 | 5 700 | 62 700 | 119.5 | 3.4 % |
| `membench-registers-config` | `BenchPort.CFG3` | storage | storage | 39 900 | 0 | 62 700 | 119.5 | 3.4 % |
| `membench-registers-config` | `BenchPort2.CFG2` | storage | storage | 57 000 | 0 | 79 800 | 119.1 | 4.5 % |
| `membench-registers-config` | `BenchPort2.CFG3` | storage | storage | 57 000 | 17 100 | 79 800 | 119.1 | 4.5 % |
| `membench-registers-poll-long` | `BenchFlag.STATUS` | effect | effect | 1 006 880 | 1 005 952 | 0 | 120.0 | 86.0 % |
| `membench-registers` | `BenchFlag.STATUS` | effect | effect | 752 176 | 690 990 | 19 530 | 119.5 | 46.8 % |

- **A poll** costs 114 to 122 on the path, of which about 32 is the bench model. `STATUS` is 72 % of `poll-short`'s
  window and 86 % of `poll-long`'s; with `UP` at 42 % of `timebase`'s, they are the reads no storage class serves.
- **The value repeats:** 94 % of `poll-short`'s polls, 83 % of `status`', and 99.9 % of `poll-long`'s give the last
  value; none of `UP`'s, `VALUE`'s, or `RX`'s. An expiry on the value ("holds until t") serves the repeats at main's
  cost plus a test (`EXPIRY` 3, an estimate): `poll-long`'s estimate is 24.3 % below its baseline's, against 2.5 % to 2.6 %
  above under every other idea.

### What the bench peripherals can't show
The bench peripherals' time is a count of the accesses to them, not the instant (6b's decisions;
`bench-peripherals.md`, "Time"). An inline access that isn't counted shifts every later `STATUS`, `VALUE`, and `UP`,
so register descriptions, events, and expiry change what this firmware observes, unless an inline access counts itself
(about 1 to 2 more instructions) or the time is the instant. The numbers above are what such registers would cost with
the instant as their time. The baselines of `membench-registers` hold, since they're the path's.

## The ideas
Each with the accesses it serves and the cost it assumes per served access. The served access's path is removed at its
measured cost, the rest stays; `mean_inline`, main's path averaged over the 38, prices a benchmark main didn't run
(5.78).

| Idea | Serves | Cost per served access | The extra over main's inline path |
|---|---|---|---|
| bound | every access, free | 0 | none |
| grants per site | an aligned access to RAM or flash at a site whose last target it hits, unless a write to a target with code | main's inline path + 1 | a slot's load, an estimate; 0 if the range is patched into the site |
| a page table, 4 KB or 1 KB | every aligned access to RAM or flash, unless a write to a page that holds a mark | the grant's + 2 | the entry's load and test, an estimate |
| register descriptions | the page table's, and the registers' storage reads and storage or ignored writes | the page table's | an estimate; a write mask would add more |
| an event per access | the page table's, and every bench write | the page table's, + 4 per event | the record, an estimate |
| the same, unaligned | the above, and the unaligned accesses inside one target (grants) or page (the others) | the same | none: the check tests the last byte |
| expiry | grants, the storage registers, and the polled reads that repeat | the grant's, + 3 per register read | the expiry's load, compare, and jump, an estimate |
| mapped | every access to RAM or flash, unaligned too | main's path less 4 (`lea`, `cmp`, `ja`, base load) | SAFIREFUZZ's: the guest's memory mapped at a fixed offset in the host, faults taken as signals; the offset's register is free only if it is pinned |
| combined | aligned and unaligned (in a page) to RAM and flash, the storage registers, and the registers' writes as events | main's path, + 4 per event; no code test on a served write | none |

**SAFIREFUZZ** (`usenix-sec23-seidel-safirefuzz`, §4.1, pp. 2905-2906): its accesses are the host's own, unchecked, on
an AArch32 host with the device's layout. On x86-64 the form is a reservation of 4 GB per machine with a base
register, which several machines can each have; the first report said no host can. "Mapped" counts it. Its window is
the lowest of the ideas on the 38 (-15.6 %), because it drops the check main has. Its faulting accesses cost a signal,
which no instruction count sees; peripherals then need a path of their own (SAFIREFUZZ hooks HAL functions), and the
bus faults, the unmapped holes of the memory map, and the execute-never rules have to come from the page protection.

### Per benchmark
The rise of the window and of the estimate over the baseline, in %, `window / estimate`; the larger of the two is
judged. The register descriptions and events equal the pages on these 47 benchmarks, where no register is accessed; likewise with the unaligned accesses. Source: `rank.json`, `rank-today.json`, printed by `tables.py`.

| Benchmark | Grants | Pages, 1 KB | Grants, unaligned | Pages, unaligned | Mapped | Combined |
|---|---:|---:|---:|---:|---:|---:|
| `coremark` | +5.3 / +7.1 | +14.5 / +18.3 | +5.3 / +7.1 | +14.5 / +18.3 | -18.2 / -20.9 | -1.3 / -0.6 |
| `embench-aha-mont64` | +1.5 / +1.4 | +3.1 / +3.1 | +1.5 / +1.4 | +3.1 / +3.1 | -2.7 / -2.7 | -0.0 / -0.0 |
| `embench-crc32` | -5.3 / -5.3 | +5.3 / +5.3 | -5.3 / -5.3 | +5.3 / +5.3 | -31.9 / -31.9 | -12.7 / -12.8 |
| `embench-cubic` | +2.2 / +2.1 | +6.8 / +6.9 | +2.2 / +2.1 | +6.8 / +6.9 | -10.0 / -10.0 | -1.1 / -1.1 |
| `embench-edn` | +6.6 / +6.5 | +19.0 / +19.1 | +6.6 / +6.5 | +19.0 / +19.1 | -24.8 / -24.8 | -1.6 / -1.6 |
| `embench-huffbench` | +9.3 / +9.3 | +19.9 / +20.0 | +9.3 / +9.3 | +19.9 / +20.0 | -17.6 / -17.7 | -0.2 / -0.2 |
| `embench-matmult-int` | +13.0 / +13.0 | +27.7 / +27.8 | +13.0 / +13.0 | +27.7 / +27.8 | -24.0 / -24.1 | -0.0 / -0.0 |
| `embench-minver` | +4.4 / +4.4 | +10.4 / +10.4 | +4.4 / +4.4 | +10.4 / +10.4 | -10.8 / -10.8 | -0.7 / -0.7 |
| `embench-nbody` | +2.1 / +2.1 | +6.2 / +6.2 | +2.1 / +2.1 | +6.2 / +6.2 | -8.3 / -8.3 | -0.6 / -0.6 |
| `embench-nettle-aes` | -7.9 / -8.0 | +4.1 / +4.2 | -7.9 / -8.0 | +4.1 / +4.2 | -38.4 / -38.5 | -15.0 / -15.0 |
| `embench-nettle-sha256` | +7.3 / +6.5 | +18.0 / +18.1 | +7.3 / +6.5 | +18.0 / +18.1 | -23.0 / -23.0 | -3.3 / -3.3 |
| `embench-nsichneu` | +8.3 / +7.8 | +23.0 / +23.1 | +8.3 / +7.8 | +23.0 / +23.1 | -30.6 / -30.7 | -0.0 / -0.0 |
| `embench-picojpeg` | +8.6 / +8.5 | +20.6 / +20.7 | +8.6 / +8.5 | +20.6 / +20.7 | -22.0 / -22.1 | -2.6 / -2.6 |
| `embench-qrduino` | +5.0 / +4.6 | +14.7 / +14.8 | +5.0 / +4.6 | +14.7 / +14.8 | -21.0 / -21.0 | -1.8 / -1.8 |
| `embench-sglib-combined` | +8.2 / +8.1 | +20.9 / +20.9 | +8.2 / +8.1 | +20.9 / +20.9 | -24.1 / -24.1 | -1.5 / -1.5 |
| `embench-slre` | +4.1 / +3.9 | +14.1 / +14.1 | +4.1 / +3.9 | +14.1 / +14.1 | -21.9 / -21.9 | -3.1 / -3.1 |
| `embench-st` | +2.1 / +2.0 | +5.5 / +5.6 | +2.1 / +2.0 | +5.5 / +5.6 | -6.8 / -6.8 | -0.3 / -0.2 |
| `embench-statemate` | +21.2 / +21.1 | +40.2 / +40.4 | +21.2 / +21.1 | +40.2 / +40.4 | -27.1 / -27.2 | -0.7 / -0.6 |
| `embench-ud` | +7.6 / +7.6 | +17.7 / +17.7 | +7.6 / +7.6 | +17.7 / +17.7 | -17.7 / -17.8 | -0.2 / -0.2 |
| `embench-wikisort` | +7.4 / +7.3 | +16.4 / +16.5 | +7.4 / +7.3 | +16.4 / +16.5 | -15.8 / -15.8 | -0.4 / -0.3 |
| `membench-system-queue` | +9.2 / +9.9 | +20.2 / +21.4 | +9.2 / +9.9 | +20.2 / +21.4 | -18.4 / -19.1 | -0.3 / -0.1 |
| `membench-system-stream` | +8.1 / +6.2 | +17.0 / +16.1 | +5.0 / +6.1 | +13.9 / +16.0 | -17.5 / -18.8 | -2.6 / -2.3 |
| `membench-system-lists` | +5.8 / +6.7 | +17.2 / +18.9 | +5.8 / +6.7 | +17.2 / +18.9 | -22.9 / -24.0 | -2.0 / -1.7 |
| `membench-system-alloc` | +5.1 / +5.9 | +12.9 / +14.5 | +5.1 / +5.9 | +12.9 / +14.5 | -14.9 / -15.7 | -1.3 / -1.0 |
| `membench-system-packets` | +8.6 / +7.5 | +17.6 / +18.6 | +5.2 / +7.3 | +14.3 / +18.5 | -18.0 / -20.6 | -2.3 / -1.7 |
| `membench-system-calls` | +5.4 / +6.1 | +18.4 / +20.0 | +5.4 / +6.1 | +18.4 / +20.0 | -27.4 / -28.6 | -3.5 / -3.3 |
| `membench-system-copies` | +8.3 / +8.8 | +19.1 / +20.7 | +8.3 / +8.8 | +19.1 / +20.7 | -20.4 / -21.3 | -0.9 / -0.6 |
| `membench-system-interpreter` | -0.9 / -0.7 | +5.3 / +6.4 | -0.9 / -0.7 | +5.3 / +6.4 | -16.9 / -18.3 | -5.3 / -5.4 |
| `membench-arrays-dot` | +65.6 / +2.5 | +67.2 / +4.8 | -0.5 / -0.5 | +1.6 / +2.2 | -7.2 / -7.4 | -2.3 / -2.1 |
| `membench-arrays-biquad` | +0.3 / +0.7 | +1.2 / +1.8 | +0.3 / +0.7 | +1.2 / +1.8 | -2.2 / -1.9 | -0.5 / -0.1 |
| `membench-arrays-fft` | +5.6 / +6.2 | +17.2 / +18.5 | +5.6 / +6.2 | +17.2 / +18.5 | -23.6 / -24.7 | -3.7 / -3.6 |
| `membench-arrays-strided` | +2.1 / +2.5 | +4.5 / +5.1 | +2.1 / +2.5 | +4.5 / +5.1 | -4.2 / -4.1 | -0.3 / -0.0 |
| `membench-arrays-cipher` | +10.9 / +4.8 | +21.2 / +16.7 | +2.2 / +4.5 | +12.5 / +16.4 | -22.3 / -25.2 | -3.8 / -3.1 |
| `membench-arrays-hash` | +26.2 / +5.2 | +35.0 / +15.5 | +4.4 / +4.4 | +13.5 / +14.8 | -20.5 / -21.7 | -4.3 / -4.4 |
| `membench-arrays-bignum` | +9.1 / +9.7 | +20.6 / +21.5 | +9.1 / +9.7 | +20.6 / +21.5 | -19.7 / -20.1 | -0.3 / -0.0 |
| `membench-arrays-pixels` | +4.3 / +4.9 | +11.1 / +12.3 | +4.3 / +4.9 | +11.1 / +12.3 | -13.0 / -13.6 | -2.1 / -1.8 |
| `membench-system` | +5.7 / +6.5 | +15.0 / +17.9 | +4.7 / +6.5 | +14.1 / +17.9 | -19.5 / -22.2 | -2.7 / -2.2 |
| `membench-arrays` | +21.4 / +2.9 | +24.9 / +6.9 | +2.1 / +2.1 | +5.8 / +6.2 | -8.0 / -8.1 | -1.2 / -1.0 |
| `membench-code-queue` | -80.3 / -24.8 | -92.8 / -35.1 | -80.3 / -24.8 | -92.8 / -35.1 | -95.1 / -56.8 | -94.1 / -46.6 |
| `membench-code-stream` | -79.6 / -22.4 | -91.5 / -32.1 | -79.7 / -22.5 | -91.8 / -32.2 | -94.0 / -52.5 | -92.9 / -42.8 |
| `membench-code-lists` | -84.0 / -29.2 | -93.1 / -35.3 | -84.0 / -29.2 | -93.1 / -35.3 | -95.5 / -58.7 | -94.3 / -46.5 |
| `membench-code-alloc` | -79.3 / -22.7 | -90.9 / -30.9 | -79.3 / -22.7 | -90.9 / -30.9 | -93.1 / -49.1 | -92.0 / -40.2 |
| `membench-code-packets` | -81.1 / -25.8 | -91.7 / -34.4 | -81.2 / -25.8 | -91.9 / -34.4 | -94.2 / -56.0 | -93.1 / -45.6 |
| `membench-code-calls` | -79.7 / -24.3 | -94.0 / -37.2 | -79.7 / -24.3 | -94.0 / -37.2 | -96.3 / -62.6 | -95.1 / -49.3 |
| `membench-code-copies` | -80.3 / -24.4 | -93.0 / -35.2 | -80.3 / -24.4 | -93.0 / -35.2 | -95.3 / -57.7 | -94.2 / -46.6 |
| `membench-code-interpreter` | -83.1 / -26.0 | -89.2 / -28.2 | -83.1 / -26.0 | -89.2 / -28.2 | -91.5 / -44.9 | -90.3 / -36.2 |
| `membench-code` | -80.0 / -24.5 | -92.1 / -34.5 | -80.0 / -24.5 | -92.2 / -34.5 | -94.5 / -56.7 | -93.3 / -45.6 |

At main's cost per served access:

| Benchmark | Grants | Pages, 1 KB | Grants, unaligned | Pages, unaligned | Mapped | Combined |
|---|---:|---:|---:|---:|---:|---:|
| `coremark` | +0.6 / +1.5 | +0.5 / +1.5 | +0.6 / +1.5 | +0.5 / +1.5 | -18.2 / -20.9 | -1.3 / -0.6 |
| `embench-aha-mont64` | +0.6 / +0.6 | +0.6 / +0.6 | +0.6 / +0.6 | +0.6 / +0.6 | -2.7 / -2.7 | -0.0 / -0.0 |
| `embench-crc32` | -10.6 / -10.6 | -10.6 / -10.6 | -10.6 / -10.6 | -10.6 / -10.6 | -31.9 / -31.9 | -12.7 / -12.8 |
| `embench-cubic` | -0.2 / -0.3 | -0.4 / -0.4 | -0.2 / -0.3 | -0.4 / -0.4 | -10.0 / -10.0 | -1.1 / -1.1 |
| `embench-edn` | +0.3 / +0.3 | +0.3 / +0.3 | +0.3 / +0.3 | +0.3 / +0.3 | -24.8 / -24.8 | -1.6 / -1.6 |
| `embench-huffbench` | +3.9 / +3.9 | +3.8 / +3.9 | +3.9 / +3.9 | +3.8 / +3.9 | -17.6 / -17.7 | -0.2 / -0.2 |
| `embench-matmult-int` | +5.6 / +5.6 | +5.6 / +5.6 | +5.6 / +5.6 | +5.6 / +5.6 | -24.0 / -24.1 | -0.0 / -0.0 |
| `embench-minver` | +1.4 / +1.4 | +1.3 / +1.3 | +1.4 / +1.4 | +1.3 / +1.3 | -10.8 / -10.8 | -0.7 / -0.7 |
| `embench-nbody` | +0.1 / +0.0 | -0.0 / -0.0 | +0.1 / +0.0 | -0.0 / -0.0 | -8.3 / -8.3 | -0.6 / -0.6 |
| `embench-nettle-aes` | -14.0 / -14.1 | -14.1 / -14.1 | -14.0 / -14.1 | -14.1 / -14.1 | -38.4 / -38.5 | -15.0 / -15.0 |
| `embench-nettle-sha256` | +1.5 / +0.6 | +0.5 / +0.5 | +1.5 / +0.6 | +0.5 / +0.5 | -23.0 / -23.0 | -3.3 / -3.3 |
| `embench-nsichneu` | +0.6 / +0.1 | +0.0 / +0.0 | +0.6 / +0.1 | +0.0 / +0.0 | -30.6 / -30.7 | -0.0 / -0.0 |
| `embench-picojpeg` | +2.5 / +2.4 | +2.3 / +2.4 | +2.5 / +2.4 | +2.3 / +2.4 | -22.0 / -22.1 | -2.6 / -2.6 |
| `embench-qrduino` | -0.1 / -0.5 | -0.6 / -0.6 | -0.1 / -0.5 | -0.6 / -0.6 | -21.0 / -21.0 | -1.8 / -1.8 |
| `embench-sglib-combined` | +1.8 / +1.6 | +1.6 / +1.6 | +1.8 / +1.6 | +1.6 / +1.6 | -24.1 / -24.1 | -1.5 / -1.5 |
| `embench-slre` | -1.1 / -1.3 | -1.3 / -1.3 | -1.1 / -1.3 | -1.3 / -1.3 | -21.9 / -21.9 | -3.1 / -3.1 |
| `embench-st` | +0.3 / +0.3 | +0.3 / +0.3 | +0.3 / +0.3 | +0.3 / +0.3 | -6.8 / -6.8 | -0.3 / -0.2 |
| `embench-statemate` | +11.6 / +11.4 | +11.3 / +11.4 | +11.6 / +11.4 | +11.3 / +11.4 | -27.1 / -27.2 | -0.7 / -0.6 |
| `embench-ud` | +2.5 / +2.5 | +2.5 / +2.5 | +2.5 / +2.5 | +2.5 / +2.5 | -17.7 / -17.8 | -0.2 / -0.2 |
| `embench-wikisort` | +2.8 / +2.7 | +2.6 / +2.6 | +2.8 / +2.7 | +2.6 / +2.6 | -15.8 / -15.8 | -0.4 / -0.3 |
| `membench-system-queue` | +3.7 / +4.1 | +3.6 / +4.1 | +3.7 / +4.1 | +3.6 / +4.1 | -18.4 / -19.1 | -0.3 / -0.1 |
| `membench-system-stream` | +3.7 / +1.2 | +3.6 / +1.2 | +0.5 / +1.1 | +0.4 / +1.1 | -17.5 / -18.8 | -2.6 / -2.3 |
| `membench-system-lists` | +0.1 / +0.5 | +0.0 / +0.5 | +0.1 / +0.5 | +0.0 / +0.5 | -22.9 / -24.0 | -2.0 / -1.7 |
| `membench-system-alloc` | +1.1 / +1.6 | +1.0 / +1.5 | +1.1 / +1.6 | +1.0 / +1.5 | -14.9 / -15.7 | -1.3 / -1.0 |
| `membench-system-packets` | +4.0 / +1.9 | +3.8 / +1.9 | +0.6 / +1.8 | +0.5 / +1.7 | -18.0 / -20.6 | -2.3 / -1.7 |
| `membench-system-calls` | -1.1 / -0.8 | -1.2 / -0.8 | -1.1 / -0.8 | -1.2 / -0.8 | -27.4 / -28.6 | -3.5 / -3.3 |
| `membench-system-copies` | +2.7 / +2.8 | +2.2 / +2.7 | +2.7 / +2.8 | +2.2 / +2.7 | -20.4 / -21.3 | -0.9 / -0.6 |
| `membench-system-interpreter` | -4.1 / -4.2 | -4.2 / -4.2 | -4.1 / -4.2 | -4.2 / -4.2 | -16.9 / -18.3 | -5.3 / -5.4 |
| `membench-arrays-dot` | +64.5 / +1.4 | +64.1 / +1.4 | -1.8 / -1.9 | -2.1 / -1.9 | -7.2 / -7.4 | -2.3 / -2.1 |
| `membench-arrays-biquad` | -0.2 / +0.2 | -0.3 / +0.2 | -0.2 / +0.2 | -0.3 / +0.2 | -2.2 / -1.9 | -0.5 / -0.1 |
| `membench-arrays-fft` | -0.2 / -0.0 | -0.3 / -0.0 | -0.2 / -0.0 | -0.3 / -0.0 | -23.6 / -24.7 | -3.7 / -3.6 |
| `membench-arrays-strided` | +0.9 / +1.1 | +0.8 / +1.1 | +0.9 / +1.1 | +0.8 / +1.1 | -4.2 / -4.1 | -0.3 / -0.0 |
| `membench-arrays-cipher` | +5.9 / -1.1 | +6.3 / -1.1 | -2.8 / -1.4 | -2.4 / -1.4 | -22.3 / -25.2 | -3.8 / -3.1 |
| `membench-arrays-hash` | +21.4 / +0.1 | +20.7 / +0.0 | -0.4 / -0.8 | -1.0 / -0.9 | -20.5 / -21.7 | -4.3 / -4.4 |
| `membench-arrays-bignum` | +3.4 / +3.7 | +3.3 / +3.7 | +3.4 / +3.7 | +3.3 / +3.7 | -19.7 / -20.1 | -0.3 / -0.0 |
| `membench-arrays-pixels` | +0.8 / +1.2 | +0.8 / +1.2 | +0.8 / +1.2 | +0.8 / +1.2 | -13.0 / -13.6 | -2.1 / -1.8 |
| `membench-system` | +0.9 / +0.8 | +0.7 / +0.8 | -0.1 / +0.8 | -0.3 / +0.7 | -19.5 / -22.2 | -2.7 / -2.2 |
| `membench-arrays` | +19.5 / +1.0 | +19.2 / +0.9 | +0.2 / +0.1 | -0.1 / +0.1 | -8.0 / -8.1 | -1.2 / -1.0 |
| `membench-code-queue` | -80.5 / -26.7 | -93.8 / -44.4 | -80.5 / -26.7 | -93.8 / -44.4 | -95.1 / -56.8 | -94.1 / -46.6 |
| `membench-code-stream` | -79.8 / -24.2 | -92.5 / -40.8 | -79.9 / -24.3 | -92.7 / -40.9 | -94.0 / -52.5 | -92.9 / -42.8 |
| `membench-code-lists` | -84.2 / -31.6 | -94.1 / -45.4 | -84.2 / -31.6 | -94.1 / -45.4 | -95.5 / -58.7 | -94.3 / -46.5 |
| `membench-code-alloc` | -79.5 / -24.3 | -91.9 / -38.7 | -79.5 / -24.3 | -91.9 / -38.7 | -93.1 / -49.1 | -92.0 / -40.2 |
| `membench-code-packets` | -81.4 / -27.8 | -92.6 / -43.6 | -81.4 / -27.8 | -92.9 / -43.7 | -94.2 / -56.0 | -93.1 / -45.6 |
| `membench-code-calls` | -79.9 / -26.4 | -95.0 / -48.1 | -79.9 / -26.4 | -95.0 / -48.1 | -96.3 / -62.6 | -95.1 / -49.3 |
| `membench-code-copies` | -80.5 / -26.3 | -94.0 / -44.8 | -80.5 / -26.3 | -94.0 / -44.8 | -95.3 / -57.7 | -94.2 / -46.6 |
| `membench-code-interpreter` | -83.4 / -27.9 | -90.2 / -35.4 | -83.4 / -27.9 | -90.2 / -35.4 | -91.5 / -44.9 | -90.3 / -36.2 |
| `membench-code` | -80.2 / -26.5 | -93.1 / -44.0 | -80.2 / -26.5 | -93.2 / -44.0 | -94.5 / -56.7 | -93.3 / -45.6 |

`membench-registers`, and its assumptions as [above](#what-the-bench-peripherals-cant-show):

| Benchmark | Grants | Pages, 1 KB | Register descriptions | Events | Expiry | Mapped | Combined |
|---|---:|---:|---:|---:|---:|---:|---:|
| `membench-registers-poll-short` | -54.5 / -0.1 | -54.4 / +0.3 | -57.7 / -2.2 | -57.7 / -1.3 | -87.5 / -24.7 | -54.6 / -1.1 | -58.9 / -4.1 |
| `membench-registers-timebase` | -68.7 / -11.4 | -68.4 / -9.4 | -68.4 / -9.4 | -68.5 / -9.4 | -69.5 / -12.0 | -69.4 / -16.3 | -69.0 / -13.1 |
| `membench-registers-status` | -73.6 / -20.0 | -73.3 / -17.1 | -73.3 / -17.2 | -76.6 / -18.9 | -85.9 / -29.8 | -74.5 / -27.1 | -77.3 / -24.8 |
| `membench-registers-items` | -87.8 / -36.2 | -87.2 / -30.7 | -92.1 / -36.0 | -88.9 / -31.9 | -92.6 / -41.5 | -89.2 / -49.9 | -93.2 / -46.8 |
| `membench-registers-writes` | -64.9 / -10.8 | -64.7 / -9.0 | -64.8 / -9.1 | -93.0 / -30.4 | -65.0 / -10.9 | -65.4 / -15.4 | -94.5 / -45.5 |
| `membench-registers-config` | -80.6 / -27.4 | -80.2 / -23.2 | -93.4 / -36.9 | -88.7 / -28.9 | -93.9 / -42.2 | -81.7 / -38.1 | -94.3 / -45.4 |
| `membench-registers-poll-long` | -50.9 / +2.6 | -50.9 / +2.6 | -51.0 / +2.6 | -51.0 / +2.6 | -89.7 / -24.3 | -50.9 / +2.6 | -51.0 / +2.5 |
| `membench-registers` | -65.7 / -10.8 | -65.5 / -9.0 | -68.7 / -11.6 | -69.1 / -10.9 | -86.4 / -27.5 | -66.3 / -15.4 | -70.9 / -16.7 |

At main's cost per served access:

| Benchmark | Grants | Pages, 1 KB | Register descriptions | Events | Expiry | Mapped | Combined |
|---|---:|---:|---:|---:|---:|---:|---:|
| `membench-registers-poll-short` | -54.5 / -0.3 | -54.5 / -0.3 | -57.8 / -3.4 | -57.9 / -2.6 | -87.8 / -27.3 | -54.6 / -1.1 | -58.9 / -4.1 |
| `membench-registers-timebase` | -68.8 / -12.4 | -68.8 / -12.4 | -68.8 / -12.4 | -68.9 / -12.4 | -69.7 / -13.0 | -69.4 / -16.3 | -69.0 / -13.1 |
| `membench-registers-status` | -73.8 / -21.4 | -73.8 / -21.4 | -73.9 / -21.4 | -77.2 / -23.8 | -86.2 / -32.1 | -74.5 / -27.1 | -77.3 / -24.8 |
| `membench-registers-items` | -88.1 / -38.9 | -88.1 / -38.9 | -93.1 / -45.6 | -89.7 / -40.6 | -93.0 / -44.7 | -89.2 / -49.9 | -93.2 / -46.8 |
| `membench-registers-writes` | -65.0 / -11.7 | -65.0 / -11.7 | -65.1 / -11.8 | -94.0 / -40.5 | -65.1 / -11.8 | -65.4 / -15.4 | -94.5 / -45.5 |
| `membench-registers-config` | -80.8 / -29.6 | -80.8 / -29.6 | -94.4 / -46.7 | -89.5 / -37.5 | -94.3 / -45.4 | -81.7 / -38.1 | -94.3 / -45.4 |
| `membench-registers-poll-long` | -50.9 / +2.6 | -50.9 / +2.6 | -51.0 / +2.5 | -51.0 / +2.5 | -90.1 / -26.9 | -50.9 / +2.6 | -51.0 / +2.5 |
| `membench-registers` | -65.8 / -11.7 | -65.8 / -11.7 | -69.1 / -15.0 | -69.5 / -14.4 | -86.7 / -30.0 | -66.3 / -15.4 | -70.9 / -16.7 |

### The room of a served access
"Room" is the cost of a served access at which the combined idea reaches 2 %, by the window and by the estimate (the
smaller binds); the columns `+k` are its larger rise with `k` more instructions than main's path per served access. On
the 38: +0 leaves 38 inside, +1 13, +2 6, +3 1, +4 none. Source: `rank.py`'s last table.

| Benchmark | Room, window | Room, estimate | Today, per access | +0 | +1 | +2 | +3 | +4 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| `coremark` | 6.32 | 6.09 | 5.62 | -0.64 | +4.96 | +10.57 | +16.17 | +21.78 |
| `embench-aha-mont64` | 8.95 | 8.91 | 6.50 | -0.01 | +0.83 | +1.66 | +2.50 | +3.33 |
| `embench-crc32` | 8.18 | 8.18 | 5.40 | -12.75 | -7.43 | -2.12 | +3.19 | +8.51 |
| `embench-cubic` | 8.63 | 8.62 | 7.35 | -1.07 | +1.34 | +3.75 | +6.16 | +8.57 |
| `embench-edn` | 5.76 | 5.75 | 5.19 | -1.57 | +4.70 | +10.96 | +17.23 | +23.50 |
| `embench-huffbench` | 6.02 | 6.02 | 5.61 | -0.19 | +5.19 | +10.57 | +15.96 | +21.34 |
| `embench-matmult-int` | 5.68 | 5.67 | 5.40 | -0.00 | +7.41 | +14.82 | +22.23 | +29.64 |
| `embench-minver` | 7.07 | 7.06 | 6.17 | -0.68 | +2.35 | +5.38 | +8.41 | +11.45 |
| `embench-nbody` | 8.55 | 8.55 | 7.28 | -0.63 | +1.45 | +3.53 | +5.62 | +7.70 |
| `embench-nettle-aes` | 7.97 | 7.97 | 5.17 | -15.01 | -8.94 | -2.85 | +3.24 | +9.33 |
| `embench-nettle-sha256` | 6.53 | 6.52 | 5.62 | -3.33 | +2.54 | +8.42 | +14.29 | +20.17 |
| `embench-nsichneu` | 5.27 | 5.27 | 5.01 | -0.00 | +7.69 | +15.38 | +23.07 | +30.76 |
| `embench-picojpeg` | 6.63 | 6.63 | 5.88 | -2.58 | +3.53 | +9.64 | +15.75 | +21.86 |
| `embench-qrduino` | 5.97 | 5.96 | 5.22 | -1.82 | +3.29 | +8.41 | +13.53 | +18.64 |
| `embench-sglib-combined` | 6.34 | 6.34 | 5.80 | -1.49 | +4.94 | +11.38 | +17.82 | +24.26 |
| `embench-slre` | 7.42 | 7.42 | 6.42 | -3.14 | +2.02 | +7.17 | +12.33 | +17.48 |
| `embench-st` | 8.71 | 8.70 | 7.43 | -0.24 | +1.52 | +3.29 | +5.05 | +6.81 |
| `embench-statemate` | 6.17 | 6.16 | 5.89 | -0.64 | +9.02 | +18.68 | +28.33 | +37.99 |
| `embench-ud` | 6.29 | 6.29 | 5.85 | -0.23 | +4.83 | +9.90 | +14.97 | +20.04 |
| `embench-wikisort` | 7.50 | 7.50 | 6.99 | -0.35 | +4.27 | +8.88 | +13.50 | +18.11 |
| `membench-system-queue` | 6.08 | 6.02 | 5.66 | -0.09 | +5.70 | +11.48 | +17.27 | +23.05 |
| `membench-system-stream` | 6.78 | 6.62 | 5.75 | -2.29 | +2.67 | +7.64 | +12.60 | +17.57 |
| `membench-system-lists` | 6.85 | 6.75 | 6.16 | -1.65 | +4.48 | +10.61 | +16.75 | +22.88 |
| `membench-system-alloc` | 6.65 | 6.50 | 5.81 | -1.01 | +3.30 | +7.62 | +11.94 | +16.25 |
| `membench-system-packets` | 6.64 | 6.36 | 5.70 | -1.67 | +3.91 | +9.49 | +15.07 | +20.65 |
| `membench-system-calls` | 7.61 | 7.52 | 6.76 | -3.27 | +3.68 | +10.62 | +17.57 | +24.51 |
| `membench-system-copies` | 6.64 | 6.56 | 6.13 | -0.59 | +5.40 | +11.39 | +17.38 | +23.37 |
| `membench-system-interpreter` | 8.00 | 7.80 | 5.69 | -5.32 | -1.92 | +1.60 | +5.13 | +8.66 |
| `membench-arrays-dot` | 8.66 | 8.21 | 5.23 | -2.07 | -0.71 | +0.66 | +2.03 | +3.40 |
| `membench-arrays-biquad` | 10.44 | 9.36 | 5.41 | -0.06 | +0.46 | +0.98 | +1.51 | +2.03 |
| `membench-arrays-fft` | 6.51 | 6.44 | 5.54 | -3.58 | +2.58 | +8.75 | +14.92 | +21.09 |
| `membench-arrays-strided` | 7.35 | 7.04 | 5.51 | -0.03 | +1.30 | +2.62 | +3.94 | +5.26 |
| `membench-arrays-cipher` | 6.76 | 6.46 | 5.60 | -3.12 | +2.83 | +8.77 | +14.72 | +20.66 |
| `membench-arrays-hash` | 6.94 | 6.86 | 5.63 | -4.34 | +0.79 | +6.00 | +11.21 | +16.41 |
| `membench-arrays-bignum` | 5.93 | 5.87 | 5.53 | -0.01 | +5.93 | +11.87 | +17.82 | +23.76 |
| `membench-arrays-pixels` | 7.13 | 6.99 | 5.95 | -1.84 | +1.85 | +5.55 | +9.24 | +12.94 |
| `membench-system` | 7.14 | 6.88 | 6.16 | -2.16 | +3.57 | +9.29 | +15.02 | +20.74 |
| `membench-arrays` | 7.17 | 7.04 | 5.54 | -1.05 | +0.99 | +3.02 | +5.06 | +7.09 |

The slack is the smaller room less main's path: 0.26 (`embench-nsichneu`) to 3.95 (`membench-arrays-biquad`), under
0.5 on 9 benchmarks and under 1 on 25. On main's baseline the rise per instruction is what the concept says: about 5 %
for 5 accesses per 100 generated instructions, 9.7 for `embench-statemate`.

### What each idea serves
Source: `rank.json`'s `served`.

| Benchmark | Accesses | Combined | Mapped | Expiry | Register descriptions, unaligned | Events | Register descriptions | Pages, unaligned | Pages, 4 KB | Pages, 1 KB | Grants, unaligned | Grants |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `coremark` | 807 554 | 807 554 | 807 554 | 807 270 | 807 554 | 807 554 | 807 554 | 807 554 | 807 554 | 807 554 | 807 270 | 807 270 |
| `membench-system-stream` | 676 838 | 676 838 | 676 838 | 676 670 | 676 838 | 675 662 | 675 662 | 676 838 | 675 662 | 675 662 | 676 670 | 675 494 |
| `membench-system-packets` | 782 188 | 782 188 | 782 188 | 781 836 | 782 188 | 780 556 | 780 556 | 782 188 | 780 556 | 780 556 | 781 836 | 780 204 |
| `membench-arrays-dot` | 215 249 | 215 185 | 215 249 | 215 114 | 215 185 | 181 121 | 181 121 | 215 185 | 181 121 | 181 121 | 215 114 | 180 986 |
| `membench-arrays-cipher` | 895 359 | 895 359 | 895 359 | 895 044 | 895 359 | 892 004 | 892 004 | 895 359 | 892 004 | 892 004 | 895 044 | 891 689 |
| `membench-arrays-hash` | 585 092 | 585 066 | 585 092 | 584 852 | 585 066 | 578 410 | 578 410 | 585 066 | 578 410 | 578 410 | 584 852 | 578 170 |
| `membench-system` | 3 129 581 | 3 129 505 | 3 129 581 | 3 127 918 | 3 129 505 | 3 127 805 | 3 127 805 | 3 129 505 | 3 127 805 | 3 127 805 | 3 127 918 | 3 126 142 |
| `membench-arrays` | 5 137 963 | 5 137 667 | 5 137 963 | 5 136 970 | 5 137 667 | 4 989 443 | 4 989 443 | 5 137 667 | 4 989 443 | 4 989 443 | 5 136 970 | 4 988 450 |
| `membench-code-queue` | 781 561 | 781 561 | 781 561 | 485 650 | 781 561 | 781 561 | 781 561 | 781 561 | 781 561 | 781 561 | 485 650 | 485 650 |
| `membench-code-stream` | 676 838 | 676 838 | 676 838 | 419 092 | 676 838 | 675 662 | 675 662 | 676 838 | 675 662 | 675 662 | 419 092 | 418 504 |
| `membench-code-lists` | 925 617 | 925 617 | 925 617 | 661 841 | 925 617 | 925 617 | 925 617 | 925 617 | 925 617 | 925 617 | 661 841 | 661 841 |
| `membench-code-alloc` | 607 881 | 607 881 | 607 881 | 384 070 | 607 881 | 607 881 | 607 881 | 607 881 | 607 881 | 607 881 | 384 070 | 384 070 |
| `membench-code-packets` | 782 188 | 782 188 | 782 188 | 514 981 | 782 188 | 780 556 | 780 556 | 782 188 | 780 556 | 780 556 | 514 981 | 514 420 |
| `membench-code-calls` | 1 299 961 | 1 299 961 | 1 299 961 | 750 951 | 1 299 961 | 1 299 961 | 1 299 961 | 1 299 961 | 1 299 961 | 1 299 961 | 750 951 | 750 951 |
| `membench-code-copies` | 789 922 | 789 922 | 789 922 | 479 947 | 789 922 | 789 922 | 789 922 | 789 922 | 789 922 | 789 922 | 479 947 | 479 947 |
| `membench-code-interpreter` | 530 361 | 530 361 | 530 361 | 418 706 | 530 361 | 530 361 | 530 361 | 530 361 | 530 361 | 530 361 | 418 706 | 418 706 |
| `membench-code` | 3 129 581 | 3 129 505 | 3 129 581 | 1 950 650 | 3 129 505 | 3 127 805 | 3 127 805 | 3 129 505 | 3 127 805 | 3 127 805 | 1 950 650 | 1 949 897 |
| `membench-registers-poll-short` | 1 060 801 | 190 401 | 78 201 | 977 485 | 161 501 | 163 201 | 161 501 | 78 201 | 78 201 | 78 201 | 78 185 | 78 185 |
| `membench-registers-timebase` | 1 680 001 | 696 001 | 693 001 | 731 964 | 693 001 | 696 001 | 693 001 | 693 001 | 693 001 | 693 001 | 692 965 | 692 965 |
| `membench-registers-status` | 2 000 001 | 1 200 001 | 1 040 001 | 1 701 952 | 1 042 001 | 1 200 001 | 1 042 001 | 1 040 001 | 1 040 001 | 1 040 001 | 1 039 952 | 1 039 952 |
| `membench-registers-items` | 5 710 001 | 5 454 001 | 4 684 001 | 5 451 958 | 5 452 001 | 4 942 001 | 5 452 001 | 4 684 001 | 4 684 001 | 4 684 001 | 4 683 958 | 4 683 958 |
| `membench-registers-writes` | 1 370 201 | 1 370 201 | 369 201 | 371 791 | 371 801 | 1 367 601 | 371 801 | 369 201 | 369 201 | 369 201 | 369 191 | 369 191 |
| `membench-registers-config` | 3 003 901 | 3 003 901 | 1 955 101 | 3 003 880 | 3 003 901 | 2 616 301 | 3 003 901 | 1 955 101 | 1 955 101 | 1 955 101 | 1 955 080 | 1 955 080 |
| `membench-registers-poll-long` | 1 010 129 | 3 249 | 1 335 | 1 008 692 | 2 756 | 2 785 | 2 756 | 1 335 | 1 335 | 1 335 | 1 319 | 1 319 |
| `membench-registers` | 1 489 296 | 672 928 | 489 328 | 1 300 433 | 607 429 | 623 845 | 607 429 | 489 328 | 489 328 | 489 328 | 489 159 | 489 159 |

## The invariants
What the path gives an access today, and what an inline path has to keep. "The oracle" is the path without it, at the
same observations.

- **The instant.** The helper computes it for each access (9 instructions). RAM, flash, and a storage register don't
  read it, so a served access needs none. An event per access must record it: the budget and the block's constant, at
  the record, and the delivery computes the instant; the record's 4 instructions include neither of them. Expiry
  compares the budget with the expiry's: a constant instant becomes a constant budget, so it must be rewritten at each entry into translated code.
- **The pieces.** A split access's pieces share its instant and are routed one by one; a range that holds the whole
  access holds each piece, so one host access is the same observation in RAM. A write needs the same atomicity: no
  other master exists, and no piece faults inside the range. A refused access (Device, `Align::Natural`) must miss
  every grant, or the site tests the alignment first, as main's does with `test` and `jnz`.
- **The marks.** A write to a marked halfword must reach `write_marked`, so a write grant excludes the marked bytes.
  And a fetch that marks a page (`Soc::fetch`, when a block is translated) has to take back the write grants that
  cover it: slots cleared, patched sites unpatched, or the page's entry changed. The translation runs outside the
  code, so nothing is in flight. None of the 55 benchmarks writes to a marked page in its window;
  `code-self-modifying` does in 133 of its 159 writes (the first report).
- **The code key.** A change of the code flushes the cache, which drops every patched site; slots and tables that
  aren't in the code hold addresses of host memory, so they must drop when a chip is cloned, replaced by
  `Soc::state_mut`, or given a fresh key.
- **The faults.** A served access can't fault, because its range holds the whole access; a miss goes to the path,
  which builds the fault at the access's address, with the state words exact as before the instruction. Inline, the
  flag and ITSTATE stores stay before the access, as main's, at 0.02 per access.
- **An instruction of several accesses** (LDM, STM, PUSH) is checked per access, its stage as today; a miss at word k
  after k served words is the path's order.
- **Host memory.** A direct access needs the address of the model's bytes. Main had `HostRegion` in the address space;
  `Ram` and `Flash` keep theirs in a `Vec`, behind a trait with no such address, so each idea but events needs the
  target to give one, which the concept calls a grant. Feature 8 left `unsafe` in `sim` out (its P9), so reading those
  bytes stays with the engine or the translated code.

Per idea, how the fast path meets them:

| Idea | Instants | Pieces and alignment | Marks and key | Faults | Open |
|---|---|---|---|---|---|
| grants per site | not needed | one range per site, the last byte's test covers the unaligned | a site's write grant ends where a target's marks start; the fetch's mark drops it | miss to the path | slot or patched code, and the drop on a mark and on a clone |
| page table | not needed | an access across a page misses | a marked page has no write entry; the entry is the one place a fetch changes | miss to the path | the granule, the table's place in the context, its entry's cost |
| register descriptions | storage only | words only; an unaligned or narrow access misses | a register holds no code | miss to the path; a hole is no entry | what "storage" promises, masks, time-dependent values, the access count |
| an event per access | recorded | as the page's | as the page's | a write that faults isn't deferred | the delivery point, the order with the path's accesses |
| expiry | compared | words only | as the grants' | miss to the path | what value expires, and who says so (the model's response) |
| mapped | not needed | the host's, unaligned too | page protection: the host's 4 KB granule holds each marked page read-only | a signal per fault, unwound into the block | the signal's handler, the reservation, `unsafe`, 16 KB or larger host pages |

### The new base and the ideas
Feature 8 makes a served access worth less than it was (about 104 against 281), and changes what an idea needs:

- **An idea that keeps the call is pointless for the 2 %:** the fixed call is 8 generated instructions, above main's
  5.8 for the whole path. Skipping the alignment, the instant, or the lookup inside the helper is worth 1.7, 9, and 36
  of its 85: a cheaper helper could bring an access from 104 to about 60, an estimate, and stays ten times main's.
- **The alignment as an idea is done:** the core's test of an aligned access is 0.4 to 2 instructions per access of
  the 8 forms that have it, so the alignment rule needs no fast path. What is left is the split access (341 and more,
  cold).
- **The route table (P3b) is the coarse page table, in Rust:** 256 entries on the top byte, one window per 16 MB. A
  generated table of it would serve the RAM and flash windows of these machines, at the cost of a page table's entry
  (a load, a test, a base and a bounds check in place of 36 instructions); it needs no revocation but the marks',
  since a window's slot doesn't change. It is no finer than a target, so a peripheral block inside the window misses,
  and a register's storage isn't reached.
- **The constant forms make a site's cost exact** (55, 59, 68 to 72), so the accesses an idea leaves on the path are
  priced at measured costs, not at an average; and an idea that hits 99 % of the sites' accesses loses 1 % of 104, not
  1 % of 281.
- **The events' gain shrinks:** a register write costs 127 on the path (`writes`), 288 at feature 7; an event removes
  it but for the record and the delivery, which still runs the target's function (28 to 35 of the 127) and which the
  estimate leaves out. So the events' estimate is a lower bound of their cost.
- **The code test is the cheapest thing to remove and the only part of the generated rise that no idea of the first
  report removed.** It sits after each store instruction, for the writes that change code. Under any grant that
  excludes marked bytes no served write can change code, so the test is needed only where a store took the path. Doing
  it there needs a cold continuation of the instruction (a store instruction of several words finishes its other
  stores first), which costs code size, not instructions.
- **The saves aren't an idea's but the call's:** an inline path keeps all its registers, so it needs no liveness; a
  path kept on the cold code can push only the live ones, which no count here prices.

## Caveats
- The extra instructions of the ideas are estimates; `--today-cost` and the room show what they decide. No idea was
  built or measured in wall time, and instructions aren't cycles (`cmp`, `ja`, and a load are cheaper than a `call`
  and a `ret`); the estimate counts 0.259 cycles per generated instruction and no Rust, which the window counts.
- Flash accesses: main's inline path checks RAM first, so a flash access costs 4 more in main. The ideas price a
  served access at the first check's cost, which is why `embench-crc32` (60 % flash) and `embench-nettle-aes` (62 %)
  end below main's baseline.
- `embench-matmult-int`, `embench-nsichneu`, and `embench-statemate` have 7 to 10 accesses per 100 of main's generated
  instructions, the densest; they decide the 2 %.
- The probe runs only on the study branch, whose counts are the same as feature 7's; the product changed nothing.

## Departures from the first report
- The baseline is main's, not 865aa8648's.
- The per-access removal is per direction and kind of access ([The scripts](#the-scripts)).
- SAFIREFUZZ is priced ("Mapped"), and the unaligned accesses, the expiring reads, and the combination are.

## Commits not kept
The commits this note names that neither main nor memory-access holds (d17d639ff, ae0040d2f, 5de55440d, 741e5e2e3,
3ac6d5b3b, 129df7c31, 70fa52b63 and 865aa8648) were prototypes, spikes, baselines, or states before a rebase; they
weren't kept, and the numbers here stand.

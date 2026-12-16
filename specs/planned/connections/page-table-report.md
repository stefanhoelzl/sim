# Feature 8: the route by a page table, the author's report

Status: built on the branch `connections-feature-8` from f0a56310c, 2026-12-15; `./x gate --full` and
`./x memcheck -p sim -p sim-engine` pass on the finished tree with the drafted other-tests patch applied. Step 2 stopped
on `membench-code` against `main`; the human accepted its rise as the cost of the bench machine's real route and
judged the table against the tree ([Decisions](page-table.md#decisions)). Milestone: [connections](README.md).

## Step 1: the spikes
[spikes/page-table.md](spikes/page-table.md). The first, the note's `match`, stopped at (b): LLVM's cold call-site
rule kept six leaves of each write form out of line. The second, the table of functions the human chose, passes:
(a) no function of a target past the description is built; (b) every access helper is the route and a `jmp`, 0
pushes before it on every form; (c) the debug test build -7.2 % against the tree's, the medians of three.

## Step 2: the measurement
### Against `main` and d5d46e234
`./x bench d5d46e234` on the 65, and the same numbers against `main`'s `bench/numbers.toml`; `generated` equal on all.

| Benchmark | against d5d46e234 (the tree) | against `main` |
|---|---:|---:|
| `membench-code-queue` | +1.10 % | +10.57 % |
| `membench-code-stream` | +2.32 % | +11.89 % |
| `membench-code-lists` | +0.79 % | +9.27 % |
| `membench-code-alloc` | +0.95 % | +9.00 % |
| `membench-code-packets` | +2.27 % | +12.21 % |
| `membench-code-calls` | +1.15 % | +12.11 % |
| `membench-code-copies` | +2.14 % | +12.19 % |
| `membench-code-interpreter` | +0.29 % | +5.55 % |
| `membench-code` | +1.34 % | +11.17 % |
| `membench-registers-poll-short` | -8.29 % | -3.35 % |
| `membench-registers-timebase` | -6.29 % | -3.74 % |
| `membench-registers-status` | -6.36 % | -2.37 % |
| `membench-registers-items` | -4.65 % | -2.79 % |
| `membench-registers-writes` | -11.80 % | -11.78 % |
| `membench-registers-config` | -7.01 % | -4.83 % |
| `membench-registers-poll-long` | -8.40 % | -3.31 % |
| `membench-registers` | -7.54 % | -3.20 % |
| sigbench, its six | -6.14 % to -8.24 % | |
| CoreMark | -0.17 % | +1.08 % |
| the other 41 | -0.19 % to 0.00 % | +0.01 % to +1.29 % |

The rises are Rust's: `generated` is equal. Per store of `membench-code-calls`, +0.95 host instructions against the
tree, +9.1 against `main`'s `CpuOnly`, whose route was one compare.

### The seven maps
The route maps' maps rebuilt from their table ([maps.py](spikes/page-table/maps.py), the scratch machine
[maps.patch](spikes/page-table/maps.patch), [maps.sh](spikes/page-table/maps.sh), the rule
[regret.awk](spikes/page-table/regret.awk)): map 1 exact from `inventory.toml` with the memories' aliases, SRAM4, and
the external windows, the PPB left out; 1b the same with SRAM1 to SRAM3 three targets; 2 to 4 as approximate as they
were; 5 the bench machine; 6 xorshift32 from 0x5EED2026. Each keeps the flash, the SRAM, membench's five blocks, and
sigbench's six. Regret, the mean over the rule's twelve benchmarks of window / the better scheme's - 1:

| Map | Targets | the tree | the table |
|---|---:|---:|---:|
| 1 full U585 | 222 | 28.69 % | 0.00 % |
| 1b U585, SRAM1/2/3 split | 224 | 28.80 % | 0.00 % |
| 2 nRF53-like | 97 | 7.82 % | 0.00 % |
| 3 RP2040-like | 54 | 5.31 % | 0.00 % |
| 4 G0-like | 34 | 4.44 % | 0.30 % |
| 5 bench | 59 | 5.50 % | 0.11 % |
| 6 synthetic | 113 | 8.43 % | 0.00 % |
| **worst** | | **28.80 %** (1b) | **0.30 %** (4) |

The table passes: its worst regret is below the tree's. Its windows are equal on maps 1 to 6, every benchmark to the
instruction (`membench-code` 123 865 671, CoreMark 17 449 453, `poll-short` 84 802 364); 1b's SRAM split moves
`membench-code` to 122 545 236. The tree's `poll-short` grows from 90.3 M (map 4) to 134.6 M (map 1). On map 4, 34
targets, the tree's `membench-code` is 3.4 % below the table's, its only benchmark above it.

### A shared page
The bench machine has none. On a scratch chip of 64 windows ([shared_page.rs](spikes/page-table/shared_page.rs)),
`Bus::read_quick` costs 74 host instructions per access at a plain page, through the bus's own table of functions, and
72 at a page two windows share, through the cold `shared` and the tree. In the engine a shared page's function adds
`Bus::read_quick`'s second lookup and that call to the helper's path.

### The listing check
[routes.awk](spikes/page-table/routes.awk) on `profile`: the ten access helpers push nothing and reserve no stack;
`read` is 10 instructions, `write` 7, each ending in `jmp *(%r9,%rax,8)`. Of the 91 route functions, the success path
of each pushes nothing; the functions whose every path is a fault push one register for their call of `refused`, and
the shared pages' functions, off the bench machine's path, push 4 to 7.

### Wall time
Not measured here: the machine's load average stayed between 8 and 14 (other sessions'), above 2. By the human's
decision it runs on a quiet machine together with `./x bench-reference`, before the milestone's merge
([Decisions](page-table.md#decisions)): the `profile` runners of d5d46e234 (A) and this branch (B), ten runs each
alternating on `membench-code-calls`, `membench-registers-poll-short`, `-items`, `sigbench-chain`, and CoreMark, with
`./x perf stat -e instructions:u,cycles:u,branch-misses:u,bp_de_redirect:u`; B passes where its median is at most A's
median plus the larger of the two spreads.

Measured on 2026-12-16 from 09:15, the load 0.38 at the start and 4.39 at the end, of which the 300 containers of
`./x perf` are a part: the `--release` runners, A from a worktree of d5d46e234, 30 runs per side (a run takes 7 to
17 ms, so ten were too few), alternating, A first in odd rounds; every run `stops 120`. The medians, the spread the
slowest run less the fastest; the whole process, the table's build and the translation included:

| Benchmark | wall A (spread) | wall B (spread) | `cycles:u` A (spread) | `cycles:u` B (spread) | `instructions:u` B/A | `branch-misses:u` B/A |
|---|---:|---:|---:|---:|---:|---:|
| `membench-code-calls` | 8.51 ms (4.36) | 9.42 ms (4.81), +10.7 % | 17.21 M (3.05) | 17.60 M (2.68), +2.30 % | +2.58 % | +1.6 % |
| `membench-registers-poll-short` | 8.74 ms (4.63) | 9.40 ms (5.29), +7.5 % | 22.65 M (3.07) | 21.70 M (1.91), -4.16 % | -6.57 % | +0.7 % |
| `membench-registers-items` | 11.74 ms (4.23) | 12.00 ms (4.20), +2.2 % | 33.28 M (1.41) | 32.39 M (7.42), -2.69 % | -3.62 % | -1.6 % |
| `sigbench-chain` | 12.66 ms (6.57) | 12.84 ms (7.29), +1.4 % | 34.87 M (4.25) | 34.31 M (12.38), -1.61 % | -6.00 % | -4.8 % |
| CoreMark | 9.31 ms (3.73) | 8.97 ms (4.70), -3.7 % | 19.03 M (1.86) | 19.21 M (1.51), +0.92 % | +1.82 % | -2.5 % |

**B passes on all five**, by wall time and by `cycles:u`: each median of B is below A's plus the larger spread. The
wall time decides little: its spread is 35 % to 55 % of its median, and on `poll-short` it rises 7.5 % where the
cycles fall 4.2 %. The cycles follow the instructions, and the branch misses and `bp_de_redirect:u` (-11.8 % to
+4.4 %) show no penalty of the indirect jump. `membench-code-calls` costs +2.3 % cycles and CoreMark +0.9 %: the
whole process's instructions, the table's build included, rise +2.58 % and +1.82 %, beside the window's +1.15 % and
-0.17 % of `./x bench`. The scripts: `target/ab/ab.sh` and `sum.sh` in the author's worktree, not committed.

## Steps 3 and 4: the code
- **Tests first**: sim `tests/unit/pages.rs`, the survey's four chips and the 4-byte one at every access
  of the route check, the sweep of every page in parts of 256 MB, `routes_allocate_nothing`, and two threads at a chip
  type's first bus; sim-model-bench `tests/unit/holding.rs`. They passed on the tree.
- **The code**: the page table, its registry and thread-local last table, the helpers' tables
  of functions, the bus's visitors' tables, `Code::fetch_held`, the tree for split pages only; `table.rs`'s tests of
  one table per chip type, by address. The coverage run found what the spike didn't: the answers' arms moved into one
  function per form (`read_answered`, `write_answered`), since a route's function takes one target's arms only; the
  tables built by a macro, which only the compiler runs; the tree instantiated only on a chip with a split page, its
  path for a list of no window gone; `unrouted` of one instance; the mapping's abort in `memory/table/unmapped.rs`,
  added to `coverage-exempt-files` beside the watchdog's abort, since it ends its process before the profile is
  written; a test of a fetch across a window's end on a page boundary, which only the tree's leaf of a gap reached
  before.
- **The listing check** on the finished tree: unchanged from the spike's, every access helper 0 pushes and a `jmp`.
- **The numbers**: `bench/numbers.toml` written; the finished tree's numbers equal it.
- **The docs:** the stale text of [What it deletes](page-table.md#what-it-deletes), route.md's Decision 3,
  `routes_allocate_nothing` in the coding guidelines' runtime hygiene, the milestone's Open item.

## Checks
- `./x check`: pass.
- `./x memcheck -p sim -p sim-engine` (before the diff read's fixes, the drafted patch applied): pass, 1 380 of 1 380;
  after them, 1 381 of 1 381.
- `./x gate --full` (before the diff read's fixes, the drafted patch applied): pass, 330 s; after them, on the
  clean tree of the code in feature 8's commit, pass, 323 s; the speed check's summary against `main`: 9 of
  59 rise more than 2 %, `membench-code`'s nine, the worst `membench-code-packets` +12.21 %.

## The mutation run
The milestone's run of feature 7 came before this feature's code, so `./x mutants --base f0a56310c`, feature 8's
parent, on the branch `connections-finish` (2026-12-15 and 16): 320 mutants, in `native.rs` 93, `memory.rs` 141,
`table.rs` 77, `code.rs` 9; `tree.rs`, `unmapped.rs`, `lib.rs`, and `map.rs` none.
- **The first run**, on 50229067e: 318 killed, 1 survived, 1 suppressed.
- **The last full run**, on c0399f8b8 with the skips and the tests in, started at a load of 1.14 (other sessions' load
  rose to 9.6 during it): **308 killed, 2 survived, 10 suppressed**, nothing timed out, out of memory, uncovered, or
  unviable. The 2 survivors are the equivalent ones listed below.

**Load moves the verdicts.** Two runs' baselines failed on the watchdog (`tree::most` past 300 ms of CPU) at a load of
11 to 25. The runs that finished under load killed mutants that a quiet run kept: the first run the two `other`
mutants and `write_answered`'s `+ 1`, all equivalent; five runs `fresh`'s two and `QuickRead`'s and `QuickWrite`'s
`none` four, which only the run that started quiet (2026-12-16 10:11, load 0.77) kept, and which pass sim's, the
engine's, the bench machine's, and the Cortex-M model's tests by scratch mutation; three of four runs
`memory.rs:2788`'s. A kill under load is weak evidence; each mutant any run kept is sorted below.

**Killed by a new test**, each checked by a scratch mutation of its own:
- `memory.rs:2788` `unary.remove_not`, `Bus::unrouted`'s `!C::CONNECTIONS.is_empty()`: only the engine's route 0 calls
  it, and no test asked it on a chip with connections. `pages.rs`
  `unrouted_empties_the_record_on_a_chip_with_connections`, on `signals.rs`' board: a delivery's record, then
  `unrouted`, the record empty.
- `memory.rs:1893` and `:1915`, `stmt.delete_call` and `unary.remove_not` each, `QuickRead`'s and `QuickWrite`'s
  `none`, the engine's shared page at a gap: `pages.rs` `a_quick_access_at_a_gap_of_a_shared_page_empties_the_record`,
  `read_quick` and `write_quick` at 0x80 of the board, whose windows all lie in its first page, after a delivery.

**Equivalent, marked beside the code:**
- `native.rs`, `expr.increment` of `write`'s tail call into its route's function and of `write_at`'s call of
  `write_answered`: "bit 0 of the answer, which the generated code doesn't read"; a store's answer is 0,
  `SLOW_FAULT` (bit 32), or `SLOW_ENDED` (bits 32 and 33), as at `write_at`'s other two calls, which feature 7
  marked. The skip binds the whole call, so it also suppresses `write`'s arguments' four `+ 1`, `address`, `word`,
  `value`, and `budget`, whose `- 1` the tests kill; feature 7's skip of `write_general`'s call in `write_at` does the
  same. Moving the call into a block of its own lines didn't narrow it.
- `table.rs:114` `literal.int_increment`, the build's `target.shape.size > 0` → `> 1`: a size is a multiple of 4, a
  check of the description, so 0 or at least 4.
- `memory.rs` `fresh`, `fn_value.unit` and `stmt.delete_call`: `watched_general` writes the record (`*changed = …`)
  before it returns, the callback's fault included, and the only exit between `fresh` and it, `Parts::wired`'s,
  needs a region shorter than the layout, which `region-is-the-layout` rules out. So `fresh` empties a record that is
  always written again: dead code. Removed by the human's decision of 2026-12-16, with its picks and the two skips
  ([bench-models.md](bench-models.md#changes-after-feature-6c)); memcheck not run again, by the same decision;
  sigbench's Rust -0.45 % to -0.78 % (`bench/numbers.toml` written), the rest unchanged.

**Equivalent, the skip not binding, so listed** (as feature 7 listed `read_general`'s):
- `native.rs:694` and `:722`, `parameter.default_shadow` of `other` in `read` and `read_at`: `read` passes it only to
  `read_at`, which passes it only to `read_general` and `refused`, which ignore it. The cargo-gamma site is the
  function's body; a skip in the parameter list, `read_at`'s and the new one of `read`, doesn't reach it.

## Other authors' tests
Drafted by the author, approved by the human, and committed by the lead; no assertion changes:
- sim-engine `map.rs:361`, :398, and `code.rs:385`: `Code::new::<C>()` becomes `Code::new()`, since `Code` no longer
  holds the chip's `holding`.
- the 15 compile tests' `.stderr` in `crates/sim/tests/compile/fail/`: the "erroneous constant" notes beyond each error
  name `table.rs`'s `Table::of` and the leaves' constants in place of `tree.rs`'s nodes; each error message unchanged.

## Left over
- Nothing: `fresh` removed (above); `./x bench-reference` and the wall-time A/B are
  measured (above; [bench-models-report.md](bench-models-report.md#against-the-competitors)).

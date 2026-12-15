# Spike: the route by a page table, its three questions

Status: the spike of [feature 8's note](../page-table.md#steps), step 1, measured 2026-12-15 on the branch
`connections-feature-8`, from `connections` at 1eb9c9f27, whose code is d5d46e234's. Its code, the note's design with
the helpers on the table and the tree left unused, is the patch [page-table-spike.patch](page-table-spike.patch) on
that tree. Question (b) misses as the note writes the design: the step stops here, and the design goes to the human
([For the lead](#for-the-lead)).

## Question
(a) Do the arms for `I` at or past the description's length compile without evaluating `C::TARGETS[I]`, on a chip of
one target and of 512? (b) Does each helper keep one jump table, the leaves inlined, and today's frame, by the listing
check? (c) Do the debug test builds of `sim` and `sim-engine`, from a clean `target/`, the median of three, take at most
10 % more wall time than the tree's at d5d46e234?

## Short answer
- **(a) Yes.** `Arm::<C, V, I>::LEAF` is `V::leaf::<I>` below the length and `V::none` past it, a constant the
  compiler picks, as the tree's `Node::FIND`; no leaf past the description is built. sim's tests compile and pass on
  `First<1>` and `Most` (512 targets), and every other test of `sim` and `sim-engine` passes, the oracle tests unedited.
- **(b) No, as the note writes it.** The `match` is one jump table of one row per target and the row of 0 (60 on the
  bench machine, `cmp $0x3c`), and the reads keep today's frame, but on every write form LLVM keeps six leaves out of
  line (the SRAM's and the five bench blocks') and the helper pushes 3 and reserves `0x50` bytes before the route.
  The cause is LLVM's inliner: a call site whose block runs below 2 % of its function's entries is cold
  (`-cold-callsite-rel-freq`, default 2) and gets the cold threshold, 45; each arm of a jump table of 60 rows runs at
  1/60, 1.7 %. The tree never met the rule: each split halves, so a leaf was inlined at 50 %.
- **With `-C llvm-args=-cold-callsite-rel-freq=0`, yes on the reads and almost on the writes:** every leaf inline, one
  jump table of 60 rows, 0 pushes before the route on the reads, 1 on the writes, a `push %rbx` at the entry for the
  sub-table path, whose shift by the grain (`shr %cl`) takes a register more.
- **With that flag and the sub-tables at one grain of 4 bytes, yes:** 0 pushes before the route on every form, the
  tree's frame, every leaf inline, one jump table of 60 rows ([The listing](#the-listing)).
- **(c) Yes:** the clean debug test build of `sim` and `sim-engine` takes 84.1 s with the table against the tree's
  80.7 s, the medians of three interleaved, +4.2 % ([Build time](#build-time)).

## The listing
`profile`, the bench machine's runner, in the release profile; the note's [awk](../page-table.md#speed) with the shift
`shr $0xa` as the route's start: pushes and stack reservations before it, and the compare before the first indirect
jump. `bench-machine-profile` is gone: `profile` runs the bench machine. The tree at d5d46e234, by the same count with
its first compare as the start: 0 pushes before the route on every form, and one `push` each in a cold block, the
fault's call of `refused`.

| Variant | reads 0 2 3 6 7 | writes 1 4 5 8 9 | bound | leaves out of line |
|---|---|---|---|---|
| the note's design, `#[inline]` as the tree's | 0 0 0 0 0 | 4 4 4 4 4 | `$0x3c` | 6 per write form (`write_plain` of 1, 48 to 52) |
| `Visit::leaf` `#[inline(always)]` | 0 0 0 0 0 | 4 4 4 4 4 | `$0x3c` | the same, their `QUICK` closures |
| and `read_plain`, `write_plain`, the quick forms `#[inline(always)]` | 3 3 3 5 5 | 5 5 5 5 5 | `$0x3c` | the access's instant (`at`), the models' callbacks |
| the arms in groups of 32, a function each | 0 0 0 0 0 | 1 5 5 5 5 | no one table | the bench blocks' callbacks |
| the note's design, `-cold-callsite-rel-freq=0` | 0 0 0 0 0 | 1 1 1 1 1 | `$0x3c` | none |
| and the sub-tables at a 4-byte grain | 0 0 0 0 0 | 0 0 0 0 0 | `$0x3c` | none |

The last row's helpers are smaller than the tree's: 63 to 66 lines for forms 0 to 5 (the tree 42 to 147), 238 and 200
for forms 6 to 9 (354 and 219). A write form of the first rows also keeps a bounds check's panic, `slice_index_fail`
and `panic_bounds_check` of 512 (`Code::stored`'s and `touched`'s index), which the inlined form folds.

## Build time
`./x cargo test --no-run -p sim -p sim-engine` from an empty target directory each, the tree (d5d46e234) and the
spike interleaved, on a machine whose load average fell from 10.7 to 2.4 over the runs
([buildtime.sh](page-table/buildtime.sh)):

| Run | tree, s | table, s | load at the end |
|---|---:|---:|---|
| 1 | 115.4 | 84.1 | 10.7, 4.5 |
| 2 | 80.7 | 82.7 | 5.6, 4.4 |
| 3 | 77.9 | 85.0 | 3.8, 2.4 |
| **median** | **80.7** | **84.1** | |

+4.2 %, within the 10 %. The tree's first run ran under the highest load; without it the table's three are +2.5 % to +9.1 %
against the tree's two others. The worst build in the tests, `FromTheBottom`'s 4.2 M entries, takes its test 10 ms
in the debug build (`opt-level` 1); not measured under coverage.

## The rest
- **The record at a gap.** The tree led an address past a window to that window's leaf, whose `fresh` emptied the record
  where the target delivers; two tests of other authors assert it (`memory.rs`'s
  `an_access_to_a_delivering_target_empties_the_record_first`, `wired.rs`'s
  `an_access_that_faults_before_a_delivery_records_nothing`). The table leads a gap to `none`. The spike's `none`
  empties the record on a chip with connections (`unrouted`), so both pass unedited; on any other it keeps it, as an
  access to a target that doesn't deliver does.
- **The note's listing pass** says "1 on the writes, as today"; at d5d46e234 the writes push none before the route.

## For the lead
The note's mechanism, as written, misses (b). Two changes make it pass, each the human's:
1. **The inliner's cold rule:** `-C llvm-args=-cold-callsite-rel-freq=0` for the release builds (the bench machine, the
   runners, the gate's speed check), in `.cargo/config.toml`'s `rustflags`; it changes every crate's inlining, not
   only the route's. No source-level form found reaches it: `#[inline(always)]` can't reach the models' callbacks,
   which are their authors' code, and the groups of 32 lose the one jump table.
2. **One grain:** every sub-table at 4 bytes in its 256 slots, the entry `0x8000 | k`, no grain field; the build fills
   256 entries per fine page whatever its edges. The note's grain saves no memory (a slot is 256 entries whatever its
   grain) and costs the write helpers a push.

## Commands
From the tree's root with the patch applied:

```text
./x cargo test -p sim -p sim-engine
./x cargo build --release -p sim-model-bench --example profile
objdump -d -C --no-show-raw-insn target/native/release/examples/profile > target/spike/helpers-table.s
awk -f specs/planned/connections/spikes/page-table/listing.awk target/spike/helpers-table.s      # the note's awk, the helper's full name printed; pushes.awk counts every push
RUSTFLAGS="-C link-arg=-fuse-ld=mold -C llvm-args=-cold-callsite-rel-freq=0" ./x cargo build --release \
    -p sim-model-bench --example profile --target-dir target/spike/coldfreq
specs/planned/connections/spikes/page-table/buildtime.sh TREE_SRC TABLE_SRC target/spike/bt   # (c): tree and table interleaved, three each
```

## The second spike: a table of functions
Status: the human's decisions after the first stop ([page-table.md](../page-table.md#decisions), 2026-12-15), measured
the same day on `connections-feature-8` from f0a56310c. Its code is the patch
[page-table-functions.patch](page-table-functions.patch) on that tree; the scratch micro-benchmark of a shared page is
[page-table/shared_page.rs](page-table/shared_page.rs).

### How it works
- **The page table** holds a route per 1 KB page: 0 for no window, `1 + i` for the target `i` whose window holds the
  whole page, `SHARED` (513) for a page a window edge splits. No sub-tables.
- **The engine's helpers:** `read::<I, C, FORM>` stores `before`, reads the route, and jumps to
  `Reads::<I, C, FORM>::TO[route & 1023]` with its own five arguments; `write` the same with `Writes`. A row is
  `read_at::<I, C, FORM, R>`: today's helper body with the route `R` in place of `Bus::read_quick`: `To<T>`, the
  target's leaf (`Bus::read_quick_at::<T>`); `Gap`, a bus fault (`Bus::unrouted`, which empties the record on a chip
  with connections); `Shared`, `Bus::read_quick`, whose route takes the tree. A target past the description gets
  `Gap`'s function, picked by the compiler, so no function of it is built.
- **The bus's own visitors** (`Bus::read`, `write`, `fetch`, `fetch_held`, `view`, `TargetId::holding`) reach their
  leaf through `Arms::<C, V>::ALL[route]`, a table of `fn(V)` per visitor; `SHARED`'s row walks the tree, whose leaf
  checks the window and calls the same table's row of its target.
- **The registry** keeps the `Mutex`, and each thread keeps the last table it took in a `thread_local!` `Cell`:
  sim's sweep tests, run as threads of one process by `cargo test`, contended for the lock 262 144 times each and
  passed the watchdog's 300 ms of CPU; alone each takes 16 ms.

### Answers
- **(a) Yes.** `First<1>` and `Most` compile and pass; every test of `sim`, `sim-engine`, and `sim-model-bench`
  passes, the oracle tests unedited, with the author's new tests (`pages.rs`, `holding.rs`) applied.
- **(b) Yes.** Every access helper is the route and a tail call: `read` 10 instructions, its last
  `jmp *(%r9,%rax,8)`, `write` 7, no push and no stack reservation in either. Of the 91 functions of the bench
  machine's helpers, every route's function pushes nothing before its success path; only a function whose every path
  is a fault (`Gap`, the read of target 48, the write of target 16) pushes one register for its call of `refused`,
  as the tree's helpers do in their fault block, and the `Shared` ones, out of the bench machine's path (it has no
  shared page), push 4 to 7 ([pushes.awk](page-table/pushes.awk), [routes.awk](page-table/routes.awk)).
- **(c) Yes:** 95.9 s against the tree's 103.3 s, the medians of three interleaved, -7.2 %
  ([Build time, the second spike](#build-time-the-second-spike)).

### Host instructions
`./x bench` on all 65 against d5d46e234's file (the tree) and `main`'s; `generated` equal everywhere.

| Benchmark | against the tree | against `main` |
|---|---:|---:|
| `membench-code`, its nine | +0.29 % to +2.32 % | +5.55 % to +12.21 % |
| `membench-registers`, its eight | -4.65 % to -11.80 % | -2.37 % to -11.78 % |
| sigbench, its six | -6.14 % to -8.24 % | (not on `main`) |
| CoreMark | -0.17 % | +1.08 % |
| the other 41 | -0.19 % to 0.00 % | +0.01 % to +1.29 % |

Per access, the window's difference over the helpers' calls under callgrind: a store of `membench-code-calls`
(555 249) +0.95 host instructions against the tree and +9.1 against `main`'s `CpuOnly`; an access of
`membench-registers-poll-short` (982 600) -7.8 against the tree. The route is the 10 or 7 instructions of the helper;
the SRAM store's function then takes the context again, which the tree's helper had in registers.

**A shared page,** on a scratch chip of 64 windows, 62 one per page and two sharing a page, `Bus::read_quick` per
access by callgrind: 74 host instructions at a plain page through `Arms`' row (not inlined, the leaf behind an
indirect call), 72 at the shared page through the cold `shared` and the tree. In the engine a shared page adds to the
plain path the second lookup and that call: the bench machine has none.

### Build time, the second spike
As [the first](#build-time), the load average falling from 11.5 to 5.4:

| Run | tree, s | table, s | load at the end |
|---|---:|---:|---|
| 1 | 126.4 | 116.9 | 11.5, 11.7 |
| 2 | 103.3 | 85.7 | 9.0, 7.5 |
| 3 | 80.0 | 95.9 | 6.7, 5.4 |
| **median** | **103.3** | **95.9** | |

The load moved the runs by more than the change; the table's three are -24 % to +20 % against the tree's, within the
10 % by the medians.

### For the lead
- The table of functions passes (a) and (b) with no LLVM flag; `membench-code` stays over the 2 % against `main` (the
  human's open question 1), now +5.55 % to +12.21 %, where the tree was +5.37 % to +10.90 %.
- Two of the spike's choices the note doesn't hold: the thread-local last table beside the registry, and the bus's own
  visitors through a table of `fn(V)` per visitor (`Bus::read` and `write` behind an indirect call), which keeps one
  mechanism of routes, at about 74 host instructions per host access.

# Feature 8: the route by a page table

Status: design note, drafted for the lead (2026-12-15) from the design the human agreed the same day
([Decisions](#decisions)); before its design read, with the questions of [For the human](#for-the-human) open.
Milestone: [connections](README.md), its [Open](README.md#open) item. It replaces the route of memory-access's feature
13 ([route.md](../memory-access/route.md)) and builds on feature 7's general path by a tail call
([bench-models.md](bench-models.md), [spikes/general-tail-call.md](spikes/general-tail-call.md)). It builds on
`connections` at d5d46e234, feature 7's commit, and the code it cites is that commit's.

Oracle tests: d5d46e234 `tests/vectors/thumb/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt`
`bench/firmware/embench-port/expected.txt` `bench/firmware/irqbench/expected.txt`
`bench/firmware/sigbench/expected.txt` `bench/firmware/code-in-ram/`.

## Goal
The slow helper's route costs the same for every chip of the Cortex-M class, whatever its number of windows. Today it
is a comparison tree, O(log n) in the windows, and on the one bench machine of 59 targets every access through the
helper pays its depth, the memories' too: `membench-code` +5.37 % to +10.90 % against `main` (a store into SRAM's
translated range 26 host instructions against `CpuOnly`'s 18 on `main`, [profile-report.md](profile-report.md)), and
`membench-registers` +0.02 % to +5.56 %, of which feature 7's six targets alone are +0.88 % to +3.51 %
([the spike](spikes/general-tail-call.md#short-answer)). A whole STM32U585 has 219 targets
([route maps](../memory-access/spikes/data/route-maps/route-maps.md#the-maps)). Done when:
- the route of `Bus::read`, `Bus::write`, `Bus::read_quick`, `Bus::write_quick`, `Bus::fetch`, `Bus::view`,
  `Bus::view_mut`, and `TargetId::holding` is one page table per chip type ([How it works](#how-it-works)), and
  `memory/tree.rs` is gone ([What it deletes](#what-it-deletes));
- the route answers equal the linear scan's on every address class of every chip in the tests, sub-page windows and
  gaps included, and the table's answers equaled the tree's before the tree went ([Tests](#tests-that-decide-done));
- every benchmark of `bench/numbers.toml`, the 65, within 2 % of `main`'s file, the exceptions of 6c and 7 removed;
  `generated` equal to feature 7's; the window cost shown constant in the window count ([Speed](#speed));
- the oracle tests pass with their data and assertions unedited; `./x gate` passes; `./x memcheck -p sim -p sim-engine`
  passes.

Out: the inline fast path of generated code and its plain ranges (`sim-engine` `routine.rs`), unchanged; feature 7's
general path, its `General` answer and the stored `before` (`native.rs:130`, :704-705), carried over unchanged; the time
model and everything firmware observes, unchanged.

## How it works
```text
 helper ──► Bus::read_quick(t) ──► top[addr >> SHIFT] ──► sub-table? ──► match entry
                                   (one u16 load)          (fine pages       │
                                                            only)            ├─ 0 ──► none
                                                                             ├─ 1 + i ──► leaf i
                                                                             └─ past ──► none
 Bus::new ──► Table::of::<C>() ──► built once per chip type, kept to the process's end
```
- **The page.** A chip's page size `PAGE` is the largest power of two that divides the base and the end of every
  non-empty window, at least 1 KB and at most 2 GB, a constant the compiler computes from `C::TARGETS` as `All::KEYS`
  does today (`memory.rs:965-1043`); an end of 2^32 counts as divisible. Where every edge is a multiple of `PAGE`,
  each page lies wholly in one window or in a gap. The bench machine's 59 targets give 1 KB: the dummies are 1 KB,
  3 KB, and 4 KB (`sim-model-bench` `machine.rs:48-232`), the bench and sig blocks 4 KB.
- **The sub-tables.** A window edge that is no multiple of `PAGE` lies inside a page, a fine page, which holds parts
  of two windows or of a window and a gap. Its entry points to a sub-table of that page, of `PAGE / FINE` entries, where
  `FINE` is the largest power of two that divides every edge of the chip, at least 4 since every base and size is a
  multiple of 4 (`memory.rs:988-992`). One `FINE` per chip keeps one shift constant for every sub-table. Example, the
  Cortex-M system control space: SysTick at `0xE000_E010`, the NVIC at `0xE000_E100`, the SCB at `0xE000_ED00`, the
  MPU at `0xE000_ED90` (DDI0553 rB.z §D1.1 p.1443,
  [system-registers.md](../../hardware/cortex-m33/ref/system-registers.md)): `FINE` 16 bytes, two fine pages,
  `0xE000_E000` and `0xE000_EC00`, of 64 entries each; the NVIC's pages between them are plain. A sub-table entry
  never points to another sub-table: two levels at most.
- **The entry.** A `u16`: 0 for no window, `1 + i` for the target `i` of the description, `0x8000 | k` for the
  sub-table `k`. `MAX_TARGETS` is 512 (`memory.rs:121`), so 10 bits name a target; fine pages number at most one per
  edge, 1 024. A `u8` names only 255 targets; a `u32` doubles the table for no use.
- **The table.** One anonymous mapping, zero where no window is, by memmap2's safe `MmapMut::map_anon`, as the
  translator's cache is (`sim-engine` `cache.rs:48-50`): the top table of 2^32 / `PAGE` entries, 8 MB of address
  space at 1 KB pages, then the sub-tables. The build writes each window's entries: 2 918 on the bench machine, in
  about five host pages; 262 144 per 256 MB window of external memory, 512 KB. The coding guidelines require the
  mapping: "a large table reserved up front is an anonymous mapping, since `calloc` clears memory it reuses"
  ([runtime hygiene](../../architecture/coding-guidelines.md#runtime-hygiene); `FAILED_APPROACHES.md`, "A counting
  allocator without `alloc_zeroed`").
- **Once per chip type.** `Table::of::<C>()` returns the table of `C`, built under a lock at its first call in the
  process from the constants of `C`, in a registry keyed by `TypeId::of::<C>()`, and kept to the process's end;
  `Bus::new` takes it and the bus holds `&'static [u8; 1 << 23]`, the top table, with the sub-tables as a slice
  beside it. Why: the table is a function of the type, as the tree was, so one copy serves every bus of a chip; a
  bus's clone and drop copy a reference; `TargetId::holding::<C>`, which has no bus (`memory.rs:190-195`), keeps its
  signature, and `map.rs:62` and the tests that call it don't change. The registry is framework code that no model
  reaches ([guidelines](../../architecture/coding-guidelines.md#type-driven-design), interior mutability). Keeping the
  mapping to the process's end is a leak by design: `Box::leak` carries its expectation, the reason one table per chip
  type in a process.
- **The lookup.** `(addr >> SHIFT) << 1` indexes the fixed-size top table, so no bounds check remains: `SHIFT` is at
  least 10. The entry is one 16-bit load of two little-endian bytes. Where the chip has fine pages, a constant, a
  marked entry reads its sub-table through `get`, whose miss answers 0 (`table-is-the-space`); a chip without them
  compiles no such branch.
- **The match.** `find::<C, V>` matches the entry in the helper's line: arm `1 + i` is `Arm::<C, V, i>::LEAF`, a
  constant the compiler picks as the tree's `Node::FIND` (`tree.rs:88-92`): the target's leaf for `i` below
  `C::TARGETS.len()`, else `none`. A `macro_rules!` writes the 512 arms; a compare of the entry with the description's
  length before the `match` lets LLVM drop the arms past it, so the jump table holds one row per target. Each arm is
  the target's leaf inlined, as the tree's leaves are (`memory.rs:1723-1748`, :1878-1896): `read_plain`, the
  `General` answer of a watched or wired target, and the rest; no call is added. Feature 7's tail call to
  `read_general` and `write_general` (`native.rs:690-739`, :884-923) stays as it is.
- **The leaves by index.** `Leaf<C, N: tree::Span>` (`memory.rs:1582-1634`) becomes `Leaf<C, const I: usize>`, its
  `INDEX` the `I` itself; `Visit::leaf::<N>` becomes `Visit::leaf::<const I: usize>`, and `Pick`, `ReadLeaf`,
  `WriteLeaf`, `QuickRead`, `QuickWrite`, and `FetchLeaf` follow. `HoldingLeaf` and `BytesLeaf` go: the entry is the
  id, and the region's place is `Leaf`'s `AT` and `LEN`.
- **No window check in the read and write leaves.** A page or a sub-page whose entry names a window lies wholly in it,
  and a `Transfer` is naturally aligned and at most 4 bytes (`memory.rs:907-922`), so it never crosses a sub-page;
  `access_at` (`memory.rs:2232-2241`) keeps the offset, `addr - base`, and drops `Window::offset`'s compare
  (`page-in-window`). The fetch keeps `fetch_at` with its check (`memory.rs:2212-2227`): its address and width aren't a
  `Transfer`.
- **The code tracking's target.** `Code::fetch`'s caller asks `holding` after each fetch (`code.rs:324-328`), today a
  second walk of the tree ([profile-report.md](profile-report.md)). The sealed trait `Code` (`memory.rs:283-289`)
  gains `holding(&self, addr)`, the bus's table; `Code`'s field `holding: fn(u32) -> Option<TargetId>`
  (`code.rs:111-124`) goes, so the translator's fetch takes no lock.
- **Checks.** The description's checks of `All::KEYS` (at most 512 targets, sorted, apart, words, the ranges) stay
  where they are, in a constant without the keys; no new compile-time assertion.

## Crate interfaces
No public API changes. In `sim::memory`: `Code::holding(&self, addr: u32) -> Option<TargetId>`, new, on the sealed
trait; `Bus`'s doc says "The route is a page table of `C`'s windows, one per chip type" in place of the comparison
tree (`memory.rs:2247-2251`), and `Bus::read`'s "the tree of `C`'s windows" becomes the table (`:2484-2485`, :2508).
Private: `memory/table.rs` with `Table`, `Table::of`, `find`, `Visit`, and `Arm`; the constants `PAGE`, `FINE`, and
the count of fine pages per chip.

## Invariants not enforced by types
- **`page-in-window`**, new: an entry names a window only for a page or sub-page that lies wholly inside it. The
  builder makes it from the same constants as the route; no type carries a range relation of a table's contents. Exit:
  an access past its window's end reaches its target at an offset past its size, whose view answers a bus fault or
  whose callback sees an offset it never sees on the board. Site: the comment at `access_at`'s offset. Tests from
  outside: route.rs's and tree.rs's linear scans over every edge class, the new chips of
  [Tests](#tests-that-decide-done).
- **`table-is-the-space`**, new: the mapping holds every entry an index can name. Its `get` on the sub-tables answers
  0, a bus fault, on a miss, never a panic: a panic on an access's path gives every helper a frame, since the helpers
  are `extern "C"` (`memory.rs:1623-1626`, views.md). Site: that `get`.
- **`route-index`** stays gone: the arm's target is the constant `Leaf::<C, I>::TARGET`; an index past the description
  compiles to `none`.

## Tests that decide done
- **Oracle tests**, as listed: no data, count, or assertion changes; the 65 entries pass the four checks of the one
  pattern on the bench machine, sliced, the fast path on and off.
- **The route tests that stay:** sim `tests/unit/route.rs` and `tests/unit/tree.rs` read, write, and fetch every window
  of chips of 1 to 9 windows and of 512 against `sim_test_support::routes`' linear scan, at each base, the byte below,
  the last byte, a gap, and each 16 MB boundary. Their chips already need sub-tables: `NINE` has windows of 0x40, 0x80,
  and 0x100 bytes, `Most` 512 windows of 0x100 bytes 0x200 apart, two in each 1 KB page.
- **New**, the author's:
  - sim, tests/unit: a chip of the system control space's eight windows (`FINE` 16) beside flash, SRAM, and a window
    whose end is 2^32, against the linear scan; a chip whose windows are all 64 KB, whose `PAGE` is 64 KB; a chip of
    one window of 4 bytes; each read, written, fetched, and asked `holding` at every access of
    `routes::accesses`.
  - sim-model-bench, tests/unit: the bench machine's `TargetId::holding` at every access of `routes::accesses` over its
    59 windows equals the linear scan.
  - **The differential, before the tree goes** (step 2): a unit test in `memory.rs` compares the table's entry with the
    tree's `HoldingLeaf` on every chip above and on 1 000 000 seeded addresses each; it goes with the tree, and its
    output goes into the author's report.
  - **No allocation per access:** `the_steady_state_allocates_nothing` and `crates/sim-engine/tests/unit/allocations.rs`
    stay; a new test in sim's `tests/unit/allocations.rs` counts none over 10 000 reads, writes, fetches, and `holding`
    calls after the first `Bus::new` of a chip.
  - **Once per chip type:** two buses of one chip share one table, by address; a clone too.
- **Memcheck:** `./x memcheck -p sim -p sim-engine`, since the helpers' route changes and a mapping enters `sim`.

### Tests that change
Other authors' tests, each drafted by the author uncommitted for the human's approval; no assertion changes:
- the 15 compile tests' `.stderr` of `crates/sim/tests/compile/fail/` whose path names
  `sim::memory::tree::List>::KEYS` (`chip_backed_past_size`, `chip_backed_not_a_word`, `chip_range_end_past_size`,
  `chip_byte_past_backed_between_ranges`, and eleven more): the constant's path; each message unchanged;
- comments naming the tree: sim `tests/unit/route.rs:1`, :149, :405; `tests/unit/tree.rs:1-4`; `code.rs:326`;
- `code.rs`'s unit tests that build a `Code` with its `holding` field, if any reads it (the author lists them).

## Speed
Here a window is a benchmark's measured region, as `./x bench` counts it, and a target's range is its address window.

**The estimate (the human's):** about 4 to 5 host instructions for the lookup against 12 to 18 for the tree on the
bench machine. On x86-64 in a position-independent binary, the lookup reads: the table's address from the bus, a shift,
the 16-bit load, the compare with the description's length and its jump, and a relative jump table's `lea`, `movslq`,
`add`, and `jmp`: about 10, less the window check's 3 that goes. The tree on the bench machine compares five to six
times before SRAM's window check (`profile-report.md`, "The route in the helpers"). So a peripheral access gains about
5 to 8, a store into SRAM about 3, and against `main`'s `CpuOnly`, whose route was one compare, an SRAM access still
pays about 5 more: on `membench-code-calls`' 542 971 helper stores about +2.7 M, near +6 % ([Risks](#risks)). Not
measured; step 2 measures it.

**The measurement:**
1. `./x bench main` and `./x bench d5d46e234` (feature 7's commit, the tree) on the 65, `membench-code`'s nine and
   `membench-registers`' eight named, each window's rise and its Rust rise; `generated` equal to feature 7's.
2. **Constant in the window count:** a scratch bench machine, as the route maps built theirs: flash, SRAM, the eleven
   bench and sig blocks, and the STM32U585's windows of
   [inventory.toml](../../hardware/stm32u585/ref/inventory.toml), secure aliases, the system control space's eight,
   and the 256 MB windows of external memory, at least 128 targets with sub-page ones. Its windows equal the bench
   machine's within 0.1 % where no access reaches a fine page; not committed.
3. **Wall time**, for branch prediction, which callgrind doesn't see: interleaved A/B on a quiet machine, the tree A
   and the table B, the `profile` runner of each, ten runs each alternating, the median and spread, with `./x perf
   stat -e instructions:u,cycles:u,branch-misses:u,bp_de_redirect:u` on `membench-code-calls`,
   `membench-registers-poll-short`, `-items`, sigbench's mix, and CoreMark
   ([profile-performance](../../../.claude/skills/profile-performance/SKILL.md)).
4. **The listing check** of route.md ([its awk](../memory-access/route.md#the-listing-check)) on `profile`: 0 pushes
   before the route on the reads but forms 6 and 7, 1 on the writes, as today; the jump table's rows one per target.

**Target:** every one of the 65 within 2 % of `main`'s file, `membench-code` and `membench-registers` included
([Decisions](#decisions)); a miss goes to the human with its profile before the tree is deleted.

## Steps
Commits in the author's worktree, which the lead squashes; each passes `./x check`.
1. The new tests that compile against the tree: the chips of the system control space, of 64 KB pages, and of 4 bytes;
   the bench machine's `holding`; the allocations.
2. The table beside the tree: `Table`, its build and registry, the differential test; the helpers on the table;
   `./x bench` against `main` and d5d46e234, the listing check, the scratch machine. A miss stops here and goes to the
   lead.
3. The tree, the differential, `HoldingLeaf`, `BytesLeaf`, and `Code`'s field deleted; the compile tests' `.stderr`.
4. The wall-time A/B, llvm-cov over the gate's unit filter, memcheck, `./x bench --write`, the docs.

## Risks
- **membench-code against `main`:** the estimate above leaves an SRAM store about 5 host instructions above
  `CpuOnly`'s one compare; the 2 % target may miss on its nine windows by about 4 points
  ([For the human](#for-the-human), 1).
- **Indirect-branch prediction:** one indirect jump per access and per form; an access mix that alternates targets at
  one helper (SRAM and a peripheral in one loop) may mispredict more than the tree's compares. Callgrind counts none of
  it; the wall-time A/B shows it.
- **LLVM's choices:** the jump table, the dropped arms, and the merged 16-bit load are the optimizer's; the listing
  check and `./x bench` show a change.
- **Compile time:** 512 arms per visitor and form, each a constant the compiler evaluates, against the tree's 2n node
  instances; measured at step 2 on the bench runner's build.
- **Coverage:** the `match` is one generic function per visitor; its best instance must take every arm and the none
  path. `Most`'s 512 windows take every arm for the read and the write; the author lists any region left.
- **The table's build and memory with many chips in parallel tests:** one mapping per chip type in a process, built
  under the registry's lock; the bench machine's build writes 2 918 entries, a chip of four 256 MB windows about 1 M.
  The memory a process maps is 8 MB per chip type at 1 KB pages, touched only where windows are.
- **Windows:** `map_anon` commits its whole size on Windows: 8 MB per chip type; only x86-64 Linux builds today
  ([process](../../process/README.md#limits)).
- **Memcheck:** memcheck shadows the mapping, not a `calloc`'s zeroing, so no test pays 8 MB of writes; a chip type's
  first `Bus::new` maps it once.
- **A whole address space at a fine page size:** a chip whose windows have 256-byte edges everywhere gets a sub-table
  per peripheral page and pays a second load there ([For the human](#for-the-human), 2).

## Mechanisms added, each with what it replaces
The page table per chip type, its sub-tables, and the `match` on its entry: the comparison tree, `All`'s keys, the
leaves by node type, and `HoldingLeaf` and `BytesLeaf`. `Code::holding` on the bus: `Code`'s `holding` field and its
second walk of the tree. The registry of tables: the tree as a constant of the type.

## What it deletes
`memory/tree.rs` whole: `Keys`, `List`, `Span`, `Whole`, `Below`, `Above`, `Node`, `find`, `split`, `leaf`, `none`;
`All`'s `tree::List` impl and its `bases` and `indices`; `HoldingLeaf`, `BytesLeaf`; `Leaf`'s node parameter; the
window compare in `access_at`; `Code`'s `holding` field in sim-engine. route.md's
[Decisions](../memory-access/route.md#decisions) 3 is a record of a built feature: a line "replaced by connections
feature 8". `Window::offset` stays for the fetch.

## Alternatives rejected
The human's, 2026-12-15, each with its reason:
- **The memories tested first:** makes some windows special.
- **A split weighted by window size:** assumes that size predicts access frequency.
- **A hint from generated code on stores into translated code:** serves that one case only.
- **Host virtual memory holding the guest's data, peripherals faulting:** a signal per peripheral access, host pages up
  to 16 KB on Apple Silicon, unsafe signal handling per OS, state rebuilt in the handler.
- **A byte map, one byte per guest address:** 4 GB of address space per chip, memory equal to the windows' total size
  with external windows of 256 MB, at most 255 windows, a reserve-then-commit per OS on Windows, and memcheck.
- **A two-level table:** one more load on every access; its page size per region isn't needed once sub-tables exist.

From earlier evidence: the fine table per crowded 16 MB of the route study ("B") paid a load chain and then still a
tree or a pointer call to reach a constant target, slower than A on 6 of 8 register benchmarks
([route study](../memory-access/spikes/data/route-study/route-study.md#pick-c-with-a--p--k-as-the-fallback)); the
`match` here reaches the constant target without a tree or a call. A table per bus instance: rejected, since its clone
copies or remaps 8 MB and `TargetId::holding` would need a bus, changing `map.rs:62` and five tests' calls.

## For the human
1. **membench-code against `main`.** On `main` it ran on `CpuOnly`, whose route is one compare; on a 59-target machine
   the table's lookup is estimated about 5 host instructions above that per SRAM access, about +6 % on its nine
   windows, where the tree is +5.37 % to +10.90 %. Recommendation: step 2 measures it before the tree is deleted, and a
   miss of the 2 % comes back with its listing; the target then is a choice between the 2 % against `main` and the
   machine's real route.
2. **The least page size, 1 KB.** The U585's peripherals sit on 1 KB edges, and the other shapes the route maps
   measured on coarser ones, 4 KB on the nRF53 shape and 16 KB on the RP2040 shape
   ([route maps](../memory-access/spikes/data/route-maps/route-maps.md#the-maps)); a finer least size grows the
   table, 32 MB of address space at 256 bytes, and a coarser one gives every 1 KB peripheral page a sub-table.
   Recommendation: 1 KB.
3. **A dependency of `sim` on memmap2**, today only `sim-engine`'s, for the anonymous mapping the guidelines require.
   Recommendation: yes; the alternative, `vec![0; n]`, is the `calloc` the guidelines rule out.
   Agreed by the human, 2026-12-15 ([Decisions](#decisions)).
4. **The tests that change** ([Tests that change](#tests-that-change)): the author's patch, drafted uncommitted.

## Decisions
The human's, 2026-12-15, on the route's options:
- **A flat page table over the whole 4 GB guest space**, one `u16` entry per page, 0 a bus fault as today, in one
  zeroed mapping that the host backs only where touched; safe Rust. Why: a route whose cost doesn't grow with the
  windows, for every Cortex-M class chip and not the U585 alone; the real U585 has more than 100 windows.
- **The page size per chip**, from its windows' edges, with sub-tables for the pages that windows much smaller than
  the rest share, as the system control space's SysTick, NVIC, and SCB in one 4 KB block. Why: a few small windows
  must not shrink the whole table.
- **The lookup:** a shift, a load, the invalid check, and a `match` on the entry compiled to a jump table inside the
  same helper, each arm the target's leaf inlined; no call added; feature 7's tail call to the general path unchanged;
  generated code's fast path unchanged. Why: the tree's leaves without its compares.
- **The measurement:** `./x bench` against `main` and feature 7's tip on the 65, a scratch chip of at least 128
  windows with sub-page ones, and an interleaved wall-time A/B on a quiet machine. Why: callgrind doesn't see branch
  prediction, and the claim is a cost constant in the windows.
- **The target:** every benchmark within 2 % of `main`, the exceptions of 6c and 7 removed. Why: the milestone's
  target, which features 6c and 7 left open for this feature.

The note's own, within those, each with its reason above: the least page 1 KB and one `FINE` per chip
([The page](#how-it-works)); `u16` entries; one table per chip type in a registry, kept to the process's end; the
read and write leaves without the window check (`page-in-window`); `Code::holding` on the bus.

The human's, 2026-12-15, on the drafted note: its direction agreed, with `sim` depending on memmap2 for the table's
anonymous mapping and one table per chip type, shared by every chip of that type and kept to the process's end. Why:
the guidelines rule out a zeroed allocation for a large table, and a shared table makes a bus's clone free and keeps
`TargetId::holding` without a bus. Questions 1, 2, and 4 stay open to the design read.

The human's, 2026-12-15, on the design read's questions:
- route.md's Decision 2 stays: the table is judged against the tree by its worst regret over the route maps' seven
  maps, besides the bench machine. Why: the design must hold for every Cortex-M class chip, and the maps exist.
- A failed anonymous mapping aborts as a failed allocation does (`std::alloc::handle_alloc_error`); `Bus::new` and
  `TargetId::holding` stay infallible. Why: the mapping reserves 16 MB of address space and backs only touched
  pages, so it fails only on a host with less than that, which no supported host is.
- membench-code against `main` stays open until step 2 measures it.
- The page-size rule waits for a survey of the windows' sizes and edges across Cortex-M families, and of whether the
  core model holds the system control space as one window.

# Feature 8: the route by a page table

Status: design note, drafted for the lead (2026-12-15) from the design the human agreed the same day
([Decisions](#decisions)), revised after its design read, the [window survey](spikes/window-survey.md), and the
[spikes](spikes/page-table.md) the same day ([Changes after the design read](#changes-after-the-design-read)), and
built ([report](page-table-report.md)); both questions of [For the human](#for-the-human) decided.
Milestone: [connections](README.md), its [Open](README.md#open) item. It replaces the route of memory-access's
feature 13 ([route.md](../memory-access/route.md)) and builds on feature 7's general path by a tail call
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
- the route of `Bus::read`, `Bus::write`, `Bus::read_quick`, `Bus::write_quick`, `Bus::fetch`, `Code::fetch_held`,
  `Bus::view`, `Bus::view_mut`, and `TargetId::holding` is one page table per chip type, each route reaching its target
  through a table of functions ([How it works](#how-it-works)); the comparison tree of `memory/tree.rs` routes only the
  pages that a window edge splits ([Decisions](#decisions));
- the route answers equal a linear scan of the windows on every chip in the tests: at each access class of
  `routes::accesses`, windows below a page, gaps, and windows past 2^32 included, and at every page's first byte of the
  whole space and every word's in a page a window edge splits ([Tests](#tests-that-decide-done));
- the 59 benchmarks of `main`'s `bench/numbers.toml` within 2 % of `main`'s file but `membench-code`, which is
  reported against `main` and against d5d46e234 (the tree), and sigbench's six at or below d5d46e234's; `generated`
  equal to feature 7's; the table's worst regret over the route maps' seven maps at most the tree's
  ([Speed](#speed), [Decisions](#decisions));
- the oracle tests pass with their data and assertions unedited; `./x gate` passes; `./x memcheck -p sim -p sim-engine`
  passes.

Out: the inline fast path of generated code and its plain ranges (`sim-engine` `routine.rs`), unchanged; feature 7's
general path, its `General` answer and the stored `before` (`native.rs:130`, :704-705), carried over unchanged; the time
model and everything firmware observes, unchanged.

## How it works
```text
 read::<I, C, FORM> ──► route = top[addr >> 10] ──► jmp Reads::<I, C, FORM>::TO[route]   (a tail call, no frame)
                        (one u16 load)                 ├─ 0 ──────► read_at::<Gap>: a bus fault
                                                       ├─ 1 + i ──► read_at::<To<i>>: target i's leaf, inlined
                                                       └─ SHARED ─► read_at::<Shared>: Bus::read_quick, the tree
 Bus::read, fetch, view, holding ──► Arms::<C, V>::ALL[route](visit)       (a table of fn(V) per visitor)
 Bus::new ──► Table::of::<C>() ──► built once per chip type, kept to the process's end
```
- **The page.** 1 KB on every chip ([Decisions](#decisions)): the table has an entry per 1 KB of the 4 GB space,
  2^22 entries, its route. A page that lies wholly in one window has the route `1 + i` of that target `i`; a page in
  no window 0; a page that a window edge splits, `SHARED` (513), whatever the windows in it. No sub-tables
  ([Decisions](#decisions)).
- **The entry.** A `u16`: 0, `1 + i` for `i` below `MAX_TARGETS`, 512 at most, or `SHARED`, `MAX_TARGETS + 1`. A `const`
  assertion in `table.rs`, `SHARED < ROUTES`, with `ROUTES` 1 024, fails the build of `sim` if `MAX_TARGETS` grows
  past a table of functions.
- **The table.** One anonymous mapping of 8 MB, zero where no window is, by memmap2's safe `MmapMut::map_anon`, as the
  translator's cache is (`sim-engine` `cache.rs:48-50`), typed `&'static [[u8; 2]; 1 << 22]` by `as_chunks_mut` and
  `try_into`, no `unsafe`. The build writes each window's whole pages and marks each page an edge splits `SHARED`: about
  2 900 entries on the bench machine; 262 144 per 256 MB window of external memory. It clamps each window's end to 2^32,
  as `Window::offset` clamps its reach (`memory.rs:883-893`). The coding guidelines require the mapping: "a large
  table reserved up front is an anonymous mapping"
  ([runtime hygiene](../../architecture/coding-guidelines.md#runtime-hygiene)).
  A failed mapping aborts through `std::alloc::handle_alloc_error` ([Decisions](#decisions)), in a file of its own,
  `memory/table/unmapped.rs`, which the workspace's `coverage-exempt-files` lists: it ends its process before the
  process writes its coverage profile, as the watchdog's abort does.
- **Once per chip type.** `Table::of::<C>()` returns the table of `C` from a registry, a
  `Mutex<BTreeMap<TypeId, Table>>` keyed by `TypeId::of::<C>()`, built under the lock at the first call in the process
  and kept to its end; `Bus::new` takes it, and the bus holds the reference. Each thread keeps the last table it took in
  a `thread_local!` `Cell`, so `TargetId::holding`, which has no bus (`memory.rs:190-195`) and keeps its signature,
  takes the lock only for another chip type: the
  [second spike](spikes/page-table.md#the-second-spike-a-table-of-functions) measured sweep tests on many threads of
  one process contending for the lock past the watchdog's 300 ms. The registry and the cache are interior mutability
  that no model reaches. A poisoned lock is taken through
  `PoisonError::into_inner`: the registry inserts a table only after its build. Keeping the mapping to the process's end
  is a leak by design: `Box::leak` carries its expectation.
- **The helpers.** `read::<I, C, FORM>` stores the context's `before`, reads the route, and jumps to
  `Reads::<I, C, FORM>::TO[route & (ROUTES - 1)]` with its own five arguments: a sibling call, which LLVM emits as
  `jmp *` where the callee's signature is the helper's, as feature 7's `read_general` and `refused` are; `write` the
  same with `Writes`. Each row is `read_at::<I, C, FORM, R>` (`write_at`), the helper's body as feature 7 left it with
  the route `R` in place of `Bus::read_quick`: `To<T>`, the target's leaf by `Bus::read_quick_at::<T>`, inlined as the
  tree's leaves are, the alignment, the `General` answer's tail call, and the store's `wrote`; `Gap`, a bus fault by
  `Bus::unrouted`; `Shared`, `Bus::read_quick`, whose route takes the tree. The masked index needs no bounds check.
  `ReadTo::<I, C, FORM, T>::AT` is `read_at::<…, To<T>>` below the description's length, else `Gap`'s, a constant the
  compiler picks, so no function of a target past the description is built; `sim::targets!` passes the literals 0 to
  511 to the macro that writes the array.
- **The bus's own routes.** `Bus::read`, `Bus::write`, `Bus::read_quick`, `Bus::write_quick`, `Bus::fetch`,
  `Code::fetch_held`, `Bus::view`, and `TargetId::holding` reach their leaf through `Arms::<C, V>::ALL[route]`, a
  table of `fn(V) -> V::Out` per visitor, built the same way from `Arm::<C, V, I>::LEAF`; `SHARED`'s row is
  `Visit::shared`, cold, which walks the tree; the tree's leaf checks the window (`Window::offset`) and calls the same
  table's row of its target, or `none`. One mechanism of leaves by index, for the helpers and the bus alike.
- **The leaves by index.** `Leaf<C, N: tree::Span>` (`memory.rs:1582-1634`) becomes `Leaf<C, const I: usize>`;
  `Visit::leaf::<N>` becomes `Visit::leaf::<const I: usize>` of `table::Visit<C>`, with `none`, `shared`, and `access`
  (the address and width the tree's window check takes); `Pick`, `ReadLeaf`, `WriteLeaf`, `QuickRead`, `QuickWrite`,
  `FetchLeaf`, `HoldingLeaf`, and `BytesLeaf` follow. The tree keeps its `List`, `KEYS`, and nodes, and visits through
  `ByTree`, which maps a node to its target's index.
- **No window check in the read and write leaves.** A page whose route names a window lies wholly in it, and a
  `Transfer` is naturally aligned and at most 4 bytes (`memory.rs:907-922`), so it never crosses a page; `access_at`
  (`memory.rs:2232-2241`) keeps the offset, `addr - base` (`page-in-window`). On a shared page the tree's `ByTree`
  checks the window before the leaf. The fetch keeps `fetch_at` with its check.
- **A gap.** The route 0 answers a bus fault, and on a chip with connections empties the record first (`unrouted`), as
  the tree's leaf of the window below a gap did for a target that delivers ([Decisions](#decisions)).
- **One lookup per fetch.** The sealed trait `Code` (`memory.rs:283-289`) gains `fetch_held`, the word and its
  target's id from one route, the leaf's constant `Leaf::<C, I>::ID`; `Bus::fetch` is the same without the id. `Code`'s
  field `holding: fn(u32) -> Option<TargetId>` (`code.rs:111-124`) goes, and with it `Code::new`'s chip parameter.
- **Checks.** The description's checks stay in `All`'s `KEYS`, which the tree needs anyway; `Table::of` names them, so
  the 15 compile tests keep their messages and paths.

## Crate interfaces
No public API changes. In `sim::memory`, each `#[doc(hidden)]`: `Code::fetch_held(&self, addr: u32, width: Width) ->
Result<(u32, TargetId), BusFault>` on the sealed trait; `Bus::route(&self, addr: u32) -> usize`;
`Bus::read_quick_at::<const I: usize>` and `Bus::write_quick_at::<const I: usize>`, `Bus::read_quick` and
`Bus::write_quick` at the target `I`; `Bus::unrouted(&mut self) -> BusFault`; the constants `SHARED` and `ROUTES`; the
macro `sim::targets!`. `Bus`'s doc says "The route is a page table of `C`'s windows, one per chip type" in place of the
comparison tree (`memory.rs:2247-2251`), and `Bus::read`'s "the tree of `C`'s windows" becomes the table
(`:2484-2485`, :2508). In `sim-engine`: `Code::new()` without its chip parameter. Private: `memory/table.rs` with
`Table`, `Table::of`, `find`, `Visit`, `Arm`, `Arms`, and `ByTree`; in `native.rs` `Route`, `To`, `Gap`, `Shared`,
`ReadTo`, `WriteTo`, `Reads`, `Writes`, `read_at`, and `write_at`.

## Invariants not enforced by types
- **`page-in-window`**, new: a route names a window only for a page that lies wholly inside it. The builder makes it
  from the same constants as the route; no type carries a range relation of a table's contents. Exit: an access past
  its window's end reaches its target at an offset past its size, whose view answers a bus fault or whose callback sees
  an offset it never sees on the board. Site: the comment at `access_at`'s offset. Tests from outside: route.rs's and
  the few-window tests' linear scans over every edge class, the sweeps, and the survey's chips of
  [Tests](#tests-that-decide-done).
- **`table-is-the-space`** is enforced by types: the table's type has 2^22 entries, the index `addr >> 10` is below that
  by its type, and the tables of functions' index is masked to their length. No `get` and no miss path remain on the
  route, so no panic is reachable from it.
- **`route-index`** stays gone: a function's target is the constant of its type; an index past the description
  compiles to the route 0's function.

## Tests that decide done
- **Oracle tests**, as listed: no data, count, or assertion changes; the 65 entries pass the four checks of the one
  pattern on the bench machine, sliced, the fast path on and off.
- **The route tests that stay:** sim `tests/unit/route.rs` and the few-window tests (`tests/unit/tree.rs`) read,
  write, and fetch every window of chips of 1 to 9 windows and of 512 against `sim_test_support::routes`' linear scan,
  at each base, the byte below, the last byte, a gap, and each 16 MB boundary. Their chips already have shared pages:
  `NINE` windows of 0x40, 0x80, and 0x100 bytes, `Most` 512 windows of 0x100 bytes 0x200 apart, two in each 1 KB page.
  The windows past 2^32 stay decided by `a_window_past_the_top_holds_the_last_address_and_not_address_0` and
  `a_window_from_the_bottom_past_the_top_refuses_the_addresses_below_its_base`; the record at a gap by
  `an_access_to_a_delivering_target_empties_the_record_first` and
  `an_access_that_faults_before_a_delivery_records_nothing`.
- **New**, the author's:
  - sim, tests/unit/pages.rs: four chips of the survey's worst shapes, from its data
    ([the survey](spikes/window-survey.md#the-worst-shapes-page-by-page)), each beside flash, SRAM, and a window whose
    end is 2^32: Renesas RA6M5's RTC `0x4008_3000`, IWDT `0x4008_3200`, WDT `0x4008_3400`, and CAC `0x4008_3600`,
    `0x200` each, AGT0 to AGT5 at `0x400E_8000` `0x100` apart, `0x100` each, and PORT0 to PORTB at `0x4008_0000`
    `0x20` apart at the SVD's sizes, `0x10` and `0xC`; SAM3X's system controller, RSTC `0x400E_1A00` `0x10`, SUPC
    `0x400E_1A10` `0x20`, RTT `0x400E_1A30` `0x10`, WDT `0x400E_1A50` `0x10`, RTC `0x400E_1A60` `0x30`, and GPBR
    `0x400E_1A90` `0x20`; nRF5340's GPIO P0 `0x4084_2500` and P1 `0x4084_2800`, `0x300` each; STM32L4's SYSCFG
    `0x4001_0000` `0x30`, VREFBUF `0x4001_0030` `0x1D0`, and COMP `0x4001_0200` `0x200` in one 1 KB page. And a chip of
    one window of 4 bytes. Each read, written, fetched, and asked `holding` at every access of `routes::accesses`,
    against the linear scan.
  - sim-model-bench, tests/unit/holding.rs: the bench machine's `TargetId::holding` at every access of
    `routes::accesses` over its 59 windows equals the linear scan.
  - **The sweep:** one `test_each!` over each chip of pages.rs and each 256 MB of the space, so that a case stays under
    the watchdog's 300 ms of CPU under coverage ([testing](../../architecture/testing.md#concepts)): the target
    `TargetId::holding` answers at each page's first byte, and in each page a window edge splits at each word's,
    equals a linear scan of the sorted windows walked beside the addresses. The same cases every run, no random seed.
  - **No allocation per access:** `the_steady_state_allocates_nothing` and `crates/sim-engine/tests/unit/allocations.rs`
    stay; `routes_allocate_nothing` in pages.rs counts none over 10 000 reads, writes, fetches, and `holding` calls
    at plain and shared pages after the first `Bus::new` of a chip, `fetch_held` among them.
  - **Once per chip type:** two threads that make the first `Bus::new` of one chip type at once, in
    `std::thread::scope`, route alike; in `table.rs`'s unit tests, two buses of one chip, a clone, and the two threads
    share one table, by address.
- **Memcheck:** `./x memcheck -p sim -p sim-engine`, since the helpers' route changes and a mapping enters `sim`.

### Tests that change
Other authors' tests, each drafted by the author uncommitted for the human's approval; no assertion changes:
- `Code::new::<C>()` becomes `Code::new()` in `sim-engine`'s unit tests at `map.rs:361`, :398, and `code.rs:385`;
- the 15 compile tests' `.stderr` of `crates/sim/tests/compile/fail/`: their notes beyond the error, since
  `tree.rs`'s "erroneous constant" notes go and `Table::of`'s and the leaves' come; each error message unchanged.

`tests/unit/tree.rs`'s name and the tree's comments in route.rs stay: the tree and its `KEYS` stay.

## Speed
Here a window is a benchmark's measured region, as `./x bench` counts it, and a target's range is its address window.

**The second spike's measurement** ([spike](spikes/page-table.md#host-instructions)): the route is 10 host instructions
in a read helper and 7 in a write helper, the jump included; against the tree a store of `membench-code-calls`
costs +0.95 host instructions and an access of `membench-registers-poll-short` -7.8; `membench-code` +0.29 % to
+2.32 % against d5d46e234, `membench-registers` -4.65 % to -11.80 %, sigbench -6.14 % to -8.24 %; against
`main` `membench-code` +5.55 % to +12.21 % ([For the human](#for-the-human), 1).

**The measurement**, at step 2, beside the tree:
1. `./x bench main` and `./x bench d5d46e234` (feature 7's commit, the tree) on the 65, `membench-code`'s nine and
   `membench-registers`' eight named, each window's rise and its Rust rise; `generated` equal to feature 7's.
2. **The seven maps** of route.md's [Decision 2](../memory-access/route.md#decisions), which the human kept: the route
   maps' maps 1 (the full U585, 219 targets), 1b, and 2 to 6
   ([route maps](../memory-access/spikes/data/route-maps/route-maps.md#the-maps)), each a scratch bench machine, not
   committed, with the tree and with the table. The table passes where its worst regret over the seven, by the route
   maps' rule, is at most the tree's. One access to a shared page measured in host instructions against a plain
   page's.
3. **Wall time**, for branch prediction, which callgrind doesn't see: interleaved A/B on a quiet machine, the tree A
   and the table B, the `profile` runner of each, ten runs each alternating, the median and spread, with `./x perf
   stat -e instructions:u,cycles:u,branch-misses:u,bp_de_redirect:u` on `membench-code-calls`,
   `membench-registers-poll-short`, `-items`, sigbench's mix, and CoreMark
   ([profile-performance](../../../.claude/skills/profile-performance/SKILL.md)). Pass: on each, the table's median at
   most the tree's median plus the larger of the two spreads (the slowest run less the fastest).
4. **The listing check** on `profile`, the bench machine's runner: each access helper, `read::<…>` and `write::<…>`,
   pushes nothing and reserves no stack before the route and ends in the indirect `jmp` of its table of functions;
   each route's function pushes nothing before its success path
   ([routes.awk](spikes/page-table/routes.awk)):

   ```text
   objdump -d -C --no-show-raw-insn target/native/release/examples/profile > target/helpers.s
   awk -f specs/planned/connections/spikes/page-table/routes.awk target/helpers.s
   ```

   Pass: 0 pushes on every form, reads and writes, as d5d46e234's helpers ([Decisions](#decisions)). The author puts
   the counts in the report; the check joins no gate.

**Target:** the 59 within 2 % of `main`'s file, `membench-registers` included, but `membench-code`, reported against
`main` and against d5d46e234, the table judged against the tree on the same machine; sigbench's six at or below
d5d46e234's ([Decisions](#decisions)); a miss goes to the human with its profile. The wall-time A/B runs on a quiet
machine with `./x bench-reference` before the milestone's merge, not in this feature ([Decisions](#decisions)).

## Steps
Commits in the author's worktree, which the lead squashes; each passes `./x check`.
1. **The spikes**, their scratch code a patch beside their report ([spike](spikes/page-table.md)): the first, the
   `match`, stopped at (b); the second, the table of functions, answers (a) whether no function of a target past the
   description is built, on a chip of one target and of 512; (b) whether each helper is the route and a tail call,
   0 pushes before the route on every form, by the listing check; (c) whether the debug test builds of `sim` and
   `sim-engine` (`./x cargo test --no-run -p sim -p sim-engine`, from a clean `target/`, the median of three) take at
   most 10 % more wall time than the tree's at d5d46e234; and the lookup's host instructions per access against the
   tree's, and one access to a shared page. Stop: a no on any of the three goes to the lead.
2. The measurement of [Speed](#speed), all four, the wall-time A/B included. A miss of the target or of a pass stops
   here and goes to the lead.
3. The new tests that compile against the tree, the first commit: the survey's four chips and the 4-byte one, the
   bench machine's `holding`, the sweep, the allocations, and the two threads. Then the table, its registry, the
   helpers' tables of functions, `fetch_held`, `Code`'s field and `Code::new`'s parameter deleted; the tests that
   change.
4. llvm-cov over the gate's unit filter, memcheck, `./x bench --write`, the docs: the stale text of
   [What it deletes](#what-it-deletes), and `routes_allocate_nothing` added to the hot paths of the coding guidelines'
   [runtime hygiene](../../architecture/coding-guidelines.md#runtime-hygiene) list.

## Risks
- **membench-code against `main`:** measured by the second spike, +5.55 % to +12.21 %: an SRAM store about 9 host
  instructions above `CpuOnly`'s ([For the human](#for-the-human), 1).
- **Indirect-branch prediction:** one indirect jump per access and per form; an access mix that alternates targets at
  one helper (SRAM and a peripheral in one loop) may mispredict more than the tree's compares. Callgrind counts none of
  it; the wall-time A/B shows it.
- **LLVM's choices:** the sibling call is LLVM's, which Rust doesn't guarantee; the listing check shows a change.
- **Compile time and code:** a function per target and form, each a constant the compiler evaluates; the second spike
  bounds the build time. LLVM folds identical functions (the dummies' faults).
- **Coverage:** a function per target and form; `Most`'s 512 windows reach every row of the helpers' tables through
  the engine's tests only where translated code reaches them; the author lists any region left.
- **The worst build in the tests:** `FromTheBottom`'s window, from `0x00FF_FFFC` to 2^32, fills about 4.2 M entries,
  8 MB written, once per test process that makes its first `Bus::new`: 10 ms in the debug build (the first spike); under
  memcheck, which lifts the limits, seconds.
- **Many chips in parallel tests:** one mapping per chip type in a process, built under the registry's lock; 8 MB of
  address space per chip type, touched only where windows are.
- **The route maps' scratch maps** went with their branches; the author rebuilds them from the route maps' table of
  maps: map 1 exact from `inventory.toml`, map 6 from its seed, the others as approximate as they were.
- **Windows:** `map_anon` commits its whole size on Windows: 8 MB per chip type; only x86-64 Linux builds today
  ([process](../../process/README.md#limits)).
- **Memcheck:** memcheck shadows the mapping, not a `calloc`'s zeroing; a chip type's first `Bus::new` maps it once.

## Mechanisms added, each with what it replaces
The page table per chip type and the tables of functions by route: the comparison tree on every page a window holds
whole, and the leaves by node type. `Code::fetch_held` on the bus: `Code`'s `holding` field and its second walk. The
registry of tables: the tree as the only route of the type. The tree stays, for the pages a window edge splits.

## What it deletes
`Leaf`'s node parameter; `HoldingLeaf`'s and `BytesLeaf`'s window checks (the tree's `ByTree` checks for them); the
window compare in `access_at`; the tree's path for a list of no window (`Visit::none` and `none` in `tree.rs`), since
the tree routes only the split pages of a chip that has them; `Code`'s `holding` field and `Code::new`'s chip parameter
in sim-engine. route.md's [Decisions](../memory-access/route.md#decisions) 3 is a record of a built feature: a line
"the shared pages' route since connections feature 8".

The text that names the tree as the route, rewritten for the table: in `memory.rs`, the module doc (`:8`),
`MAX_TARGETS` (`:120`), `TargetId::holding` (`:191`), the core's test of the answer (`:253`), and the leaf and visitor
docs (`:1581`, :1621-1622, :1636, :1652, :1720, :1750, :1791, :2144), with `Bus`'s and `Bus::read`'s of
[Crate interfaces](#crate-interfaces); in `sim-engine`, `code.rs`'s diagram (`:9`), its field doc (`:111`) and comment
(`:326`), and `native.rs:499` and :880.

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
- **A page size per chip:** see [Decisions](#decisions) and [the survey](spikes/window-survey.md#answer).

From earlier evidence: the fine table per crowded 16 MB of the route study ("B") paid a load chain and then still a
tree or a pointer call to reach a constant target, slower than A on 6 of 8 register benchmarks
([route study](../memory-access/spikes/data/route-study/route-study.md#pick-c-with-a--p--k-as-the-fallback)); the
`match` here reaches the constant target without a tree or a call. A table per bus instance: rejected, since its clone
copies or remaps 8 MB and `TargetId::holding` would need a bus, changing `map.rs:62` and five tests' calls. The fetch
kept as two lookups: rejected, since the table makes `fetch_held` one arm's constant, and the profile's trap is read,
not avoided.

## For the human
1. **membench-code against `main`.** On `main` it ran on `CpuOnly`, whose route is one compare; on the 59-target
   machine the second spike measured +5.55 % to +12.21 % on its nine windows, where the tree is +5.37 % to +10.90 %;
   decided: the rise is accepted, the table judged against the tree ([Decisions](#decisions)).
2. **The tests that change** ([Tests that change](#tests-that-change)): `Code::new`'s calls in sim-engine's unit
   tests and the 15 compile tests' `.stderr` notes; the author's patch, drafted uncommitted.

## Changes after the design read
The design read's findings (2026-12-15), each fixed in the section it names:
- The page size and its example, after [the survey](spikes/window-survey.md): the human's fixed 1 KB page with
  sub-tables of a grain per page; the entry's bounds derived again; the SCS example replaced by RA6M5's AGT pages
  ([How it works](#how-it-works), [Decisions](#decisions)).
- 3: the builder clamps each window's end to 2^32; `PastTheTop`'s and `FromTheBottom`'s tests named
  ([The table](#how-it-works), [Tests](#tests-that-decide-done)).
- 4: a failed mapping aborts through `handle_alloc_error`, the human's decision ([The table](#how-it-works)).
- 5: `Table::of` and `LAYOUT` name `All::<C>::CHECKS`; the `.stderr` notes change beyond the path
  ([Checks](#how-it-works), [Tests that change](#tests-that-change)).
- 6: the differential is the sweep against a linear scan, systematic, no seed, per chip and 256 MB, kept after the tree
  ([Tests](#tests-that-decide-done)).
- 7: step 1 is a spike with three questions and its stop ([Steps](#steps)).
- 8: the listing check's awk with the shift as the marker and the jump table's bound ([Speed](#speed)).
- 9: the wall-time A/B at step 2, before the tree goes, with its pass ([Speed](#speed), [Steps](#steps)).
- 10: the target is the 59 against `main`'s file and sigbench's six against d5d46e234's ([Goal](#goal),
  [Speed](#speed)).
- 11: marked entries take the length compare's branch out of line, so plain pages pay nothing; one sub-page access
  measured ([The match](#how-it-works), [Speed](#speed)).
- 12: `table-is-the-space` is now carried by the types, its tests from outside named; a poisoned lock is taken through
  `into_inner` ([Invariants](#invariants-not-enforced-by-types), [Once per chip type](#how-it-works)).
- 13: the registry is a `BTreeMap` keyed by `TypeId`; the interior-mutability rule linked under determinism hygiene;
  a test of two threads at the first `Bus::new` ([Once per chip type](#how-it-works), [Tests](#tests-that-decide-done)).
- 14: the stale text listed, `tree.rs` renamed, `routes_allocate_nothing` added to the guidelines at step 4
  ([What it deletes](#what-it-deletes), [Tests that change](#tests-that-change), [Steps](#steps)).
- 15: `FromTheBottom`'s build of about 4.2 M entries and its cost under coverage ([Risks](#risks)).
- 16: taken: `Code::fetch_held`, one lookup per fetch ([How it works](#how-it-works),
  [Crate interfaces](#crate-interfaces)).
- 17: the top table typed `[[u8; 2]; 1 << 22]`; the seven maps of route.md's Decision 2 measured, map 1 the full
  U585 ([The table](#how-it-works), [Speed](#speed)).
- After the human's decisions on the first spike's stop: [How it works](#how-it-works),
  [Crate interfaces](#crate-interfaces), [Tests](#tests-that-decide-done), [Speed](#speed), [Steps](#steps),
  [Risks](#risks), and [What it deletes](#what-it-deletes) for the table of functions, the tree kept for shared
  pages, the listing check at 0 pushes on every form (the note said 1 on the writes; d5d46e234's push none), and the
  record at a gap; the registry's thread-local last table, and the bus's own visitors through a table of functions,
  from the second spike.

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

The note's own, within those, each with its reason above: `u16` entries with a sub-table's number and grain in a
marked one; a fixed slot of 256 entries per sub-table, so every index is masked to its array; one table per chip type
in a registry, kept to the process's end; the read and write leaves without the window check (`page-in-window`);
`Code::fetch_held` on the bus.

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

The human's, 2026-12-15, after the [window survey](spikes/window-survey.md):
- **A fixed 1 KB page on every chip**, with a sub-table for each page that more than one window shares or a window
  edge splits; a sub-table's grain is the largest power of two dividing that page's edges, down to the access grain.
  It replaces the page size per chip above. Why: with the PPB out, a page derived per chip is 1 KB on every surveyed
  chip with a real decoded block below 1 KB, and larger only on chips of 4 KB to 16 KB slots, where it saves address
  space, not memory; a rule that lets a few small windows keep a larger page needs a threshold the 45 chips don't
  give; the worst chip has 27 sub-tables, and the system control space reaches no chip's table.

The human's, 2026-12-15, on the revised note: the note's own choices agreed (the `u16` entry encoding, sub-table
slots of 256 entries, the spike's 10 % bound on debug build time, the wall-time A/B's pass rule), and the tests that
change as [listed](#tests-that-change), drafted by the author for the human's approval. Why: they carry out the
design the human chose, and no assertion changes.

The human's, 2026-12-15, after the spike's stop ([spike](spikes/page-table.md) on `connections-feature-8`):
- **Each target reached through a table of functions**, one per target, by a tail call from the helper, in place of
  the `match` on the entry. Why: the 60-row jump table met LLVM's cold call-site rule (a row taken under 2 % of the
  time gets a small inlining budget), so writes kept a frame; `#[inline(always)]` only moved the call to the closures
  and the models' callbacks; a function per target needs no inlining, and the helper keeps no frame. A spike first.
- **A page that several windows share** reaches today's tree by a cold tail call, in place of sub-tables. Why: no
  sub-tables' storage, grain, or shift; the tree exists and is tested; few chips have such pages.
- **The global flag `-cold-callsite-rel-freq=0`** only if the table of functions falls short. Why: it changes inlining
  in every crate and is an internal LLVM option.
- **The listing check passes at 0 pushes before the route on every form**, as d5d46e234's helpers do.
- **An address in a gap empties the record on a chip with connections**, as the spike does. Why: it changes no result,
  and two tests of other authors pass unedited.

The human's, 2026-12-15, after step 2's stop ([report](page-table-report.md)):
- **membench-code's rise against `main`**, +5.55 % to +12.21 %, is accepted as the cost of the bench machine's real
  route; the table is judged against the tree on the same machine. The target: every benchmark within 2 % of `main`
  but `membench-code`, which is reported against `main` and against d5d46e234; sigbench at or below d5d46e234's file.
  Why: `main`'s CPU-only machine routed one compare over 2 targets.
- **The thread-local cache of the last table** beside the registry: approved. Why: sweep tests on many threads of one
  process contended for the lock past the watchdog's limit.
- **The bus's own visitors through a table of `fn(V)`**: approved. Why: one mechanism of routes.
- **The wall-time A/B** runs on a quiet machine with `./x bench-reference`, before the milestone's merge, not in this
  feature. Why: the machine's load stayed above 2 at step 2.

The human's, 2026-12-15, on the built feature:
- **`crates/sim/src/memory/table/unmapped.rs` in the workspace's `coverage-exempt-files`**: approved. Why: the abort of
  a failed mapping ends its process before the process writes its coverage profile, as the watchdog's abort does.
- **The other authors' tests that change**, `Code::new()` in sim-engine's unit tests and the 15 compile tests'
  `.stderr` notes: approved, committed in feature 8's commit. Why: no assertion changes.

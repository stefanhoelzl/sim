# Feature 8: the route by a page table

Status: design note, drafted for the lead (2026-12-15) from the design the human agreed the same day
([Decisions](#decisions)), revised after its design read and the [window survey](spikes/window-survey.md) the same day
([Changes after the design read](#changes-after-the-design-read)); the questions of [For the human](#for-the-human)
open. Milestone: [connections](README.md), its [Open](README.md#open) item. It replaces the route of memory-access's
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
  `Bus::view`, `Bus::view_mut`, and `TargetId::holding` is one page table per chip type
  ([How it works](#how-it-works)), and `memory/tree.rs` is gone ([What it deletes](#what-it-deletes));
- the route answers equal a linear scan of the windows on every chip in the tests: at each access class of
  `routes::accesses`, sub-page windows, gaps, and windows past 2^32 included, and at every page's and every sub-page's
  first byte of the whole space ([Tests](#tests-that-decide-done));
- the 59 benchmarks of `main`'s `bench/numbers.toml` within 2 % of `main`'s file, and sigbench's six at or below
  d5d46e234's, the exceptions of 6c and 7 removed; `generated` equal to feature 7's; the table's worst regret over
  the route maps' seven maps at most the tree's ([Speed](#speed));
- the oracle tests pass with their data and assertions unedited; `./x gate` passes; `./x memcheck -p sim -p sim-engine`
  passes.

Out: the inline fast path of generated code and its plain ranges (`sim-engine` `routine.rs`), unchanged; feature 7's
general path, its `General` answer and the stored `before` (`native.rs:130`, :704-705), carried over unchanged; the time
model and everything firmware observes, unchanged.

## How it works
```text
 helper ──► Bus::read_quick(t) ──► top[addr >> 10] ──► entry > len? ──yes──► subs[k][(addr & 0x3FF) >> grain]
                                   (one u16 load)          │ no                  (fine pages only, out of line)
                                                           ▼                              │
                                                       match entry ◄──────────────────────┘
                                                           ├─ 0 ──► none
                                                           └─ 1 + i ──► leaf i
 Bus::new ──► Table::of::<C>() ──► built once per chip type, kept to the process's end
```
- **The page.** 1 KB on every chip ([Decisions](#decisions)): the top table has an entry per 1 KB of the 4 GB space,
  2^22 entries. A page that lies wholly in one window or in a gap is plain; its entry names the window or none.
- **The sub-tables.** A page that more than one window shares or that a window edge splits is fine: its entry points
  to a sub-table of that page. The sub-table's grain is the largest power of two that divides that page's edges inside
  it, at least 4 bytes, since every base and size is a multiple of 4 (`memory.rs:988-992`), and at most 512 bytes,
  since an edge inside a 1 KB page is no multiple of 1 KB; the sub-table has 1 KB / grain entries, 2 to 256. Example,
  Renesas RA6M5's AGT0 to AGT5 at `0x400E_8000`, `0x100` apart: two fine pages of grain 256 bytes, four entries each
  ([the survey](spikes/window-survey.md#the-worst-shapes-page-by-page)). A sub-table entry is never marked: two
  levels at most. The Cortex-M system control space is no example: under backlog `A-nvic-scb-systick` it lies on a
  bus the core owns, and the chip's description refuses a target over it
  ([the survey](spikes/window-survey.md#the-cores-ppb)).
- **The entry.** A `u16`: 0 for no window; `1 + i` for the target `i` of the description, at most 512, since
  `MAX_TARGETS` is 512 (`memory.rs:121`), 10 bits; and `0x8000 | g << 10 | k` for the sub-table `k` of the grain
  `4 << g`: `k` in 10 bits, `g` from 0 to 7 in 3 bits. The bounds: a fine page holds a window edge that is no multiple
  of 1 KB, so a chip has at most two per non-empty window, 1 024, the 10 bits of `k`; the worst chip of the survey has
  27. A grain below 4 bytes fails the description's check of `memory.rs:988-992` at compile time, and more than 512
  targets its check of `memory.rs:968-971`. One `const` assertion in `table.rs` on the framework's constants,
  `2 * MAX_TARGETS <= 1 << 10` and `MAX_TARGETS < 0x8000`, fails the build of `sim` if `MAX_TARGETS` grows past the
  fields. A `u8` names only 255 targets; a `u32` doubles the table for no use.
- **The table.** One anonymous mapping, zero where no window is, by memmap2's safe `MmapMut::map_anon`, as the
  translator's cache is (`sim-engine` `cache.rs:48-50`): the top table, typed `&'static [[u8; 2]; 1 << 22]`, 8 MB of
  address space, then the sub-tables, typed `&'static [[[u8; 2]; 256]; 1024]`, one slot of 256 entries each whatever
  its grain, 512 KB; both views of the mapping by `as_chunks` and `try_into`, no `unsafe`. The build writes each
  window's entries: 2 918 on the bench machine, in about five host pages; 262 144 per 256 MB window of external
  memory, 512 KB. It clamps each window's end to 2^32, as `Window::offset` clamps its reach (`memory.rs:883-893`): a
  window past the top, as route.rs's `PastTheTop` (`route.rs:361-366`) and `FromTheBottom` (`:405-410`), fills its
  pages up to the last. The coding guidelines require the mapping: "a large table reserved up front is an anonymous
  mapping, since `calloc` clears memory it reuses"
  ([runtime hygiene](../../architecture/coding-guidelines.md#runtime-hygiene); `FAILED_APPROACHES.md`, "A counting
  allocator without `alloc_zeroed`"). A failed mapping aborts through `std::alloc::handle_alloc_error`, as a failed
  allocation does ([Decisions](#decisions)).
- **Once per chip type.** `Table::of::<C>()` returns the table of `C`, built under a lock at its first call in the
  process from the constants of `C`, in a registry, a `Mutex<BTreeMap<TypeId, &'static Table>>` keyed by
  `TypeId::of::<C>()` (the root `clippy.toml:6` disallows `HashMap`), and kept to the process's end; `Bus::new` takes
  it, and the bus holds the two references. Why: the table is a function of the type, as the tree was, so one copy
  serves every bus of a chip; a bus's clone and drop copy a reference; `TargetId::holding::<C>`, which has no bus
  (`memory.rs:190-195`), keeps its signature and takes the lock per call, which no hot path makes, and `map.rs:62` and
  the tests that call it don't change. The registry's `Mutex` is interior mutability that no model reaches, so the
  interior-mutability rule under "Determinism hygiene" of the
  [coding guidelines](../../architecture/coding-guidelines.md) doesn't list it. A poisoned lock is taken through
  `PoisonError::into_inner`: the registry inserts a table only after its build, so a build that panicked left the map
  as it was. Keeping the mapping to the process's end is a leak by design: `Box::leak` carries its expectation, the
  reason one table per chip type in a process.
- **The lookup.** `top[(addr >> 10) as usize]`: the index is below 2^22 by its type, so no bounds check remains. The
  entry is one 16-bit load of two little-endian bytes. A marked entry reads
  `subs[k & 0x3FF][((addr & 0x3FF) >> (2 + g)) & 0xFF]`, every index masked to its array's length.
- **The match.** `find::<C, V>` matches the entry in the helper's line: arm 0 is `none`, and arm `1 + i` is
  `Arm::<C, V, i>::LEAF`, a constant the compiler picks as the tree's `Node::FIND` (`tree.rs:88-92`): the target's leaf
  for `i` below `C::TARGETS.len()`, else `none`. A `macro_rules!` writes the 513 arms. The compare of the entry with
  the description's length before the `match` lets LLVM drop the arms past it, so the jump table holds one row per
  target and the row of 0; it is also the one branch to the sub-tables: an entry past the length, a marked one, reads
  its sub-table's entry there, out of line, and a sub-table entry past the length, which the builder never writes,
  becomes 0. A plain page pays no instruction for the sub-tables. Each arm is the target's leaf inlined, as the tree's
  leaves are (`memory.rs:1723-1748`, :1878-1896): `read_plain`, the `General` answer of a watched or wired target, and
  the rest; no call is added. Feature 7's tail call to `read_general` and `write_general` (`native.rs:690-739`,
  :884-923) stays as it is. Whether the arms for `i` past the length compile without evaluating `C::TARGETS[i]`
  (`memory.rs:1587`) is the [spike's](#steps) first question.
- **The leaves by index.** `Leaf<C, N: tree::Span>` (`memory.rs:1582-1634`) becomes `Leaf<C, const I: usize>`, its
  `INDEX` the `I` itself; `Visit::leaf::<N>` becomes `Visit::leaf::<const I: usize>`, and `Pick`, `ReadLeaf`,
  `WriteLeaf`, `QuickRead`, `QuickWrite`, and `FetchLeaf` follow. `HoldingLeaf` and `BytesLeaf` go: the entry is the
  id, and the region's place is `Leaf`'s `AT` and `LEN`.
- **No window check in the read and write leaves.** A page or a sub-page whose entry names a window lies wholly in it,
  and a `Transfer` is naturally aligned and at most 4 bytes (`memory.rs:907-922`), so it never crosses a sub-page;
  `access_at` (`memory.rs:2232-2241`) keeps the offset, `addr - base`, and drops `Window::offset`'s compare
  (`page-in-window`). The fetch keeps `fetch_at` with its check (`memory.rs:2212-2227`): its address and width aren't a
  `Transfer`.
- **One lookup per fetch.** Today the translator's fetch walks the tree twice, `Bus::fetch` and then
  `TargetId::holding` for the code tracking's range (`code.rs:324-328`; [profile-report.md](profile-report.md), "The
  route at translation"). The sealed trait `Code` (`memory.rs:283-289`) gains `fetch_held`, the word and its target's
  id from one arm, the arm's constant `Leaf::<C, I>::ID`; `Bus::fetch` is the same lookup without the id. `Code`'s
  field `holding: fn(u32) -> Option<TargetId>` (`code.rs:111-124`) goes, and with it `Code::new`'s chip parameter.
  The profile's candidate 7 measured this shape with the tree: the fetch -17.1 k on CoreMark, and a net +25.7 k only
  because LLVM then left dynasm's `write_value` out of `drain`; [step 2](#steps) reads `drain` and `write_value`
  together, as [One walk per fetch](profile-report.md#one-walk-per-fetch) says.
- **Checks.** The description's checks of `All::KEYS` (at most 512 targets, sorted, apart, words, the ranges) stay
  where they are, in a constant `All::<C>::CHECKS` without the keys. `Table::of` names it, `let () =
  All::<C>::CHECKS;`, as `Bus::new` names `WIRING` and `MODELS` (`memory.rs:2309-2310`), and so does `LAYOUT` in place
  of the keys (`memory.rs:1061`), so the 15 compile tests still fail.

## Crate interfaces
No public API changes. In `sim::memory`: `Code::fetch_held(&self, addr: u32, width: Width) -> Result<(u32, TargetId),
BusFault>`, new, on the sealed trait; `Bus`'s doc says "The route is a page table of `C`'s windows, one per chip type"
in place of the comparison tree (`memory.rs:2247-2251`), and `Bus::read`'s "the tree of `C`'s windows" becomes the
table (`:2484-2485`, :2508). In `sim-engine`: `Code::new()` without its chip parameter. Private: `memory/table.rs`
with `Table`, `Table::of`, `find`, `Visit`, and `Arm`; the constant `All::<C>::CHECKS`.

## Invariants not enforced by types
- **`page-in-window`**, new: an entry names a window only for a page or sub-page that lies wholly inside it, and a
  marked entry names the sub-table of its own page. The builder makes it from the same constants as the route; no type
  carries a range relation of a table's contents. Exit: an access past its window's end reaches its target at an
  offset past its size, whose view answers a bus fault or whose callback sees an offset it never sees on the board.
  Site: the comment at `access_at`'s offset. Tests from outside: route.rs's and the few-window tests' linear scans
  over every edge class, the sweeps of every page and sub-page, and the survey's chips of
  [Tests](#tests-that-decide-done).
- **`table-is-the-space`** is enforced by types: the top table's type has 2^22 entries, the index `addr >> 10` is
  below that by its type, and the sub-tables' indices are masked to their arrays' lengths. No `get` and no miss path
  remain, so no panic is reachable from the lookup; a panic on an access's path would give every helper a frame, since
  the helpers are `extern "C"` (`memory.rs:1623-1626`, views.md). Its tests from outside: the sweeps reach every top
  entry, and RA6M5's `PORTn` page every entry of a sub-table of grain 4.
- **`route-index`** stays gone: the arm's target is the constant `Leaf::<C, I>::TARGET`; an index past the description
  compiles to `none`.

## Tests that decide done
- **Oracle tests**, as listed: no data, count, or assertion changes; the 65 entries pass the four checks of the one
  pattern on the bench machine, sliced, the fast path on and off.
- **The route tests that stay:** sim `tests/unit/route.rs` and the few-window tests (`tests/unit/tree.rs`, renamed)
  read, write, and fetch every window of chips of 1 to 9 windows and of 512 against `sim_test_support::routes`' linear
  scan, at each base, the byte below, the last byte, a gap, and each 16 MB boundary. Their chips already need
  sub-tables: `NINE` has windows of 0x40, 0x80, and 0x100 bytes, `Most` 512 windows of 0x100 bytes 0x200 apart, two
  in each 1 KB page. The windows past 2^32 stay decided by
  `a_window_past_the_top_holds_the_last_address_and_not_address_0` and
  `a_window_from_the_bottom_past_the_top_refuses_the_addresses_below_its_base`.
- **New**, the author's:
  - sim, tests/unit: four chips of the survey's worst shapes, from its data
    ([the survey](spikes/window-survey.md#the-worst-shapes-page-by-page)), each beside flash, SRAM, and a window whose
    end is 2^32: Renesas RA6M5's RTC `0x4008_3000`, IWDT `0x4008_3200`, WDT `0x4008_3400`, and CAC `0x4008_3600`,
    `0x200` each, AGT0 to AGT5 at `0x400E_8000` `0x100` apart, `0x100` each, and PORT0 to PORTB at `0x4008_0000`
    `0x20` apart at the SVD's sizes, `0xC` and `0x10` (grain 4 bytes); SAM3X's system controller, RSTC `0x400E_1A00`
    `0x10`, SUPC `0x400E_1A10` `0x20`, RTT `0x400E_1A30` `0x10`, WDT `0x400E_1A50` `0x10`, RTC `0x400E_1A60` `0x30`,
    and GPBR `0x400E_1A90` `0x20`; nRF5340's GPIO P0 `0x4084_2500` and P1 `0x4084_2800`, `0x300` each, in one 4 KB
    page; STM32L4's SYSCFG `0x4001_0000` `0x30`, VREFBUF `0x4001_0030` `0x1D0`, and COMP `0x4001_0200` `0x200` in one
    1 KB page. And a chip of one window of 4 bytes. Each read, written, fetched, and asked `holding` at every access of
    `routes::accesses`, against the linear scan.
  - sim-model-bench, tests/unit: the bench machine's `TargetId::holding` at every access of `routes::accesses` over its
    59 windows equals the linear scan.
  - **The sweep:** one `test_each!` over each chip of the tests and each 256 MB of the space, so that a case stays
    under the watchdog's 300 ms of CPU under coverage ([testing](../../architecture/testing.md#concepts)): the target
    `TargetId::holding` answers at each page's first byte and at each sub-page's first byte equals a linear scan of
    the sorted windows walked beside the addresses. The same cases every run, no random seed
    ([testing](../../architecture/testing.md#decisions)). It stays after the tree goes.
  - **No allocation per access:** `the_steady_state_allocates_nothing` and `crates/sim-engine/tests/unit/allocations.rs`
    stay; a new test in sim's `tests/unit/allocations.rs`, `routes_allocate_nothing`, counts none over 10 000 reads,
    writes, fetches, and sub-page accesses after the first `Bus::new` of a chip, and `fetch_held` calls once it
    exists (step 2).
  - **Once per chip type:** two buses of one chip share one table, by address; a clone too; two threads that make the
    first `Bus::new` of one chip type at once, in `std::thread::scope`, share one table.
- **Memcheck:** `./x memcheck -p sim -p sim-engine`, since the helpers' route changes and a mapping enters `sim`.

### Tests that change
Other authors' tests, each drafted by the author uncommitted for the human's approval; no assertion changes:
- the 15 compile tests' `.stderr` of `crates/sim/tests/compile/fail/` whose path names
  `sim::memory::tree::List>::KEYS` (`chip_backed_past_size`, `chip_backed_not_a_word`, `chip_range_end_past_size`,
  `chip_byte_past_backed_between_ranges`, and eleven more): the constant's path, and the notes beyond it, since
  `tree.rs`'s "erroneous constant" notes go and `Table::of`'s and `CHECKS`' come; each error message unchanged;
- `tests/unit/tree.rs` renamed `tests/unit/few_windows.rs`, with `main.rs:29`'s `mod`;
- comments naming the tree: sim `tests/unit/route.rs:1`, :149, :405; `tests/unit/tree.rs:1-4`;
- `Code::new::<C>()` becomes `Code::new()` in `sim-engine`'s unit tests at `map.rs:361`, :398, and `code.rs:385`.

## Speed
Here a window is a benchmark's measured region, as `./x bench` counts it, and a target's range is its address window.

**The estimate (the lead's, before the design read):** about 4 to 5 host instructions for the lookup against
12 to 18 for the tree on the
bench machine. On x86-64 in a position-independent binary, the lookup reads: the table's address from the bus, a shift,
the 16-bit load, the compare with the description's length and its jump, and a relative jump table's `lea`, `movslq`,
`add`, and `jmp`: about 10, less the window check's 3 that goes. The tree on the bench machine compares five to six
times before SRAM's window check (`profile-report.md`, "The route in the helpers"). So a peripheral access gains about
5 to 8, a store into SRAM about 3, and against `main`'s `CpuOnly`, whose route was one compare, an SRAM access still
pays about 5 more: on `membench-code-calls`' 542 971 helper stores about +2.7 M, near +6 % ([Risks](#risks)). Beyond
the human's estimate: a sub-page access pays about 10 more for its masks, shift, and second load, and a fetch saves its
second lookup. Not measured; the spike and step 2 measure it.

**The measurement**, at step 2, the tree still beside the table:
1. `./x bench main` and `./x bench d5d46e234` (feature 7's commit, the tree) on the 65, `membench-code`'s nine and
   `membench-registers`' eight named, each window's rise and its Rust rise, CoreMark's `drain` and `write_value` read
   together; `generated` equal to feature 7's.
2. **The seven maps** of route.md's [Decision 2](../memory-access/route.md#decisions), which the human kept: the route
   maps' maps 1 (the full U585, 219 targets), 1b, and 2 to 6
   ([route maps](../memory-access/spikes/data/route-maps/route-maps.md#the-maps)), each a scratch bench machine, not
   committed, with the tree and with the table. The table passes where its worst regret over the seven, by the route
   maps' rule, is at most the tree's. **Constant in the window count:** the bench machine's windows equal map 1's
   within 0.1 % where no access reaches a fine page. One sub-page access, a read of map 6's at a fine page, measured
   in host instructions against a plain page's.
3. **Wall time**, for branch prediction, which callgrind doesn't see: interleaved A/B on a quiet machine, the tree A
   and the table B, the `profile` runner of each, ten runs each alternating, the median and spread, with `./x perf
   stat -e instructions:u,cycles:u,branch-misses:u,bp_de_redirect:u` on `membench-code-calls`,
   `membench-registers-poll-short`, `-items`, sigbench's mix, and CoreMark
   ([profile-performance](../../../.claude/skills/profile-performance/SKILL.md)). Pass: on each, the table's median at
   most the tree's median plus the larger of the two spreads (the slowest run less the fastest).
4. **The listing check** on `profile` and `bench-machine-profile`: route.md's
   [awk](../memory-access/route.md#the-listing-check) with the table's shift as the route's start marker and the jump
   table's bound printed:

   ```text
   objdump -d -C --no-show-raw-insn target/native/release/examples/profile > target/helpers.s
   awk '/^[0-9a-f]+ <sim_engine::native::(read|write)::/ {name = $2; route = 0; n = 0; rows = "-"; next}
        name && /^$/ {print name, n, rows; name = ""; next}
        name && /shr +\$0xa,/ {route = 1}
        name && !route && /push|sub +\$0x[0-9a-f]+,%rsp/ {n++}
        name && route && match($0, /cmp +\$0x[0-9a-f]+,/) {bound = substr($0, RSTART, RLENGTH)}
        name && route && rows == "-" && /jmp +\*%/ {rows = bound}' target/helpers.s
   ```

   It prints each helper with its pushes before the route and the compare before its jump table's indirect jump.
   Pass: 0 pushes on the reads but forms 6 and 7, 1 on the writes, as today; the compare's bound the description's
   length, a jump table of one row per target and the row of 0 (60 on the bench machine). The author puts the counts
   in the report; the check joins no gate.

**Target:** the 59 within 2 % of `main`'s file, `membench-code` and `membench-registers` included, and sigbench's six
at or below d5d46e234's ([Decisions](#decisions)); a miss goes to the human with its profile before the tree is deleted.

## Steps
Commits in the author's worktree, which the lead squashes; each passes `./x check`.
1. **The spike**, in a scratch commit not kept: `find` with the 513-arm `match` beside the tree, on the bench machine
   and on `Most`. It answers: (a) do the arms for `I` at or past the description's length compile without evaluating
   `C::TARGETS[I]` (`memory.rs:1587`), on a chip of one target and of 512; (b) does each helper keep one jump table,
   the leaves inlined, and today's frame, by the listing check; (c) do the debug test builds of `sim` and `sim-engine`
   (`./x cargo test --no-run -p sim -p sim-engine`, from a clean `target/`, the median of three) take at most 10 % more
   wall time than the tree's at d5d46e234. Stop: a no on any of the three goes to the lead with its listing and
   numbers, and the design to the human, before any test is written. Then the new tests that compile against the tree,
   the first commit: the survey's four chips and the 4-byte one, the bench machine's `holding`, the sweep, the
   allocations, and the two threads.
2. The table beside the tree: `Table`, its build and registry, `fetch_held`; the helpers on the table; the measurement
   of [Speed](#speed), all four, the wall-time A/B included. A miss of the target or of a pass stops here and goes to
   the lead.
3. The tree, `HoldingLeaf`, `BytesLeaf`, `Code`'s field, and `Code::new`'s parameter deleted; the tests that change.
4. llvm-cov over the gate's unit filter, memcheck, `./x bench --write`, the docs: the stale text of
   [What it deletes](#what-it-deletes), and `routes_allocate_nothing` added to the hot paths of the coding guidelines'
   [runtime hygiene](../../architecture/coding-guidelines.md#runtime-hygiene) list.

## Risks
- **membench-code against `main`:** the estimate above leaves an SRAM store about 5 host instructions above
  `CpuOnly`'s one compare; the 2 % target may miss on its nine windows by about 4 points
  ([For the human](#for-the-human), 1).
- **Indirect-branch prediction:** one indirect jump per access and per form; an access mix that alternates targets at
  one helper (SRAM and a peripheral in one loop) may mispredict more than the tree's compares. Callgrind counts none of
  it; the wall-time A/B shows it.
- **LLVM's choices:** the jump table, the dropped arms, the merged 16-bit load, and the sub-table branch out of line
  are the optimizer's; the listing check and `./x bench` show a change.
- **Compile time:** 513 arms per visitor and form, each a constant the compiler evaluates, against the tree's 2n node
  instances; the spike bounds it.
- **Coverage:** the `match` is one generic function per visitor; its best instance must take every arm, the none path,
  and the sub-table path. `Most`'s 512 windows take every arm for the read and the write; the author lists any region
  left.
- **The worst build in the tests:** `FromTheBottom`'s window, from `0x00FF_FFFC` to 2^32, fills about 4.2 M entries,
  8 MB written, once per test process that makes its first `Bus::new`. In a debug build under coverage that is a loop
  of about 4 M stores with their counters, estimated 20 ms to 80 ms, under the watchdog's 300 ms; under memcheck,
  which lifts the limits, seconds. The author measures it at step 1; a build near 100 ms writes each window's run of
  pages with `fill`.
- **The table's build and memory with many chips in parallel tests:** one mapping per chip type in a process, built
  under the registry's lock; the bench machine's build writes 2 918 entries. The address space a process maps is
  8.5 MB per chip type, touched only where windows are.
- **The route maps' scratch maps** went with their branches; the author rebuilds them from the route maps' table of
  maps: map 1 exact from `inventory.toml`, map 6 from its seed, the others as approximate as they were.
- **Windows:** `map_anon` commits its whole size on Windows: 8.5 MB per chip type; only x86-64 Linux builds today
  ([process](../../process/README.md#limits)).
- **Memcheck:** memcheck shadows the mapping, not a `calloc`'s zeroing, so no test pays 8 MB of writes for the
  mapping alone; a chip type's first `Bus::new` maps it once.

## Mechanisms added, each with what it replaces
The page table per chip type, its sub-tables, and the `match` on its entry: the comparison tree, `All`'s keys, the
leaves by node type, and `HoldingLeaf` and `BytesLeaf`. `Code::fetch_held` on the bus: `Code`'s `holding` field and its
second walk of the tree. The registry of tables: the tree as a constant of the type.

## What it deletes
`memory/tree.rs` whole: `Keys`, `List`, `Span`, `Whole`, `Below`, `Above`, `Node`, `find`, `split`, `leaf`, `none`;
`All`'s `tree::List` impl and its `bases` and `indices`; `HoldingLeaf`, `BytesLeaf`; `Leaf`'s node parameter; the
window compare in `access_at`; `Code`'s `holding` field and `Code::new`'s chip parameter in sim-engine. route.md's
[Decisions](../memory-access/route.md#decisions) 3 is a record of a built feature: a line "replaced by connections
feature 8". `Window::offset` stays for the fetch.

The text that names the tree, rewritten for the table: in `memory.rs`, the module doc (`:8`), `MAX_TARGETS` (`:120`),
`TargetId::holding` (`:191`), the core's test of the answer (`:253`), `All` (`:958`), `LAYOUT` (`:1057`), and the
leaf and visitor docs (`:1581`, :1621-1622, :1636, :1652, :1720, :1750, :1791, :2144), with `Bus`'s and `Bus::read`'s
of [Crate interfaces](#crate-interfaces); in `sim-engine`, `code.rs`'s diagram (`:9`), its field doc (`:111`) and
comment (`:326`), and `native.rs:499` and :880.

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
1. **membench-code against `main`.** On `main` it ran on `CpuOnly`, whose route is one compare; on a 59-target machine
   the table's lookup is estimated about 5 host instructions above that per SRAM access, about +6 % on its nine
   windows, where the tree is +5.37 % to +10.90 %. Step 2 measures it before the tree is deleted, and a miss of the
   2 % comes back with its listing; the target then is a choice between the 2 % against `main` and the machine's real
   route.
2. **The tests that change** ([Tests that change](#tests-that-change)): the 15 compile tests' `.stderr`, the rename of
   `tests/unit/tree.rs`, the tree's comments in route.rs and tree.rs, and `Code::new`'s calls in sim-engine's unit
   tests; the author's patch, drafted uncommitted.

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

# Feature 4: the translator on the path

Status: built (a8f587371); agreed by the human, the design read folded in. Milestone: [memory-access](README.md).
Concept: [concept.md](concept.md), whose sections this note builds without repeating them; feature 3's note,
[models.md](models.md), built the path it uses.

Oracle tests: 903cd57fc `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `bench/firmware/coremark-port/expected.txt`
`bench/firmware/membench/expected.txt` `crates/sim-engine/tests/props/main.rs`
`crates/sim-model-cortex-m/tests/unit/end_to_end.rs`

## Goal
Every load and store of the translated code calls one helper, which takes the access through the core's alignment and
the route to its target at the access's exact instant. The translator emits no region check, holds no host address of
a model, and knows no RAM and no flash; the inline seam that feature 3 left goes with the inline accesses. The core's
alignment, with Arm's default memory map, and its execute-never check are functions of the core, outside the `Soc`.
Done when:
- no generated code reads or writes guest memory but through the helper; `RegionLayout`, `RegionAccess`, `Inline`,
  `host_regions`, and `compiled_for` are gone;
- the oracle tests pass with their data and assertions unedited (`git diff 903cd57fc` on the paths above shows only
  the lines that build a description, which lose their `inline` field);
- the benchmark tests pass with their stored cycles, and `./x bench --write` writes `bench/numbers.toml` anew
  ([Speed](#speed));
- `./x gate` passes.

## Public API
None. The peripheral API of feature 3 stays word for word; what changes is crate interfaces.

## Crate interfaces
- `sim::memory::Pieces` (today private, memory.rs:593-653): the parts of one access in the order the bus takes them,
  at most three naturally aligned pieces, then the core's fault at which the access stops, if any. `Pieces::split(addr,
  width)` gives the largest naturally aligned pieces in ascending address order, as feature 3 built them;
  `Pieces::refused(addr, kind)` gives no piece and the fault; `Pieces::until(self, kind, stop: fn(u32) -> bool)`
  keeps the pieces before the first whose address `stop` holds, then the fault. A `fn` pointer, not a closure, keeps
  it one instantiation (FAILED_APPROACHES.md, "llvm-cov counts the best single instantiation").
- `Soc::read(&mut self, pieces: Pieces, at: Instant) -> Result<u32, Fault>` and `Soc::write(&mut self, pieces:
  Pieces, value: u32, at: Instant) -> Result<(), Fault>` in place of today's, which take an `Align` (memory.rs:734-786).
- `Translate::align(addr: u32, width: Width, align: Align) -> Pieces`, an associated function: the core's alignment
  ([Question 1](#decisions)). `Armv8m` implements it with the default memory map.
- `BlockOut::read(width, align, fault)` and `BlockOut::write(width, align, fault)` in place of `slow_load` and
  `slow_store` (block.rs:728-739); `Layout.access`, the helper's address, in place of `slow_load`, `slow_store`, and
  `regions` (block.rs:442-449).
- `FaultKind::ExecuteNever`: a fetch from an address the core doesn't execute from, refused before the route.

## What each item becomes
| Today | Becomes |
|---|---|
| the inline load and store, their region check and host read and write, `region`, `check`, `read_host` (translate/memory.rs:76-121, :131-216) | the address in eax, a store's value in edx, then `BlockOut::read` or `::write`; a signed load's `movsx` after the call |
| the inline alignment test `check_alignment` (translate/memory.rs:123-129) | deleted: the core's alignment in the helper |
| `Cold::Load`, `Cold::Store`, and their cold paths, the flash's among them (translate/memory.rs:39-59, :291-327) | deleted; the emitter's one cold path left is `UnalignedPcLoad` |
| `COLDS_PER_INSTRUCTION`, 14 (translate/mod.rs:95-97) | 1: the load of the pc's cold path; the fault exits are `BlockOut`'s own list (block.rs:516) |
| the ISA's `SAFETY` of the regions' bounds (translate/mod.rs:509-516), `Translate`'s `# Safety` (block.rs:150-153) | the code reads and writes guest memory only through `BlockOut::read` and `::write` |
| `slow_load`, `slow_store`, `slow_call`, `slow_access` (block.rs:489-495, :728-771) | `BlockOut::read`, `::write`, and one call site; the access word gains a write bit |
| `Layout.slow_load`, `.slow_store`, `.regions` (block.rs:442-449) | `Layout.access` |
| `RegionAccess`, `RegionLayout`, `BlockOut::regions` (block.rs:400-421, :598-602; sim lib.rs:21) | deleted |
| `native::slow_load`, `slow_store`, their addresses (native.rs:341-383) | `native::access::<I>`, one `extern "C"` helper, and its address |
| the access word's decoding `access` (native.rs:301-315) | the same, with the write bit |
| `REGIONS`, `Context.regions`, `native::region` (native.rs:41-42, :98-99, :153-156) | deleted |
| `Context.space` (native.rs:89) | unchanged: the helper's one pointer to the `Soc` |
| `layout_of`'s regions, `compiled_for`, `out`'s flush on another layout (lib.rs:257-321) | `Layout` without regions; `out` keeps its `BlockOut` |
| `execute`'s regions' host addresses (lib.rs:467-471) | deleted |
| `Target.inline`, `Inline`, `SocState::inline`, `Soc.regions`, `HostRegion`, `regions`, `host_regions` (memory.rs:471-502, :522-523, :570-574, :663-690, :808-821) | deleted; `Soc::new`, `state_mut`, and `Clone` lose their host regions (:707, :724, :825-835) |
| `Soc::path`, the alignment in the `Soc` (memory.rs:788-795) | deleted: the core's alignment, `Translate::align` |
| `Soc::route` of the whole access (memory.rs:797-806) | the route of each piece, alone |
| `Pieces`, `Piece`, `largest`, `mask` (memory.rs:593-653) | `Pieces` a crate interface, its parts each a piece or the core's fault |
| `exception_for`'s execute-never guard by address (reset.rs:60-62) | the arm `(ExecuteNever, _)`: IACCVIOL |
| the translator's `fetch` (translate/mod.rs:385-395) | `execute_never` first, then `Code::fetch` |
| `execute_never` (reset.rs:73-78) | unchanged, beside the new `device`, in one module of the default memory map |
| the `inline` fields of the descriptions: `CPU_ONLY` (testing.rs:44-69), breakpoints.rs:29-53, four doctests (memory.rs:7-54, sim-engine lib.rs:19-51, sim-isa-armv8m lib.rs:7-35, sim-model-cortex-m lib.rs:90-133) | deleted |
| the invariant `window-is-bytes` (models.md) | deleted as a product invariant: a model shorter than its window answers as a window that ends there; the even ends of [`even-ends`](#invariants-not-enforced-by-types) take its place |
| the stale code docs: the flush on another layout (sim-engine lib.rs:16-17, :107), `FaultKind::Bus` "the whole access" (memory.rs:99), `FaultKind::Unaligned` (memory.rs:101) | the author's edits: a full arena only; a piece no window holds; the core's alignment refused it |

## How it works
```text
 load, store ──► address in eax ──► call access::<I> ──► instant
                                                           │
                       Translate::align ◄──────────────────┘
                       (Natural, Device)
                              │ Pieces
                              ▼
                    Soc::read, ::write ──► for each part: route ──► dyn SocState ──► target
                                                 fault: stop
 translator's fetch ──► execute_never ──► Code::fetch ──► route ──► peek
```
- **The call site.** `Emitter::load` and `Emitter::store` (translate/memory.rs:163-216) keep what they do before the
  access: the flags and ITSTATE to their state words (`before_access`, :95-100), the address in eax, a store's value in
  edx. Then `BlockOut::read` or `::write` writes today's call site (block.rs:744-771): the map's six caller-saved
  registers (RSI, RDI, R8 to R11, translate/mod.rs:132-143) pushed, the address, the access word, and the context in
  the argument registers, the helper's address in rax, the call, the registers popped, and `bt rax, 32; jc` to the
  block's fault exit. A signed byte or halfword load sign-extends eax after the call, as the cold path does today
  (translate/memory.rs:310-314). `load_multiple` stages each word as today (:220-240), each word one call.
- **The access word** keeps its bits (block.rs:489-495): the width's bytes in bits 6:0, natural alignment in bit 8,
  the instruction's constant in bits 31:9, at most `BlockCycles::MAX`. Bit 7 says a write.
- **The helper** `native::access::<I: Translate>(context, address, word, value) -> u64` is the one `extern "C"`
  function the generated code calls, generic over the ISA only, so that `I::align` is a direct call. It decodes the
  word, computes the instant from the run's entry as feature 3's slow paths do (native.rs:317-328), takes the pieces
  from `I::align`, and calls `Soc::read` or `Soc::write`. Its answer is today's: the value, or `SLOW_FAULT` with the
  fault in the context (native.rs:330-339, block.rs:486-487). Feature 5 adds "code changed" to the answer.
- **The core's alignment** (`Armv8m::align`): an aligned access is one piece. An unaligned one under `Align::Natural`
  is refused as `FaultKind::Unaligned` before any piece. An unaligned one under `Align::Any` is split, and its pieces
  are kept up to the first in Device memory, where the access stops with `Unaligned`. That follows `ValidateAddress`,
  which raises UNALIGNED for an unaligned access to Device memory [DDI0553 rB.z §E2.1.419 p.2088 lines 40-47], and
  B7.6's rule RWCVX [DDI0553 rB.z §B7.6 p.228]. Without an MPU the memory type is `DefaultMemoryAttributes`: Device
  for address bits 31:29 0b010, 0b101, 0b110, and 0b111 [DDI0553 rB.z §E2.1.101 p.1960-1961], the same ranges that
  `execute_never` names (reset.rs:73-78). `CCR.UNALIGN_TRP` isn't modeled; the rule takes it in when the core does
  (concept, "Alignment").
- **The pieces in order.** The pseudocode does an unaligned access byte by byte in ascending address order, each byte
  validated and accessed alone, and a fault at a byte leaves the bytes before it done [DDI0553 rB.z §E2.1.302 p.2046
  lines 20-24, 39-43] [§E2.1.293 p.2040-2041]. The M33 makes "two or more aligned" bus transfers of it
  ([timing notes](../../hardware/cortex-m33/ref/timing-notes.md)). So the `Soc` takes the parts in order and routes
  each piece alone: a piece no window holds is a bus fault, a target's `BusFault` stops the access, and the pieces
  before a fault stay written. Larger pieces than bytes are unobservable in Normal memory, and Device memory never sees
  a piece of an unaligned access. Only an unaligned access splits, and its pieces are bytes and halfwords: an unaligned
  word gives a byte, a halfword, and a byte, or two halfwords. So the one place where a piece differs from its bytes is
  a halfword piece across an odd end, a window's or a model's: the model faults the whole piece (`range`,
  memory.rs:326-334, :443), where the pseudocode writes its first byte [DDI0553 rB.z §E2.1.302 p.2046 lines 42-43].
  The rule [`even-ends`](#invariants-not-enforced-by-types) rules it out: every window's base and size, and every
  `Ram`'s and `Flash`'s length, are even. Why the rule and not byte pieces: every description has even ends already,
  the per-description tests check it in one line each, and byte pieces would change feature 3's split tests and
  double the calls of an unaligned word.
- **What a fault names.** `Fault.addr` stays the access's address, as today (memory.rs:741-745); the faulting piece's
  address, BFAR's value, comes with the exception model.
- **Execute-never.** The translator's `fetch` (translate/mod.rs:385-395) tests `execute_never` of each halfword's
  address before `Code::fetch`, and gives `FaultKind::ExecuteNever`: an XN region faults before any lookup, whatever
  target lies there. `DefaultPermissions` sets XN [DDI0553 rB.z §E2.1.102 p.1961 lines 13-29], and `CheckPermission`
  applies it to instruction fetches only [DDI0553 rB.z §E2.1.48 p.1942 lines 8, 26], as reset.rs:52 cites, so the
  reset's vector reads (reset.rs:38-39) and data accesses don't test it. `exception_for` maps `ExecuteNever` to
  IACCVIOL and loses its guard by address (reset.rs:60-62): one place decides XN.
- **No layout.** The generated code depends on no SoC, so the engine builds its `BlockOut` once and never flushes on
  a core of another chip (lib.rs:290-321). A translator that runs cores of different code at the same addresses would
  run stale blocks: the invariant [`translator-runs-one-code`](#invariants-not-enforced-by-types).
- **Instants** are feature 3's: every piece, and every access of an `LDM` or `STM`, at the edge of the instruction's
  first cycle (models.md, "How it works").

## Invariants not enforced by types
- **`translator-runs-one-code`** (new): the cores one `Translator` runs hold the same code at the same addresses, as a
  core and its clones do; `CortexM` owns its translator (sim-model-cortex-m lib.rs:135-139). Today `compiled_for`
  guards the case of another region layout only (lib.rs:290-299). Why no type: `Translator::run` takes any `Core`.
  Its site: the doc of `Translator::run`, the entry that runs code, under a heading `# Correctness` with the reason
  `invariant-not-enforced: translator-runs-one-code`. Exit: feature 5's marks, if a key of the code proves cheap, or a
  translator built for one `Soc`. Tests: the slicing tests run clones through one translator; new, a core run in two
  slices through one translator ends equal to the same core run on a fresh translator, and a second core of other
  code through the first's translator after `__private::with_arena`'s full arena runs its own code; the engine's
  tests of a flush use a full arena.
- **`even-ends`** (new): every window's base and size, and every `Ram`'s and `Flash`'s length, are even, so that no
  halfword piece crosses an end ([How it works](#how-it-works)). Why no type: the descriptions are slices of constant
  data and the lengths are chosen at run time, as for `description-sorted`. Its site: `Pieces::split`'s doc. Exit: the
  public API for building machines. Tests: one assertion in each description's test, next to `description-sorted`'s.
  Restated by the human on 2026-12-04, after feature 5b's marks: every window's base and size are multiples of 4, the
  lengths stay even, so that an aligned piece's halfwords lie in one word of `Marks`' bits, which count halfwords from
  the window's base; a second site, `Marks::covers`' doc; its test, sim tests/unit/code.rs.
- **`cold-paths-bounded`** (translate/memory.rs:278-285) keeps its site with a bound of 1 an instruction.
- **`description-sorted`** and **`route-index`** (models.md) stay; both gone with feature 13: a `const` assertion in
  the bus's tree checks the order, and each leaf takes its target as a constant
  ([route.md](route.md#invariants-not-enforced-by-types)). **`window-is-bytes`** goes as a product invariant
  ([What each item becomes](#what-each-item-becomes)); the two oracle files keep their assertions of it
  (isa/main.rs:922-938, props/main.rs:441-456) as a fact of those harnesses' descriptions, unedited, since an oracle
  file changes only its description lines. The other tests that assert it (models.rs:245-253, sim-engine
  lib.rs:708-722, translate/tests.rs:109-128) keep `description-sorted`'s half and assert `even-ends` in place of it.

## Tests that decide "done"
- Oracle tests: the line under the status names them. Their data and assertions stay; the descriptions lose their
  `inline` field (isa/main.rs:391-426, props/main.rs:157-193). The vectors hold no bus fault (their exception outcomes
  are UNALIGNED, UNDEFINSTR, NOCP, stack overflow, SVC, BKPT, and a forced HardFault), so the route's new order meets
  none of them.
- Changed expectations of other authors' tests, drafted by the author ([Question 4](#decisions)):
  - a halfword store across the RAM's end writes its first byte, then faults (translate/runs/memory.rs:97-109);
  - a translation at an execute-never address faults `ExecuteNever` before the target's `peek`: the cases of
    `exception_for` by address (isa tests/unit/bus.rs:46-56, kinds.rs:155-180) move to the fetch;
  - another region layout flushes nothing: `another_region_layout_flushes_the_cache` (sim-engine tests/unit/main.rs:
    643-656) goes with its rule; the tests that need a flush (maps.rs:66-87, main.rs:752-770, stops.rs:397-413)
    get it from a full arena (`__private::with_arena`, lib.rs:111-114);
  - the translator's code-shape tests look for the call site where they look for the inline check today
    (translate/tests.rs:564-585, :659-704); those of the inline path with only a RAM (:311-323, :393-407) go with it;
    the bound of cold paths is 1 (:224-251); `Layout`s lose `regions` (:130-156).
- Tests of `sim::memory` whose rule the note reverses or moves, each with where its assertion goes:
  - `an_access_no_window_holds_whole_is_a_bus_fault` (sim tests/unit/models.rs:290-322): its misses below, between,
    and above the windows and past a window's end stay, with `Pieces::split`; its cases across two adjacent windows
    (`FLASH + 6` and `FLASH + 7` into the RAM) are reversed: each piece reaches its own target, and the reads answer;
  - `natural_alignment_faults_before_any_call` (:381-405) moves to `Armv8m::align`'s tests (sim-isa-armv8m): the
    `Soc` sees `Pieces::refused` and calls no target, which the `Pieces` tests keep;
  - the split tests (:439-476) keep their cases on `Pieces::split` and `Soc::read`, `::write` with those pieces;
  - `a_store_with_a_piece_outside_its_target_writes_nothing` (:478-491) is reversed: the pieces before the one
    outside are written, then the bus fault, per the pseudocode ([How it works](#how-it-works));
  - `another_layout_empties_the_table_and_a_branch_to_0_misses_it_again` (sim-engine lib.rs:882-895) goes with its
    rule; that a flush empties the table stays in the test above it (:875-880), and `CHIPS` (:706) keeps one chip.
- The callers of `Soc::read` and `::write` with an `Align` take `Pieces::split` or `Armv8m::align`, their assertions
  as they are: machine.rs:56-63 (sim-model-cortex-m tests/unit), breakpoints.rs:154-157, isa tests/unit/main.rs:205-211,
  translate/runs/mod.rs:96, and the doctest memory.rs:43-52.
- `unsafe`: the engine's tests under valgrind's memcheck with `--smc-check=all` (native.rs:1-4,
  `specs/planned/handler-tier/translator.md#tests-that-decide-done` at `983c36404`), run by the author for the new `extern "C"`
  helper and reported; its two dereferences are those of `slow_load` (native.rs:346-351).
- New, the author's first commit:
  - `Armv8m::align` for each width, aligned and at each misalignment, under `Natural` and `Any`; an unaligned access in
    each Device range faults `Unaligned` before any piece, an aligned one there reaches its target; an access from
    0x3FFF_FFFE into 0x4000_0000 gives its first piece, then `Unaligned`.
  - `Pieces`: `split`, `refused`, and `until` at each part; `Soc::read` and `::write` on a recording target: the parts
    in order, a piece routed to each of two adjacent targets, a later piece's bus fault after an earlier piece written,
    a refused part stopping the access, the value assembled little-endian.
  - The helper: the access word of each width and direction; a read and a write reach their target at the instants of
    the instant tests (sim-engine tests/unit/instants.rs), now with RAM and flash on the path too.
  - The generated code: a guest loop of N loads and M stores on a recording RAM gives N reads and M writes.
  - Execute-never: a target with `peek` in 0x4000_0000 still faults the fetch with `ExecuteNever`.
  - The allocation tests (sim-engine tests/unit/allocations.rs) cover a run whose every access takes the helper.
- `./x bench`: the benchmark tests pass with their stored cycles; [Speed](#speed) says what moves.

## Speed
The slow path is the oracle, and feature 4 makes it the only path. The milestone's 2 % target is the fast path's
(features 8 and on), not this feature's: here the condition is equal guest cycles and a current `bench/numbers.toml`.

Measured on a copy of 903cd57fc whose `CPU_ONLY` targets have no `Inline` (testing.rs:44-69), so that every access
of every benchmark took today's slow path, the same work as the helper's (2026-12-02, `./x bench`, the benchmark
tests, callgrind's calls and inclusive counts):
- What was counted: each benchmark's `target/bench/counts/<benchmark>/callgrind.out` of that copy, which callgrind
  writes for the window alone (`profile::window`), the same window as the `rust` and `generated` columns. The table's
  accesses are the calls into `slow_load` and `slow_store` there; on CoreMark 620 734 and 188 338, 809 072. The calls
  into `Soc::read` and `::write`, one per access, are 623 073 and 192 298, 815 371: callgrind sees 0.8 % of the
  calls from generated code as jumps. The costs per access below divide by the `Soc` calls; the table's accesses, and
  the 245 over all, may be up to 1 % high for it.
- The 38 benchmark tests pass with their stored cycles: the path changes no guest cycle.
- Cost per access, CoreMark: 623 073 loads at 256 host instructions in Rust, 192 298 stores at 250. Of them, the slow
  path's own 35 (the word, the instant), `Soc::read`'s own 80 (the fold over the pieces), `Soc::path` 73 (alignment,
  bisection, split), the trait object and the target's function 18, `Ram::read` 34, and a `memcpy` of variable length
  16 (memory.rs:340, :392). The generated code grows by 16 an access: the call site's 21 instructions in place of the
  inline 5 (translate/memory.rs:104-121). Over all benchmarks: 245 in Rust and 15 generated per access.
- Feature 4's helper does the same work, the core's alignment a direct call in place of `path`'s test, and saves the
  two jumps of the cold path: about 250 host instructions an access, ±10 %. Making the path cheaper is the fast path's
  question, not this feature's.
- `loads` falls by one per access (the inline host address's load, `[r15 + host]`); `stores` and `forwardings` stay.
- The `estimate` counts the generated code alone (tools/bench/counts.py:32-35): it rises 8 to 160 %. The host
  instructions of the window rise 2.3 to 26.8 times, 11.3 times over all.

| Benchmark | Accesses | Per 100 generated | `generated` | `rust` | Instructions, times | `estimate` |
|---|---|---|---|---|---|---|
| `coremark` | 809 k | 5.5 | 14.7 M to 27.8 M | 3.1 M to 210.5 M | 13.4 | +89 % |
| `embench-aha-mont64` | 91 k | 0.7 | 13.6 M to 15.1 M | 48 k to 23.3 M | 2.8 | +11 % |
| `embench-crc32` | 875 k | 5.1 | 17.2 M to 29.3 M | 24 k to 222.1 M | 14.6 | +70 % |
| `embench-cubic` | 467 k | 2.5 | 18.4 M to 25.2 M | 39 k to 110.2 M | 7.4 | +37 % |
| `embench-edn` | 1 138 k | 6.3 | 18.2 M to 36.4 M | 40 k to 292.0 M | 18.0 | +100 % |
| `embench-huffbench` | 732 k | 5.8 | 12.6 M to 23.6 M | 39 k to 170.4 M | 15.4 | +88 % |
| `embench-matmult-int` | 1 452 k | 7.4 | 19.5 M to 42.7 M | 41 k to 360.8 M | 20.7 | +119 % |
| `embench-minver` | 479 k | 2.9 | 16.3 M to 24.0 M | 42 k to 122.2 M | 9.0 | +48 % |
| `embench-nbody` | 465 k | 4.0 | 11.7 M to 15.4 M | 19 k to 60.4 M | 6.5 | +32 % |
| `embench-nettle-aes` | 963 k | 6.1 | 15.8 M to 28.7 M | 46 k to 242.5 M | 17.2 | +82 % |
| `embench-nettle-sha256` | 670 k | 5.9 | 11.4 M to 22.0 M | 40 k to 170.3 M | 16.7 | +92 % |
| `embench-nsichneu` | 1 230 k | 7.7 | 16.0 M to 35.7 M | 47 k to 314.9 M | 21.9 | +123 % |
| `embench-picojpeg` | 1 198 k | 7.1 | 16.9 M to 33.6 M | 45 k to 263.9 M | 17.5 | +98 % |
| `embench-qrduino` | 836 k | 6.0 | 13.8 M to 24.8 M | 43 k to 176.6 M | 14.5 | +80 % |
| `embench-sglib-combined` | 969 k | 6.6 | 14.6 M to 29.7 M | 29 k to 240.2 M | 18.5 | +104 % |
| `embench-slre` | 745 k | 5.2 | 14.4 M to 26.0 M | 25 k to 189.7 M | 15.0 | +81 % |
| `embench-st` | 276 k | 1.8 | 15.4 M to 19.6 M | 57 k to 66.6 M | 5.6 | +27 % |
| `embench-statemate` | 955 k | 9.7 | 9.9 M to 25.7 M | 41 k to 240.4 M | 26.8 | +160 % |
| `embench-ud` | 769 k | 5.0 | 15.3 M to 27.8 M | 35 k to 197.0 M | 14.6 | +82 % |
| `embench-wikisort` | 984 k | 9.0 | 10.9 M to 18.9 M | 32 k to 126.1 M | 13.3 | +74 % |
| `membench-system` | 3 244 k | 5.9 | 55.3 M to 105.3 M | 11.4 M to 813.4 M | 13.8 | +91 % |
| `membench-arrays` | 5 170 k | 2.0 | 261.6 M to 342.9 M | 9.3 M to 1 343.7 M | 6.2 | +31 % |

The kernels of the two mixes lie between 2.3 times (`membench-arrays-biquad`, 0.5 accesses per 100 generated
instructions) and 18.8 times (`membench-system-calls`, 7.0). The gate's run time stays fine: `./x bench`'s callgrind
runs of all 38 benchmarks took 44 s on 16 threads, the slowest 36 s (`membench-arrays`, 1.69 G host instructions), and
no benchmark test took over 0.42 s natively. The speed check's line names every benchmark as more than 2 % over
`main`'s file, which it reports and doesn't fail on (testing.md, "System tests").

## Risks
- Speed: the table above. The milestone stays on its branch until the fast path is built (concept, "Decisions").
- A `dyn` call and a function pointer per access, on every access: the hot-path rule's exception (coding guidelines,
  "Hot path"), which feature 3 left to this measurement ([Question 2](#decisions)).
- The new order of an unaligned access's pieces follows the pseudocode. QEMU 11.1.2, the vectors' second oracle,
  resolves both pages' translations of an access across a page first (accel/tcg/cputlb.c:1726-1790), then stores the
  first page's part before the second's (:2700-2722), and an address no device holds fails as a transaction after
  the first page's bytes (:2460-2466): at a window end on a page boundary it likely writes the first bytes too. No
  vector holds the case; a disagreement there goes to the hardware-capture queue.
- QEMU doesn't raise UNALIGNED for an unaligned access to Device memory (target/arm/ptw.c:3301-3307), where the
  pseudocode and this note do: a known disagreement of an oracle, which the author marks in the core's reference
  notes ([instruction set](../../hardware/cortex-m33/ref/instruction-set.md)), as testing.md's "Details and edge
  cases" asks. No vector touches Device memory (the vectors' memory is at 0x1000_0000, isa/main.rs:36-39).
- The Device rule turns an unaligned data access at 0x4000_0000 and above, outside 0x6000_0000 to 0x9FFF_FFFF, into
  UNALIGNED where today it reaches a target or misses one. No test makes one: the engine's unaligned use of
  `UNMAPPED + 1` is a branch target (stops.rs:384), and decode.rs:221 loads aligned.
- A translator shared by cores of different code runs stale blocks once the layout's flush is gone; only tests share
  one, and they move to a full arena ([Invariants](#invariants-not-enforced-by-types)).
- Code size: a call site is about 55 bytes against the inline path's 20 and its cold path; a block of the cap's 48
  `STMDB` of 14 registers stays under 40 KiB of the 128 KiB a `BlockOut` reserves (block.rs:452-454).
- The test edits are wide again: about ten test files and four doctests build a description or a `Layout`.

## Mechanisms added, each with what it replaces
- `native::access::<I>`, one helper: `slow_load` and `slow_store` (native.rs:341-370).
- `Translate::align` with `Armv8m::align` and the default memory map's `device`: the alignment in `Soc::path`
  (memory.rs:789-795) and the inline `check_alignment` (translate/memory.rs:123-129).
- The route of each piece alone: the route of the whole access (memory.rs:797-806).
- `Pieces` with the core's fault as a part: the private `Pieces` (memory.rs:601-637).
- The fetch's execute-never check and `FaultKind::ExecuteNever`: `exception_for`'s guard by address (reset.rs:60-62).
- The access word's write bit: two helpers told apart by their address.

## What it deletes
The inline accesses, their cold paths, and the flash's cold path; `RegionAccess`, `RegionLayout`, `Layout.regions`,
`BlockOut::regions`, `slow_load`, `slow_store`, `Layout.slow_load`, `Layout.slow_store`, `REGIONS`,
`Context.regions`, `native::region`, `compiled_for`, and the flush on another layout; `Inline`, `Target.inline`,
`SocState::inline`, `HostRegion`, `Soc::host_regions`, and `Soc::path`; the product invariant `window-is-bytes`,
whose assertions outside the oracle files become `even-ends`.

## Decisions
The human took the four recommendations below on 2026-12-02 ("continue with feature 4").
1. **Where the core's alignment lives.** As `Translate::align`, an associated function of the ISA trait that the
   engine's helper calls through its type parameter, or as a function pointer in the `Layout` or the context.
   Recommended: `Translate::align`. Why: the engine is generic over the ISA already, so the call is direct and the
   context holds no second pointer; the default memory map is the architecture's, beside `exception_for`.
2. **The `dyn` per access.** Each access makes a call through `dyn SocState` and the target's function pointer,
   about 250 host instructions an access in all. Recommended: accept it for the slow path, as a measured decision
   against the hot-path rule, and leave the hot path to the fast path. Why: the path is the oracle of every fast path,
   and removing the `dyn` takes a type parameter for the SoC on `Translator`, `Core`, and `CortexM`, which feature 3's
   decisions rejected. Replaced by feature 10 ([chip-type.md](chip-type.md)): the chip is a type, and an access calls
   no `dyn`.
3. **The `Code` trait.** The concept replaces it with `ExecutableMemory::peek`; this note keeps it. Recommended:
   feature 5 deletes it. Why: feature 5 rebuilds the fetch, with RAM's `peek` and the marks of translated halfwords,
   and the benchmarks' oracle test (benchmarks/main.rs:25, :69) and the translator's recording seam
   (translate/tests/flag_words.rs:319) would change twice.
4. **Other authors' tests.** Recommended: as in feature 3, the author drafts the edits, uncommitted, the oracle tests'
   description lines and the changed expectations above among them; the lead commits them, and the diff read checks
   that no other assertion changed. Why: the inline seam is in every description, and the expectations change by
   the vendor's pseudocode, not by the author's choice.

## Commits not kept
The commits this note names that neither main nor memory-access holds (a8f587371 and 903cd57fc) were prototypes, spikes,
baselines, or states before a rebase; they weren't kept, and the numbers here stand.

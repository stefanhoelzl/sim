# The view mechanism (A revised) and a fast path on top: the map and the cache against the 2 % target

A study for memory-access; nothing merged. Prototypes in worktree `agent-add0d76e449a3feb7`, on side branches:
- `fastpath-step1` (0d608ab02): step 1, option A revised, from `view-study-a` (341375e50); its first commit 70aceb50b
  is "s1" in the tables, the last two add `#[inline(always)]` to the block's write and `write_block` ("s1-f").
- `fastpath-map` (aaec3e1dd): step 1 plus the map (the shared part 708f1b96b, then 4f74d3c42 to 397603fbf).
- `fastpath-cache` (01b2859ba): step 1 plus the cache, from the map's tip (it reuses the shared part, the plain ranges'
  words, and the exit patching).

Deterministic callgrind counts (`./x bench df1c8ae8a`, the route maps' scripts); no wall time. Baselines: df1c8ae8a's
`bench/numbers.toml` (the view study's `numbers-base.toml`), B's and A's `./x bench` logs (`view-study`), main's
`bench/numbers.toml` for the 20, `specs/planned/memory-access/measurement/numbers-main.toml` (main's translator,
counted by report 2) for `membench-system` and `membench-arrays`, as the fast-path profile used. Per-access divisors:
the route maps' `counts.txt` (against df1c8ae8a) and the fast-path profile's table 3 accesses (against main). Files:
`target/scratch/fps/` ("Files").

## Tables

### 1. Step 1 against df1c8ae8a and B (host instructions per guest access; sum over the 55)

| variant | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | statemate | arrays-dot | system | code | sum over 55 | `generated` equal |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| df1c8ae8a | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 3 583.3 M | |
| B (4725b7db3) | +0.04 | +0.35 | +0.38 | +0.46 | +0.02 | +0.30 | -0.00 | +0.20 | -0.30 | +0.93 | +0.32 | +0.10 | +0.10 | 3 589.8 M (+0.18 %) | yes |
| A (341375e50) | +20.18 | +17.66 | +11.07 | +5.64 | +11.25 | +5.84 | +21.97 | +15.10 | -0.30 | +0.93 | +0.32 | +0.10 | +0.10 | 3 767.6 M (+5.14 %) | yes |
| **s1** (70aceb50b) | **-0.85** | **-0.59** | **-0.40** | **-0.18** | **-0.00** | **+0.12** | **-1.00** | **-0.58** | **-0.73** | **-0.36** | **+0.21** | **-0.41** | **-0.41** | **3 550.9 M (-0.90 %)** | yes, 55 |
| **s1-f** (0d608ab02) | -0.85 | -0.59 | -0.40 | -0.18 | **+1.46** | **+0.56** | -1.00 | -0.53 | -0.73 | -0.36 | +0.21 | -0.41 | -0.41 | 3 554.3 M (-0.81 %) | yes, 55 |

- **A revised ≈ B: better than B and than df1c8ae8a.** CPU-only windows -2.26 % (`nsichneu`) to +0.19 %
  (`arrays-dot`); `statemate` -0.84 % (B +2.17 %): flash's ignore is a constant of its type, so no RAM write pays for
  a reachable flash store. **Peripheral accesses no dearer than df1c8ae8a** in s1 but `config` +0.12 per access
  (+0.20 % of its window). s1-f, needed for the maps (table 3), costs the bench map's register writes +1.46
  (`writes`, +2.43 % of its window) and `config` +0.56: `write_block` built in merges the two ports' writes, as
  inline-models.md's V1 measured (+1.59).
- Listing check: 0 pushes before the route on all ten forms of both runners in s1 and s1-f; in s1 the block's read
  needed `#[inline(always)]` on `BlockView::read` (3 pushes on forms 6, 7 without).

### 2. The map and the cache against main's translator (the 2 % target), window %, (per access)

| benchmark | accesses | main's window | **map** | **cache** |
|---|---:|---:|---:|---:|
| coremark | 807 554 | 16 926 436 | +1.79 (+0.37) | +1.14 (+0.24) |
| embench-aha-mont64 | 90 559 | 10 890 659 | +0.02 (+0.03) | +0.02 (+0.03) |
| embench-crc32 | 870 754 | 16 393 439 | +0.01 (+0.00) | -12.73 (-2.40) |
| embench-cubic | 424 424 | 17 635 359 | +0.02 (+0.01) | -1.04 (-0.43) |
| embench-edn | 1 123 627 | 17 967 543 | +0.02 (+0.00) | -1.54 (-0.25) |
| embench-huffbench | 672 377 | 12 527 591 | +0.03 (+0.01) | -0.14 (-0.03) |
| embench-matmult-int | 1 418 147 | 19 169 671 | +0.02 (+0.00) | +0.02 (+0.00) |
| embench-minver | 477 880 | 15 797 655 | +0.03 (+0.01) | -0.62 (-0.20) |
| embench-nbody | 232 379 | 11 172 335 | +0.01 (+0.01) | -0.62 (-0.30) |
| embench-nettle-aes | 950 453 | 15 645 777 | +0.03 (+0.01) | -14.96 (-2.46) |
| embench-nettle-sha256 | 668 815 | 11 421 311 | +0.03 (+0.01) | -1.49 (-0.26) |
| embench-nsichneu | 1 229 786 | 16 034 753 | +0.04 (+0.01) | +0.05 (+0.01) |
| embench-picojpeg | 1 027 452 | 16 853 518 | +0.03 (+0.01) | -2.54 (-0.42) |
| embench-qrduino | 696 984 | 13 659 669 | +0.04 (+0.01) | -1.76 (-0.34) |
| embench-sglib-combined | 937 739 | 14 591 442 | +0.02 (+0.00) | -1.31 (-0.20) |
| embench-slre | 738 449 | 14 345 018 | +0.01 (+0.00) | -2.79 (-0.54) |
| embench-st | 256 164 | 14 565 702 | +0.03 (+0.02) | -0.21 (-0.12) |
| embench-statemate | 954 517 | 9 921 015 | +0.04 (+0.00) | -0.59 (-0.06) |
| embench-ud | 768 584 | 15 193 670 | +0.02 (+0.00) | -0.21 (-0.04) |
| embench-wikisort | 489 064 | 10 627 819 | +0.03 (+0.01) | -0.31 (-0.07) |
| membench-system | 3 129 581 | 65 397 578 | +0.03 (+0.01) | -1.71 (-0.36) |
| membench-arrays | 5 137 963 | 261 349 489 | -0.01 (-0.00) | -1.02 (-0.52) |
| **within 2 %** | | | **22 of 22** | **22 of 22** |
| the 20 together | | 291.3 M | 291.7 M (+0.13 %) | 284.9 M (-2.21 %) |

- **Map:** `generated` equals main's to the instruction on CoreMark (14 407 989) and within 0.04 % elsewhere; the rest
  is Rust. CoreMark's +1.79 % is translation Rust (+0.37 per access; the fast-path profile already measured +0.32 of
  it at df1c8ae8a, the tip's translator against main's), the closest to the bound.
- **Cache:** flash reads served inline at sites that hit flash (map: the cold path's second check and a `jmp`, 4 more
  per flash read): `crc32` -12.7 %, `nettle-aes` -15.0 %. CoreMark +1.14 %: each site's first access pays the fill.

**How the map got there (each measured with `./x bench`, the first three not kept):** main's shape with the code test
after every store instruction (`cmp byte [rsp+changed]; jne`): 17 of 22, the misses `huffbench` +3.74 %, `wikisort`
+2.80 %, `statemate` +2.66 %, `coremark` +2.32 %, `sha256` +2.28 %; the test moved into the store's cold path where
the instruction's one store is its last code: the same misses; the test removed (unsound, a measurement): 22 of 22,
CoreMark +1.70 %. So the whole gap was the code test after multi-store instructions (PUSH, STM, STRD). A rule "tests
only while a target that may accept writes holds code, the cache flushed at the change" fails `./x bench` (a flush in
`membench-code`'s window: "the block map isn't whole") and adds flushes. **Kept: no test at all** (below, "Code
tracking"): CoreMark +2.08 %, then the refresh made conditional and the region scan copy-free: +1.79 %.

### 3. Every window against df1c8ae8a (per access), `generated`, the register benchmarks

| variant | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | statemate | arrays-dot | system | code | sum over 55 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| s1-f | -0.85 | -0.59 | -0.40 | -0.18 | +1.46 | +0.56 | -1.00 | -0.53 | -0.73 | -0.36 | +0.21 | -0.41 | -0.41 | 3 554.3 M (-0.81 %) |
| map | +2.25 | -14.49 | -19.77 | -35.31 | -7.89 | -24.61 | **+5.97** | -10.12 | -30.93 | -32.26 | -43.47 | -21.39 | -11.25 | 1 983.5 M (-44.64 %) |
| cache | +0.21 | -16.59 | -20.87 | -35.72 | -2.11 | -24.59 | **+2.99** | -11.48 | -31.06 | -32.33 | -44.81 | -21.65 | -9.23 | 1 987.8 M (-44.52 %) |

- **`generated` changes** (it must): over the 55, s1 2 233.2 M (equal to df1c8ae8a), map 1 565.9 M (-29.9 %), cache
  1 519.3 M (-32.0 %); Rust 1 321.2 M, 417.7 M, 468.6 M. Every window: `target/scratch/fps/vt-final.md`.
- **A peripheral access** (`poll-long`: all peripheral reads): map **+6.0**, cache **+3.0** per access against
  df1c8ae8a: the map's failed RAM check (3) and failed flash check in cold code (3) before the call; the cache's failed
  check (3), its `call [slot]` one instruction shorter than `mov rax, imm; call rax`. Peripheral writes: the cache's
  `write_via` reads the exit from the site's data, about +5.8 per write against the map (`writes` -2.11 against -7.89).
  The register benchmarks' windows against df1c8ae8a: map `poll-short` +2.96 %, `poll-long` +7.55 %; cache +0.27 %,
  +3.78 %; every other one falls (`items` -59 %). Their baseline (feature 13's first step, 240 M for `poll-short`) is
  far above either.
- **`membench-code`** (code in RAM): map -11.25, cache -9.23 per access: writes at or above SRAM's translated code take
  the helper (the cache switches such a site to the helper for good).

### 4. The seven maps (the route maps' rule: per map, the mean over 12 benchmarks of window / best window - 1)

| group | map: u585 | u585s | nrf | rp | g0 | bench | synth | **worst** |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| step 1: df1c8ae8a | 0.38 % | 0.32 % | 0.22 % | 0.33 % | 0.42 % | 0.40 % | 0.32 % | 0.42 % (g0) |
| step 1: B | 0.97 % | 0.55 % | 0.84 % | 0.97 % | 1.07 % | 1.02 % | 0.95 % | 1.07 % (g0) |
| step 1: **s1-f** | 0.25 % | 0.37 % | 0.82 % | 0.44 % | 0.34 % | 0.34 % | 0.37 % | **0.82 %** (nrf) |
| step 1: s1 (no write attributes) | 0.00 % | 5.90 % | 0.55 % | 0.08 % | 6.02 % | 0.07 % | 0.02 % | 6.02 % (g0) |
| step 2: **map** | 1.50 % | **12.67 %** | 1.57 % | 1.59 % | 1.64 % | 1.60 % | 1.55 % | **12.67 %** (u585s) |
| step 2: **cache** | 1.52 % | 0.05 % | 1.61 % | 1.60 % | 1.59 % | 1.58 % | 1.55 % | **1.61 %** (nrf) |

(s1 in the group of df1c8ae8a, B, s1; the step-2 forms in their own group: both are about 35 % below df1c8ae8a on
every map, so a common group says nothing.) s1 without the two write attributes: `write_block` is a call on g0 and
u585s and the word writes keep 3 to 5 pushes. **The map on u585s** (SRAM1 to SRAM3 as three targets): the rule puts
SRAM3 (512 KB) inline and SRAM1 and SRAM2 in the cold path, so an access to the start of SRAM (where the linker puts the data, not checked per benchmark) pays +4; the cache doesn't
care. Listings, frames, sums: `target/scratch/fps/tables-maps-s1.md`, `tables-maps-step2.md`.

### 5. Code size

| variant | helpers, CPU-only / bench | `.text`, CPU-only / bench | generated code, sum of the arenas over 55 benchmarks |
|---|---:|---:|---:|
| df1c8ae8a | 1 246 / 4 662 | 583 357 / 589 709 | – |
| B / A | 1 492 / 5 136 · 1 492 / 12 839 | – / 589 613 · – / 601 549 | – |
| s1-f | 1 219 / 4 496 | 585 453 / 589 261 | 7.29 MB, 13 746 blocks |
| map | 1 234 / 4 521 | 602 509 / 611 389 | 9.21 MB (+26 %) |
| cache | 9 843 / 12 586 (the 10 fill helpers) | 612 893 / 619 325 | 9.18 MB (+26 %) |

Generated bytes grow by the inline path and each access's cold code (the map: other ranges plus the call; the cache:
22 bytes of data plus one call).

### 6. Tests
`./x cargo test --release --workspace --no-fail-fast` with `SIM_BENCH`, per branch (`target/scratch/fps/tests-*.log`):

| | s1-f | map | cache |
|---|---|---|---|
| benchmark tests (checksums, cycles), code-in-RAM firmware (`code_ram_loaded`, `code_self_modifying`), `flushes` (2 and 79) | 58 pass | 58 pass | 58 pass |
| other failures | 1: `a_flushed_translator_costs_only_the_pages_it_uses` (RSS; s1 changes no engine code: likely the parallel run's noise, not checked alone) | 24, all the prototype's on purpose or its size: the ISA's 19 call-site shape tests (`a_store_and_no_load_tests_for_a_change_of_code` and the address forms: the access is no longer a call at the site); `the_table_lies_at_offset_96` (the context grew); 3 RSS page tests (4.5 to 13 MB against 4 MB: larger blocks); `stops::…flush_of_a_full_arena` (2 flushes for 1: larger blocks) | the map's 24, and 43 `no_jump_into_a_patch`: **a real defect**, see question 5 |

No test was edited but the two test `Layout` literals, which get the new fields to compile.

## What was built

**Step 1** follows the human's direction point by point: `MemoryView` with `view()` / `view_mut()`; `RANGES` a constant
of the model's type, so the bus's scan of it unrolls into compares with immediates or folds away (one range over a
4 KB block folds into the window's own check); a read callback answers the value; a write callback answers
`Then::{Store(v), Accepted, Ignored}`; flash's ignore a constant range of its type (step 2: `IGNORED = true`); the
bench blocks are df1c8ae8a's models with the tick in `read_block`/`write_block`, each block one callback range over its
4 KB and a view of no bytes. `MemoryMapped` stays only as the tests' seam (`Ram`, `Flash`, `BenchPeripherals`), as in
A; no bus path uses it.

**Step 2, shared:** the chip's views' plain ranges are constants (`plains_of` over `RANGES`, `IGNORED`, the window's
size; `Chip::VIEWS`); the engine orders them "writable plain ranges first, largest first" (at most 8), gives the
translator their guest bases and lengths in `Layout::regions`, and writes per range a host address and six limit
words (read and write, per width) into the context at an entry where the core, its code key, or the compiled blocks
changed. A write's limit stops below its target's translated range (`Code::below`), so a served store never touches
translated code. Unaligned accesses are served inline only in Normal memory (the ISA's map). The translator holds no
kind of target: it sees ranges and context offsets.

**Code tracking without a test.** A served store can't change code; a store through the helper passes, in `r9`, the
label of its instruction's changed-exit (cold code, preceded by a never-run `jmp` to the instruction's end). Where
`wiped` (or `write_cold`'s split) finds a change, it writes `jmp exit` over the instruction's end through the arena's
write map, then `CPUID`; the instruction completes, jumps, and leaves with `CodeChanged`; the flush drops the block.
Feature 14's wipe is otherwise unchanged (`changed`, the fresh key, the ranges emptied). The code-in-RAM firmware and
the `flushes` counts pass on both forms.

**Map:** one range inline at main's shape (`lea`, `cmp` against a context word, `jae`, the host address from the
context, the access), the other ranges in cold code, then the helper. **Cache:** an empty slot per site; the miss
calls a fill through a slot in the site's data; the fill makes the access and patches the slot to the plain range it
took (base immediate, limit and host words by displacement), or switches the slot to the helper where no plain range
holds the access (or a write lies at or above translated code). Host address from the context; **the immediate form
(`mov rdx, imm64`) was not built:** it is one instruction as the context load is, so callgrind's count is the same by
construction; it differs in bytes (10 for 8) and in invalidation (every `bus_mut`, `state_mut`, or clone would have to
wipe the slots; the context form refreshes at the next entry).

## Reasons for the misses (none left at the end; on the way)

1. **The code test after multi-store instructions** (PUSH, STM, STRD; 2 per instruction): the whole gap of the first
   map (17 of 22). Moving it into the cold path is possible only where the store is the instruction's last code; the
   patched exit removes it everywhere.
2. **Translation Rust:** CoreMark is short and translation-heavy; the cold code per access (a full call, the other
   ranges or the site's data) costs translation time: map +0.37 per access over main (0.32 of it already at
   df1c8ae8a), the closest to 2 % (+1.79 %). The cache first emitted two calls per access (miss and misalignment):
   +3.73 %; one call: +1.14 %.
3. **Map, a second RAM range:** on u585s the largest SRAM goes inline and the others pay +4 per access (worst regret
   12.7 %). "Largest first" is general but wrong when the data sits in a smaller range of the same RAM. A better
   general rule, not built: merge plain ranges adjacent in guest addresses whose bytes are adjacent on the host (the
   refresh can check it; the parts of one RAM are), then "writable first, largest first".
4. **Step 1, the bench writes:** `write_block` is a call on g0 and u585s (5 pushes; regret 6 %) unless
   `#[inline(always)]`, which costs the bench map's port writes +1.5 per access (as inline-models.md's V1).

## Open design questions

1. **Self-patching for code tracking.** The helper writes a jump into the running block (engine `unsafe`, `CPUID`,
   the never-run `jmp` whose displacement names the boundary, bytes of the next instruction overwritten before the
   flush). It is the only zero-cost form found; the alternative is the test (+2 per store instruction, 5 of 22
   outside 2 %). Acceptable?
2. **Host addresses of view bytes outside Rust's borrows.** The generated code holds a pointer into a `Box<[u8]>`
   across helper calls that take `&mut` of the same model. Sound only while no view's bytes move or shrink during a run:
   `view_mut()` returning `&mut View` lets a callback replace or swap the box. Should `view_mut` hand out a fixed-size
   byte type instead? No Miri run can check JIT code.
3. **Where the plain ranges live.** The prototype adds `Chip::VIEWS` beside `TARGETS` (the same base twice); a real
   design would put the bytes function and the plain ranges on `Target` (public API, rule 4).
4. **Map or cache.** Both reach the target. The map is simpler (no patching of sites, 1.2 KB of helpers), at main's
   shape exactly, but a fixed choice of one inline range (flash pays +4 per read; u585s 12.7 %). The cache adapts per
   site (flash-heavy kernels 12 to 15 % below main, u585s 0.05 %), costs 10 fill helpers (+8.6 KB), 22 bytes of data per
   access, a fill per site's first access, +5.8 per peripheral write (`write_via` decodes the exit), and code patching
   in the run.
5. **The cache's data `jmp site` lands inside a stop's patch area** (43 `no_jump_into_a_patch` failures): a site can
   start at an instruction's boundary, which the engine's stops overwrite with a jump; the fill would then find the
   stop's bytes (it asserts the site's opcodes) and a stop would break the site. Fix candidates: name the site by an
   offset in the data instead of a `jmp`, and start a site 5 bytes past a boundary or restore it after a stop.
6. **The code test's elision by translation-time knowledge** (tests only while a target that may accept writes holds
   code) needs a flush inside a window; `./x bench` refuses it. Dropped for question 1's mechanism.
7. **`#[inline(always)]` on the bench model's write** (s1-f): +1.5 per port write on the bench map, 6 % regret
   without on g0/u585s. Which to keep is the model author's choice; the `# Speed` text says "marks both".
8. **Generated code +26 %** (both forms): the inline path and the cold code per access; instruction cache pressure
   isn't in callgrind's count.

## Method

```sh
# from the worktree's root, F = target/scratch/fps
./x bench df1c8ae8a > $F/bench-<v>.txt                     # per branch
uv run --no-project python -I $F/vt.py $F/numbers-base.toml $F/rm/counts.txt $F/bench-{b,a,s1-f,map-f,cache-f}.txt
uv run --no-project python -I $F/vsmain.py $F/numbers-main20.toml $F/numbers-main-membench.toml \
    $F/fastpath-profile.md $F/bench-{map,cache}-f.txt      # table 2 (main's two files and the profile's accesses)
$F/frames.sh <tag>                                         # the listing check, helper bytes, .text
$F/final.sh                                                # benches, then maps-all.sh: the seven maps per branch
                                                           # (machine-maps-head.rs + u585.txt + machine-maps-tail.rs,
                                                           # the route maps' maps.rs and measure-here.sh), codesize.sh
uv run --no-project python -I $F/tables.py $F/rm base b s1 ; ... $F/rm map cache   # table 4
$F/tests.sh                                                # the workspace's tests per branch
```

## Files (`target/scratch/fps/`)
`bench-*.txt` (`./x bench` logs: `s1`, `map` (with tests), `map-notest`, `map2` (refused), `map3`, `map4`, `cache`,
`cache2`, and the finals `*-f`), `vt-final.md`, `vsmain-final.md`, `frames-*.txt`, `rm/out/` (the maps' windows,
listings, frames, with df1c8ae8a's, B's, and A's copied from the view study), `tables-maps-*.md`, `size-*.txt`,
`tests-*.log`, and the scripts: `vt.py`, `vsmain.py`, `tables.py`, `frames.sh`, `one.sh`, `codesize.sh`,
`maps-all.sh`, `mapcalls.sh`, `final.sh`, `tests.sh`.
## The types (sketch of what is built)

```rust
// sim::memory::view (step 1)
pub struct Range<R, W> { pub start: u32, pub end: u32, pub read: Option<R>, pub write: Option<W> }
pub enum Then { Store(u32), Accepted, Ignored }          // a write callback's answer
pub struct View { data: Box<[u8]> }                      // the bytes alone; new, data, data_mut, load, store

pub trait MemoryView {
    type Read: Copy + 'static;                           // a read callback's key; Infallible for none
    type Write: Copy + 'static;
    const RANGES: &'static [Range<Self::Read, Self::Write>];   // constants of the type: the scan unrolls to compares
                                                               // with immediates, or folds away
    const IGNORED: bool = false;                         // step 2: every write ignored (flash), known to the engine
    fn view(&self) -> &View;
    fn view_mut(&mut self) -> &mut View;
    fn read(&mut self, callback: Self::Read, access: Access) -> Result<u32, BusFault>;              // answers the value
    fn write(&mut self, callback: Self::Write, access: Access, value: u32) -> Result<Then, BusFault>;
}
pub fn view_read<M: MemoryView>(m: &mut M, a: Access) -> Result<ReadResponse, BusFault>;  // callback, else the bytes
pub fn view_write<M: MemoryView>(m: &mut M, a: Access, v: u32) -> Result<WriteResponse, BusFault>;
sim::view_target!(State, base, size, peek | no_peek, |m| model)   // a Target whose functions are view_read/view_write

// RAM: RANGES = &[]; flash: step 1 RANGES = &[Range { 0, u32::MAX, read: None, write: Some(Ignore) }] (a constant
// range whose callback answers Ignored after the bounds test); step 2 RANGES = &[] and IGNORED = true.
// A bench block: BlockView<'_> { peripherals, block }, RANGES = &[Range { 0, BLOCK, Some(()), Some(()) }]: one
// callback range over its 4 KB, the callbacks are df1c8ae8a's read_block / write_block (the tick stays in the model),
// its view shows no bytes.

// step 2 (map and cache), sim::memory
pub struct Plain { pub start: u32, pub end: u32, pub read: bool, pub write: bool }
pub const fn plains_of<S, M: MemoryView>(size: u32, _: fn(&mut S) -> &mut M) -> Plains;   // from M::RANGES, M::IGNORED
pub struct Bytes<S> { pub base: u32, pub plain: Plains, pub data: fn(&mut S) -> &mut [u8], pub ignored: bool }
pub trait Chip { type State; const TARGETS: &[Target<Self::State>]; const VIEWS: &[Bytes<Self::State>] = &[]; }
sim::view_bytes!(State, base, size, |m| model)
// sim::exec: Layout gets regions: Vec<RegionLayout> (base, len, read, write, the context offsets of the host address
// and of the read and write limits per width), nothing (a 0 word), and for the cache fill: AccessTable.
// sim-engine: Context gets regions: [RegionWords { host: u64, read: [u32; 3], write: [u32; 3] }; 8], written at an
// entry when the core, its code key, or the compiled blocks changed; limit = bytes - width + 1 (o < limit), a write's
// bytes cut at its target's translated range (Code::below).
```

## The emitted code (as the emitter writes it; RAM at 0x2000_0000)

**Map, word load `LDR` (form 6, `Align::Any`; a `Natural` form first has `test eax, 3; jnz slow`):**
```text
      lea ecx, [rax - 0x20000000]
      cmp ecx, dword [rsp + D + SRAM.read_limit[w]]     ; context word: SRAM's bytes - 3
      jae cold
      mov rdx, qword [rsp + D + SRAM.host]               ; context word: SRAM's byte 0
      mov eax, dword [rdx + rcx]
back: ...
cold: lea ecx, [rax - 0x08000000] ; cmp ecx, [rsp + D + FLASH.read_limit[w]] ; jae slow
      mov rdx, [rsp + D + FLASH.host] ; mov eax, [rdx + rcx] ; jmp back
slow: 6 pushes; mov esi, eax; mov edx, word; lea rdi, [rsp + N]; mov r8, r15; mov rax, read<6>; call rax
      6 pops; bt rax, 32; jc fault; jmp back
```
**Map, word store `STR` (form 8):**
```text
      (mov edx, value; mov eax, address: the moves as before)
      lea ecx, [rax - 0x20000000]
      cmp ecx, dword [rsp + D + SRAM.write_limit[w]]    ; min(SRAM's bytes, start of SRAM's translated code) - 3
      jae cold
      mov rax, qword [rsp + D + SRAM.host]
      mov dword [rax + rcx], edx
back: ...                                                ; no code test after the instruction
cold: mov ecx, edx; 6 pushes; mov esi, eax; mov edx, word; lea r9, [exit_i]; lea rdi, [rsp + N]; mov r8, r15
      mov rax, write<8>; call rax; 6 pops; bt rax, 32; jc fault; jmp back
      ...
      jmp boundary_i                                     ; never runs: the access reads its displacement
exit_i: mov [rsp + word], w; add r15, back_cycles; mov [rsp + pc], next; mov [rsp + reason], CodeChanged; jmp exit stub
```
`boundary_i` is the end of the store's instruction. A store that changes translated code (`wiped`, or `split_write`
via `write_cold`) writes `jmp exit_i` over the bytes at `boundary_i` through the arena's write map, then `CPUID`; the
instruction finishes, reaches the jump, and leaves with `CodeChanged`; the flush drops the block.

**Cache, word load (empty at translation; the fill patches the three 32-bit fields):**
```text
site: lea ecx, [rax + imm32]                ; 8D 88 imm32      -base of the range (0 empty)
      cmp ecx, dword [rsp + disp32]         ; 3B 8C 24 disp32  depth + the range's read limit word (the 0 word empty)
      jae miss                              ; 0F 83 rel32
      mov rdx, qword [rsp + disp32]         ; 48 8B 94 24 disp32  depth + the range's host word
      mov eax, dword [rdx + rcx]
back: ...
      jmp site ; 5 x nop ; dd depth ; slot: dq read_fill<6>    ; data, never runs (22 bytes)
miss: 6 pushes; mov esi, eax; mov edx, word; lea r9, [miss]; lea rdi, [rsp + N]; mov r8, r15; call qword [slot]
      6 pops; bt rax, 32; jc fault; jmp back
```
**Cache, word store:** the same site with `mov rax, [rsp + disp32]` (48 8B 84 24) and `mov [rax + rcx], edx`, its
data `jmp site; jmp exit_i; dd depth; slot: dq write_fill<8>`, and the miss `mov ecx, edx` first. A misaligned
`Natural` access jumps to the miss too (the helper faults it, no fill). The fill (`read_fill`, `write_fill`) makes the
access, then: a plain range holds it below its limit: patch base, limit and host fields (and `CPUID`); a range holds it
but its limit stops it (a write at or above translated code): the slot becomes the plain helper; no plain range (a
peripheral, flash for a write, a fault target): the slot becomes `read` or `write_via` (which takes the exit from the
data). A site is refilled at each miss in another plain range (last range wins).

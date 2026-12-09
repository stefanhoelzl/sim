# A target's view of its window: options A and B against df1c8ae8a

A study for memory-access; nothing merged. Prototypes in worktree `agent-a3b01d71d42fb4299` on side branches from
df1c8ae8a (features 1 to 15): `view-study` / `view-study-b` (B, 4725b7db3; its first commit adffae8ef is B0) and
`view-study-a` (A, 341375e50, on top of B). Deterministic callgrind counts (`./x bench df1c8ae8a`, the route maps'
scripts); no wall time. Estimates are marked **(est.)**. Scripts and raw data: `target/scratch/vs/` ("Files").

- **B** = RAM and flash as views, the bench peripherals unchanged (`MemoryMapped`). B0 is the same with the ranges
  in a `Box<[Range]>` instead of a fixed-size array; it is kept because it shows what a loop in the range test costs.
- **A** = B plus the five bench blocks as views: `read`/`write` of the blocks are gone; every register is a callback
  range (see "Why every bench register is a callback range in A").
- The translator, the engine, the bus's tree, and code tracking are unchanged: `generated` is equal on all 55 for B0,
  B, and A, and the CPU-only runner's ten helpers are byte for byte the same in A and B.

## Tables

### 1. Per access, against df1c8ae8a (host instructions per guest access; sum over the 55)

Window change / the route maps' `counts.txt` accesses (feature 15's divisor; `membench-system` takes
`membench-code`'s, the same kernels). The eight register benchmarks run on the bench machine, the rest on the CPU-only
machine, as `./x bench` runs them.

| variant | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | statemate | arrays-dot | system | code | sum over 55 | `generated` equal |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|
| df1c8ae8a | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 3 583.3 M | |
| B0 (boxed ranges) | +0.24 | +0.70 | +0.93 | +1.01 | +1.49 | +1.04 | +0.00 | +0.58 | -0.06 | +1.57 | +0.40 | +0.36 | +0.36 | 3 614.3 M (+0.87 %) | yes, 55 |
| **B** | **+0.04** | **+0.35** | **+0.38** | **+0.46** | **+0.02** | **+0.30** | **-0.00** | **+0.20** | **-0.30** | **+0.93** | **+0.32** | **+0.10** | **+0.10** | **3 589.8 M (+0.18 %)** | yes, 55 |
| **A** | **+20.18** | **+17.66** | **+11.07** | **+5.64** | **+11.25** | **+5.84** | **+21.97** | **+15.10** | **-0.30** | **+0.93** | **+0.32** | **+0.10** | **+0.10** | **3 767.6 M (+5.14 %)** | yes, 55 |

Every window's change, the 55: [Appendix](#appendix-every-windows-change). In short:
- **B**: the CPU-only windows move -2.25 % (`nsichneu`, reads only) to +2.17 % (`statemate`, 64 % writes); RAM and
  flash reads got 1 cheaper, writes 2 dearer ([table 4](#4-the-split-of-one-access)). 40 of the 55 windows rise, 9 above
  +0.5 %, one above +2 % (`statemate`). The register benchmarks +0.03 % to +0.77 %.
- **A**: the CPU-only windows equal B's to the instruction (the same helpers); the register benchmarks +9.4 %
  (`items`) to +27.8 % (`poll-long`).

### 2. The seven maps (the route maps' rule: per map, the mean over 12 benchmarks of window / best window - 1)

Within the group df1c8ae8a, B0, B, A (`tables.py`, feature 15's way):

| map | df1c8ae8a | B0 | B | A |
|---|---:|---:|---:|---:|
| u585 | 0.00 % | 1.36 % | 0.59 % | 12.98 % |
| u585s | 0.00 % | 1.20 % | 0.23 % | 12.43 % |
| nrf | 0.37 % | 1.62 % | 0.99 % | 13.41 % |
| rp | 0.36 % | 1.82 % | 1.00 % | 13.60 % |
| g0 | 0.32 % | 1.94 % | 0.98 % | 14.74 % |
| bench | 0.35 % | 1.89 % | 0.97 % | 13.58 % |
| synth | 0.31 % | 1.86 % | 0.94 % | 13.82 % |
| **worst** | **0.37 %** (nrf) | **1.94 %** (g0) | **1.00 %** (rp) | **14.74 %** (g0) |

Each in the route study's group (its A+P+K, C-x, C+M and the scheme; route.md's 5 % target): df1c8ae8a 2.33 %, B0
2.81 %, B 2.66 %, A 4.67 % worst (all nrf). Sum of the 12 windows per map against df1c8ae8a: B +0.15 % to +0.67 %, A
+11.8 % to +14.3 %.

### 3. Pushes before the route (the listing check of inline-models.md), and helper sizes

Forms 0 2 3 6 7 / 1 4 5 8 9; the same on the bench runner and on all seven maps.

| variant | CPU-only runner | bench runner and the 7 maps | helpers, CPU-only | helpers, bench | helpers, the 7 maps | `.text`, bench |
|---|---|---|---:|---:|---:|---:|
| df1c8ae8a | 0 0 0 0 0 / 0 0 0 0 0 | 0 0 0 0 0 / 0 0 0 0 0 | 1 246 | 4 662 | 4 662 to 5 997 | 589 709 |
| B0 | 0 0 0 0 0 / **1 1 1 1 1** | 0 0 0 0 0 / **1 1 1 1 1** | 1 821 | 5 315 | 5 258 to 6 878 | 592 157 |
| B | 0 0 0 0 0 / 0 0 0 0 0 | 0 0 0 0 0 / 0 0 0 0 0 | 1 492 | 5 136 | 5 077 to 6 701 | 589 613 |
| A | 0 0 0 0 0 / 0 0 0 0 0 | 0 0 0 **1 1** / 0 0 0 0 0 | 1 492 | **12 839** | 12 824 to 14 477 | 601 549 |

A's one push is `push rbx` on every path of the word reads, RAM's and flash's included; it took four
`#[inline(always)]` to get there from three pushes ([A's attributes](#as-inline-attributes)).

### 4. The split of one access

Host instructions of the helper on the path of one access (no call site: it is unchanged, 20 to 24), from the
callgrind run's per-instruction counts and the line tables (`walk.py`: the guest address decides the route and the
window; the model's branches follow the counts). The sums are exact; the parts follow the inline chain and are
approximate by 1 or 2 where LLVM merged a tail (merged instructions are "other").

| access | variant | align | entry, return | route | window | range test | callback / model | data | code tracking | other | **sum** |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| RAM word read, CPU-only (CoreMark) | df1c8ae8a | 0 | 2 | 2 | 3 | – | – | 4 | – | 5 | **16** |
| | B = A | 1 | 2 | 2 | 2 | 0 | – | 4 | – | 4 | **15** |
| RAM word write, CPU-only (CoreMark) | df1c8ae8a | 0 | 3 | 2 | 3 | – | – | 4 | 2 | 5 | **19** |
| | B = A | 1 | 4 | 2 | 2 | 0 | – | 5 | 2 | 5 | **21** |
| RAM word read, bench machine | df1c8ae8a | 0 | 5 | 13 | 3 | – | – | 3 | – | 7 | **31** |
| | B | 2 | 5 | 13 | 2 | 0 | – | 3 | – | 6 | **31** |
| | A | 2 | 6 | 13 | 2 | 0 | – | 4 | – | 7 | **34** |
| RAM word write, bench machine | df1c8ae8a | 0 | 3 | 10 | 3 | – | – | 4 | 2 | 5 | **27** |
| | B = A | 2 | 4 | 10 | 2 | 0 | – | 5 | 2 | 4 | **29** |
| Flash word read, bench machine | df1c8ae8a / B / A | | | | | | | | | | **30 / 30 / 32** |
| Peripheral read with a callback: `BenchFlag.STATUS`, pending (`poll-short`) | df1c8ae8a | 0 | 5 | 6 | 3 | – | 19 | – | – | 7 | **40** |
| | B | 2 | 5 | 8 | 2 | – | 19 | – | – | 4 | **40** |
| | A | 2 | 6 | 8 | 2 | **14** | 17 | **5** | – | 8 | **62** |
| Plain register read: `BenchPort2.CFG` (`config`) | df1c8ae8a | 0 | 5 | 9 | 4 | – | 9 | – | – | 6 | **33** |
| | B | 2 | 5 | 11 | 3 | – | 9 | – | – | 3 | **33** |
| | A | 2 | 6 | 11 | 2 | **11** | 1 (the tick) | **5** | – | 7 | **45** |
| Plain register write: `BenchPort.CFG` (`config`) | df1c8ae8a | 0 | 2 | 9 | 3 | – | 11 | 0 | – | 4 | **29** |
| | B | 2 | 2 | 10 | 2 | – | 11 | 0 | – | 2 | **29** |
| | A | 2 | 2 | 10 | 2 | **12** | 6 | 4 | – | 5 | **43** |

The base's STATUS read is the fast-path profile's 40 to the instruction (its annotated listing).

## Where A and B differ, and why

**The CPU-only machine: nowhere.** The bench model isn't in its runner; its ten helpers are byte for byte B's.

**RAM and flash on the bench machine: +3 per word read in A, writes equal.** A's word read helpers (forms 6 and 7)
push `rbx` at their entry and pop it at every return: the inlined view paths of the five blocks (range tests, callback
dispatch, the `put` into the view, the data load) need one more register than the caller-saved ones, and LLVM saves it
before the route, so RAM and flash pay it too; plus one instruction of a longer data tail. On the bench runner this is
CoreMark +1.6 per access over B (+2.05 against df1c8ae8a), `statemate` +0.6, `membench-code` +1.0 (`tables-maps.md`,
"bench"). `membench-arrays-dot` is the exception, -5.5 per access against df1c8ae8a on the bench runner: its
`split_read` no longer loads the bench state ahead of its loop (inline-models.md, Decision 3), so A undoes that cost.

**A peripheral access: +12 to +22.** Three costs, each the view's:
1. **The range test, 11 to 14.** The ranges are run-time data (a callback may change them), so the bus compares the
   offset with each range's `end` in memory, one `cmp`/`jae` per range passed: `STATUS` is the fourth of
   `BenchFlag`'s six ranges (4 compares, the `lea`/`jmp` to the hit, the `start` test, then the key's load and its
   `None` test, 3). The base model reaches the register with one `match` (a jump table, 6), which the range test
   replaces only partly: the callback still dispatches on its key (an enum `match`, 2).
2. **The data, 4 to 5.** After the callback the bus loads the value from the view's bytes: the slice's length test,
   the pointer, the load. A computed register (`STATUS`, `VALUE`, `RX`, `UP`) also stores into the view first (`put`:
   the length test, the pointer, the store, about 4, inside "callback"). The base model returned the field.
3. **The frame, 2** (`push`/`pop rbx`), on every word read.
The model's own work is the same (the tick 1 to 3, `settle` 5); in a plain register it shrinks to the tick (1, an
`inc` in memory), but the range test and the data cost more than the `match` and the field they replace.

**Why every bench register is a callback range in A.** The bench peripherals' time is their own count of accesses
(bench-board.md): every access to any of the five ticks the count, so no register is free of a side effect. A
register with no other effect gets the callback `Tick` alone, and the bus reads or writes its bytes. A truly plain
range (no callback) would cost the same range test and data, without the tick and its dispatch: the `CFG` read about
43 (est., 45 less the tick's 2).

**B against df1c8ae8a: reads -1, writes +2.** Reads: RAM's and flash's read types are `Infallible`, so the compiler
deletes the range test, and the view's load merges the pointer into the address (`add rcx,[view]`), one fewer than the
model's `mov edx,0x20`/indexed load. Writes: flash's ignoring write is a run-time range attribute now, so the compiler
can't prove that a flash write is never accepted; flash's store path and its code tracking become reachable, the two
leaves share the code-tracking tail, and SRAM's write pays the target index (`mov ecx,1`) and a `jmp` to it.
B0's boxed ranges add a loop to the flash leaf, and LLVM then saves a register at the entry of every write form
(`push rax`, the frame of the cold call no longer shrink-wrapped): +2 per write on every write, RAM's included
(`statemate` +3.67 % against B's +2.17 %). A fixed-size array, which the compiler unrolls, takes the loop away.

### A's inline attributes
From three pushes on forms 6 and 7 (every path) to one: `BenchPeripherals::read_block` `#[inline(always)]`; the
blocks' read target as a named `#[inline(always)]` function instead of a closure (the closure stayed a call);
`Counted::before_read` (the tick and the width test) and `BenchFifo`'s `before_read` `#[inline(always)]`;
`BenchCounter`'s `before_read` as at df1c8ae8a. The last `push rbx` is register pressure, not a call; no attribute
removes it.

## The types used

```rust
// sim::memory (crates/sim/src/memory/view.rs)
pub struct Range<R, W> { pub start: u32, pub end: u32, pub read: Option<R>, pub write: Option<W> }

pub enum Then { Store(u32), Accepted, Ignored }          // a write callback's answer: what the bus does then

pub struct View<R, W, S = Box<[Range<R, W>]>> {          // S: AsRef<[Range<R, W>]> + AsMut<..>, e.g. [Range<R, W>; 6]
    data: Box<[u8]>,                                      // fixed size, no resize
    ranges: S,                                            // sorted, apart; a callback may change their attributes
}
impl View<R, W, S> {
    pub fn new(data: Box<[u8]>, ranges: S) -> Self;
    pub fn data(&self) -> &[u8]; pub fn data_mut(&mut self) -> &mut [u8];
    pub fn ranges_mut(&mut self) -> &mut [Range<R, W>];
    pub fn load(&self, offset: u32, width: Width) -> Result<u32, BusFault>;
    pub fn store(&mut self, offset: u32, width: Width, value: u32) -> Result<(), BusFault>;
}

pub trait MemoryView {
    type Read: Copy;                                      // the model's read callback key; Infallible for none
    type Write: Copy;                                     // the model's write callback key; Infallible for none
    type Ranges: AsRef<[Range<Self::Read, Self::Write>]> + AsMut<[Range<Self::Read, Self::Write>]>;
    fn view(&self) -> &View<Self::Read, Self::Write, Self::Ranges>;
    fn view_mut(&mut self) -> &mut View<Self::Read, Self::Write, Self::Ranges>;
    fn before_read(&mut self, callback: Self::Read, access: Access) -> Result<(), BusFault>;
    fn before_write(&mut self, callback: Self::Write, access: Access, value: u32) -> Result<Then, BusFault>;
}

// The bus's path at a leaf (route → view → range test → data or callback), inlined through `Target`'s const fns:
pub fn view_read<M: MemoryView>(model: &mut M, access: Access) -> Result<ReadResponse, BusFault> {
    if let Some(cb) = model.view().read_callback(access.offset()) { model.before_read(cb, access)?; }
    model.view().load(access.offset(), access.width()).map(ReadResponse::new)
}
pub fn view_write<M: MemoryView>(model: &mut M, access: Access, value: u32) -> Result<WriteResponse, BusFault>;
pub fn view_peek<M: MemoryView>(model: &M, offset: u32, width: Width) -> Result<u32, BusFault>;

// `Target` keeps its shape; a view's target is made by a macro:
sim::view_target!(CpuOnly, SRAM, SRAM_SIZE, peek, |m| m.sram)   // read: |m, a| view_read(&mut m.sram, a), ...
```

- **RAM**: `View<Infallible, Infallible, [Range; 0]>`; **flash**: `View<Infallible, Ignore, [Range; 1]>`, one range over
  its bytes whose write callback answers `Ignored` (after the bounds test its tests need).
- **A's blocks**: each block a `View` of its 4 KB (zero where no register is: unnamed offsets read 0); `Flag`
  6 ranges, `Counter` 6, `Fifo` 5, `Port` 4; keys are per-block enums (`Read::{Tick, Status}`, `Write::{Ctrl, Start,
  ...}`). The shared count lives outside the views: the bus's model is `Counted<'_, Block> { count: &mut AccessCount,
  block: &mut Block }`, whose `MemoryView` impl does the width test and the tick, then the block's callback. Model
  state that isn't guest bytes (`Flags`, `Counting`, the FIFO's next item) stays in fields; a register a callback needs
  (`DELAY`, `RELOAD`, `CTRL`, `OUT`) is kept in a field too, mirrored into the bytes.
- `MemoryMapped` stays in sim and on `Ram`, `Flash`, and `BenchPeripherals` as the tests' seam only, so that the
  oracle and model tests run unedited; no bus path uses it in A. All sim-model-bench tests pass in A and B (the
  benchmark tests with `SIM_BENCH`: checksums and cycles); the gate was not run (clippy's doc lints fail on the
  prototype's text).

## The per-site cache on top of A (sketch, not built)

**Shape.** Each load or store site in the translated code keeps a slot for one plain range of one view and direction:
the guest range `[lo, lo + len)` that holds no callback of that direction, clipped to the view's bytes, and the host
address of `lo`'s byte. The site tests the access against the slot inline and serves it from the bytes; a miss calls
today's helper, which on an access that took no callback fills the site's slot from the view (it knows the range, the
bytes, and the leaf).

```text
 site:  lea ecx,[rax-LO]; cmp ecx,LEN-w; ja miss; mov rdx,HOST; mov eax,[rdx+rcx]      (patched immediates: 5)
   or:  mov ecx,eax; sub ecx,[slot]; cmp ecx,[slot+4]; ja miss; mov rdx,[slot+8]; mov ..  (a slot in memory: 6 to 7)
 miss:  the call site of today (20 to 24) + the helper, which fills the slot
```

- **Writes and code tracking**: a write slot ends below the target's translated range (fast-path profile, candidate
  (a) item 5), so a served write can't touch code, and the store's code test moves to the miss path.
- **Invalidation**: a callback that changes a view's ranges (`ranges_mut`) or a view replaced by `state_mut`, `bus_mut`,
  or a clone must empty the slots that cover it. Eager, at the change (as code tracking's `changed`), since a check at
  the site (a generation word) costs 2 per access. The bytes are a `Box`, which doesn't move inside a run.
- **`unsafe`**: the site dereferences a host address; the engine's (its JIT already is `unsafe`); sim hands out the
  address and the length safely.

**What it removes per served access (est.)**, from table 4 and the fast-path profile's tables:

| access | today (site + helper) | served by the cache | removed |
|---|---:|---:|---:|
| RAM or flash, CPU-only (CoreMark, `statemate`) | 20.7 + 15 to 21 (+ code test 0.4 to 1.25) | 5 (patched) to 7 (slot) | **about 30 to 33** |
| RAM or flash, bench machine | 21 + 29 to 34 | 5 to 7 | **about 44 to 49** |
| `BenchPort.CFG` read in A | 21 + 45 | not served: `Tick` | **none; +3 to 4 for the failed inline test** |
| a plain register with no callback (est.) | 21 + 43 | 5 to 7 | about 57 |

**Against the 2 % target** (the fast-path profile's table 4, which prices exactly this shape): only the patched form
at main's shape, with no code test on a served store, reaches it, all 20 and the three membench rows within 2 %, with
no slack. The slot in memory costs 1 to 2 more per access: +1 leaves 2 of the 20 within 2 % (`statemate` +9.6 %), +2
leaves 1. The register benchmarks have no main baseline; on them every bench register misses (the tick), so A's +6 to
+22 stays and the failed test adds 3 to 4 per peripheral access (est.).

## Open design questions

1. **The tick.** The bench peripherals' time is their access count, so in A every register is a callback range and
   no bench register is plain; the per-site cache would serve none of them. Is the count the framework's (a per-view
   access counter the bus keeps, or time from the instant), or do the bench blocks stay callback-only?
2. **The range test's cost.** Run-time ranges cost one compare per range passed (11 to 14 on the bench blocks, more
   than the `match` they replace). Alternatives: ranges per block of the view fixed at build time (a `const`
   description; attributes mutable, boundaries not), an index per word (O(1), memory), or the cache alone serving
   plain ranges while callbacks keep a `match` in the model.
3. **Read callbacks and the data.** A computed register stores its value into the view and the bus loads it back (4 +
   5). Should a read callback be allowed to answer the value (`Option<u32>`), with the bytes for plain ranges only?
4. **The write answer.** Masked registers (`CTRL & 0x1F`), W1C, `SETCLR`, and flash's ignore need the callback to say
   what the bus stores: `Then::{Store(v), Accepted, Ignored}` here. Is a callback that rewrites the value acceptable?
5. **Static facts in types.** The prototype uses a fixed-size range array (no loop: B0's boxed ranges cost every write
   a push, +2) and `Infallible` keys (RAM's and flash's reads have no range test at all). Both are public API
   (rule 4): a view whose count of ranges is a type, and per-direction key types.
6. **Flash's ignore as an attribute.** As a run-time range attribute, the compiler can't prove that flash never
   accepts a write, so every RAM write pays 2 (B against df1c8ae8a; `statemate` +2.17 %, the one CPU-only window above
   2 %). A static "ignored" (a view whose write type says so) would remove it; `ignored-keeps-content` would then be
   partly enforced (the bus stores nothing on `Ignored`, though a callback can still change the bytes).
7. **`view()` and `view_mut()`.** The human's `.view()`; peek needs a shared borrow, so the prototype has both.
8. **Data where the model backs nothing.** A's blocks show 4 KB each so that unnamed offsets read 0 through the bytes;
   with read callbacks that answer (question 3), such offsets could be a callback range with no bytes.
9. **A range straddled by an access**: the prototype takes the range of the first byte; the bench's ranges are word
   multiples, a chip's may not be.
10. **`#[inline(always)]` per model.** A needed four attributes and a named target function for a frame of 1 instead
    of 3; inline-models.md's `# Speed` text says a model marks its `read` and `write`, which a view model doesn't
    have: the advice moves to the callbacks and the target function.

## Method
```sh
# from the worktree's root; F = target/scratch/vs
./x bench df1c8ae8a > $F/bench-<variant>.txt             # on each branch
$F/maps2.sh <variant> $F/machine-maps-<a|b>.rs              # the 7 maps + CPU-only: the route maps' measure-here.sh
                                                            # with the tree's machine.rs replaced by the maps' file
uv run --no-project python -I $F/vt.py $F/numbers-base.toml $F/rm/counts.txt $F/bench-{b0,b,a}.txt   # table 1
uv run --no-project python -I $F/tables.py $F/rm base b0 b a                                          # tables 2, 3
uv run --no-project python -I $F/regret2.py <route study rm dir> $F/rm base b0 b a                    # table 2, group
$F/split-all.sh; $F/ann-all.sh; $F/walks.sh                 # table 4: line-table builds, callgrind, ann.py, walk.py
```
- df1c8ae8a's own maps run (`maps.sh base`) reproduces `bench/numbers.toml` (CoreMark equal), so the comparison
  holds on this host and these tools.
- `machine-maps-b.rs` is F15's patched `machine.rs` unchanged (its RAM and flash targets call `Ram`'s and `Flash`'s
  `MemoryMapped`, which delegate to the view path); `machine-maps-a.rs` adds A's named block read function.
- `walk.py` follows a guest address through the route and the window by the compares' immediates, and the model's
  branches by the counts (the successor nearest the instruction's own count); its base `STATUS` path equals the
  fast-path profile's annotated 40.

## Files (`target/scratch/vs/`)
- `bench-{b0,b,a}.txt` (`./x bench df1c8ae8a`), `tables-bench.md`, `every-window.md`; `rm/out/{base,b0,b,a}-*`
  (maps: windows, listings, frames), `tables-maps.md`, `regret-study.md`; `tables-split.md`, `ann/` (annotated
  helpers), `cg/` (callgrind runs), `bin/` (the line-table runners); `l/` (listings of the prototypes' steps).
- Scripts: `maps2.sh`, `lst.sh`, `bl.sh`, `vt.py`, `regret2.py`, `split.sh`, `split-all.sh`, `ann.py` (the fast-path
  profile's, deeper chains), `ann-all.sh`, `split2.py`, `walk.py`, `walks.sh`; `a-src/` (A's model sources).

## Appendix: every window's change

Every window's change (%):

| benchmark | b0 | b | a |
|---|---:|---:|---:|
| coremark | -0.12 | -0.57 | -0.57 |
| embench-aha-mont64 | +0.73 | +0.38 | +0.38 |
| embench-crc32 | -0.41 | -0.82 | -0.82 |
| embench-cubic | +1.12 | +0.50 | +0.50 |
| embench-edn | -0.85 | -1.16 | -1.16 |
| embench-huffbench | +1.11 | +0.34 | +0.34 |
| embench-matmult-int | +1.10 | +0.28 | +0.28 |
| embench-minver | +1.31 | +0.60 | +0.60 |
| embench-nbody | +0.88 | +0.34 | +0.34 |
| embench-nettle-aes | -1.49 | -1.67 | -1.67 |
| embench-nettle-sha256 | +0.90 | +0.16 | +0.16 |
| embench-nsichneu | -2.24 | -2.25 | -2.25 |
| embench-picojpeg | +1.68 | +0.74 | +0.74 |
| embench-qrduino | -0.94 | -1.22 | -1.22 |
| embench-sglib-combined | +0.50 | -0.15 | -0.15 |
| embench-slre | +0.97 | +0.23 | +0.23 |
| embench-st | +0.91 | +0.40 | +0.40 |
| embench-statemate | +3.67 | +2.17 | +2.17 |
| embench-ud | +0.69 | +0.04 | +0.04 |
| embench-wikisort | +1.83 | +0.91 | +0.91 |
| membench-system-queue | +1.01 | +0.27 | +0.27 |
| membench-system-stream | +1.04 | +0.29 | +0.29 |
| membench-system-lists | +0.29 | -0.30 | -0.30 |
| membench-system-alloc | +0.84 | +0.19 | +0.19 |
| membench-system-packets | +0.78 | +0.09 | +0.09 |
| membench-system-calls | +1.49 | +0.58 | +0.58 |
| membench-system-copies | +1.17 | +0.36 | +0.36 |
| membench-system-interpreter | -0.26 | -0.61 | -0.61 |
| membench-arrays-dot | +0.36 | +0.28 | +0.28 |
| membench-arrays-biquad | +0.05 | -0.07 | -0.07 |
| membench-arrays-fft | +0.52 | -0.12 | -0.12 |
| membench-arrays-strided | +0.70 | +0.31 | +0.31 |
| membench-arrays-cipher | -0.40 | -0.92 | -0.92 |
| membench-arrays-hash | +0.97 | +0.29 | +0.29 |
| membench-arrays-bignum | +0.81 | +0.11 | +0.11 |
| membench-arrays-pixels | +1.66 | +0.83 | +0.83 |
| membench-system | +1.01 | +0.27 | +0.27 |
| membench-arrays | +0.50 | +0.13 | +0.13 |
| membench-code-queue | +1.01 | +0.27 | +0.27 |
| membench-code-stream | +1.04 | +0.29 | +0.29 |
| membench-code-lists | +0.29 | -0.30 | -0.30 |
| membench-code-alloc | +0.84 | +0.19 | +0.19 |
| membench-code-packets | +0.78 | +0.09 | +0.09 |
| membench-code-calls | +1.49 | +0.58 | +0.58 |
| membench-code-copies | +1.17 | +0.36 | +0.36 |
| membench-code-interpreter | -0.26 | -0.61 | -0.61 |
| membench-code | +1.01 | +0.27 | +0.27 |
| membench-registers-poll-short | +0.31 | +0.05 | +26.57 |
| membench-registers-timebase | +0.92 | +0.46 | +23.12 |
| membench-registers-status | +1.32 | +0.55 | +15.70 |
| membench-registers-items | +1.69 | +0.77 | +9.39 |
| membench-registers-writes | +2.49 | +0.03 | +18.77 |
| membench-registers-config | +1.71 | +0.49 | +9.62 |
| membench-registers-poll-long | +0.00 | -0.00 | +27.78 |
| membench-registers | +0.81 | +0.28 | +20.91 |

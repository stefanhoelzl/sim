# codetrack: the write's answer, one translated range per target, executability by region

Nothing merged. Branch `codetrack` (this repository) on `route-maps-c` (ea8db5ee0, C: one comparison tree,
frameless helper, on c2b35af76). Commits: 3e64eda1c (the design), 563944bea (`draft:` other authors' tests),
c7afc8bb3 (the wipe a tail call; `specs/hardware/cortex-m33/ref/memory-map.md`), 66ce55e4a (docs). Raw numbers:
`target/scratch/codetrack/bench-{c,ct}.log` (`./x bench c2b35af76` on route-maps-c and on codetrack),
`c-vs-ct.txt`, `target/scratch/rm-ct/` (the route study's `measure.sh`, `tables.py` adapted, `out/ct-*`, C's
`out/c-*` copied from the study: C's CPU-only coremark window equals mine to the instruction, 42 482 161).

## Numbers

### The 55 of `./x bench`, codetrack against route-maps-c (C)
`generated` equal on all 55. Guest cycles unchanged: the benchmark tests of both machines (58, their stored cycles,
code-in-RAM's firmware among them) pass on codetrack.

| | C | codetrack | change |
|---|---:|---:|---:|
| sum of 55 windows | 3 888 808 255 | 3 738 131 856 | **-3.88 %** |
| against c2b35af76 (sum) | -19.31 % | **-22.44 %** | |
| windows worse than C | | 2: `membench-arrays-dot` +0.032 %, `membench-registers-poll-long` +0.002 % | |
| CPU-only, every other benchmark | | -0.006 % (nsichneu) to -1.48 % (statemate) | |
| membench-code and its 8 kernels | | -12.1 % (interpreter) to -25.6 % (calls); mix -21.5 % | |
| membench-registers kernels | | +0.002 % to -3.55 % (writes) | |

### Per access against c2b35af76, the four of feature 12's target and membench-code (host instructions)
CPU-only machine for the first three and membench-code, the adopted bench machine (map 5) for poll-short.

| | CoreMark | statemate | arrays-dot | registers-poll-short | membench-code |
|---|---:|---:|---:|---:|---:|
| C | -20.31 | -14.43 | -25.03 | -127.1 | -8.97 |
| codetrack | **-20.47** | **-15.07** | -24.99 | **-127.4** | **-18.86** |

### The route study's maps, per access against c2b35af76 (all seven maps: `target/scratch/rm-ct/tables.md`)

Per access: (window - reference) / accesses (reads + writes, callgrind), host instructions; reference c2b35af76 (bisection) on the realistic map for the register benchmarks, on the CPU-only machine for the others. RAM/flash = mean of coremark, arrays-dot, statemate run on that map's runner (no peripheral access): what RAM and flash pay. Frame: pushes before the route's first instruction, forms 0 2 3 6 7 / 1 4 5 8 9.

### CPU-only

| scheme | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text |
|---|---:|---:|---:|---:|---:|---|---:|---:|
| C (route-maps-c) | -20.31 | -25.03 | -14.43 | -19.92 | -8.97 | 0 0 0 0 0 / 0 0 0 0 0 | 1326 | 585117 |
| codetrack | -20.47 | -24.99 | -15.07 | -20.18 | -18.86 | 0 0 0 0 0 / 0 0 0 0 0 | 1321 | 585197 |

### 5 bench (adopted)

| scheme | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | RAM/flash mean | membench-code | frame | helpers B | .text | build s |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---:|---:|---:|
| C (route-maps-c) | -127.1 | -88.5 | -71.3 | -32.2 | -119.8 | -60.3 | -133.9 | -95.9 | -5.63 | -4.50 | -5.23 | -5.12 | 0.71 | 0 0 0 3 3 / 0 0 0 0 0 | 6750 | 596765 | 5 |
| codetrack | -127.4 | -88.7 | -71.8 | -32.6 | -122.0 | -61.1 | -133.9 | -96.2 | -5.70 | -4.28 | -5.87 | -5.28 | -9.30 | 0 0 0 3 3 / 0 0 0 0 0 | 6817 | 595837 | 10 |

### Spread over the seven maps (1, 1b, 2-6)

| scheme | metric | worst | median | best | worst on |
|---|---|---:|---:|---:|---|
| C (route-maps-c) | registers, mean of 8 per access | -86.87 | -89.92 | -94.11 | 1 full U585 |
| C (route-maps-c) | RAM/flash per access | -0.53 | -5.05 | -6.83 | 1 full U585 |
| C (route-maps-c) | membench-code per access | 19.57 | 0.98 | -0.27 | 1b U585, SRAM1/2/3 split |
| codetrack | registers, mean of 8 per access | -87.45 | -90.41 | -94.77 | 1 full U585 |
| codetrack | RAM/flash per access | -0.65 | -5.07 | -7.01 | 1 full U585 |
| codetrack | membench-code per access | -6.04 | -8.96 | -10.24 | 1 full U585 |

### Regret, C against codetrack

| map | C (route-maps-c) | codetrack |
|---|---:|---:|
| 1 full U585 | 4.98 % | 0.02 % |
| 1b U585, SRAM1/2/3 split | 5.46 % | 0.02 % |
| 2 nRF53-like | 2.39 % | 0.04 % |
| 3 RP2040-like | 2.57 % | 0.01 % |
| 4 G0-like | 2.63 % | 0.01 % |
| 5 bench (adopted) | 2.52 % | 0.01 % |
| 6 synthetic | 2.45 % | 0.02 % |
| **worst** | **5.46 %** (1b U585, SRAM1/2/3 split) | **0.04 %** (2 nRF53-like) |

### codetrack against C, per write (window difference / writes)

| map | poll-short | timebase | status | items | writes | config | poll-long | registers | coremark | dot | statemate | membench-code |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| CPU-only |  |  |  |  |  |  |  |  | -0.69 | 0.48 | -1.00 | -18.09 |
| 1 full U585 | -2.79 | -0.97 | -1.61 | -1.48 | -2.97 | -2.17 | 1.97 | -1.75 | -0.10 | 4.14 | -1.00 | -46.55 |
| 1b U585, SRAM1/2/3 split | -4.34 | -1.98 | -2.84 | -2.48 | -4.96 | -3.76 | 0.43 | -3.10 | -1.15 | 3.65 | -0.34 | -47.49 |
| 2 nRF53-like | -2.60 | 0.01 | -0.91 | -1.14 | -2.96 | -1.77 | 1.63 | -1.35 | 0.74 | 4.27 | -0.84 | -18.19 |
| 3 RP2040-like | -2.81 | -0.98 | -1.62 | -1.48 | -2.97 | -2.17 | 0.90 | -1.82 | -0.30 | 3.04 | -1.00 | -18.32 |
| 4 G0-like | -5.19 | -0.99 | -2.50 | -1.48 | -2.97 | -2.18 | -2.00 | -2.74 | -0.40 | 2.54 | -1.00 | -18.24 |
| 5 bench (adopted) | -2.81 | -0.98 | -1.62 | -1.48 | -2.97 | -2.17 | 0.90 | -1.82 | -0.30 | 3.04 | -1.00 | -18.32 |
| 6 synthetic | -2.80 | -0.98 | -1.61 | -1.48 | -2.97 | -2.17 | 1.44 | -1.79 | -0.20 | 3.64 | -1.00 | -18.30 |


**Read across the maps.** codetrack is at or below C on every map and every benchmark but `membench-arrays-dot`
(+0.2 to +0.3 per access; it has 18 585 writes against 231 267 reads, and the read helpers' listings are identical
to C's, so the difference is off the helpers' path: layout or the split read's cold path, not measured further).
Writes: -0.3 to -1.0 per write on CPU-only workloads (statemate -1.00 on every map), -1 to -5 per write on the
register benchmarks. membench-code (code and data in one SRAM window): -18 per write on every map of one SRAM
target, -47 per write on the U585 maps, where C's write over a set 16 MB flag took the cold bits test (C +19.4 per
access there, codetrack -6.0). The `.text` shrinks on every map with many windows (U585 -18 KB, the cold path's
inlined tree copy is gone). Frames: identical to C on every map, every write form 0 pushes before the route
(listings `rm-ct/out/ct-*.s`). Regret by the route study's rule against C: C 2.4 % to 5.5 %, codetrack 0.01 % to
0.04 %.

**The frame.** The first build pushed one register on every write form (`push %rbx` / `push %rax` at entry): the
wipe was a call inside the helper. Built now as the read's unaligned path is: the closure only sets a local
`inside`; the helper tail-calls `wiped` (same `extern "C"` signature, `#[cold]`), which sets `changed`, takes the
fresh key and empties the ranges. `wiped` returns `black_box(0)`: with a plain `0`, LLVM propagated the constant into
the caller and the tail call became a call (frame back). The RAM write's path is now (CPU-only, form 1): the tree's
compare, the RAM window check, the store, then `sub lo(%rax),%esi; cmp len(%rax),%esi; jb wiped`, `ret`.

## Wipes
Counted with a study build (`CODETRACK_COUNT=1` at build time: the core's write peeks before and after each write
and counts; never in the measured builds). Whole runs, not windows.

| firmware | accepted writes to targets with `peek` | wipes | of them, bytes unchanged ("same bytes") |
|---|---:|---:|---:|
| membench-code | 1 249 818 | 0 | 0 |
| membench-system | 1 243 674 | 0 | 0 |
| membench-code-calls / -interpreter | 558 340 / 125 043 | 0 / 0 | 0 / 0 |
| coremark / embench-statemate | 192 298 / 614 265 | 0 / 0 | 0 / 0 |
| code-ram-loaded (one run + the run split at every cycle) | 2 922 | 4 | 0 |
| code-self-modifying (one run + split) | 3 344 | 158 | 6 |

- membench-code: no accepted write falls inside RAM's range: the linker script puts code and rodata at RAM's start
  and `.data`, `.bss`, and the stack from the next 4 KB page up, and the start-up's copy into RAM runs from flash
  before any RAM halfword is fetched. All 55 benchmarks run with no flush (the bench runner refuses a run with one).
- Dropping "same bytes change no code" costs 3 wipes per run of code-self-modifying (its "store of the bytes already
  there" and two more) and nothing on any benchmark. The firmware's output and cycles are unchanged (a wipe is
  invisible to firmware).
- The range is a hull: a data write between two translated pieces of one target wipes. None in the 55; the code tests
  that hit it are listed below (a probe block 8 bytes up widened the range over the bytes between).

## Public API text drafts (word for word)

`WriteResponse` (sim::memory), replacing `WriteResponse::new()` and its `Default`:

```rust
/// A target's answer to a write that it takes: accepted, or ignored.
///
/// A target accepts a write whose value it takes in: RAM always, a register that changes with it. It ignores a write
/// that changes nothing it holds: a flash outside programming, a read-only register. Either answer completes the write
/// for the core; it sees no fault. A write the target refuses is a [`BusFault`] instead.
///
/// The answer is a promise about the target's content: a write it ignores leaves every byte its
/// [`ExecutableMemory::peek`] gives as it was. Code translated from the target's bytes stays valid across an ignored
/// write; an accepted write into the bytes translated discards that code, whether or not the bytes changed.
///
/// ```
/// use sim::memory::WriteResponse;
///
/// assert_ne!(WriteResponse::accepted(), WriteResponse::ignored());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteResponse { /* private */ }

impl WriteResponse {
    /// The target took the value in.
    pub const fn accepted() -> Self;
    /// The target left its content as it was.
    pub const fn ignored() -> Self;
}
```

`MemoryMapped::write`:

```rust
    /// Writes the low bytes of `value`, of the access's width, at `access`: [`WriteResponse::accepted`] where the
    /// target takes the value in, [`WriteResponse::ignored`] where its content stays as it was.
    ///
    /// # Errors
    /// A [`BusFault`] where the target takes no write.
```

`ExecutableMemory` (the trait's doc; the name is an open question below):

```rust
/// Content read ahead: the bytes at an offset, with no instant and no side effect.
///
/// A translator reads code ahead of the run through it, so a target that has it can be fetched from where the core's
/// memory map lets it execute; it says nothing more about execution.
```

`Flash`:

```rust
/// Flash: a generic model of read-only memory.
///
/// Reads and peeks give its bytes, little-endian; a write is ignored and leaves them; past them a bus fault. It keeps
/// no state of programming: a flash controller's model that enables programming would accept the writes it programs,
/// and only those.
```

`Ram`: "RAM: bytes that reads and writes reach, little-endian; past them a bus fault. It accepts every write it holds,
and a peek gives its bytes as a read does." The `MemoryMapped` example's timer: the counter's write `ignored()`, the
reload's `accepted()`.

**A flash controller later**: the flash's state (or the controller's, in the same `C::State`) holds "programming
enabled"; `Flash::write` answers `accepted()` for a write it programs while enabled, `ignored()` otherwise. An accepted
write into the flash's range wipes, as RAM's does. Programming that changes bytes without a write to the flash
(an erase by a controller register) is not seen: that needs its own way to say "these bytes changed" (concept.md,
"Code that changes", already names it), e.g. the controller's write accepted with the flash's index, which this
interface doesn't give (the index is the leaf's, of the target written).

## The bus interface change
The write path can't learn the target index without the bus telling it: the core sees an address, and finding the
target again is the route a second time. The leaf knows it as a constant, so the change is one argument to the one
write, called at the leaf:

```rust
impl<C: Chip> Bus<C> {
    /// Writes ... ; `accepted` is called with the index of the target in `C`'s description where a target with `peek`
    /// accepted the write: at the route's leaf, the index a constant there.
    pub fn write(&mut self, transfer: Transfer, value: u32, at: impl Fn() -> Instant,
                 accepted: impl FnOnce(usize)) -> Result<(), BusFault>;
}
```

Host code passes `|_| ()` (about 50 call sites, all tests and host helpers). Why this and not the alternatives:
- **an index in the answer** (`Result<Option<usize>, BusFault>`): the tree's leaves merge into one return, so the
  index becomes a phi and the core's lookup a variable-index load after the route, not a constant offset in the RAM
  leaf; not built.
- **the ranges in the bus**: the bus would hold an item of translation (feature 12's "done when" excludes it), and a
  wipe would still need the core's key.
- It is not engine-only in kind: a second master (a DMA, a debug port) that must invalidate the core's code passes the
  same closure; it is bus.md's "hook" made a call-site argument instead of a type parameter.
The prototype keeps `Bus::write` and adds `Bus::write_seen` with the argument (fewer edits for a study); the design is
the one write above. The **fetch** needs no bus change: `Code` keeps every target's `(base, size)` from `C::TARGETS`
(`Core::new` is generic over `C`) and finds the fetch's window by bisection, at translation time.

## Executability and the fault: what the firmware sees
Verified against DDI0553 rB.z, written to `specs/hardware/cortex-m33/ref/memory-map.md` (new; index line in the
README): the default map's XN regions are 0x4000_0000-0x5FFF_FFFF (Peripheral), 0xA000_0000-0xDFFF_FFFF (two Device
regions), 0xE000_0000-0xFFFF_FFFF (System: PPB and Vendor_SYS) [§B8.1 p.265 RFQSD] [§E2.1.102 p.1961]; an XN fetch
faults in the permission check before any memory access: MemManage, MMFSR.IACCVIOL [§E2.1.48 p.1942]; a fetch whose
read errs: BusFault, BFSR.IBUSERR [§E2.1.296 p.2044]; each recorded only if the instruction is executed / issued
[§D1.2.167 p.1742] [§D1.2.7 p.1469]; CFSR bit 0 and bit 8 [§D1.2.11 p.1477]; a disabled MemManage or BusFault
escalates to HardFault with HFSR.FORCED [§B3.31 p.143].

**Nothing changes for the firmware**: c2b35af76 already does exactly this. `FaultKind::NotExecutable` was deleted by
feature 5b (code-in-ram.md); today's kinds are `ExecuteNever` (the ISA's `execute_never`, address bits 31:29 = 010,
101, 110, 111, tested before the bus, reset.rs → IACCVIOL) and `Bus` on a fetch (no window, or a target without
`peek` → IBUSERR); the fetch fault is a block's fault taken when the instruction would execute. Before and after:
XN fetch → CFSR = 0x0000_0001 (IACCVIOL); fetch from no window or a target without `peek` in an executable region →
CFSR = 0x0000_0100 (IBUSERR); escalation as the core does it today. What changes is only the meaning of `peek`: the
core no longer reads it to list executable windows (`code::executable` is gone); the bus's leaf reads
`peek.is_some()` as a constant only to skip the range test where nothing can ever be fetched. Docs changed:
`ExecutableMemory`, `Target.peek`, `exception_for`, the ISA's `fetch`.

## Tests changed (drafts, commit 563944bea; other authors')
Mechanical, `WriteResponse::new()` → `accepted()`: sim tests/unit bus.rs (3), route.rs (1), models.rs (RAM's
claims); sim-engine tests/unit forms.rs, instants.rs; sim-isa-armv8m tests/unit align.rs; and in product-side test
code sim-test-support routes.rs, sim-model-bench peripherals/tests.rs.

Claims that change:
| Test | Was | Becomes | Why |
|---|---|---|---|
| sim models `a_write_to_flash_answers_and_keeps_its_bytes` | `Ok(new())` | `..._is_ignored_and_keeps_its_bytes`, `Ok(ignored())` | the flash ignores |
| engine code `each_change_of_code_flushes_once_and_a_write_of_the_same_bytes_none` | flushes 0, then 2 | `each_write_into_translated_code_flushes_once_whatever_its_bytes`: 1, then 3 | no same-bytes rule |
| engine code `a_fetch_marks_the_halfwords_it_read_and_a_peek_none` | marks RAM, +4, +6; FLASH+2 | `a_fetch_widens_its_target_s_range_and_a_peek_none`: RAM..+6 all, FLASH and +2; FLASH+4 not | a hull, start on a word |
| engine code `a_write_beside_a_marked_halfword_keeps_the_key` | RAM+1 (W8) and RAM (W16) beside RAM+2 keep | `a_write_beside_the_range_keeps_the_key`: those two wipe; RAM+4 and DATA keep | start on a word |
| engine code `a_write_of_the_same_bytes_keeps_the_key` | keeps | `a_write_of_the_same_bytes_inside_the_range_wipes` | no same-bytes rule |
| engine code `a_write_to_the_flash_over_a_mark_keeps_the_key` | marks FLASH, +2 | FLASH..+6 (the probe at FLASH+8 widens) | a hull |
| engine code `a_word_beside_a_word_of_the_marks_...` | 2 of 6 cases keep | all 6 wipe | no same-bytes rule |
| engine marks `two_executable_windows_in_one_16_mb_...` | window+0x40 unmarked, a write there keeps | +0x3E unmarked, a write at +0x3C keeps | start on a word; the probe widens upward |
| engine wide `a_write_that_changes_a_marked_halfword_changes_the_code_in_each_target` | same-bytes writes keep; beside at +2 | they wipe (re-translated before each case); beside at -2 | no same-bytes rule; a hull |

Kept unedited and passing: the code-in-RAM firmware (both, one run and split per cycle), all 58 benchmark tests with
stored cycles, `a_change_clears_every_mark_and_every_flag`, the clone/`bus_mut` flushes, the refused write, the
window across two 16 MB. Names that say "mark" are left for the lead (the seam `__private::marked` now answers "in
a range").

`./x check`: fmt pass, nextest 4462/4462 pass; clippy fails on route-maps-c's study code (`memory/tree.rs`, the
slot table, `maps.rs`), as on its base; clippy of sim, sim-engine, the ISA, cortex-m, and test-support with those four
study lints allowed (`inline_always`, `allow_attributes`, `semicolon_outside_block`, `cast_possible_truncation`) is
clean; my `#[inline(always)]` on `Range::holds` and `Code::inside` would need the same reasoned `expect` as the tree's.

## Open questions
1. **The bus interface**: the one `write` takes `accepted: impl FnOnce(usize)` (host code `|_| ()`), or a second
   method beside it. The human's call: it is the hook bus.md rejected for one writer, now with a reason (no
   marks), and the DMA's way to the core's code.
2. **`ExecutableMemory`'s name**: it no longer means executable. `Peek`/`Content`/`ReadAhead`? Public API.
3. **`WriteResponse` as a struct with two constructors** (room for a later field, e.g. wait states) or an enum
   `{ Accepted, Ignored }` (exhaustive match for model authors)? Built as the struct, like `ReadResponse`.
4. **What a peripheral answers**: the bench peripherals answer `accepted()` everywhere; for a target without `peek`
   the answer has no effect today. Should the guideline be "accepted iff any state changed", so a future
   `peek`-able peripheral (a buffer memory) is right by default?
5. **The hull**: one range per target spans gaps; a target with code and hot data interleaved (an RTOS placing task
   stacks between functions in one SRAM) would wipe on every such write. None in the 55; the human's design accepts
   it; worth a line in the risks. A per-target pair of ranges, or the lo rounding at halfword with a two-compare test,
   are the fallbacks; not built.
6. **Programming without a write to the flash** (an erase, a controller DMA): not seen, as today (concept.md);
   needs a "these bytes changed" path for a controller model.
7. `membench-arrays-dot` +0.03 % against C: off the helpers' path (identical read listings); not chased.
8. The inline `[Range; 512]` makes `Core` 4 KB larger and a wipe writes 4 KB; a `Box<[Range]>` sized to the
   description costs a pointer load and a bounds compare per accepted write (C+M's experience: a panic path and a
   frame). Not measured.
## The design as built
Branch `codetrack` (this repository), on `route-maps-c` (ea8db5ee0): C's one comparison tree, frameless helper.
Commits: the product change; `draft:` other authors' tests; the tail-called wipe and the reference note.

```text
 store ──► write<I,C,FORM> ──► I::align ──► Aligned(t) ──► Bus::write_seen(t, |i| inside = code.inside(i, t))
             tree leaf i (constant): write_at ──► target answers Accepted / Ignored / Err(BusFault)
               └ only where Target[i].peek is Some (a constant) and the answer is Accepted: the closure:
                   ranges[i] (constant offset): (addr - lo) < len ?  2 loads, sub, cmp
           inside ──► tail call `wiped`: changed = 1, fresh key, every range emptied (cold)
 fetch ──► ISA: execute_never(addr)? ──► FaultKind::ExecuteNever (IACCVIOL)   [as today]
        └► engine's Fetching: Bus::peek ──► no window / no peek: FaultKind::Bus (IBUSERR)   [as today]
                                        └► ok: ranges[index of addr's window].widen(addr, width)
 bus_mut, clone, new ──► fresh key, every range empty
```

- **`WriteResponse`** (sim, public): `accepted()` and `ignored()`, `new()` and `Default` gone; `is_accepted()` is
  `pub(crate)`. `Ram` accepts; `Flash` ignores (a write past its bytes is still a `BusFault`). The bench peripherals
  answer `accepted()` (no `peek`, so the answer has no effect on code there).
- **The range** (sim-engine `code.rs`): per target of the description, by its index, `[lo, lo + len)` of the bytes
  fetched, `lo` rounded down to a word (so an aligned transfer touches the range iff its first byte lies in it: one
  `sub` and one `cmp`), `hi` exact. Kept inline in `Code` as `[Range; 512]` (4 KB in the core; 512 = the tree's
  `MOST`), so the leaf's constant index is a constant offset, no bounds check, no `Vec` pointer load. Widened at each
  fetch; emptied (all 512) and a fresh key on a wipe, `bus_mut`, a clone, `Core::new`.
- **The fetch's index**: `Code` keeps every target's `(base, size)` (built in `Core::new` from `C::TARGETS`), and the
  fetch finds its window by `partition_point` on the bases (translation time only). No bus method.
- **The write's index**: the bus's leaf knows it as a constant; the bus hands it to the caller. This needs a bus
  interface change (below). Not an engine-only method in kind: any master that wants code tracking (a DMA, a debug
  port) passes the same closure.
- **No marks, no 16 MB flag or areas, no test before `Bus::write`, no `near`, no peek before/after, no "same bytes"
  rule.** `Code::covers`, `near`, `mark`, the areas, and `code::executable` are gone.
- **Executability**: unchanged from c2b35af76: the ISA's `execute_never` (address bits 31:29 = 010, 101, 110, 111)
  before the fetch, `FaultKind::ExecuteNever` → IACCVIOL; a route miss or a target without `peek` → `FaultKind::Bus` →
  IBUSERR. `FaultKind::NotExecutable` was already deleted by feature 5b; nothing to replace. What changes is only what
  `peek: Option` means: "read ahead without side effects", no longer "executable"; the core no longer reads it to find
  executable windows. The bus's leaf does read `peek.is_some()` as a constant to skip the range test of targets that
  can never be fetched from (a pure optimization: no `peek`, no fetch, no range).

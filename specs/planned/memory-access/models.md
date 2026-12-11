# Feature 3: models in place of the address space

Status: agreed by the human; the design read folded in. Milestone: [memory-access](README.md). Concept:
[concept.md](concept.md), whose sections this note builds without repeating them.

Oracle tests: 09e1ccf22 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `bench/firmware/coremark-port/expected.txt`
`bench/firmware/membench/expected.txt` `crates/sim-engine/tests/props/main.rs`
`crates/sim-model-cortex-m/tests/unit/end_to_end.rs`

## Goal
RAM and flash become models of the agreed peripheral API, an SoC becomes a constant description and a state struct
behind one `Soc` that knows no SoC type, and the ELF loader, the harnesses, the translation's fetch, and the slow paths
reach memory through it. Every slow-path access carries its exact instant. The generated code stays as it is but for
one immediate: the inline RAM and flash accesses keep their host addresses through a temporary seam, which feature 4
deletes with them. Done when:
- `AddressSpace` and its builder are gone, and nothing outside the models holds memory bytes;
- the oracle tests pass with their data and assertions unedited (`git diff 09e1ccf22` on the paths above shows only
  the lines that build and read memory);
- `./x bench` against the feature's base gives the same `generated`, `forwardings`, `loads`, `stores`, and
  `estimate` for every benchmark ([Speed](#speed));
- `./x gate` passes; `sim` keeps `#![deny(unsafe_code)]` with no exception (sim lib.rs:7).

## Public API
Agreed by the human: the concept's signatures and the derives below. In `sim::memory`, beside `sim::time::Instant`:

```rust
pub trait MemoryMapped {
    fn read(&mut self, access: Access) -> Result<ReadResponse, BusFault>;
    fn write(&mut self, access: Access, value: u32) -> Result<WriteResponse, BusFault>;
}
pub trait ExecutableMemory {
    fn peek(&self, offset: u32, width: Width) -> Result<u32, BusFault>;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]                       // 16 bytes
pub struct Access { /* at: Instant, offset: u32, width: Width */ }
impl Access {
    pub const fn new(offset: u32, width: Width, at: Instant) -> Self;
    pub const fn offset(&self) -> u32;
    pub const fn width(&self) -> Width;
    pub const fn instant(&self) -> Instant;
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]                       // 4 bytes
pub struct ReadResponse { /* value: u32 */ }
impl ReadResponse { pub const fn new(value: u32) -> Self; }
impl From<u32> for ReadResponse;
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]              // no bytes
pub struct WriteResponse { /* private */ }
impl WriteResponse { pub const fn new() -> Self; }
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, thiserror::Error)]
#[error("bus fault")]
pub struct BusFault { /* private */ }
impl BusFault { pub const fn new() -> Self; }
#[non_exhaustive]
pub enum Width { W8, W16, W32 }                                  // its derives and `bytes()` as today, memory.rs:21-42
```

A `ReadResponse` is opaque: only the path inside `sim` reads its value. `Width` keeps today's derives, `Hash`
included: the decision against `Hash` holds for the new types and removes nothing. The layout the concept leaves
open: `Access` is 16 bytes and a read's `Result` 8, both in registers; a unit test pins both sizes. Each trait and
type has a doctest (C-EXAMPLE): a two-register peripheral implementing `MemoryMapped`, and `Ram` and `Flash` read
and peeked.

In `sim::time`, agreed by the human (2026-12-02): `Clock` (time.rs:255-287) stays the period's one source, its fields
private and its derives as today, `Hash` included. Its constructor becomes fallible, and its error is new:

```rust
impl Clock {
    pub const fn new(freq: Freq) -> Result<Self, PeriodNotWhole>;   // today `-> Self`
    pub fn edge(self, cycle: CycleAt) -> Option<Instant>;           // unchanged; one multiplication inside
    pub fn cycle_at_or_after(self, instant: Instant) -> CycleAt;    // unchanged
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the period of {0:?} isn't a whole number of picoseconds")]
pub struct PeriodNotWhole(pub Freq);
```

`Clock::new` takes the period in whole picoseconds once and refuses a frequency whose period isn't whole, 48 MHz and
120 MHz among them (concept, "Time").

## Crate interfaces
Temporary, as the concept says: the public API for building machines comes later.
- `sim::memory::Target<S>`: the concept's struct, written by an SoC's author with safe functions of `&S` and
  `&mut S`, plus `inline: Option<Inline<S>>` until feature 4, where `Inline<S> { access: RegionAccess, bytes:
  fn(&mut S) -> &mut [u8] }` gives the inline code its host bytes, as `host_regions` does today (memory.rs:303).
  `RegionAccess` is today's `memory::Access` enum (memory.rs:53-60) under that name, `sim::RegionAccess` beside
  `sim::RegionLayout` (sim lib.rs:19-22), since its name goes to the public `Access`.
- `sim::memory::Soc`, not generic: `Soc::new<S>(targets: &'static [Target<S>], state: S)` with `S: Clone + Debug +
  PartialEq + 'static`; `state::<S>()` and `state_mut::<S>()` give the state struct, `None` for another type; `read`
  and `write` (address, `Width`, `Align`, `Instant`, giving `Result<_, Fault>`) are the path; `host_regions` serves
  the inline seam; `impl Code for Soc` is the route and `peek`. `Soc` is `Clone`, `Debug`, and `PartialEq`.
- `sim::memory::{Ram, Flash}`: `new(bytes: Vec<u8>)`, `bytes()`, `bytes_mut()`. Both implement `MemoryMapped`,
  little-endian, and answer a bus fault at an offset past their bytes. `Flash` also implements `ExecutableMemory`,
  and ignores a write: it answers a `WriteResponse` and keeps its bytes. It is a generic model of read-only memory,
  not the STM32U585's flash, and keeps no state of programming. RAM isn't executable before feature 5. Moved by
  feature 14 ([code-tracking.md](code-tracking.md)) to `sim_model_bench::memory`, with the CPU-only machine:
  `ExecutableMemory` is `Peek`, `Ram` answers `WriteResponse::Accepted`, `Flash` `WriteResponse::Ignored`.
- `Core<I>` holds `soc: Soc` in place of `address_space` (exec/mod.rs:23) and `clock: Clock`, moved from `CortexM`
  (cortex-m lib.rs:105), whose `run_until` and `now` read the core's. `CortexMConfig.clock` stays a `Freq`;
  `CortexM::new` takes a `Soc` and returns `Result<Self, PeriodNotWhole>`, the error of `Clock::new` as it is, the
  smallest change; `CortexM::soc` gives the `Soc` (lib.rs:117-151, :213-217). `cpu_only` builds its 160 MHz core
  under a named invariant, as it builds its map (testing.rs:54-57).
- `sim::elf::load(elf, machine, regions: &mut [Region<'_>])`, `Region { base: u32, bytes: &mut [u8] }`: the caller
  passes its models' `bytes_mut()`; the checks before the first write stay (elf.rs:100-111).
- `FaultKind` is `Unaligned`, `Bus`, or `NotExecutable`: a fetch from a target without `peek`, until feature 5.
- `BlockCycles::MAX` (block.rs:286-293) is 2^23 - 1, the bound of the access word's constant.

## What each item becomes
| Today | Becomes |
|---|---|
| `Width`, `Align`, memory.rs:21-51 | `Width` public and `#[non_exhaustive]`, its derives as today; `Align` unchanged |
| `memory::Access`, memory.rs:53-60 | `sim::RegionAccess`, until feature 4 |
| `FaultKind::{Unmapped, ReadOnly}`, memory.rs:64-73 | `FaultKind::Bus`: a route miss and every `BusFault` |
| `FaultKind::NotExecutable` | a fetch from a target without `peek`, until feature 5 |
| `Fault`, `AccessKind`, memory.rs:75-95 | unchanged |
| `RegionError`, `NotInOneRegion`, `Place`, memory.rs:97-118, :231-244 | deleted |
| `Code`, memory.rs:120-127, and its impl, :345-358 | `Code` until feature 4, implemented by `Soc` through `peek` |
| `Region`, `AddressSpaceBuilder`, `AddressSpace`, memory.rs:129-343 | `Ram`, `Flash`, `Target<S>`, `Soc` |
| `HostRegion`, `host_regions`, memory.rs:246-310 | `Soc::host_regions` over the targets' `Inline`, until feature 4 |
| `RegionLayout`, `Layout.regions`, `BlockOut::regions`, block.rs:398-438, :585-589 | unchanged, `access: RegionAccess` |
| `BlockCycles`, block.rs:286-293 | at most 2^23 - 1 cycles, saturating there as today at `i32::MAX` |
| `slow_access`, block.rs:479-482 | the access word also carries the instruction's cycle constant |
| `Context.space: *mut AddressSpace`, native.rs:81 | `*mut Soc`; the context also holds the run's entry and the core's `Clock` |
| `slow_load`, `slow_store`, native.rs:315-337 | `Soc::read`, `Soc::write` at the access's exact instant |
| `layout_of`, `compiled_for`, `execute`'s host addresses, lib.rs:248-290, :456-464 | over `Soc::host_regions` |
| `exception_for`, reset.rs:58-70 | `None` only for `NotExecutable` |
| `StopReason::Unsupported`, cortex-m lib.rs:58-60 | only for a fetch from RAM, until feature 5 |
| `Clock`, time.rs:255-287; `CortexM.clock`, cortex-m lib.rs:105 | `Clock` with a fallible `new`, held by `Core` |
| `elf::load` into a builder, elf.rs:80-113 | into the caller's `Region`s |
| `testing::cpu_only`, testing.rs:52-74 | a `CpuOnly { flash: Flash, sram: Ram }`, its description, and its `Soc` |
| the inline accesses, the cold flash path (translate/memory.rs:77-85, :140, :194, :301) | unchanged but the enum's name |

## How it works
```text
 slow paths ──► Soc::read, ::write ──► align ──► route ──► dyn SocState ──► read, write
 translate, reset ──► Code::fetch ───────────────────► route ──► dyn SocState ──► peek
```
- **The `Soc`.** `Soc::new` copies each target's window, whether it has a `peek`, and its `Inline` access into a
  table of its own, with no `S`, and boxes the description and the state together as a private
  `Box<dyn SocState>`. `SocState` is a private trait with one method per target function, taking the target's index
  (read, write, peek, the inline bytes), and `clone_box`, `as_any`, `as_any_mut`, and `eq_state`, which compares the
  states and never a function pointer; its one implementation is generic over `S`. The table's fields are private to
  their module (FAILED_APPROACHES.md, "Merging an unsafe crate into a larger crate"). No code is unsafe. The engine
  sets `Context.space` to the `Soc` at each run's entry, as today (lib.rs:466), its one pointer; the box keeps the
  host addresses of the inline seam valid when a `Core` moves.
- **The route** bisects the table's bases, sorted, as `AddressSpace::locate` does (memory.rs:331-336), then makes the
  call through the trait object, which calls the target's function: two indirect calls per slow-path access, the
  `dyn` per access that the coding guidelines' hot-path rule asks a measured decision for; the benchmarks don't take
  the slow path today ([Speed](#speed)), and feature 4 measures it. An access no window holds whole is a bus fault, as
  an access across two regions is today (memory.rs:338).
- **The path** of `Soc::read` and `Soc::write`, not generic, in this order: the alignment, the route of each piece,
  the calls. `Align::Natural` faults `Unaligned` before the route (memory.rs:320); `Align::Any` splits an unaligned
  access into its largest naturally aligned pieces in ascending address order, at most three, in a fixed array. Every
  piece must lie in the target that holds the first, else the access faults before any call, which keeps today's
  rule. A target's own fault after a written piece leaves that piece written; RAM and flash give none, since their
  windows equal their bytes ([Invariants](#invariants-not-enforced-by-types)). The pieces, their order, and a
  target's fault between them, against the Arm manual, are feature 4's (concept, "Open").
- **The instant** (concept, "Time") is the edge of the instruction's first cycle, the same for every access of an
  `LDM`, `STM`, `PUSH`, or `POP`. At each entry into the code, `execute` (lib.rs:452-454) keeps in the context the
  core's cycle count, the budget it starts with, and the core's `Clock`. `BlockOut::slow_call` (block.rs:726)
  puts into the access word's bits 31:9 what a fault exit there gives back, the block's max less the cycles before the
  instruction (block.rs:613), at most `BlockCycles::MAX`; the generated code changes only in that immediate of its
  `mov edx`. The slow path computes the cycles since the entry as the budget at entry, less the budget, less the
  constant, and the instant as `Clock::edge` of the entry's cycle plus them, `Instant::MAX` where `edge` gives
  `None`. The read checked the formula for an entry at a block's start, a block run once, and an entry at a boundary.
- **The fetch** of the translation and of reset (`Armv8m::reset`, reset.rs:29) is `Code::fetch` on the `Soc`: the
  route, then `peek`; a route miss gives `Bus`, a target without `peek` `NotExecutable`. The ISA's `translate` keeps
  its signature.
- **The inline seam:** `Soc::host_regions` yields, per target with an `Inline`, its base, its access, its host address,
  and as its length the smaller of the window and the model's bytes, since the inline code trusts the length.
  `compiled_for` and the flush on another layout stay until feature 4.
- **Harnesses** read the models' bytes through the state struct (`soc.state::<CpuOnly>()`, then `sram.bytes()`), with
  no access and no time; the vectors' harness builds an SoC of two RAMs and a flash in place of its three regions
  (isa/main.rs:381-398).

## Invariants not enforced by types
- **`description-sorted`**: a description's windows are sorted by base and don't overlap, or the bisection misses a
  target. Why no type: the descriptions are slices of constant data, and a `const` check needs the human's approval.
  Exit: the public API for building machines. Tests: one per description, the CPU-only machine's, the vectors', and
  each test SoC's. Gone with feature 13: a `const` assertion in the bus's tree makes such a description a compile
  error ([route.md](route.md#invariants-not-enforced-by-types)).
- **`window-is-bytes`**: a `Ram`'s or a `Flash`'s window equals its bytes, or an access past them faults in the model
  after a split piece was written. Why no type: the bytes' length is chosen at run time. Exit: as above. Tests: the
  same tests per description.
- **`route-index`**: the route's index names a target of the same `Soc`'s description; `Soc::new` builds the table
  and the boxed description from one slice, and its index into the description is the site. Exit: as above. Tests:
  the route's tests reach every target of the test SoC. Gone with feature 13: each leaf of the bus's tree takes its
  target as a constant, so no run-time index remains ([route.md](route.md#invariants-not-enforced-by-types)).
- **`cpu-only-clock`**: `cpu_only`'s 160 MHz has a whole period, 6 250 ps, so its `Clock::new` can't fail; the
  machine's tests build it. Gone with connections feature 3: `Clock::new` takes any frequency and returns the clock
  ([clocks.md](../connections/clocks.md#public-api)).

## Tests that decide "done"
- Oracle tests: the line under the status names them. Their data and assertions stay; the lines that build and read
  memory change (benchmarks/main.rs:68-72, :82-93; isa/main.rs:381-398, :599-627; props/main.rs:149-163, :319), as
  [Decisions](#decisions) says.
- Changed expectations, a write to flash ignored: the program runs on, and the flash keeps its bytes (cortex-m
  tests/unit/run.rs:213-225; engine tests/unit/edges.rs:158-178). The tests of `ReadOnly` lose that kind
  (cortex-m lib.rs:355-367, isa tests/unit/kinds.rs:100). The tests of a fetch from RAM keep theirs (run.rs:227-240,
  kinds.rs:101 and :176, end_to_end.rs:228-232).
- The doctests that build an `AddressSpace` build a `Soc` (memory.rs:3-19, sim-engine lib.rs:19-41, sim-isa-armv8m
  lib.rs:7-27, sim-model-cortex-m lib.rs:79-100), and the loader's tests (`crates/sim/tests/unit/elf.rs`) load into
  `Region`s, their cases kept.
- New, the author's first commit:
  - `Ram` and `Flash` at each width and at the first and last offset; past their bytes a bus fault; a write to
    `Flash` a `WriteResponse` that leaves its bytes; `peek` equals a read.
  - The sizes of `Access` and of a read's `Result`; the accessors give what `new` took.
  - The tests of the [invariants](#invariants-not-enforced-by-types), per description.
  - The route: the first and last byte of a window, a miss below, between, and above the windows, an access past a
    window's end.
  - The path, on a recording test target: it sees offsets, never addresses, and only aligned pieces; a natural
    access faults before any call; each unaligned case of each width gives its pieces and its little-endian value; a
    store with a piece outside the target writes nothing.
  - The `Soc`: `state::<S>()` of another type is `None`; a clone is equal and independent; two `Soc`s of one
    description with other states differ. One test state, whose description holds a target with `peek` and `Inline`
    and one without, drives the generic code through every arm (FAILED_APPROACHES.md, "llvm-cov counts the best single
    instantiation").
  - The instant: a recording target outside the inline windows gets the exact instant of each slow-path access, worked
    out by hand, in one run, in a run entered at a boundary, and in a run split at every cycle; every access of one
    `STM` gets the same instant; a cost class over 2^23 cycles, then a slow access, gives the instant of the saturated
    count.
  - `Clock::new`: 160 MHz gives edges of 6 250 ps; 48 MHz and 120 MHz give `PeriodNotWhole`, and so does
    `CortexM::new`; `edge` past the last instant is `None`. `Clock`'s tests at 3 Hz (sim tests/unit/time.rs:78-100)
    take whole periods, their cases kept.
  - `exception_for` of a bus fault on a fetch, a read, and a write, of `NotExecutable`, and of an execute-never fetch.
  - The inline length: a model shorter than its window gives the model's length.
- The tests of `AddressSpace` (`crates/sim/tests/unit/memory.rs`) go; each assertion moves to the test of the item
  that keeps its rule (FAILED_APPROACHES.md, "Rewriting tests around a changed API").

## Speed
The generated code is the same instruction for instruction: the access word's immediate and the slow paths' baked
addresses change value, not instructions. Measured on this branch's `./x bench` runs
(`target/bench/counts/*/callgrind.out`, 2026-12-02):
- the window of no benchmark calls `slow_load` or `slow_store` (0 calls in all 38), so the slow path's new work costs
  nothing there;
- the translation's `Code::fetch` is 3 to 5.5 % of the `rust` column (CoreMark 160 k of 2.98 M, `membench-system`
  554 k of 11.05 M, crc32 0.7 k of 22.9 k), and `execute` adds the run's entry to the context at every entry.

So `generated`, `forwardings`, `loads`, `stores`, and `estimate` stay exactly, and the guest cycles with them; the
`rust` column moves by more than the speed check's 0.1 %. The check: `./x bench <base>` shows the five columns equal
for every benchmark, the benchmark tests pass their stored cycles, and `./x bench --write` writes the `rust` column
anew; the author's report gives each benchmark's change of it.

Measured at the feature's end (`./x bench 09e1ccf22`, 2026-12-02): the five columns equal on every benchmark; the
`rust` column 2.75 to 3.52 % higher, 3.16 % in all (CoreMark +3.20 %, `membench-system` +3.08 %, `membench-arrays`
+3.25 %), from the fetch through the route and its `dyn`. A `dyn` call per target at each run's entry, which
`host_regions` made first, went when the `Soc` kept its host regions (the diff read, 0.55 % of the rise).

## Risks
- The test edits are wide: about 20 test files build an `AddressSpace` (for example main.rs:93-110 and
  stops.rs:28-36 in `crates/sim-engine/tests/unit/`), and a test that swaps layouts (sim-engine lib.rs:834-839,
  main.rs:516) uses a second description, since a window equals its model's bytes.
- `Width` becomes `#[non_exhaustive]`: the translator's two exhaustive matches (translate/memory.rs:114-120,
  :198-202) take a wildcard arm for `W32`, an edit of its source, not of its code.
- The `dyn` per slow-path access: two indirect calls, off the benchmarks today; in feature 4 every access takes the
  path, and its measurement decides.
- `BlockCycles::MAX` at 2^23 - 1 saturates a block's cycles earlier than today's `i32::MAX`; the CPU-only machine's
  costs are a few cycles a class (costs.rs:103-118), and a test pins the saturated instant.
- A budget at entry other than the one the code charges against gives every slow-path instant an offset; the instant
  tests at a boundary entry and in split runs catch it (`execute`'s `start` and `charged`, lib.rs:452-454).
- A longer inline length than the model's bytes would let generated code past the host memory; the smaller of the two
  and its test prevent it.
- The other author's work on `crates/sim-model-cortex-m/tests/benchmarks/` and `bench/numbers.toml` comes first;
  this feature rebases onto it.

## Mechanisms added, each with what it replaces
- The `Soc` behind `dyn SocState`: `AddressSpace` (memory.rs:259-343).
- The route by bisection over the descriptions: `AddressSpace::locate` (memory.rs:313-342).
- The path's alignment and split: the natural check of `locate` (memory.rs:320); the split replaces reading unaligned
  bytes in place (memory.rs:273).
- `Ram` and `Flash`: `Region` and the reads and writes of `AddressSpace`.
- `Target<S>`: `AddressSpaceBuilder`.
- `Inline<S>`: `HostRegion` and `host_regions`, until feature 4.
- `Clock` on `Core`: `CortexM.clock`; its whole period replaces the `u128` division of `edge` (time.rs:270-273).
- The run's entry in the context and the instruction's constant in the access word: none; feature 4's helper keeps
  them.

## What it deletes
`AddressSpace`, `AddressSpaceBuilder`, `Region`, `Place`, `RegionError`, `NotInOneRegion`, `HostRegion`,
`FaultKind::{Unmapped, ReadOnly}`, `CortexM.clock`, and `crates/sim/tests/unit/memory.rs`.

## Later
Evidence, not work of this milestone: a table of targets known when the SoC is built lets the translator resolve a
constant address to its target at translation.

## Decisions
The human's, 2026-12-02, on the draft's questions and on the design read.
- A slow-path access carries its exact instant in this feature: the run's entry in the context, the instruction's
  constant in the access word through `BlockOut::slow_call`, a block's cycles capped at 2^23 - 1 for it. Why: no
  access carries an inexact instant, and the generated code changes only in an immediate.
- A write to flash is the model's behavior: the milestone's `Flash`, a generic model of read-only memory, ignores it
  and answers a `WriteResponse`. The STM32U585's flash and its controller, with programming and its errors, are that
  SoC's models, later (soc-boot); a generic `Flash` keeps no such state. A fetch from RAM stays
  `StopReason::Unsupported` until feature 5. Why: a target's answer is its model's, with no special case in the
  framework.
- The author drafts the edits of other authors' tests, the oracle tests' memory lines included, uncommitted; the lead
  commits them, and the diff read checks that no assertion changed, as
  `specs/planned/handler-tier/typed-state.md#tests` at `983c36404` did. Why: no test keeps an `AddressSpace`.
- `Ram` and `Flash` are crate interfaces in `sim::memory`. Why: an SoC's author uses them, and the API for building
  machines comes later.
- The new public types derive `Clone`, `Copy`, `Debug`, `PartialEq`, and `Eq`, with `const` constructors and
  accessors, and no `Hash`; `ReadResponse` is opaque; `Width` keeps its derives. Why: C-DEBUG and C-COMMON-TRAITS,
  and only the framework reads a response.
- No SoC type parameter on `Translator`, `Core`, or `CortexM`, and no unsafe code: the `Soc` holds its description and
  state behind a private trait object, its route is a non-generic bisection, and its call goes through the trait
  object to the target's function. Why: the route and the slow paths stay non-generic, and the coding guidelines'
  unsafe rule stays as it is; the `dyn` per slow-path access is measured in feature 4. Replaced by feature 10
  ([chip-type.md](chip-type.md)): the chip is a type, `Soc<C>`, on `Core`, `Translator`, and `CortexM`.
- The descriptions are sorted by base and searched by bisection, with a unit test per description for order and
  overlap. Why: today's `locate` does so, and a description with an overlap is a bug its test finds.
- The `rust` column of `bench/numbers.toml` is written anew in this feature, the other columns equal. Why: the fetch
  moves it by its measured share ([Speed](#speed)).
- No `Period` type: `Clock` stays the period's one source, held by `Core`; `Clock::new` returns `Result<Self,
  PeriodNotWhole>` and takes the whole period once, `edge` and `cycle_at_or_after` keep their signatures, and
  `CortexMConfig.clock` stays a `Freq`. Why: the smallest change that gives one multiplication per instant and refuses
  a period that isn't whole.

## Commits not kept
The commit this note names that neither main nor memory-access holds (09e1ccf22) was a prototype, spike, baseline, or
state before a rebase; it wasn't kept, and the numbers here stand.

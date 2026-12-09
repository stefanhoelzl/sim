# Feature 12: the bus and its master

Status: built, on memory-access, measured ([Changes by the author](#changes-by-the-author)); its marks replaced by
feature 14's range per target ([code-tracking.md](code-tracking.md)); agreed by the human
(2026-12-05; [Decisions](#decisions)); its prototype is measured ([Speed](#speed)); its design read's findings are in
([Changes](#changes-after-the-design-read)). Milestone: [memory-access](README.md). It
reshapes the path of features 8 to 11 ([slow-path.md](slow-path.md), [chip-type.md](chip-type.md),
[bounds.md](bounds.md)) and moves the code tracking of feature 5b ([code-in-ram.md](code-in-ram.md)) from the chip to
the core. The code it cites is 3386e0c41's, memory-access's tip with features 1 to 11, the base of the numbers.

Oracle tests: 3386e0c41 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-cortex-m/tests/benchmarks/` `crates/sim-model-bench/tests/benchmarks/`
`bench/firmware/coremark-port/expected.txt` `bench/firmware/membench/expected.txt` `bench/firmware/code-in-ram/`
`crates/sim-model-cortex-m/tests/unit/end_to_end.rs` `crates/sim-engine/tests/props/`

## Goal
The structure the human agreed (2026-12-05) in types: a chip is a [`Chip`](chip-type.md) type, its targets, windows,
and state; inside it, masters issue transfers and the bus leads each transfer by address to a target. A transfer is
one naturally aligned piece, and a route miss or a target's refusal is a bus fault. The core, the ISA and the engine,
is the only master: the alignment rule, the split into transfers, and the code tracking (marks, the key, "code
changed") are its business, not the bus's. Today's two parallel pairs on `Soc` (memory.rs:1110-1270), the engine's
compare of `code()` around a split write (native.rs:414-424), and `Written`, which exists for one crate's speed in
another's interface, give way to one transfer per direction. Done when:
- the bus has one `read` and one `write` of one transfer, and `peek`; it holds no mark, no key, and no item of
  translation ([Interfaces](#interfaces));
- the marks and the key are the core's, in sim-engine, and no engine-only method of the bus exists;
- the [targets](#speed) hold, `generated` and the guest cycles are equal, and `./x bench --write` wrote
  `bench/numbers.toml` anew;
- the oracle tests pass with their data and assertions unedited (only lines that name a type or reach the bus change);
- `./x gate` passes, and the engine's tests pass under memcheck with `--smc-check=all`, since `native.rs` changes.

Out: the frameless helper and the fast path (13 and on); a second master, a debug port, and their hook
([A second master](#a-second-master)); the engine and ISA split (`Translate`, `align`, the forms), which stays.

## Public API
None changes. `MemoryMapped`, `ExecutableMemory`, `Access`, `ReadResponse`, `WriteResponse`, `BusFault`, `Width`, and
`Instant` stay word for word. Every item below is a crate interface: what sim-engine, sim-isa-armv8m, the models, and
the tests use, as temporary as today's `Target` until the public API for building machines. A DMA model, a master that
a peripheral author writes, will write against the bus's transfer: that signature goes to the human word for word
then.

## Interfaces
**The bus** (sim, `sim::memory`), today's `Soc<C>` without its marks and key:

```rust
pub struct Transfer { addr: u32, width: Width }          // today's Piece: Copy, Eq, private fields
impl Transfer {
    pub const fn new(addr: u32, width: Width) -> Option<Self>;   // None if not naturally aligned
    pub const fn addr(self) -> u32;
    pub const fn width(self) -> Width;
}

pub struct Bus<C: Chip> { routes: Routes, state: C::State }      // Clone, PartialEq (the states), Debug
impl<C: Chip> Bus<C> {
    pub fn new(state: C::State) -> Self;
    pub const fn state(&self) -> &C::State;
    pub fn state_mut(&mut self) -> &mut C::State;                // plain: the bus keeps no key
    pub fn read(&mut self, transfer: Transfer, at: impl Fn() -> Instant) -> Result<u32, BusFault>;
    pub fn write(&mut self, transfer: Transfer, value: u32, at: impl Fn() -> Instant) -> Result<(), BusFault>;
}
impl<C: Chip> ExecutableMemory for Bus<C> {                      // the content at an address: route, target's peek
    fn peek(&self, offset: u32, width: Width) -> Result<u32, BusFault>;
}
```

`read` and `write` are today's `read_piece` and `write_piece`, arms included; `write` tests no mark. The bus holds the
chip's state because a transfer reaches a target's model through it; `Chip` stays the SoC's description. `peek` is
the public `ExecutableMemory`, implemented by the bus: no new trait, and an offset on the bus is an address.

One function cuts a window at each 16 MB line, for the bus's slots and the core's marks alike (today's private
`Window::regions`, memory.rs:560-564, made a crate interface):

```rust
/// The bytes of the window of `size` bytes at `base` in each 16 MB it touches, in ascending order: each part from its
/// first byte to its last, inclusive, its 16 MB the first byte's top 8 bits; none for an empty window. A window that
/// reaches past 2^32 ends at its last address (the clamp of bounds.md).
pub fn parts(base: u32, size: u32) -> impl Iterator<Item = RangeInclusive<u32>>;
```

**The core's side in sim** (`sim::exec`, re-exported at sim's root as its other items are): `Align`, `Fault`,
`FaultKind`, `AccessKind`, `Parts` as `Alignment`, and `Pieces` move there from `sim::memory`, `Pieces` as `Transfers`
without its fault. The free splitting function and its loop serve the engine's split and host code alike:

```rust
pub enum Alignment {                                   // decision 6, option A: the fault beside the transfers
    Aligned(Transfer),
    Split { transfers: Transfers, then: Option<FaultKind> },
    Refused(FaultKind),
}
impl Transfers {
    pub const fn split(addr: u32, width: Width) -> Self;                     // today's Pieces::split, no fault
    /// The transfers before the first whose address `stop` holds, and `kind` after them; `Err(kind)` at the first.
    pub fn until(self, kind: FaultKind, stop: fn(u32) -> bool)
        -> Result<(Self, Option<FaultKind>), FaultKind>;
    /// Each transfer in order until a bus fault; the value assembled, each transfer masked, the fault at the access's
    /// address. Generic and inlined; one instance in sim's unit tests, `transfers::taken` and `given`, runs every arm
    /// (FAILED_APPROACHES.md, "llvm-cov counts the best single instantiation").
    pub fn read(self, read: impl FnMut(Transfer) -> Result<u32, BusFault>) -> Result<u32, Fault>;
    pub fn write(self, value: u32, write: impl FnMut(Transfer, u32) -> Result<(), BusFault>) -> Result<(), Fault>;
}
pub trait Fetch {                                    // what the translator reads code through: today's Code::fetch
    fn fetch(&mut self, addr: u32, width: Width) -> Result<u32, Fault>;
}
// Translate::translate and ::translate_first take `&mut dyn Fetch`; Armv8m::reset takes `&dyn ExecutableMemory`.
let word = Transfers::split(addr, Width::W32).read(|t| bus.read(t, || at))?;   // host code
```

The split path takes its transfers through the same `read` and `write`, inlined; the one-transfer path calls
`Bus::read` and `::write` directly ([Changes by the author](#changes-by-the-author)).

**The core** (sim-engine): `Core` moves here from `sim::exec` with the code tracking as a private field:

```rust
#[derive(Debug)]                // as today (C-DEBUG); Clone by hand, below; no PartialEq, as today
pub struct Core<I: Translate, B: ?Sized> {
    pub isa: I, pub state: I::State, pub clock: Clock, pub budget: CycleBudget,
    code: Code,                 // the marks of the halfwords translated, the key of the code; private
    bus: B,                     // last, so that the core coerces to Core<I, dyn ExecutableMemory>; private
}
impl<I: Translate, C: Chip> Core<I, Bus<C>> {
    /// The core on `bus`, no halfword marked, a fresh key.
    pub fn new(isa: I, state: I::State, clock: Clock, budget: CycleBudget, bus: Bus<C>) -> Self;
}
impl<I: Translate, B: ?Sized> Core<I, B> {
    /// The bus the core runs on.
    pub const fn bus(&self) -> &B;
    /// The bus, to change it outside a run. The core forgets what it translated: a fresh key and no mark, so the next
    /// run of any translator flushes its cache, since a change through it is seen by no mark.
    pub fn bus_mut(&mut self) -> &mut B;
}
/// A clone with a bus of its own, a fresh key, and no mark: no translation is kept for it yet.
impl<I: Translate + Clone, C: Chip> Clone for Core<I, Bus<C>>;
// Translator::run(&mut self, core: &mut Core<I, Bus<C>>), as today.
```

`Code`, its `Marks`, and `CodeKey` are private to sim-engine. Two seams in `__private` serve the tests: `marked(&core,
addr)`, read-only, in place of `Soc::marked`, and `write(&mut core, transfer, value)`, the core's write of one transfer
from Rust, the function the helpers call ([The core's own writes from Rust](#the-cores-own-writes-from-rust)).

### The core's own writes from Rust
[code-in-ram.md's Decision 1](code-in-ram.md#decisions) (the human, 2026-12-02) put the marks in the `Soc` so that a
write of the core in Rust, exception stacking later, meets the same test as a translated store. Here every write of the
core passes one function of sim-engine, the core's write: `Code::covers`, then `Bus::write`, over a mark the cold
compare. The translated stores reach it through the helpers. A write of the core in Rust reaches it through a seam
beside `Fetch`, designed and not built, since no such write exists yet:

```rust
pub trait Store {               // sim::exec, beside Fetch: the core's write from Rust
    fn write(&mut self, transfer: Transfer, value: u32, at: Instant) -> Result<(), BusFault>;
}
```

The engine's private object that implements `Fetch` implements `Store` by the core's write, and hands it to the ISA's
code that writes in Rust, as it hands `Fetch` to the translator. The ISA reaches the bus no other way, so such a write
meets the marks without `bus_mut`, which would flush everything. The feature that builds the first such write builds
the trait; the structure of the human, 2026-12-05, replaces code-in-ram.md's Decision 1 ([Decisions](#decisions), 2).

## The hook, or not
With the core the only writer, no hook is needed, and neither is the write's answer: the core tests its own marks
before it writes, by address, and only over a mark peeks before and after.
- **No answer.** A write that leaves the bytes as they were changes no code ([concept](concept.md#code-that-changes)),
  so a change needs the content before the write. An answer after it can't give it: the core would peek before every
  write to an executable target, or flush at every write over a mark, also at each write a `Flash` ignores.
- **No hook.** The marks by address need no route, so the bus doesn't call the core. A hook in the bus's arms (the
  core's marks behind a type parameter of `write`) costs what today's test costs and adds a call into the core to a
  bus that today only the core writes; the prototype without it costs less ([Speed](#speed)).
- **Every writer is covered.** The core's helpers write through the core's test. Host code reaches a core's bus
  mutably only through `Core::bus_mut`, which takes a fresh key; `CortexM` gives out `&Bus` only. So a host write into
  translated code, which today's `Soc::write` tests, still takes effect, by a flush at the next run.

## How it works
```text
 load ──► read<I, C, FORM> ──► I::align ──► Alignment::Aligned(t) ────────► Bus::read(t) ──► arm ──► target
                                         └► Alignment::Split ──► cold: Transfers::read, each t ──┘
 store ──► write<I, C, FORM> ──► I::align ──► One(t) ──► Code::covers(t)? ──no──► Bus::write(t) ──► arm ──► target
                                                            │ yes, cold
                                          peek, Bus::write, peek: changed? ──► fresh key, no mark, changed byte
 translate ──► &mut dyn Fetch ──► the engine's fetch: Bus peek, then Code::mark
 every return to Rust: core's key == cache's? ──► no: flush
```
- **The marks by address: a second view of the description.** The bus's slots are the route's view of `C::TARGETS`,
  which window an address reaches; the core's table is the code's view, where content can be translated from: the
  windows with a `peek`. Both come from the same description through the same cut, `parts`, so no rule of the route is
  copied into the core. `Code::new` cuts each executable window at each 16 MB line with `parts`; in each 16 MB with an
  executable part, one area spans from the lowest first byte of those parts to the highest last byte, a bit per
  halfword, so several windows in one 16 MB share one area and a window across two 16 MB has one area in each. Per
  16 MB the core keeps a flag "a halfword here is marked" and the index of its area. `covers` loads the flag of
  `t.addr() >> 24`, the shift the bus's slot computes too; only over a set flag does it test the bits, as today's
  `covers` does per target. The memory is today's for each chip of one executable window per 16 MB (176 KB for the
  CPU-only machine). No design without the second table costs the same: the only other way to the bits is the route's
  index, which the bus would have to give the core, an engine-only method; the prototype's two arrays of 256 bytes
  (flag, area) cost less than today's per-target test ([Speed](#speed)).
- **The write.** `Code::covers` first: no flag, then `Bus::write`. Over a mark, a cold function peeks, writes, peeks,
  and if the bytes differ takes a fresh key, clears every mark, and sets the context's `changed`. The split's cold
  path writes each transfer through the same function: `noting_change` and `Written` go.
- **The key.** `Core::new`, a clone, `bus_mut`, and a change of code take a fresh one. The engine compares the field
  at each return to Rust, with no `dyn` call; the rest is code-in-ram.md's key check.
- **The helper's pointer.** `Context.space` points to the bus of the core, `Core<I, Bus<C>>`, with the provenance of
  the whole core, in place of its chip; the helper steps back by the bus's offset in the core and projects its fields
  `code` and `bus`, both disjoint from `state`, which `Context.state` points to. The bus at the pointer keeps a load's
  path free of the offset ([Changes by the author](#changes-by-the-author)).
- **The fetch.** The engine's `write()` (lib.rs:433-444) hands the ISA a private `Fetching { code, bus }`, whose
  `fetch` peeks through `dyn ExecutableMemory` and marks: the ISA reaches code only through it.
- **The rare paths** of the core's side, the split, the write over a mark, and the bus fault, stay cold functions of
  the engine as today, calling only `Bus::read`, `::write`, and `peek` ([The frameless helper](#the-frameless-helper)).

## Today, and what it becomes
| Today (sim unless named) | Becomes | Crate |
|---|---|---|
| `Soc<C>` (memory.rs:1013-1016) | `Bus<C>`: `Routes` and the state | sim |
| `Soc::new(state)`, `state()` | `Bus::new`, `Bus::state` | sim |
| `Soc::state_mut()`: a fresh key (:1046) | `Bus::state_mut`, plain; the fresh key is `Core::bus_mut`'s | sim; sim-engine |
| `read(Pieces, Instant)`, `write(Pieces, u32, Instant)` (:1110, :1193) | `Transfers::read`, `::write` with `Bus::read`, `::write` per transfer | sim |
| `read_piece(Piece, Fn)`, `write_piece(…) -> Written` (:1136, :1216) | `Bus::read`, `Bus::write -> Result<(), BusFault>` | sim |
| `peek(addr, width) -> Fault` (:1063) | `ExecutableMemory::peek` of `Bus`, a `BusFault`; reset makes its `Fault` | sim |
| `fetch` (:1077), `marked` (:1085) | the engine's `Fetching`; `__private::marked` | sim-engine |
| `code()` (:1053), `CodeKey` (:812-828) | `Core`'s private `Code`, `CodeKey` private | sim-engine |
| `write_at`'s marks test, `write_marked` (:1299-1340) | the core's test before `Bus::write`, and its cold write | sim-engine |
| `Piece` (:646-679) | `Transfer`, accessors `addr`, `width` | sim (`memory`) |
| `Pieces` (:734-805) | `Transfers`, plus `read` and `write`, in `sim::exec` | sim |
| `Parts`, `Align`, `Fault`, `FaultKind`, `AccessKind` | `Alignment::{Aligned, Split, Refused}` (decision 6), and the others the same, in `sim::exec` | sim |
| `Written` (:830-838) | deleted | |
| `Code` trait (:496-511), `impl Code for Soc` (:1343-1355) | deleted: `Fetch` for the translator, `ExecutableMemory` for reset and the engine's `dyn` | sim |
| `Marks` per target, `Routes.arm_marks`, `.more_marks`, `.code` (:840-949) | `Marks` by address in the core's `Code`; `Routes` keeps windows and slots | sim-engine; sim |
| `Routes` (:897-981) | private to the bus | sim |
| `Window::regions` (:560-564), private | `parts(base, size)`, a crate interface: the bus's slots and the core's marks | sim |
| `sim::Core` (exec/mod.rs:23-34), its pub `soc` | `sim_engine::Core`, `Core::new`, private `bus` with `bus()`, `bus_mut()` | sim-engine |
| `noting_change`, `reach_pieces` (native.rs:414-462) | deleted: the split writes each transfer through the core's test | sim-engine |

## Where the callers move
At 3386e0c41; "tests" lists other authors' files, which the author drafts uncommitted and the lead commits.

| Caller | Today | Becomes |
|---|---|---|
| the helpers | native.rs:505-560 (`read_piece` :524, `write_piece` :553), `split` :466-482, `entered` :490-498 | `Bus::read`, the core's write, cold paths of the helper's arguments; `entered` gives `(context, code, bus)` |
| the engine | lib.rs:269 `run`, :392-403 `check` (`core.soc.code()`), :433-444 `write`, :612 `space`, `dyn Code` at 18 signatures | `Core<I, Bus<C>>`; `core.code` direct; `Fetching`; `&raw mut *core`; `Core<I, dyn ExecutableMemory>` |
| the ISA | memory_map.rs:4, :29-40; translate/mod.rs:75, :338-447 (`fetch` :444-447), :618-651; reset.rs:3, :29-39; lib.rs:30 | `sim::{Alignment, Transfers, …}`; `&mut dyn Fetch`; reset on `&dyn ExecutableMemory` |
| the `Translate` trait | sim exec/block.rs:32, :183-204 (`align`, `translate`, `translate_first` and their docs naming `Code::fetch`) | `&mut dyn Fetch` |
| the engine's docs | cache.rs:139 (`sim::memory::CodeKey`); lib.rs:16-20 | the core's key, private |
| ISA tests that translate directly | translate/tests.rs:197, :219, :224, :227, :971; tests/carry.rs:53; tests/stops.rs:81; tests/stops/allocations.rs:38; tests/less_code.rs:51; tests/flag_words.rs:500-501; runs/mod.rs:133 (`form`) | a test `Fetch` of the ISA crate's tests, `Recorder`: it peeks a `&Bus` and records each address it fetched, no mark |
| the marks read inside the ISA crate | translate/tests/flag_words.rs:504-507 (`soc.marked`) | the `Recorder`'s addresses: `__private::marked` takes a core and can't serve a translation without one |
| `CortexM` | lib.rs:45, :126, :136, :164, :182, :185, :261-262; testing.rs:156 | `Core<Armv8m, Bus<C>>`, `new(…, bus, …)`, `bus() -> &Bus<C>` |
| `CortexM::soc()` | breakpoints.rs:157; tests unit end_to_end:181, :215 (oracle), main:142, run:222; benchmarks harness:53, :65, code_in_ram:65 (oracle); sim-model-bench tests unit path:94, benchmarks main:147 (oracle) | `bus()` |
| the examples | sim-model-cortex-m examples/shared halt.rs:14, results.rs:17 | `core.bus().peek`, `core.bus().state()` |
| `Soc::new`, `Soc::<X>`, `Soc<X>` | 255 lines in 49 files, product and tests | `Bus::new`, `Bus<X>` |
| `Core { … }` literals | 28: cortex-m lib.rs:185; engine lib.rs:51, :934; tests unit code:72, forms:231, conditions:125, helper:117, instants:117, main:250, stops:49, :126, :1020, stops/kept:64, :169, wide:51, :248; props cases:467, flags:228, programs:89, carry:267; compile core_of_another_chip:25; ISA lib.rs:33, runs/mod.rs:113, translate/tests/flag_words.rs:317, tests/unit main:180, align:235, isa/main:734 (oracle, type line); vectors reads.rs:165 | `Core::new(isa, state, clock, budget, bus)` |
| `core.soc` | 75 uses in 37 files (lib.rs:393, :439, :612, :918; the rest tests, among them `core.soc = …` at one_code:29, allocations:29, edges:140, main:379, :523, :557, reset:91, stops:135, :537) | `core.bus()`, `*core.bus_mut() = …` |
| `Pieces::split` with `Soc::read`/`::write` | engine tests programs:110, code:274, stops:112; ISA runs/mod.rs:98, tests main:209, :215, isa/main:585 (oracle); bench tests main:62, :97; cortex-m breakpoints:145-148, machine:63-78; test-support routes:139; vectors reads:92; sim tests code:81, :271, models:23, pieces (15), route (10), wide (8) | `Transfers::split(…).read(&mut \|t\| bus.read(t, \|\| at))`, and `.write` |
| `read_piece`, `write_piece`, `Written` | ISA tests align:64; sim tests pieces:482-579, wide:243-248 | `Bus::read`, `::write`; the `Written` claims go ([Tests](#tests-that-decide-done)) |
| `fetch`, `marked`, `code()` | sim tests code (14 fetches, 4 marks, 8 keys), pieces:577, :587, wide:169-240 | sim-engine tests through `__private::write`, `__private::marked`, and the flush count ([Tests](#tests-that-decide-done)) |
| `state_mut()` | engine tests helper:203, wide:182; ISA isa/main:650 (oracle); test-support routes:145; sim tests code, models, pieces, route, wide | `bus_mut().state_mut()` on a core; `Bus::state_mut` on a bus |
| `Soc::peek` | reset.rs:38-39; bench tests main:75, :79; cortex-m harness:53 (oracle), end_to_end:221, :225 (oracle), run:222; sim tests code, models, wide | `ExecutableMemory::peek`, a `BusFault` |
| the compile tests | sim tests/compile chip_compare_two_chips, chip_state_of_another_type; engine core_of_another_chip | `Bus<…>`; their `.stderr` |

## Invariants
- Instants, transfers and their order, faults at the access's address, values masked both ways, and changes of code:
  the same functions, tested by the same tests. Determinism: nothing new; the key's counter stays unobserved.
- **Marks and key:** every write of the core passes `Code::covers`; a change of code, `Core::new`, a clone, and
  `bus_mut` take a fresh key; nothing else gives `&mut` to a core's bus.

### Invariants not enforced by types
- **`marks-cover-cache`** goes: the ISA reaches code only through `&mut dyn Fetch`, whose one implementation, private
  to sim-engine, marks what it reads into the core whose key the cache takes; cache, marks, and key share one crate.
- **`space-is-the-chip`** becomes **`space-is-the-core`**: `Context.space` points to the bus of the `Core<I, Bus<C>>`
  being run, of the helpers' `I` and `C`, with the core's provenance. Same sites, same reason, same tests (two chips
  interleaved under memcheck, the compile test).
- **`route-index`**, **`description-sorted`**, and **`even-ends`** stay with the bus; `even-ends` also keeps one
  transfer's halfwords in one word of the core's bits. Feature 13 retires `route-index` and `description-sorted`
  ([route.md](route.md#invariants-not-enforced-by-types)).

## Tests that decide "done"
- **Oracle tests:** as listed; no data, count, or assertion changes.
- **New**, the author's first commit where they compile against today's interfaces: two executable windows in one 16
  MB, each marked by a fetch and each changed by a write (the prototype's gap: three of code.rs fail on it); a window
  across two 16 MB, marked and changed on each side of the line; `parts` of a window inside one 16 MB, across two, up
  to 2^32, and empty; a host write through `bus_mut` into translated code runs the new code at the next run; a clone
  and `bus_mut` flush a shared translator once; a split store whose first transfer changes code and whose second faults
  flushes once; `Transfers::read` and `::write` assemble, mask, and stop at the core's fault, one test per arm of their
  one instance; the bus's `peek` as `ExecutableMemory`.
- **Compile tests:** a `Core { … }` literal outside sim-engine, and `core.bus = …`: the bus changes only through
  `bus_mut`.
- **Coverage:** `Code`, `Marks`, and `Transfers` aren't generic; `Bus::read` and `::write` keep `Wide`'s one instance
  ([chip-type.md](chip-type.md#coverage)); the core's write and its cold paths take `Wide` in sim-engine's
  tests/unit/wide.rs, as the helpers do today.
- **Claims that go:** `Written` per way to a target (wide.rs:245-248, pieces.rs:485): the core's flush count in
  sim-engine's tests says it.
- **Mutations the author reports:** `covers` without its flag; the area index of the wrong 16 MB; `parts` that doesn't
  cut at the 16 MB line; `bus_mut` without the fresh key; the split's transfers written past the core's test.
- The allocation tests pass unedited but for types; the marks are allocated in `Core::new`.

**code-in-ram's tests in sim tests/unit/code.rs**, one by one. A moved test goes to sim-engine's tests/unit/code.rs on
the same chip of flash, RAM, and a data target without `peek`; its verdict comes from the core's seams: it fetches
through a translated block, writes through `__private::write`, the core's write that the helpers call, reads marks
through `__private::marked`, and reads a change of code as the flush of the next run (`__private::stats`).

| Test (line) | Becomes | Verdict from |
|---|---|---|
| `ram_s_peek_equals_its_read_at_each_width_at_its_first_and_last_offset` (:94) | kept in sim: a model's test | `Ram` |
| `a_fetch_marks_the_halfwords_it_read_and_a_peek_none` (:114) | moved: a translated block's halfwords marked, `ExecutableMemory::peek` of the bus none | `marked` |
| `a_fetch_that_reads_nothing_is_a_bus_fault_and_marks_nothing` (:131) | moved: a run whose pc lies in the data target ends in a fetch's bus fault, no mark | `RunEnd::Fault`, `marked` |
| `a_write_beside_a_marked_halfword_keeps_the_key` (:154) | moved | no flush |
| `a_write_of_the_same_bytes_keeps_the_key` (:166) | moved | no flush |
| `a_write_that_changes_a_marked_halfword_changes_the_key` (:177) | moved: each width and each transfer of an unaligned word | one flush |
| `a_write_to_the_flash_over_a_mark_keeps_the_key` (:197) | moved | no flush |
| `a_change_clears_every_mark_and_every_flag` (:207) | moved | `marked` false at every address |
| `a_clone_and_state_mut_take_a_fresh_key_and_equality_ignores_it` (:223) | split: the bus's equality of states stays in sim; a clone and `bus_mut` flushing once move | `==`; one flush |
| `a_refused_write_over_a_mark_is_a_bus_fault_and_keeps_the_key` (:262) | moved | `BusFault`, no flush |
| `a_window_based_at_2_modulo_4_breaks_even_ends` (:314), `test_routes!` of `AT_0_MOD_4` (:311) | kept in sim: the description's and the route's | the windows |
| `a_word_beside_a_word_of_the_marks_changes_the_key_where_it_changes_a_marked_halfword` (:327) | moved. Its premise, halfwords 63 and 64 of the window in two words of the bits, holds while the bits start at the window's base: the area of its 16 MB starts at its one executable window's base, so offset 126 is still bit 63. A case of an area based below the window, a second window lower in the same 16 MB, joins it | one flush or none per case |

## Speed
Prototype `feature-12-draft-proto` (25ee2c5c5): the bus's `write_piece` without marks, the marks by address beside it in
the `Soc` as the core will hold them, tested before the write by `write_tracked`, which the write helper calls. `./x
bench` against 3386e0c41's `bench/numbers.toml`, host instructions saved per access (the accesses of
[instant.md](instant.md#speed); `membench-code`'s as `membench-system`'s 3 244 k,
[code-in-ram.md](code-in-ram.md#speed)):

| CoreMark | `embench-statemate` | `membench-arrays-dot` | `membench-registers-poll-short` | `membench-code` |
|---:|---:|---:|---:|---:|
| 2.58 | 9.74 | 1.05 | 1.13 | about 2.5, an estimate |

Over all 55 windows -4.38 %, every one lower (-14.46 % `embench-statemate` to -0.02 % `membench-registers-poll-long`);
`generated` equal on all 55. The benchmark tests pass with their stored cycles, among them code-in-ram's firmware; the
unit tests of sim, the engine, the ISA, and both models pass but three marks tests of two windows in one 16 MB, which
the prototype doesn't merge (the trybuild tests weren't run). `membench-code`'s number divides by another benchmark's
accesses, so it is no target.

Unmeasured: the key compared without a `dyn` call (saves), `Core`'s layout, and the split's `dyn` call per transfer
(cold). Targets: every window at or below 3386e0c41's, `generated` equal, and on each of CoreMark,
`embench-statemate`, `membench-arrays-dot`, and `membench-registers-poll-short` at most 1 per access short of the
prototype's; a step that misses goes to the lead. `embench-statemate`'s 9.7 is likely layout ([Risks](#risks)).

## The frameless helper
Done by feature 13 ([route.md](route.md#how-it-works)): the tail calls to `read_unaligned` and `write_cold`, and the
route a comparison tree with no rare path in the bus. The rest of this section is the plan it started from.

The next feature (`A-frameless-helper`, [ideas](../../backlog/ideas.md)) takes the helper's frame away: today the
`Alignment` that `I::align` returns by memory keeps 0x50 bytes and five pushes. It reshapes the rare paths and measures
them (the lead, 2026-12-05); this feature only adds no engine-only method of the bus, so that every rare path of the
core's side can call `Bus::read`, `::write`, and `peek` alone. The bus's own rare path, no arm's target (the bisection,
no window), stays one cold call inside `Bus::read` and `::write`; whether it costs a frame once its shape changes is
that feature's measurement.

## A second master
Designed for, not built. A DMA issues transfers through the same `Bus::read` and `::write`. Two things change then:
- the bus leaves `Core`: the machine owns it, `Translator::run` takes it beside the core, and the DMA's turn gets it
  too. Its model lives in `C::State`, which the bus holds, so the framework, not the model's own call, makes the
  DMA's transfers;
- its writes into translated code reach the core's marks: either the bus gains the hook then, a type parameter of
  `write` called in the arms of executable targets with the core's `Code` behind it (feature 11's per-arm test, about
  2 per write), or the machine routes the DMA's writes through the core's write. The human decides then; the targets
  and the transfer don't change. A debug port is a master the same way ([concept](concept.md#executable-memory)).

## Steps
Each compiles, passes `./x check`, and is measured on the four benchmarks; the lead squashes them.
1. The new tests that compile against today's interfaces (two windows in one 16 MB, a window across two).
2. `parts`, `Transfer`, `Transfers` with `read` and `write`, and the move of `Parts` as `Alignment`, `Align`, `Fault`,
   `FaultKind`, and `AccessKind` to `sim::exec`; the host callers on `Transfers`.
3. `Bus<C>` with `read`, `write`, and `ExecutableMemory`; `Core` in sim-engine with `Code`, `new`, `bus`, `bus_mut`;
   `Fetch`, the ISA tests' `Recorder`; the core's write; every call site. One step: a core without its marks or a bus
   with them half way isn't compilable without a second mechanism.
4. `split.py`'s ranges, `bench/numbers.toml`, the docs.

## Alternatives rejected
- **A hook in the bus's write**, the core's marks behind it: today's cost per write, and the bus calls into the core
  for one writer. It stays the way for a second master.
- **The write's answer** (the target and offset an executable write reached): no content before the write
  ([The hook, or not](#the-hook-or-not)).
- **The marks in the translator**: a core run by two translators, or whose bus a test replaces, misses changes the
  other made; the key would then have to live in the bus.
- **A content key in the bus** (fresh at `new`, a clone, `state_mut`) with `Core`'s bus a pub field: a host write
  transfer into translated code between runs goes unseen, a named invariant in place of a type.
- **`Core` kept in sim, the tracking in `sim::exec`**: `Code` and `CodeKey` would be pub items of sim that only the
  engine uses; in sim-engine they are private.
- **Marks per target in the core**: the core would need the route's index from the bus, an engine-only method.
- **A value instant** in place of the closure: feature 10 measured the closure's step at +1.5 / -1.1 / +2.2 / -2.8 per
  access ([chip-type.md](chip-type.md#speed)); one form per direction keeps the measured one, and host code writes `||
  at`.

## Risks
- LLVM's choices: the prototype's savings, `embench-statemate`'s most of all, rest on layout once the write's arms carry
  no index and no marks; a later change can undo them without a failed test. `./x bench` is the check.
- A chip whose data and executable windows share 16 MB pays the bits' test on each data write once code there is
  marked (a U585's SRAM1 to SRAM3 as separate targets); today the flag is per target. soc-boot measures it on its
  description.
- Step 3 is wide: about 50 files, mostly types and `core.soc`; the diff read checks assertions by `git diff -w`.
- A test that changes a core's bus between runs flushes at the next run through `bus_mut`: cost only, no observation.
- `space-is-the-core` casts to the core generic over `I`; the field projections keep `state` out of the reference.

## Mechanisms added, each with what it replaces
`Bus<C>`: `Soc<C>` less its marks and key. `Transfer`: `Piece`. `parts`: `Window::regions`, now shared by the bus's
slots and the core's marks. `Transfers::read` and `::write`: `Soc::read`, `::write`, `reach_pieces`, and
`noting_change`. The core's `Code`, marks by address: `Routes`' marks and key, `Marks` per target, `write_marked`, and
`Written`. `Fetch`: `Code::fetch`; the ISA tests' `Recorder`: `Soc::marked` inside the ISA crate. `ExecutableMemory` for
`Bus`: `Soc::peek` and `Code::peek`. `Core::new`, `bus`, `bus_mut`: `Core`'s pub `soc` and `Soc::state_mut`'s fresh
key. `__private::write`: the sim tests' `Soc::write` over a mark.

## What it deletes
`Written`; the `Code` trait and its impl; `Soc::fetch`, `::marked`, `::code`, and `read` and `write` over pieces;
`noting_change` and `reach_pieces`; `Routes.arm_marks`, `.more_marks`, and `.code`; the per-target `Marks`; the
invariant `marks-cover-cache`; the `dyn` call of the key check.

For the lead, [concept.md](concept.md): "The helper" and "Code that changes" say "the core" where they say the chip or
the `Soc` for the marks; the diagram's "lookup" is the bus. [code-in-ram.md](code-in-ram.md) and
[chip-type.md](chip-type.md) are records of built features: a line "reshaped by feature 12" at their marks, their
Decision 1 of code-in-ram, and `Written`. memory.rs's, native.rs's, and sim-engine's lib.rs's docs change with the code.

## Decisions
The human's, 2026-12-05: 1 to 5 as the draft recommended; 6 with the name and the third case the human chose.
1. **No hook, no answer.** The core tests its own marks before its write; the bus calls nothing of the core. Replaced
   by feature 14 ([code-tracking.md](code-tracking.md#decisions)): the bus answers the id of a target with `peek` that
   accepted the write, and the core tests its range of that target after the write.
   Recommended. Why: one writer, no route needed by address, -4.38 % over the 55 in the prototype; the hook waits for a
   second master.
2. **The code tracking in `Core`, in sim-engine, its bus private** behind `Core::new`, `bus`, and `bus_mut`, which
   takes a fresh key; the core's writes from Rust later through `Store` beside `Fetch`. This replaces
   [code-in-ram.md's Decision 1](code-in-ram.md#decisions), the marks in the `Soc`: its reason, the core's own writes
   in Rust meeting the test, holds through `Store`. Recommended. Why: every writer covered by type, a host write
   included; `Code` and `CodeKey` private to the crate that uses them; 28 literals and 75 uses of `core.soc` change.
3. **The marks by address**, a second view of the description beside the route's, cut by the one function `parts`: a
   flag and an area per 16 MB, the bits of each area's executable parts. Recommended. Why: no route from the bus;
   equal memory and cost for every chip today; no design without the table found at equal cost. Replaced by feature
   14 ([code-tracking.md](code-tracking.md#decisions)): one translated range per target; the marks, their flag and
   areas, and `parts` are gone.
4. **The names**: `Bus`, `Transfer`, `Transfers`, `Fetch`, `parts`; `Alignment`, `Transfers`, `Align`, and the faults in
   `sim::exec`. Recommended. Why: the human's terms, one term per concept, the core's items beside `Translate::align`.
5. **The instant as a closure** in the one `read` and `write`, for host code too. Recommended. Why: feature 10's
   measured form; host code writes `|| at`.
6. **`Parts` stays, as `Alignment`** (the human, 2026-12-05, in place of the name `Parts`), `Translate::align`'s answer:
   `Aligned(Transfer)`, one bus transfer; `Split(Transfers)`, an unaligned access the ISA allows, two or three aligned
   transfers; `Refused(FaultKind)`, the ISA's fault (`UNALIGN_TRP`, an unaligned `LDRD`, `LDREX`, or `LDM`), so
   `Transfers` carries no fault. It exists for feature 8's one-transfer path ([slow-path.md](slow-path.md#decisions),
   1), but it is the ISA's verdict a load/store unit makes too, and its other form, the engine's own test, puts the
   ISA's knowledge into the engine at equal cost (0 / 0 / +0.6 / 0 per access, feature 8). The shape of a split that
   the ISA stops after some transfers (Device memory) is the human's, 2026-12-05, option A of the author's question:
   `Split { transfers, then: Option<FaultKind> }`, the fault beside the transfers; a stop at the first transfer is
   `Refused`. The other option was a fourth case, `Stopped(Transfers, FaultKind)`.

## Changes after the design read
The lead's findings (2026-12-05), each rewriting the section it names:
- The marks' table is a second view of the description, cut by `parts`, a crate interface the bus's slots share; the
  rule per 16 MB part; no design without the table at equal cost ([How it works](#how-it-works),
  [Interfaces](#interfaces), Decision 3).
- The core's writes from Rust reach `Code::covers` through `Store` beside `Fetch`, designed, not built; the replaced
  Decision 1 of code-in-ram goes to the human ([The core's own writes from Rust](#the-cores-own-writes-from-rust),
  Decision 2).
- `Transfers::read` and `::write` take `&mut dyn FnMut`: one instance ([Interfaces](#interfaces)).
- The callers: the ISA tests that translate through a `Recorder`, the marks read in the ISA crate, `CortexM::soc()`,
  the `Translate` trait, cache.rs's doc ([Where the callers move](#where-the-callers-move)).
- code-in-ram's tests of sim tests/unit/code.rs one by one, with the seams of their verdicts
  ([Tests](#tests-that-decide-done)).
- The rare paths on the helper's arguments are feature 13's, which measures them: their step and the draft's Decision
  6 are dropped; this feature adds no engine-only method of the bus ([The frameless helper](#the-frameless-helper)).
- The four benchmarks of the target named; `membench-code`'s number an estimate ([Speed](#speed)).
- `Core`'s derives and `bus_mut`'s doc ([Interfaces](#interfaces)); the Decision on `Parts`.

## Changes by the author
The author's departures, each measured with `./x bench` against 3386e0c41 on the four benchmarks of the
[targets](#speed); the lead accepted the first two (2026-12-05), the others are for the diff read.
- **`until` answers a `Result`**, `Ok((transfers, then))` or `Err(kind)`, and the ISA's `align` makes the `Alignment`
  of it inline. With an `Alignment` from its cold call, the compiler merged that call's possible `Aligned` into the
  aligned path and lost the transfer's width as a constant: +26 % Rust over the 55. The cases stay option A's.
- **`Transfers::read` and `::write` generic and inlined**, in place of `&mut dyn FnMut`: `membench-arrays-dot` reads
  unaligned data, 33 903 split reads of its 215 249 accesses, so the split path is hot there. Its window: `dyn` 35.92 M,
  generic 34.83 M, the split's transfers handed by reference 34.59 M; 3386e0c41's 34.12 M.
- **`Context.space` points to the core's bus**, with the core's provenance, in place of the core: with the core at the
  pointer, each load computed the bus's offset, one instruction per load (`membench-registers-poll-short` +0.9 M).
- **The core's cold write takes the transfer and the value apart**: as a tuple they went by memory, three stores on
  every write's path.
- **The split is a function per direction, generic over the chip alone** (`split_read`, `split_write`), and the core's
  write sets the context's `changed` itself: a branch in code generic over the form ran only in some forms' instances,
  which the coverage's best single instantiation counts as uncovered. `membench-arrays-dot`'s window 34.43 M, in place
  of 34.36 M with the split per form.

Measured at the feature's tip, host instructions saved per access against 3386e0c41:

| CoreMark | `embench-statemate` | `membench-arrays-dot` | `membench-registers-poll-short` | `membench-code` |
|---:|---:|---:|---:|---:|
| 2.39 | 9.64 | -1.42 | 0.93 | 1.45, information |

Over all 55 windows -3.78 % (Rust -6.82 %), `generated` equal on all 55; every window at or below 3386e0c41's but
`membench-arrays-dot`'s, +0.90 %, which misses its target (at most 1 per access short of the prototype's 1.05): its
split reads cost more than today's `Soc::read` over pieces, the `Alignment` of the cold path copied into the helper and
the core's fault after the transfers. The human accepted it (2026-12-05), and approved the six `draft:` commits of the
other authors' tests.

## Commits not kept
The commits this note names that neither main nor memory-access holds (3386e0c41 and 25ee2c5c5) were prototypes, spikes,
baselines, or states before a rebase; they weren't kept, and the numbers here stand.

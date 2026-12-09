# Feature 14: code tracking by the target's answer

Status: built, on memory-access; agreed by the human (2026-12-05, [Decisions](#decisions)); its design read's
findings are in ([Changes](#changes-after-the-design-read)). Milestone:
[memory-access](README.md). It builds on feature 13's route ([route.md](route.md)) and replaces the code tracking that
feature 5b built ([code-in-ram.md](code-in-ram.md)) and feature 12 moved into the core ([bus.md](bus.md)). The code it
cites is c2b35af76's with feature 13 as route.md describes it. Evidence, none of it merged: the studies' reports and result tables
are in [spikes/data/](spikes/data/); their prototypes and spikes (the branches and commits named below), scripts, and
logs weren't kept, and the numbers here stand:
- the code tracking study, [codetrack.md](spikes/data/codetrack/codetrack.md): the prototype
  `codetrack` (66ce55e4a) on `route-maps-c`, with the write's answer handed to a closure (`Bus::write_seen`), the drafts
  of the other authors' tests (563944bea), and the reference note `memory-map.md`;
- the first prototype of the returned answer, `proto-f14-answer` (823dc0eb3), and three shapes on it,
  `spike-f14-s1` (088ba3da9), `spike-f14-s2` (e1a6010b8), and `spike-f14-s3` (e59dc13f4); tables in
  [n1314/tables.md](spikes/data/n1314/tables.md);
- the answer spike, [answer-spike.md](spikes/data/answer-spike/answer-spike.md): the shapes `x1`, `x1b`,
  `x2`, and `x3`; `x1b` (`spike-f14-x1b`, 566179fa1) is this design; its tables in
  [answer-spike/as/tables.md](spikes/data/answer-spike/as/tables.md).

Oracle tests: as [feature 13's](route.md), at feature 13's commit.

## Goal
A write's answer says what the core needs to know of code: a target either accepts a write, taking its value in, or
ignores it, leaving its content as it was. The core keeps, per target, the range of the bytes the translator read code
from, and an accepted write into that range discards the translated code. No marks by address, no 16 MB flag, no test
before the write, no peek before and after it. Whether code may run at an address is the ISA's, by region; `peek` only
says that content can be read ahead. RAM and flash leave sim for sim-model-bench, with the CPU-only machine, and the
ELF loader only parses. Done when:
- `WriteResponse` is the enum and `ExecutableMemory` is `Peek`, their docs word for word as agreed
  ([Public API](#public-api));
- `Bus::write` answers `Result<Option<TargetId>, BusFault>`, one `u16` (a `const` assertion), `Some` where a target
  with `peek` accepted the write;
- the core's marks, their 16 MB flag and areas, `parts`, `Code::covers`, the cold compare, and the rule "a write of the
  same bytes changes no code" are gone ([What it deletes](#what-it-deletes));
- `Ram` and `Flash` are items of sim-model-bench, not of sim; the CPU-only machine and its runners live there too;
  `sim::elf` parses and hands out segments, and the machine's constructor fills its own models
  ([RAM, flash, and the loader](#ram-flash-and-the-loader));
- `specs/hardware/cortex-m33/ref/memory-map.md` holds the default map's XN regions and the faults of a fetch;
- the [targets](#speed) hold, `generated` and the guest cycles are equal, and `./x bench --write` wrote
  `bench/numbers.toml` anew;
- the oracle tests pass with their data and assertions unedited; only lines that name `ExecutableMemory`, `Ram`,
  `Flash`, or the CPU-only machine's path change, and the one assertion the human approved
  ([Decisions](#decisions), 11);
- `./x gate` passes, and the engine's tests pass under memcheck with `--smc-check=all`, since `native.rs` changes.

Out: a flash controller that programs, and a "these bytes changed" path for a change made without a write to the
memory ([Open points](#open-points)); a helper that stores bytes into a model (maybe after the access optimizations,
which may change how RAM and flash are defined); a `Poke`; GDB; a second master.

## Public API
**`WriteResponse`** (`sim::memory`), in place of the struct, `WriteResponse::new()`, and its `Default`; the text the
human approved, adapted to the enum:

```rust
/// A target's answer to a write that it takes: accepted, or ignored.
///
/// A target accepts a write whose value it takes in: RAM always, a register that changes with it. It ignores a write
/// that changes nothing it holds: a flash outside programming, a read-only register. Either answer completes the write
/// for the core; it sees no fault. A write the target refuses is a [`BusFault`] instead.
///
/// The answer is a promise about the target's content: a write it ignores leaves every byte its [`Peek::peek`] gives
/// as it was. Code translated from the target's bytes stays valid across an ignored write; an accepted write into the
/// bytes translated discards that code, whether or not the bytes changed.
///
/// ```
/// use sim::memory::WriteResponse;
///
/// assert_ne!(WriteResponse::Accepted, WriteResponse::Ignored);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WriteResponse {
    /// The target took the value in.
    Accepted,
    /// The target left its content as it was.
    Ignored,
}
```

**`Peek`**, the name the human chose for `ExecutableMemory`, its text as drafted and agreed (Decision 8), with the
bus's byte lanes in place of "little-endian" (Decision 10):

```rust
/// Content read ahead: the bytes at an offset, with no instant and no side effect.
///
/// A translator reads code ahead of the run through it, so a target that has it can be fetched from where the core's
/// memory map lets it execute; it says nothing more about execution.
pub trait Peek {
    /// The value of `width` at `offset`, zero-extended, in the bus's byte lanes: the byte at `offset + k` is the
    /// value's bits 8k to 8k + 7.
    ///
    /// # Errors
    /// A [`BusFault`] where there is no content.
    fn peek(&self, offset: u32, width: Width) -> Result<u32, BusFault>;
}
```

**`MemoryMapped::write`**, as drafted and agreed: "Writes the low bytes of `value`, of the access's width, at
`access`: [`WriteResponse::Accepted`] where the target takes the value in, [`WriteResponse::Ignored`] where its content
stays as it was." The `# Errors` line stays; the trait's example: the timer's counter write `Ignored`, its reload
`Accepted`.

**The byte lanes** (Decision 10): every text that says "little-endian" of a value on the bus says the lanes instead:
`MemoryMapped::read` and `::write`, `Access`, `Bus::read` and `::write`, `Transfers::read` and `::write`
(exec/access.rs:208), and `Peek::peek`, each "the byte at offset
`k` of the access is the value's bits 8k to 8k + 7". The convention is the bus's; a big-endian core swaps the bytes in
its own load and store.

**`Ram` and `Flash` leave the public API** (Decision 8): sim's examples that build one (the module example of
`sim::memory`, the `MemoryMapped` and `Peek` examples) define a small model of their own. **`WriteResponse`'s
`#[non_exhaustive]`** means a model's author constructs one of the two answers and a match outside sim needs a wildcard
arm; the core matches it inside sim.

## Interfaces
Crate interfaces (sim, `sim::memory`):

```rust
/// The most targets a chip's description has: the length of the bus's tree, of the ids, and of the core's ranges.
pub const MAX_TARGETS: usize = 512;

/// A target of a chip's description, by its index there: what the bus answers for a write that a target with `peek`
/// accepted, and what a fetch's address names. Only sim makes one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TargetId(Index);                       // Index: a private #[repr(u16)] enum of the values 0 to 511
impl From<TargetId> for usize { /* the index */ }
impl TargetId {
    /// The target of `C` whose window holds `addr`, by the bus's tree; none outside every window.
    pub fn holding<C: Chip>(addr: u32) -> Option<Self>;
}

// compile-time: the whole answer is one u16, its None and Err in Index's niches (512, 513)
const _: () = assert!(size_of::<Result<Option<TargetId>, BusFault>>() == 2);

impl<C: Chip> Bus<C> {
    /// Writes ...; `Some` with the target's id where a target with `peek` accepted the write, `None` where it ignored
    /// it or has no `peek`.
    ///
    /// # Errors
    /// A [`BusFault`] where no window holds the transfer or its target refuses it.
    pub fn write(&mut self, transfer: Transfer, value: u32, at: impl Fn() -> Instant)
        -> Result<Option<TargetId>, BusFault>;
}
// Transfers::write<T>(self, value, write: impl FnMut(Transfer, u32) -> Result<T, BusFault>) -> Result<(), Fault>:
// generic over the answer, so host code's `|t, v| bus.write(t, v, || at)` stays as it is.
```
`Index` and its table `ALL: [Index; MAX_TARGETS]` are a source file generated once and committed,
`crates/sim/src/memory/index.rs` (the spike's has 523 lines), with no currency test (the human, 2026-12-05): a
`const` assertion beside it, `Index::I511 as usize + 1 == MAX_TARGETS`, fails the build until the file and the limit
agree. The file's first comment says how it was generated, so a change of the limit regenerates it once. A
`macro_rules!` can't name 512 variants without writing them out. There is no
`TargetId::new`: the leaf's id is the constant `Leaf::<C, N>::ID = TargetId(ALL[INDEX])`, written in the `const` item
beside its target (route.md), so no `const fn` runs only in constants. `TargetId::holding` is not a method of `Bus`: it
is a function of the chip's type, the tree with a visitor that answers `Leaf::<C, N>::ID`, and it reads no state.
`MAX_TARGETS` replaces route.md's 512 in its assertion; the author of this feature makes that edit.

`Target.peek`'s doc: "The content at an offset read ahead without side effects, if the target gives it: what a fetch
reads." The type alias `Peek<S>` (memory.rs:467), a crate interface, would share the trait's name: the field's type is
written out as `read`'s and `write`'s are, and the alias goes. `parts` goes.

Private (sim-engine): `Code { key, ranges: [Range; MAX_TARGETS], holding: fn(u32) -> Option<TargetId> }`;
`Range { lo, len }`, `lo` rounded down to a word, and `Range::holds(addr)`; `Code::holds(id, addr)`,
`Code::widen(id, addr, width)`; `wiped`, the tail-called end of a write that discards code. `Fetching` sees only
`dyn Peek`, so `Code::new::<C>` keeps `TargetId::holding::<C>` from the generic `Core` in `holding`, called at
translation time only.

Added by the author with the lead's approval ([Changes by the author](#changes-by-the-author)): `CpuOnly::load(&mut
self, &Firmware) -> Result<(), MachineError>` (sim-model-bench), the constructor's placement, which a test calls to see
the models after an error; `Alignment::transfers(self) -> Result<(Transfers, Option<FaultKind>), FaultKind>` (sim), "an
aligned access is one transfer", in place of native.rs's private `transfers`.

### RAM, flash, and the loader
RAM and flash are concepts every chip has, but their behavior differs per chip: the U585's flash ignores a store,
another chip's may fault or program. So sim keeps the interfaces, `MemoryMapped` and `Peek`, and no model. The human
put the models in sim-model-bench (Decision 8, after the design read).

**The structure.** sim-model-bench depends on sim-model-cortex-m's `testing` CPU-only machine today, and that machine
needs the models: with the models in sim-model-bench, that is a cycle of normal dependencies. So the CPU-only machine
moves into sim-model-bench too, and the `testing` feature of sim-model-cortex-m goes:

```text
 sim ◄── sim-engine ◄── sim-isa-armv8m ◄── sim-model-cortex-m ◄── sim-model-bench
  ▲                                                                memory: Ram, Flash, range, array, set, load, store
  │                                                                cpu_only: CpuOnly, TestMachine, machine, MachineError
  │                                                                machine: BenchMachine; examples profile, bench,
  │                                                                          bench-machine-profile, bench-machine
  └── dev-dependency on sim-model-bench: sim, sim-engine, sim-isa-armv8m, sim-model-cortex-m, sim-vectors
```

- **Normal dependencies**: sim-model-bench on sim, sim-engine, sim-isa-armv8m, and sim-model-cortex-m without a
  feature; nothing depends on sim-model-bench. sim-test-support stays a dev-dependency only, so its
  `#[global_allocator]` reaches no benchmark binary.
- **Dev-dependencies on sim-model-bench**, each a dev cycle, which Cargo allows: sim, sim-engine, sim-isa-armv8m,
  sim-model-cortex-m, and sim-vectors, for the tests that build a `Ram` or a `Flash` or run the CPU-only machine.
- **Which tests see a second copy.** An integration test (a crate's `tests/`) links the crate's library, the same copy
  sim-model-bench links: one copy. A unit test in a crate's own `src/` is built from a test copy of the crate, and
  sim-model-bench links the library copy beside it. Three such modules use the models: sim-isa-armv8m's
  src/translate/tests.rs and tests/flag_words.rs, sim-model-cortex-m's src/breakpoints.rs, and sim-vectors'
  src/rules/reads.rs (no cycle there). They use `Ram` and `Flash` only through sim's traits, and sim is one copy, so
  no type of the crate under test crosses: they compile. sim-isa-armv8m and sim-model-cortex-m already dev-depend on
  crates that depend on them (sim-engine, sim-model-cortex-m), so the second copy is no new kind of build.
- **`test_routes!` and `Wide`** (sim-test-support) are macros that name `::sim::memory::Ram` in their caller; they name
  `::sim_model_bench::memory::Ram`, so each caller, sim's and sim-engine's tests, has that dev-dependency.
- **The models**: today's `Ram`, `Flash`, and their helpers `range`, `array`, `set`, `load`, and `store`
  (memory.rs:271-427) move to `sim_model_bench::memory` unchanged but for their answers: `Ram` accepts every write it
  holds, `Flash` ignores one. Their tests in sim's tests/unit/models.rs move with them.
- **The CPU-only machine**: sim-model-cortex-m's src/testing.rs moves to `sim_model_bench::cpu_only`, with
  `CortexM::cpu_only_on` (sim-model-cortex-m lib.rs:27-39, the host's test seam), which becomes the free function
  `cpu_only::machine_on`. The examples `profile` and `bench` of sim-model-cortex-m, with examples/shared, move to
  sim-model-bench; tools/bench/sims/sim.py's `RUNNERS` names them there, and route.md's listing check builds
  `-p sim-model-bench --example profile`.

**The loader parses.** `sim::elf::load(elf, machine, &mut [Region]) -> Result<Image, ElfError>` (elf.rs:96) becomes
`sim::elf::parse(elf, machine) -> Result<Firmware<'_>, ElfError>`. `Firmware<'a>` borrows the ELF bytes: its
`segments()` gives each `PT_LOAD` segment's physical address and file bytes as `&'a [u8]`, with no copy; it owns the
`Image` of symbols, which `Firmware::image()` gives, so `Image` (lib.rs:39, examples/shared/results.rs:3) stays.
`Region` and `ElfError::OutsideRegions` leave sim. The CPU-only machine's constructor copies each segment into the model
that holds it, with every place checked before the first byte as the loader does today, and answers
`MachineError::OutsideMemories { index, addr }` for a segment that no memory holds whole: the segment's program header
index and physical address, the claim `ElfError::OutsideRegions` made. No byte-store helper and no `Poke`: the
constructor writes its own models' bytes.

## How it works
```text
 store ──► write<I,C,FORM> ──► Aligned(t)? ──no──► jmp write_cold (split, refused: each transfer as below)
              │ yes
              ▼
           Bus::write(t) ──► tree leaf of target i ──► answers Accepted / Ignored / Err(BusFault)
              │                 Some(Leaf::<C, N>::ID) only where target i has peek (a constant) and answered Accepted
              ▼                 one u16: the test below folds into each leaf
           Some(id) and ranges[id] holds t.addr()? ──yes──► jmp wiped: changed = 1, fresh key, every range empty
 fetch ──► ISA: execute_never(addr)? ──yes──► FaultKind::ExecuteNever ──► IACCVIOL     (as today)
              └► the engine's Fetching: Bus::peek ──► no window, no peek ──► FaultKind::Bus ──► IBUSERR (as today)
                                                 └► ok: ranges[TargetId::holding::<C>(addr)] widened
 Core::new, a clone, bus_mut ──► fresh key, every range empty
```
- **The answer, one value.** The tree's leaf knows its target's id and whether it has `peek` as constants. Where it
  has none, the leaf answers `None` whatever the model said: nothing is fetched from it, so nothing is translated from
  it. `Result<Option<TargetId>, BusFault>` is one `u16`, so each leaf's answer is a constant and LLVM jump-threads the
  join of the tree's leaves: the core's test `Some(id) if holds` folds into each leaf. RAM's leaf tests its range at a
  constant offset right after the store (`sub -0x10a8(%r8),%esi; cmp -0x10a4(%r8),%esi; jb`), the peekless leaves
  return directly, and every model stays inlined: no frame. With the answer as two values, a tag and an index, the
  join stays, the test runs after it with a variable index, and LLVM tail-merges the bench blocks' leaves into one
  model call that keeps the context live: three pushes on every write path ([Speed](#speed)).
- **The range.** Per target of the description, by index: `[lo, lo + len)` of the bytes fetched, `lo` rounded down to
  a word, so that a naturally aligned transfer touches the range exactly when its first byte lies in it: one
  subtraction and one compare. It is a hull: a write between two translated pieces of one target discards the code.
  The table is inline in `Code`, 512 entries of 8 bytes, so the id indexes it with no pointer load.
- **The fetch's id.** `Fetching` asks `TargetId::holding::<C>`, which `Core::new` hands it as a function pointer,
  for the id of the fetch's address: the same tree as the bus's route, with a visitor that answers the leaf's constant
  id, at translation time only. So the range a fetch widens is the one a write's id names, by construction: one tree,
  one constant per leaf. `Code` keeps no windows and searches nothing.
- **The wipe.** A write that lands inside its target's range tail-calls `wiped` with the helper's arguments, after
  `Bus::write` made the write, so `rare-from-scratch` (route.md) doesn't cover it: `wiped` redoes nothing; it sets the
  context's `changed`, takes a fresh key, and empties every range. `wiped` returns `black_box(0)`, so that LLVM can't
  fold the
  constant into the helper and turn the jump into a call (the study's first build kept a push on every write form).
- **No rule of the same bytes.** An accepted write into the range discards the code whether or not its bytes changed:
  the core needs no content before the write. The study counted the cost: no wipe in any of the 55 benchmarks, and 3
  more per run of code-in-RAM's self-modifying firmware, 158 against 152 over its two runs ([Wipes](#wipes)).
- **Executability is the ISA's, by region.** The Armv8-M default map makes 0x4000_0000 to 0x5FFF_FFFF and 0xA000_0000
  to 0xFFFF_FFFF execute-never; a fetch there faults in the permission check before any memory access, IACCVIOL; a
  fetch whose read errs, no window or a target without `peek`, is IBUSERR
  ([memory-map.md](../../hardware/cortex-m33/ref/memory-map.md)). c2b35af76 already does exactly this
  (memory_map.rs:10, reset.rs:58-60, translate/mod.rs:459-463): firmware sees no change. What changes is what `peek`
  means: content read ahead, no longer "executable"; the core no longer lists executable windows (`code::executable`
  goes).

## Today, and what it becomes
| Today (feature 13's tip) | Becomes | Crate |
|---|---|---|
| `WriteResponse(())`, `new()`, `Default` (memory.rs:245-254) | `enum WriteResponse { Accepted, Ignored }`, `#[non_exhaustive]` | sim, public |
| `ExecutableMemory` (:154-160) | `Peek`, its doc | sim, public |
| "little-endian" in the docs of the bus's values (:155, :779, :840, and the trait docs) | the byte lanes | sim, public |
| `Ram`, `Flash`, `range`, `array`, `set`, `load`, `store` (:271-427) | `sim_model_bench::memory` | sim-model-bench |
| sim-model-cortex-m's `testing`: `CpuOnly`, `machine`, `MachineError` (testing.rs), `CortexM::cpu_only_on` (lib.rs:27-39), examples `profile` and `bench` | `sim_model_bench::cpu_only`, its examples | sim-model-bench |
| `Peek<S>`, the alias (:467) | the field's type written out | sim |
| `Bus::write -> Result<(), BusFault>` | `-> Result<Option<TargetId>, BusFault>`, one `u16` | sim |
| `write_at` maps the answer to `()` (:722-743) | answers the `WriteResponse`; the leaf makes the id | sim |
| `parts` (:503) | deleted | sim |
| `elf::load` into `Region`s, `ElfError::OutsideRegions` (elf.rs:9-24, :76-130) | `elf::parse`, `Firmware::segments`; the placement in the CPU-only machine's constructor, `MachineError::OutsideMemories` | sim; sim-model-bench |
| `Code`: `marked[256]`, `area[256]`, `areas` (sim-engine code.rs:43-101) | `ranges: [Range; MAX_TARGETS]` | sim-engine |
| `Code::covers`, `covers_bits`, `mark`, `executable` (:108-169) | `holds`, `widen` | sim-engine |
| the core's write: `covers`, then the cold compare (:181-216) | `Bus::write`, then `holds`, then `wiped` | sim-engine |
| `__private::write`'s doc, "the test of the marks, then the bus's write" (lib.rs:181-186) | "the bus's write, then the test of the target's range" | sim-engine |
| `__private::marked` | the same seam: "inside a translated range" | sim-engine |
| the bench peripherals' and the test chips' writes answer `new()` | `Accepted` | sim-model-bench, sim-test-support |

## Invariants
- Instants, transfers and their order, faults at the access's address, and values masked both ways: the same
  functions, tested by the same tests. Determinism: the key's counter stays unobserved, and a wipe is invisible to
  firmware.
- **Code and its ranges:** every write of the core passes `Bus::write`, whose answer the core tests; the ranges cover
  every byte translated, since the one `Fetch`, private to sim-engine, widens them; `Core::new`, a clone, `bus_mut`, and
  a wipe take a fresh key and empty them. A `TargetId` is made only in sim, a constant of a leaf of the tree that
  both the write and the fetch take, so a write's id and a fetch's name the same target.
- **The answer is one scalar**: the `const` assertion on its size; a field added to the answer fails to compile, and
  the listing check (no push before the route on a write form) shows a lost threading.

### Invariants not enforced by types
- **`ignored-keeps-content`**, new: a write a target answers `Ignored` leaves every byte its `peek` gives as it was.
  No type carries it: the answer is the model's word about its own state. Exit: a model that changes its peeked bytes
  and answers `Ignored` leaves stale code running, observable. It is public API text (`WriteResponse`'s doc), so the
  model's author keeps it. Sites: the `Ignored` arm of `answer`, where the bus relies on it, and sim-model-bench's
  `Flash::write`, the one model that answers `Ignored`. Tests from outside: code-in-RAM's firmware at every slicing
  (oracle), and a test per model that a write answered `Ignored` leaves `peek`'s bytes.
- **`space-is-the-core`** (bus.md) stays, with `wiped` as one more site: it calls `entered` under the helper's contract
  after `Bus::write`, and `write`'s references aren't used past the jump.
- **`marks-cover-cache`** stays gone; `rare-from-scratch` and `even-ends` stay; `route-index` and `description-sorted`
  went with feature 13. `even-ends` keeps a range's start on a word inside its window.

## Coverage
- `Code`, `Range`, `holds`, and `widen` aren't generic; their unit tests and sim-engine's code.rs reach every region.
- **`answer(response: WriteResponse, executable: bool, id: TargetId) -> Option<TargetId>`** is not generic: it takes
  no state. The leaf passes its constants. Its arms run through sim's `Peeks` chip (tests/unit/wide.rs:209-228), a RAM
  with `peek` and one without, and a third target of that test chip that answers `Ignored`, all in sim's integration
  tests: `Accepted` with and without `peek`, and `Ignored`. `Wide`, ten RAMs with `peek`, reaches only one side.
- **`TargetId`**: no `TargetId::new`; the ids are constants. `From<TargetId> for usize` runs in tree.rs's chip of 512
  targets with `peek`, by writes to its targets 0, 1, and 511, each answering `Some` of the id that
  `TargetId::holding` gives for the same address, which runs there too.
- `write`, `write_cold`, and `wiped` are generic over the chip and the form; one instance of `write` takes a wipe, a
  write outside the range, an ignored write, and a bus fault: forms.rs's per-form tests of feature 13 already store into
  translated code and past it, the flash's store answered `Ignored`; the rule of `Ignored` is tested in sim's
  tests/unit/answers.rs and the engine's `a_write_to_the_flash_over_translated_code_keeps_the_key`.
- `elf::parse` and `Firmware` aren't generic; sim's tests/unit/elf.rs reaches them, the CPU-only machine's tests the
  placement and `MachineError::OutsideMemories`.

## Tests that decide "done"
- **Oracle tests:** as listed; no data, count, or assertion changes; the code-in-RAM firmware (both, one run and split
  at every cycle) and all 58 benchmark tests with their stored cycles.
- **New**, the author's: each model's answer (`Ram` accepts, `Flash` ignores and keeps its bytes, a bench block
  accepts); `Bus::write`'s `Some` for an accepted write to a target with `peek`, `None` for one without and for an
  ignored one; `Range::holds` at `lo - 1`, `lo`, `lo + len - 1`, `lo + len`, and an empty range; a range widened below,
  above, and across a gap; a write between two translated pieces of one target wipes (the hull); a fetch into each of
  two targets in one 16 MB widens only its own range; a segment no model of the CPU-only machine holds is its
  constructor's error, and leaves its models as they were; the reference note's citations, checked by the reviewer.
- **The flushes of code in RAM**, new, in sim-model-bench's tests: each code-in-RAM firmware run once asserts
  `__private::Stats::flushes`, the count derived in the test's doc from the stores into translated code in
  `bench/firmware/code-in-ram/ram_loaded.c` and `self_modifying.c`, each copy or patch into a RAM range that code was
  fetched from since the last wipe one flush. The study counted 2 per run of `code-ram-loaded` and 79 of
  `code-self-modifying` (4 and 158 over a run and its split run); the author's derivation must give them, else the
  difference goes to the lead.
- **The oracle edit the human approved** (Decision 11): sim-model-cortex-m tests/unit/end_to_end.rs:229-236, the
  segment at each memory's end: `Some(ElfError::OutsideRegions { index: 0, addr: end })` becomes the CPU-only machine's
  `MachineError::OutsideMemories { index: 0, addr: end }`, the same claim, a segment no memory holds is an error with
  its address.
- **Other authors' tests this feature edits** (the study's drafts in 563944bea, adapted to the enum; the author drafts
  them uncommitted, the lead commits them):
  - mechanical, `WriteResponse::new()` to `WriteResponse::Accepted`: sim tests/unit bus.rs (3), route.rs (1),
    models.rs; sim-engine tests/unit forms.rs, instants.rs; sim-isa-armv8m tests/unit align.rs; sim-test-support
    routes.rs; sim-model-bench peripherals/tests.rs;
  - mechanical, `ExecutableMemory` to `Peek` in imports and bounds, about 30 test files, oracle files among them
    (sim-isa-armv8m tests/isa/main.rs, sim-model-cortex-m end_to_end.rs and benchmarks/harness.rs, sim-engine
    tests/props): type lines only;
  - mechanical, `Ram` and `Flash` imported from `sim_model_bench::memory` in place of `sim::memory`: sim tests/unit
    code.rs, models.rs, wide.rs, and tests/compile/fail chip_compare_two_chips.rs and chip_state_of_another_type.rs
    (with their `.stderr`); sim-engine tests/unit code.rs, forms.rs, helper.rs, instants.rs, main.rs, marks.rs,
    wide.rs, tests/props carry.rs, cases.rs, flags.rs (oracle, import lines only), and tests/compile/fail
    core_bus_assigned.rs, core_literal.rs, core_of_another_chip.rs (with their `.stderr`); sim-isa-armv8m
    tests/isa/main.rs (oracle, import lines only), tests/unit align.rs and main.rs, and src/translate/tests.rs and
    tests/flag_words.rs; sim-model-cortex-m src/breakpoints.rs's test chip, tests/unit machine.rs, main.rs, and
    reset.rs; sim-vectors src/rules/reads.rs; sim-test-support wide.rs and routes.rs (the macros' paths); the doctests
    of sim-engine's lib.rs, sim-isa-armv8m's lib.rs, and sim-model-cortex-m's lib.rs:92-126;
  - mechanical, `sim_model_cortex_m::testing` to `sim_model_bench::cpu_only`: sim-model-cortex-m tests/benchmarks
    harness.rs, code_in_ram.rs, and main.rs (oracle, import lines only), tests/unit end_to_end.rs (oracle, import
    lines, and the approved assertion), machine.rs, and main.rs; sim-model-bench src/machine.rs, tests/benchmarks
    main.rs, tests/unit main.rs and path.rs; the moved examples;
  - sim tests/unit models.rs, `Ram`'s and `Flash`'s own tests: they move to sim-model-bench's tests with their
    models, their assertions unedited but for the claim below;
  - sim tests/unit elf.rs (15 tests): `load_into` becomes `parse` and the segments.
  `a_segment_outside_every_region_is_an_error`
    moves to the CPU-only machine's tests as `MachineError::OutsideMemories`. `a_segment_across_two_regions_is_an_error`
    can't exist there: its two regions are adjacent, and the CPU-only machine's flash and SRAM are 384 MB apart; it
    becomes a segment from the flash's last word past its end, `OutsideMemories`, beside the oracle's case of a
    segment at each memory's end;
  - sim tests/unit bus.rs:535, `Ok(())` of a RAM write: `Ok(TargetId::holding::<C>(addr))`;
  - sim tests/unit transfers.rs, the four tests of `parts` (`a_window_inside_one_16_mb_is_one_part` and the next
    three): deleted with `parts`;
  - claims that change:

| Test | Was | Becomes | Why |
|---|---|---|---|
| sim models `a_write_to_flash_answers_and_keeps_its_bytes` | `Ok(new())` | `..._is_ignored_and_keeps_its_bytes`, `Ok(Ignored)` | the flash ignores |
| engine code `each_change_of_code_flushes_once_and_a_write_of_the_same_bytes_none` | flushes 0, then 2 | `each_write_into_translated_code_flushes_once_whatever_its_bytes`: 1, then 3 | no rule of the same bytes |
| engine code `a_fetch_marks_the_halfwords_it_read_and_a_peek_none` | RAM, +4, +6 marked; FLASH + 2 | `a_fetch_widens_its_target_s_range_and_a_peek_none`: RAM to +6; FLASH and +2, not +4 | a hull, its start on a word |
| engine code `a_write_beside_a_marked_halfword_keeps_the_key` | RAM + 1 (W8) and RAM (W16) keep | `a_write_beside_the_range_keeps_the_key`: those two wipe; RAM + 4 and DATA keep | the start on a word |
| engine code `a_write_of_the_same_bytes_keeps_the_key` | keeps | `a_write_of_the_same_bytes_inside_the_range_wipes` | no rule of the same bytes |
| engine code `a_write_to_the_flash_over_a_mark_keeps_the_key` | FLASH, +2 marked | FLASH to +6 (the probe at FLASH + 8 widens) | a hull |
| engine code `a_word_beside_a_word_of_the_marks_...` | 2 of 6 cases keep | all 6 wipe | no rule of the same bytes |
| engine marks `two_executable_windows_in_one_16_mb_...` | window + 0x40 unmarked, a write there keeps | + 0x3E unmarked, a write at + 0x3C keeps | the start on a word; the probe widens upward |
| engine wide `a_write_that_changes_a_marked_halfword_changes_the_code_in_each_target` | same-bytes writes keep; beside at + 2 | they wipe, re-translated before each case; beside at - 2 | no rule of the same bytes; a hull |

  Kept unedited and passing in the study: `a_change_clears_every_mark_and_every_flag`, the clone and `bus_mut`
  flushes, the refused write, and the window across two 16 MB. The names that say "mark" are the lead's to rename.
- **Mutants:** `Code::holds` replaced by `false` fails the code tests and the self-modifying firmware; the leaf's `peek`
  test
  replaced by `true` changes only speed: an expected survivor.

## Speed
Per access against c2b35af76, as in [route.md](route.md#speed): the CPU-only machine for CoreMark, `embench-statemate`,
`membench-arrays-dot`, and `membench-code`; the bench machine, against feature 13's step 1, for
`membench-registers-poll-short` and `-writes`. Frame: pushes before the route, forms 0 2 3 6 7 / 1 4 5 8 9, bench
machine; the CPU-only machine's are 0 on every form in each row but shape 1's (1 on each write form).

| Scheme | CoreMark | `statemate` | `arrays-dot` | `membench-code` | `poll-short` | `writes` | frame |
|---|---:|---:|---:|---:|---:|---:|---|
| feature 13 (`proto-f13-covers`) | -19.63 | -13.05 | -24.83 | -12.63 | -126.8 | -117.6 | 0 0 0 3 3 / 1 1 1 1 1 |
| **`Option<TargetId>`, one `u16` (`spike-f14-x1b`), this design** | **-20.47** | **-15.07** | **-24.99** | **-18.86** | **-127.4** | **-122.0** | 0 0 0 3 3 / 0 0 0 0 0 |
| the answer to a closure (`codetrack`, rejected) | -20.47 | -15.07 | -24.99 | -18.86 | -127.4 | -122.0 | 0 0 0 3 3 / 0 0 0 0 0 |
| `Option<u16>`, two values (`proto-f14-answer`) | -20.47 | -15.07 | -24.99 | -18.86 | -124.2 | -94.9 | 0 0 0 3 3 / 0 0 0 3 3 |
| shape 1: two values, the range test in a cold tail call | -18.85 | -10.58 | -24.48 | -17.01 | -124.1 | -94.8 | 0 0 0 3 3 / 0 0 0 3 3 |
| shape 2: watched ranges in the bus, a bool (rejected) | -20.44 | -15.07 | -24.93 | -18.84 | -127.4 | -122.0 | 0 0 0 3 3 / 0 0 0 0 0 |
| shape 3: the core's ranges as an argument, a bool | -20.44 | -15.07 | -24.92 | -18.83 | -127.2 | -122.0 | 0 0 0 3 3 / 0 0 0 0 0 |

Worst regret over the seven maps against the closure: `x1b` 0.12 % (the U585 with SRAM1 to SRAM3 apart), shape 2
0.01 %, shape 3 0.38 %, `x3` (one value, the range table indexed with no test of the tag) 1.36 %, `x2` (two values, the
bench models `#[inline(always)]`) 4.60 %, two values 10.10 %, shape 1 12.43 %. `x1b` runs the closure's instruction
count to the instruction on the CPU-only machine and on six maps; on the 1b map LLVM tail-merges two of the three
identical SRAM leaves with the index in a register, 0.0 to 1.0 per write. Against feature 13 `x1b`'s worst regret is
0.01 %, feature 13's against it 3.02 %. `x1b` needs no `#[inline(always)]` beyond what the prototype has and no change
of feature 15's. The read forms keep 3 pushes on the word reads in every scheme, the model's call that feature 15
inlines.

Targets, against feature 13's tip, which the author measures at step 1 on the CPU-only machine and the seven maps
with the route maps' scripts: every benchmark window at or below it, `generated` equal; the saving per access on the
benchmarks of the table at least `x1b`'s against `proto-f13-covers` less 0.3: CoreMark 0.84, `statemate` 2.02,
`membench-code` 6.23, `poll-short` 0.6, `writes` 4.4 (`arrays-dot`'s 0.16 is inside the tolerance: at or below); no
push before the route on any write form, on every map. The closure's and `x1b`'s numbers are from `route-maps-c`,
whose leaf took a run-time index; where a target misses on feature 13's tip, the author measures the closure there
before the step goes to the lead.

## Wipes
The study's counts (`CODETRACK_COUNT=1`, a study build that peeks before and after each write; whole runs):

| Firmware | accepted writes to targets with `peek` | wipes | of them, bytes unchanged |
|---|---:|---:|---:|
| membench-code | 1 249 818 | 0 | 0 |
| membench-system | 1 243 674 | 0 | 0 |
| coremark / embench-statemate | 192 298 / 614 265 | 0 / 0 | 0 / 0 |
| code-ram-loaded (one run, and split at every cycle) | 2 922 | 4 | 0 |
| code-self-modifying (one run, and split) | 3 344 | 158 | 6 |

## Steps
Commits in the author's worktree, which the lead squashes; each compiles, passes `./x check`, and is measured with
`./x bench` and route.md's listing check.
1. The reference note `memory-map.md` (on this branch already), and the new tests that compile against today's code.
2. `Ram`, `Flash`, and the CPU-only machine with its examples to sim-model-bench, the dev-dependencies,
   tools/bench/sims/sim.py; `elf::parse` and the machine's placement; every import.
3. `WriteResponse` as the enum, each model's answer, `ExecutableMemory` as `Peek`, the alias written out; the docs and
   their byte lanes.
4. `MAX_TARGETS`, `TargetId` and its generated `Index` with its `const` assertion, `TargetId::holding`, the size's
   assertion, `Bus::write`'s answer, `Transfers::write` over any answer;
   `Code`'s ranges; the core's write, `wiped`, the split's writes; the marks, their flag and areas, the cold compare,
   and `parts` deleted; every call site.
5. The llvm-cov run, memcheck, the seven maps, `bench/numbers.toml`, the docs.

## Alternatives rejected
The answer spike's and this note's numbers, worst regret over the seven maps against the closure:
- **The closure hook** (`Bus::write_seen(…, accepted: impl FnOnce(usize))`, the study's): rejected by the human, no
  closure on `Bus::write`. It measures as `x1b` does on six maps.
- **The watcher**, shape 2: watched ranges owned by the bus, `Written { Plain, Watched }` returned, `Bus::watch` and
  `Bus::unwatch_all`: 0.01 %, but state in the bus that only the engine sets; rejected by the human.
- **`Option<u16>` returned, two values** (`proto-f14-answer`): 10.10 %; the join of the leaves keeps a tag and an index,
  the range test after it with a variable index, and three pushes on every write path.
- **Shape 1**, two values with the range test in a cold tail call: 12.43 %; every accepted RAM write pays the jump.
- **Shape 3**, the core's ranges passed to every write, a bool returned: 0.38 %; an argument on every write, host
  code's too.
- **`x2`**, two values with the bench models `#[inline(always)]`: 4.60 %; the frame goes, the join stays.
- **`x3`**, one value with no test of its tag before the indexed range test: 1.36 %; with no branch LLVM has nothing
  to thread, so every write runs the indexed load.
- **`x1`**, `Written(NonZeroU32)` with the index in a niche-packed value: equal to `x1b` to the instruction; the
  human kept `Option<TargetId>`.
- **The marks by address with the 16 MB flag** (features 5b and 12, feature 13's hot test): a test before every write,
  a peek before and after over a mark, one push on every write form; on the CPU-only machine 2.2 to 3.6 per write more
  than the range on CoreMark, `statemate`, and `arrays-dot`, and 11.4 on `membench-code`.
- **C+M**, marks per executable window without 16 MB: a compare per executable window on every write and one push on
  every write form; 3.3 % to 7.8 % regret against C.
- **The fetch's id from a bus method**: an engine-only method of the bus; `TargetId::holding` is a function of the
  chip's type and reads no state.
- **The rule of the same bytes kept**: it needs the content before the write, so a peek on every write into a range;
  dropping it costs 3 wipes per run of the self-modifying firmware and nothing on any benchmark.
- **`WriteResponse` as a struct with two constructors** (the study's build): the human chose the enum, so a model's
  author constructs one of two named answers; `#[non_exhaustive]` keeps room for a later answer.
- **`Ram` and `Flash` kept in sim**: one model of each for every chip, where chips differ (a flash that ignores a
  store, one that faults, one that programs).
- **The models in sim-test-support**: its `#[global_allocator]` would reach the benchmark binaries, and it is a
  test-only crate; the human chose sim-model-bench.
- **The CPU-only machine kept in sim-model-cortex-m, its memories a type parameter of `testing`**: it breaks the
  cycle, but a machine generic over its own memories for one user is type gymnastics; moving the machine is smaller.
- **`answer` generic over the state**: one instance reaches one side of its branch; it takes no state, so it isn't.
- **The fetch's index by `partition_point` in `Code`** (the study's): a second search of the description beside the
  tree, and an invariant between them; the tree's own visitor gives the same id by construction.
- **`Index` by `macro_rules!`**, a proc macro, or a file with a currency test that writes it: the first can't name
  512 variants without writing them out; the human chose a file generated once and committed, checked by a `const`
  assertion.
- **A byte-store helper or a `Poke` for the loader**: the chip's constructor owns its models and writes their bytes;
  a helper may come after the access optimizations, which may change how RAM and flash are defined.

## Risks
- **Interleaved code and data in one target**: the range is a hull, so an RTOS that puts hot data between functions in
  one SRAM wipes on each such write. None in the 55; per-target pairs of ranges are the fallback
  ([Open points](#open-points)).
- **A model that answers `Ignored` and changes its peeked bytes** leaves stale code
  ([`ignored-keeps-content`](#invariants-not-enforced-by-types)).
- **One memory at two windows** (the U585's secure aliases, the boot alias): a write through one target into code
  fetched through the other is unseen, as with today's marks (soc-boot backlog, `A-code-marks-aliases`).
- **LLVM's threading of the join**: the answer's speed rests on LLVM folding the test into each leaf. The size
  assertion keeps the answer one value; byte-identical leaves can still merge (the 1b map's 0.12 %); the listing check
  shows a lost threading.
- The tail-called `wiped` rests on `black_box`; the listing check shows a lost jump.
- The test-file edits are wide (about 60 files, mostly the trait's name and the models' and machine's paths); the
  diff read checks assertions by `git diff -w`.
- sim's, sim-engine's, and the ISA's tests dev-depend on sim-model-bench, the top of the stack: building their tests
  builds every crate. Three in-crate unit modules see sim-model-bench's copy of their crate beside their test copy;
  no type crosses between them today, and one that did would fail to compile, not pass wrongly.

## Mechanisms added, each with what it replaces
`WriteResponse`'s two answers: the answer without content. `TargetId` and `Bus::write`'s answer: the core's test of the
marks before the write. The ranges per target: the marks, their 16 MB flag and areas, and `parts`. `wiped`: the cold
compare and `write_marked`. `Peek`: `ExecutableMemory`, its meaning narrowed. `elf::parse` and the constructor's
placement: `elf::load` into `Region`s. `TargetId::holding`: the core's own search of the windows. `memory-map.md`: none,
a reference note.

## What it deletes
`WriteResponse::new()` and its `Default`; the alias `Peek<S>`; `parts`; `Ram`, `Flash`, and their helpers from sim,
and sim-model-cortex-m's `testing` feature (they move); `Region`, `elf::load`, and `ElfError::OutsideRegions`; `Code`'s
`marked`, `area`, `areas`, `Area`,
`covers`, `covers_bits`, `mark`, and `code::executable`; `write_marked` and the peeks around a write; the rule "a
write of the same bytes changes no code".

For the lead: code-in-ram.md and bus.md are records of built features: a line "replaced by feature 14" at their marks,
code-in-ram's Decision 1, and bus.md's Decisions 1 and 3. [concept.md](concept.md), "Code that changes" and "Executable
memory", say the answer and the ranges, and drop the rule of the same bytes; models.md's `Ram` and `Flash` say "moved
by feature 14"; the docs that name `--features testing` or the CPU-only runner's crate (tools/bench, route.md's listing
check, bench-peripherals.md) name sim-model-bench. memory.rs's, elf.rs's, code.rs's, native.rs's, and reset.rs's docs
change with the code.

## Open points
1. **Interleaved code and data** in one target: one hull per target; a pair of ranges, or `lo` on a halfword with a
   second compare, if a workload shows it.
2. **A flash erase without a write** to the flash (a controller register, a controller's DMA): not seen, as today; it
   needs a way to say "these bytes changed" when a flash controller is modeled.
3. **The 4 KB range table**: `[Range; MAX_TARGETS]` inline makes `Core` 4 KB larger and a wipe writes 4 KB; a table
   sized to
   the description costs a pointer load and a bounds compare per accepted write. Not measured.
4. **`membench-arrays-dot` +0.03 %** against C in the study, off the helpers' path; not chased.
5. **What a peripheral answers**: whether the guideline is "accepted where any state changed", so that a later
   peripheral with `peek` (a buffer memory) is right by default.

## Changes by the author
The author's departures, for the diff read:
- **`Alignment::transfers`** (sim, the lead's approval): with the covered store gone, nothing reaches the cold paths
  with an aligned access, since a helper takes them only where `I::align` doesn't answer `Aligned`; native.rs's private
  `transfers` kept an `Aligned` arm no test reaches, and an in-crate test doesn't count, the copies being scored apart.
  The conversion is a method of the type, its three arms in sim's tests/unit/alignment.rs.
- **`Code`'s third field `holding: fn(u32) -> Option<TargetId>`**: `Fetching` sees the bus only as `dyn Peek`, so
  `Code::new::<C>` keeps `TargetId::holding::<C>` for the fetch's target.
- **`CpuOnly::load`** (sim-model-bench, the lead's approval): the constructor's placement as a method, so that the
  test "an error leaves the memories as they were" sees the models.
- **The models' helpers** `load` and `store` test the width with `==` (a byte, a halfword, else a word) in place of a
  `match`: outside sim `Width` is `#[non_exhaustive]`, and a wildcard arm is a region no test reaches. A slice copy of
  `width.bytes()` bytes measured +9.8 % on `membench-arrays-dot` and was dropped; `array` and `set` stay.
- **`Target.peek`** written out carries `#[expect(clippy::type_complexity)]` with its reason; `peek_at` takes the target.
- **Other authors' tests the note didn't list** (the lead's approval): sim's compile tests of feature 13
  (`chip_of_513_targets`, `chip_windows_out_of_order`, `chip_windows_overlap`, `chip_of_512_targets`) and sim-engine's
  lib.rs in-crate test import `Ram` or `Flash` from sim-model-bench; tree.rs's scan expects the id of an even, peeking
  target and none of an odd one; bus.rs:535 answers `Ok(None)`, not `TargetId::holding`'s id, since its chip has no
  `peek`, and so does the write of `chip_of_512_targets`; `chip_of_513_targets.stderr` quotes the limit's assertion,
  `MAX_TARGETS` in place of `tree::MOST`.
- **The step-1 tests**: only the test of two targets in one 16 MB compiles and passes on feature 13's code; the other
  new tests came with the step that brings their API or behavior.

Measured at step 4, against feature 13's tip (347647344): over the 55, 3 729.6 M against 3 875.8 M (-3.78 %), every
window below, `generated` equal. Per access: CoreMark 0.87, `statemate` 2.03, `arrays-dot` 0.68, `membench-code`
6.24, `poll-short` 0.58, `writes` 4.41 fewer host instructions. The seven maps and the CPU-only machine: every benchmark
at or below feature 13 on every map, worst regret 0.00 % (feature 13's against it 3.05 %, the G0 shape); no push
before the route on any write form of any map, the read forms 0 0 0 3 3 on the maps and 0 on the CPU-only machine.
The flushes: 2 and 79, the derivation in sim-model-bench's tests/benchmarks/flushes.rs. Mutants: `Code::holds` as
`false` fails 22 engine tests, both code-in-RAM firmwares, and the flushes test; the leaf's `peek` test as `true` fails
sim's answer and tree tests, so it is no survivor: the answer is `Bus::write`'s, visible to host code.

## Decisions
The human's, 2026-12-05, recorded as taken; they replace [code-in-ram.md's](code-in-ram.md#decisions) Decision 1 and
[bus.md's](bus.md#decisions) Decisions 1 and 3 on the marks, the flag, and the test before the write:
1. **`WriteResponse` is `#[non_exhaustive] enum WriteResponse { Accepted, Ignored }`**, public API; its doc text is the
   study's, adapted to the enum ([Public API](#public-api)).
2. **An accepted write discards the target's translated code where it lies inside that target's translated range**;
   the engine keeps one range per target.
3. **The marks' bits, the 16 MB flag and areas, the core's test before the write, and the rule "the same bytes change
   no code" go.**
4. **`Bus::write(…) -> Result<Option<TargetId>, BusFault>`**, `Some` only where a target that can hold code accepted.
5. **`TargetId`**, its field private, made only by the bus; at most 512 targets, a compile error beyond.
6. **`ExecutableMemory` is renamed `Peek`** (public API), meaning only "content readable ahead without side effects".
7. **Executability is the ISA's by region**: the Armv8-M default map's execute-never regions give IACCVIOL, a fetch
   from nothing that peeks IBUSERR; firmware sees no change.
8. **The texts of `Peek` and `MemoryMapped::write`** as drafted; **`Ram` and `Flash` leave sim's public API**: RAM
   and flash are concepts every chip has, but their implementations differ per chip; each chip's crate keeps its own
   models, and today's code moves to sim-model-bench (the human, after the design read: not sim-test-support, whose
   `#[global_allocator]` would land in the benchmark binaries and which is test-only). No
   byte-store helper now, maybe after the access optimizations, since they may change how flash and RAM are defined.
   No `Poke`: the ELF loader only parses and hands out segments, and each chip's constructor fills its own models.
   GDB is out of scope. sim's, sim-engine's, the ISA's, cortex-m's, and sim-vectors' tests dev-depend on sim-model-bench
   (the human, 2026-12-06, accepting that building their tests builds every crate).
9. **The answer is one value**: `TargetId` wraps a `#[repr(u16)]` enum of the 512 indices, so that
   `Result<Option<TargetId>, BusFault>` is one `u16` (a `const` assertion), the index from a `const` table, no
   `unsafe`, as `spike-f14-x1b` (566179fa1) built it. Why: one value lets LLVM fold the core's test into each leaf;
   two values, a tag and an index, did not (10.10 % against 0.12 %, [Speed](#speed)). It replaces this note's earlier
   Decision 9 (the watcher, recommended there), and the closure and the watcher are rejected.
10. **The byte order is the bus's lane convention**, "the byte at offset k is the value's bits 8k to 8k + 7", not
    "little-endian", in `Peek::peek`, `Access`, `MemoryMapped`, and the bus's docs; a big-endian core swaps in its own
    load and store.
11. **The oracle edit of end_to_end.rs:229-236** (the human, after the design read): `ElfError::OutsideRegions` becomes
    the CPU-only machine's `MachineError::OutsideMemories { index, addr }`, the same claim.

## Changes after the design read
The design read's findings (2026-12-05), each rewriting the section it names; 1 and 2 the human's, 4 the lead's call:
1. `Ram`, `Flash`, and the CPU-only machine move to sim-model-bench; the dependency edges, the dev cycles, and the
   unit tests that see a second copy are stated ([RAM, flash, and the loader](#ram-flash-and-the-loader)).
2. The oracle assertion of end_to_end.rs:229-236 names `MachineError::OutsideMemories`
   ([Tests](#tests-that-decide-done),
   Decision 11).
3. `answer` isn't generic, its arms through sim's `Peeks` chip and a target that answers `Ignored`; no
   `TargetId::new`, the ids constants; `From<TargetId> for usize` through tree.rs's chip of 512 targets
   ([Coverage](#coverage)).
4. The fetch's id comes from the same tree, `TargetId::holding::<C>`, handed to `Fetching` as a function pointer;
   `Code`'s windows, the `partition_point`, and `target-id-is-the-index` go ([How it works](#how-it-works)).
5. `Index` is a file generated once and committed, checked against `MAX_TARGETS` by a `const` assertion (the
   human); `MAX_TARGETS` is the one limit ([Interfaces](#interfaces)).
6. A test asserts the flushes of both code-in-RAM firmwares ([Tests](#tests-that-decide-done)).
7. The speed targets are against feature 13's tip on the seven maps ([Speed](#speed)).
8. `wiped` is a site of `space-is-the-core` and outside `rare-from-scratch`, whose wording in route.md is narrowed to
   the cold functions ([Invariants](#invariants-not-enforced-by-types)).
9. `answer`'s `Ignored` arm is a site of `ignored-keeps-content`.
10. The edit and doc lists name cortex-m's doctest, `Image`, `__private::write`'s doc, `Transfers`' docs, and the
    models' helpers; the models' lines are cited once, memory.rs:271-427.
11. `a_segment_across_two_regions_is_an_error` becomes a segment past the flash's end; `Firmware` borrows the ELF bytes
    ([RAM, flash, and the loader](#ram-flash-and-the-loader)).
12. One name, `holds`, for `Code` and `Range`; `#[non_exhaustive]` is said of model authors constructing the answer.

## Commits not kept
The commits this note names that neither main nor memory-access holds (c2b35af76, 66ce55e4a, 563944bea, 823dc0eb3,
088ba3da9, e1a6010b8, e59dc13f4, 566179fa1 and 347647344) were prototypes, spikes, baselines, or states before a rebase;
they weren't kept, and the numbers here stand.

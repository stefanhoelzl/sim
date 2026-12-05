# Feature 14: code tracking by the target's answer

Status: draft, for the design read; its mechanism and its public API names are the human's (2026-12-05,
[Decisions](#decisions)), `WriteResponse`'s text agreed; the shape of the write's answer goes back to the human
first, with the spikes of its returned shapes ([Decisions](#decisions), 9). Milestone: [memory-access](README.md).
It builds on feature 13's route ([route.md](route.md)) and replaces the code tracking that feature 5b built
([code-in-ram.md](code-in-ram.md)) and feature 12 moved into the core ([bus.md](bus.md)).
The code it cites is c2b35af76's with feature 13 as route.md
describes it. Evidence, none of it merged:
- the code tracking study, `target/scratch/codetrack/codetrack.md` of worktree `agent-a0e9cac6f28a2731b`: branch
  `codetrack` (66ce55e4a) on `route-maps-c`, with the write's answer handed to a closure (`Bus::write_seen`), the drafts
  of the other authors' tests (563944bea), and the reference note `memory-map.md`;
- this note's prototype, `proto-f14-answer` (823dc0eb3): `codetrack` with the write's answer returned,
  `Result<Option<u16>, BusFault>`, as the human decided; measured on the seven maps, its tables in
  `target/scratch/n1314/` of worktree `agent-a897bb82fa97421c6`; sim-engine's tests pass on it.
- three spikes of returned shapes on it, `spike-f14-s1`, `-s2`, and `-s3`, measured the same way ([Speed](#speed)).

Oracle tests: as [feature 13's](route.md), at feature 13's commit.

## Goal
A write's answer says what the core needs to know of code: a target either accepts a write, taking its value in, or
ignores it, leaving its content as it was. The core keeps, per target, the range of the bytes the translator read code
from, and an accepted write into that range discards the translated code. No marks by address, no 16 MB flag, no test
before the write, no peek before and after it. Whether code may run at an address is the ISA's, by region; `peek` only
says that content can be read ahead. Done when:
- `WriteResponse` is the enum and `ExecutableMemory` is `Peek`, their docs word for word as agreed
  ([Public API](#public-api));
- `Bus::write` answers `Result<Option<TargetId>, BusFault>`, `Some` where a target with `peek` accepted the write;
- the core's marks, their 16 MB flag and areas, `parts`, `Code::covers`, the cold compare, and the rule "a write of the
  same bytes changes no code" are gone ([What it deletes](#what-it-deletes));
- `specs/hardware/cortex-m33/ref/memory-map.md` holds the default map's XN regions and the faults of a fetch;
- the [targets](#speed) hold, `generated` and the guest cycles are equal, and `./x bench --write` wrote
  `bench/numbers.toml` anew;
- the oracle tests pass with their data and assertions unedited; only lines that name `ExecutableMemory` change;
- `./x gate` passes, and the engine's tests pass under memcheck with `--smc-check=all`, since `native.rs` changes.

Out: a flash controller that programs, and a "these bytes changed" path for a change made without a write to the
memory ([Open points](#open-points)); a second master.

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

**`Peek`**, the name the human chose for `ExecutableMemory`; its doc for the human's word-for-word agreement
([Decisions](#decisions), 8):

```rust
/// Content read ahead: the bytes at an offset, with no instant and no side effect.
///
/// A translator reads code ahead of the run through it, so a target that has it can be fetched from where the core's
/// memory map lets it execute; it says nothing more about execution.
pub trait Peek {
    /// The little-endian value of `width` at `offset`, zero-extended.
    ///
    /// # Errors
    /// A [`BusFault`] where there is no content.
    fn peek(&self, offset: u32, width: Width) -> Result<u32, BusFault>;
}
```

Also for the human's agreement, the study's texts adapted to the enum:
- `MemoryMapped::write`: "Writes the low bytes of `value`, of the access's width, at `access`:
  [`WriteResponse::Accepted`] where the target takes the value in, [`WriteResponse::Ignored`] where its content stays as
  it was." The `# Errors` line stays; the trait's example: the timer's counter write `Ignored`, its reload `Accepted`.
- `Ram`: "RAM: bytes that reads and writes reach, little-endian; past them a bus fault. It accepts every write it holds,
  and a peek gives its bytes as a read does."
- `Flash`: "Flash: a generic model of read-only memory. Reads and peeks give its bytes, little-endian; a write is
  ignored and leaves them; past them a bus fault. It keeps no state of programming: a flash controller's model that
  enables programming would accept the writes it programs, and only those."

## Interfaces
Crate interfaces (sim, `sim::memory`):

```rust
/// A target of a chip's description, by its index there: what the bus answers for a write that a target with `peek`
/// accepted. Only the bus makes one; a description has at most 512 targets (route.md).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TargetId(u16);
impl From<TargetId> for usize { /* the index */ }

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

`Target.peek`'s doc: "The content at an offset read ahead without side effects, if the target gives it: what a fetch
reads." The type alias `Peek<S>` (memory.rs:467), a crate interface, would share the trait's name: the field's type is
written out as `read`'s and `write`'s are, and the alias goes. `parts` goes.

Private (sim-engine): `Code { key, ranges: [Range; 512], windows: Box<[(u32, u32)]> }`; `Range { lo, len }`, `lo`
rounded down to a word; `Code::inside(id, transfer)`, `Code::widen(addr, width)`; `wiped`, the tail-called end of a
write that discards code.

## How it works
```text
 store ──► write<I,C,FORM> ──► Aligned(t)? ──no──► jmp write_rare (split, refused: each transfer as below)
              │ yes
              ▼
           Bus::write(t) ──► tree leaf i (a constant) ──► target i answers Accepted / Ignored / Err(BusFault)
              │                 Some(TargetId(i)) only where target i has peek (a constant) and answered Accepted
              ▼
           Some(id) and ranges[id] holds t.addr()? ──yes──► jmp wiped: changed = 1, fresh key, every range empty
 fetch ──► ISA: execute_never(addr)? ──yes──► FaultKind::ExecuteNever ──► IACCVIOL     (as today)
              └► the engine's Fetching: Bus::peek ──► no window, no peek ──► FaultKind::Bus ──► IBUSERR (as today)
                                                 └► ok: ranges[index of the window] widened
 Core::new, a clone, bus_mut ──► fresh key, every range empty
```
- **The answer.** The tree's leaf knows its target's index and whether it has `peek` as constants. Where it has none,
  the leaf answers `None` whatever the model said: nothing is fetched from it, so nothing is translated from it. The
  bench peripherals and every register model answer as the model's author decides; their answer has no effect on code.
- **The range.** Per target of the description, by index: `[lo, lo + len)` of the bytes fetched, `lo` rounded down to
  a word, so that a naturally aligned transfer touches the range exactly when its first byte lies in it: one
  subtraction and one compare. It is a hull: a write between two translated pieces of one target discards the code.
  The table is inline in `Code`, 512 entries of 8 bytes, so the id indexes it with no pointer load.
- **The fetch's index.** `Code` keeps every target's window, from `C::TARGETS` in `Core::new`, and finds the fetch's
  window by `partition_point` on the bases, at translation time only; no bus method. Both indices are positions in
  `C::TARGETS`, so the range a fetch widens is the one a write's id names.
- **The wipe.** A write that lands inside its target's range tail-calls `wiped` with the helper's arguments: the
  context's `changed`, a fresh key, every range emptied. `wiped` returns `black_box(0)`, so that LLVM can't fold the
  constant into the helper and turn the jump into a call (the study's first build kept a push on every write form).
- **No rule of the same bytes.** An accepted write into the range discards the code whether or not its bytes changed:
  the core needs no content before the write. The study counted the cost: no wipe in any of the 55 benchmarks, and 3
  more per run of code-in-RAM's self-modifying firmware, 158 against 152 over its two runs ([Wipes](#wipes)).
- **Executability is the ISA's, by region.** The Armv8-M default map makes 0x4000_0000 to 0x5FFF_FFFF and 0xA000_0000
  to 0xFFFF_FFFF execute-never; a fetch there faults in the permission check before any memory access, IACCVIOL; a
  fetch whose read errs, no window or a target without `peek`, is IBUSERR
  ([memory-map.md](../../hardware/cortex-m33/ref/memory-map.md)). c2b35af76 already does exactly this (memory_map.rs:10,
  reset.rs:58-60, translate/mod.rs:459-463): firmware sees no change. What changes is what `peek` means: content
  read ahead, no longer "executable"; the core no longer lists
  executable windows (`code::executable` goes).

## Today, and what it becomes
| Today (feature 13's tip) | Becomes | Crate |
|---|---|---|
| `WriteResponse(())`, `new()`, `Default` (memory.rs:245-254) | `enum WriteResponse { Accepted, Ignored }`, `#[non_exhaustive]` | sim, public |
| `ExecutableMemory` (:154-160) | `Peek`, its doc | sim, public |
| `Peek<S>`, the alias (:467) | the field's type written out | sim |
| `Bus::write -> Result<(), BusFault>` | `-> Result<Option<TargetId>, BusFault>` | sim |
| `write_at` maps the answer to `()` (:722-743) | answers the `WriteResponse`; the leaf makes the id | sim |
| `parts` (:503) | deleted | sim |
| `Code`: `marked[256]`, `area[256]`, `areas` (sim-engine code.rs:43-101) | `ranges: [Range; 512]`, `windows` | sim-engine |
| `Code::covers`, `covers_bits`, `mark`, `executable` (:108-169) | `inside`, `widen` | sim-engine |
| the core's write: `covers`, then the cold compare (:181-216) | `Bus::write`, then `inside`, then `wiped` | sim-engine |
| `__private::marked` | the same seam: "inside a translated range" | sim-engine |
| `Ram::write`, `Flash::write` answer `new()` | `Accepted`; `Ignored` | sim |
| the bench peripherals' and the test chips' writes answer `new()` | `Accepted` | sim-model-bench, sim-test-support |

## Invariants
- Instants, transfers and their order, faults at the access's address, and values masked both ways: the same
  functions, tested by the same tests. Determinism: the key's counter stays unobserved, and a wipe is invisible to
  firmware.
- **Code and its ranges:** every write of the core passes `Bus::write`, whose answer the core tests; the ranges cover
  every byte translated, since the one `Fetch`, private to sim-engine, widens them; `Core::new`, a clone, `bus_mut`, and
  a wipe take a fresh key and empty them. A `TargetId` is made only by the bus's leaf, from the description's index.

### Invariants not enforced by types
- **`ignored-keeps-content`**, new: a write a target answers `Ignored` leaves every byte its `peek` gives as it was.
  No type carries it: the answer is the model's word about its own state. Exit: a model that changes its peeked bytes
  and answers `Ignored` leaves stale code running, observable. It is public API text (`WriteResponse`'s doc), so the
  model's author keeps it; site: `Flash::write`, the one model that answers `Ignored`. Tests from outside: code-in-RAM's
  firmware at every slicing (oracle), and a test per model that a write answered `Ignored` leaves `peek`'s bytes.
- **`target-id-is-the-index`**, new: a `TargetId`'s value and the fetch's `partition_point` both name a position in
  `C::TARGETS`. Both are computed from the one description, the bus's in its constant keys, the core's in `Core::new`;
  no type ties two computations. Exit: a write into code fetched from another target goes unseen. Sites: the leaf's
  id and `Code::widen`. Tests from outside: the wide.rs test of a change of code in each of `Wide`'s executable targets.
- **`marks-cover-cache`** stays gone; `space-is-the-core`, `rare-from-scratch`, `route-index`, `description-sorted`,
  and `even-ends` stay. `even-ends` keeps a range's start on a word inside its window.

## Coverage
- `Code`, `Range`, `inside`, and `widen` aren't generic; their unit tests and sim-engine's code.rs reach every region.
- The leaf's answer is a branch on a constant, the target's `peek`: one instance runs one side. It goes into a function
  generic over the state alone, `answer(response, executable: bool, index)`, that both sides of `Wide`'s targets reach
  in one instance; the leaf passes the constant.
- `write`, `write_rare`, and `wiped` are generic over the chip and the form; one instance of `write` takes a wipe, a
  write outside the range, an ignored write, and a bus fault: forms.rs's per-form tests of feature 13 already store into
  translated code and past it; a store that a target answers `Ignored` joins them.
- `WriteResponse`'s match in `answer` covers both arms through `Ram` and `Flash` in `Wide`.

## Tests that decide "done"
- **Oracle tests:** as listed; no data, count, or assertion changes; the code-in-RAM firmware (both, one run and split
  at every cycle) and all 58 benchmark tests with their stored cycles.
- **New**, the author's: each model's answer (`Ram` accepts, `Flash` ignores and keeps its bytes, a bench block
  accepts); `Bus::write`'s `Some` for an accepted write to a target with `peek`, `None` for one without and for an
  ignored one; `Range::holds` at `lo - 1`, `lo`, `lo + len - 1`, `lo + len`, and an empty range; a range widened below,
  above, and across a gap; a write between two translated pieces of one target wipes (the hull); a fetch into each of
  two targets in one 16 MB widens only its own range; the reference note's citations, checked by the reviewer.
- **Other authors' tests this feature edits** (the study's drafts in 563944bea, adapted to the enum; the author drafts
  them uncommitted, the lead commits them):
  - mechanical, `WriteResponse::new()` to `WriteResponse::Accepted`: sim tests/unit bus.rs (3), route.rs (1),
    models.rs; sim-engine tests/unit forms.rs, instants.rs; sim-isa-armv8m tests/unit align.rs; sim-test-support
    routes.rs; sim-model-bench peripherals/tests.rs;
  - mechanical, `ExecutableMemory` to `Peek` in imports and bounds, about 30 test files, oracle files among them
    (sim-isa-armv8m tests/isa/main.rs, sim-model-cortex-m end_to_end.rs and benchmarks/harness.rs, sim-engine
    tests/props): type lines only;
  - sim tests/unit bus.rs:535, `Ok(())` of a RAM write: `Ok(Some(_))`, matched, since a test makes no `TargetId`;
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
- **Mutants:** `inside` replaced by `false` fails the code tests and the self-modifying firmware; the leaf's `peek` test
  replaced by `true` changes only speed: an expected survivor.

## Speed
Per access against c2b35af76, as in [route.md](route.md#speed): the CPU-only machine for CoreMark, `embench-statemate`,
`membench-arrays-dot`, and `membench-code`; the bench machine, against feature 13's step 1, for
`membench-registers-poll-short` and `-writes`. Frame: pushes before the route, forms 0 2 3 6 7 / 1 4 5 8 9, bench
machine.

| Scheme | CoreMark | `statemate` | `arrays-dot` | `membench-code` | `poll-short` | `writes` | frame |
|---|---:|---:|---:|---:|---:|---:|---|
| feature 13 (`proto-f13-covers`) | -19.63 | -13.05 | -24.83 | -12.63 | -126.8 | -117.6 | 0 0 0 3 3 / 1 1 1 1 1 |
| the answer to a closure (`codetrack`, rejected) | -20.47 | -15.07 | -24.99 | -18.86 | -127.4 | -122.0 | 0 0 0 3 3 / 0 0 0 0 0 |
| `Option<TargetId>` returned (`proto-f14-answer`) | -20.47 | -15.07 | -24.99 | -18.86 | -124.2 | -94.9 | 0 0 0 3 3 / 0 0 0 3 3 |
| shape 1: the same, the range test in a cold tail call | -18.85 | -10.58 | -24.48 | -17.01 | -124.1 | -94.8 | 0 0 0 3 3 / 0 0 0 3 3 |
| shape 2: watched ranges in the bus, a bool returned | -20.44 | -15.07 | -24.93 | -18.84 | -127.4 | -122.0 | 0 0 0 3 3 / 0 0 0 0 0 |
| shape 3: the core's ranges as an argument, a bool returned | -20.44 | -15.07 | -24.92 | -18.83 | -127.2 | -122.0 | 0 0 0 3 3 / 0 0 0 0 0 |

The CPU-only machine's frames: 0 on every form but shape 1's writes, 1 push each.

**Why the returned `Option<TargetId>` costs** (the bench machine's word write, `write::<…, 9>`): every leaf of the tree
returns into one join, carrying a tag (`Ok(None)`, `Ok(Some)`, `Err`) and the index in two registers; the range test
runs after the join with the index as a variable (`movzwl %dx,%eax; sub -0x10b0(%rbx,%rax,8),%esi; cmp …`). The join
also changes LLVM's inlining: one bench block's model write stays a call whose result flows into the join, so the
context and the address live across it in callee-saved registers, pushed at the helper's entry on every path, RAM's
too: three pushes on the word writes. With the closure each leaf tests its own range at a constant offset and returns
on its own; every model is inlined and nothing is live across a call. Shape 1 moves the test to a cold function
reached by a tail call with the index in the fourth argument: the join and the pushes stay, and every accepted RAM
write pays the jump, so it is worse still (12.43 % worst regret). Shapes 2 and 3 keep the test at the leaf, against
the leaf's constant index, and return only a bool: the closure's code, without a closure.

Worst regret over the seven maps against the closure: shape 2 0.01 %, shape 3 0.38 % (the bench map; the argument's
pointer costs a register), `Option<TargetId>` 10.10 %, shape 1 12.43 %. Against feature 13, shape 2 is lower on every
map (feature 13's regret 2.67 % to 3.10 %, shape 2's at most 0.01 %), 3.0 to 11.4 host instructions less per write on
the CPU-only benchmarks and 4 to 8 less on the register benchmarks; `membench-arrays-dot` alone pays up to 2.5 more
per write on the maps, its 18 585 writes against 231 267 reads, and its window stays below feature 13's on the CPU-only
machine. Tables: `target/scratch/n1314/tables.md` of worktree `agent-a897bb82fa97421c6`; the shapes are the branches
`spike-f14-s1` (088ba3da9), `spike-f14-s2` (e1a6010b8), and `spike-f14-s3` (e59dc13f4), each on `proto-f14-answer`.

Targets, for the shape the human picks in [Decision 9](#decisions): every window at or below feature 13's tip,
`generated` equal; on each of the five benchmarks of the table at most 0.3 per access above shape 2's; no push before
the route on any write form; the seven maps' worst regret against shape 2 at most 0.5 %. `Option<TargetId>` as
decided misses all of them. A step that misses goes to the lead.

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
2. `WriteResponse` as the enum, each model's answer, `ExecutableMemory` as `Peek`, the alias written out; the docs.
3. `TargetId`, `Bus::write`'s answer, `Transfers::write` over any answer; `Code`'s ranges; the core's write, `wiped`,
   the split's writes; the marks, their flag and areas, the cold compare, and `parts` deleted; every call site.
4. The llvm-cov run, memcheck, the seven maps, `bench/numbers.toml`, the docs.

## Alternatives rejected
- **The closure hook** (`Bus::write_seen(…, accepted: impl FnOnce(usize))`, the study's): the human rejected a
  closure on `Bus::write` (2026-12-05); shapes 2 and 3 measure as it does ([Speed](#speed)).
- **The marks by address with the 16 MB flag** (features 5b and 12, feature 13's hot test): a test before every write,
  a peek before and after over a mark, one push on every write form; on the CPU-only machine 2.2 to 3.6 per write more
  than the range on CoreMark, `statemate`, and `arrays-dot`, and 11.4 on `membench-code`.
- **C+M**, marks per executable window without 16 MB: a compare per executable window on every write and one push on
  every write form; 3.3 % to 7.8 % regret against C.
- **The ranges in the bus**: the bus would hold an item of translation, and a wipe would still need the core's key.
- **The fetch's index from a bus method**: an engine-only method of the bus; the bisection runs at translation time.
- **The rule of the same bytes kept**: it needs the content before the write, so a peek on every write into a range;
  dropping it costs 3 wipes per run of the self-modifying firmware and nothing on any benchmark.
- **`WriteResponse` as a struct with two constructors** (the study's build): the human chose the enum, so a model's
  author matches it exhaustively; `#[non_exhaustive]` keeps room for a later answer.

## Risks
- **Interleaved code and data in one target**: the range is a hull, so an RTOS that puts hot data between functions in
  one SRAM wipes on each such write. None in the 55; per-target pairs of ranges are the fallback ([Open
  points](#open-points)).
- **A model that answers `Ignored` and changes its peeked bytes** leaves stale code
  ([`ignored-keeps-content`](#invariants-not-enforced-by-types)).
- **One memory at two windows** (the U585's secure aliases, the boot alias): a write through one target into code
  fetched through the other is unseen, as with today's marks (soc-boot backlog, `A-code-marks-aliases`).
- LLVM's choices: the tail-called `wiped` rests on `black_box`; the listing check shows a lost jump.
- The test-file edits are wide (about 40 files, mostly the trait's name); the diff read checks assertions by
  `git diff -w`.

## Mechanisms added, each with what it replaces
`WriteResponse`'s two answers: the answer without content. `TargetId` and `Bus::write`'s answer: the core's test of the
marks before the write. The ranges per target: the marks, their 16 MB flag and areas, and `parts`. `wiped`: the cold
compare and `write_marked`. `Peek`: `ExecutableMemory`, its meaning narrowed. `memory-map.md`: none, a reference note.

## What it deletes
`WriteResponse::new()` and its `Default`; the alias `Peek<S>`; `parts`; `Code`'s `marked`, `area`, `areas`, `Area`,
`covers`, `covers_bits`, `mark`, and `code::executable`; `write_marked` and the peeks around a write; the rule "a
write of the same bytes changes no code".

For the lead: code-in-ram.md and bus.md are records of built features: a line "replaced by feature 14" at their marks,
code-in-ram's Decision 1, and bus.md's Decisions 1 and 3. [concept.md](concept.md), "Code that changes" and "Executable
memory", say the answer and the ranges, and drop the rule of the same bytes. memory.rs's, code.rs's, native.rs's, and
reset.rs's docs change with the code.

## Open points
1. **Interleaved code and data** in one target: one hull per target; a pair of ranges, or `lo` on a halfword with a
   second compare, if a workload shows it.
2. **A flash erase without a write** to the flash (a controller register, a controller's DMA): not seen, as today; it
   needs a way to say "these bytes changed" when a flash controller is modeled.
3. **The 4 KB range table**: `[Range; 512]` inline makes `Core` 4 KB larger and a wipe writes 4 KB; a table sized to
   the description costs a pointer load and a bounds compare per accepted write. Not measured.
4. **`membench-arrays-dot` +0.03 %** against C in the study, off the helpers' path; not chased.
5. **What a peripheral answers**: whether the guideline is "accepted where any state changed", so that a later
   peripheral with `peek` (a buffer memory) is right by default.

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
5. **`TargetId(u16)`**, its field private, made only by the bus; at most 512 targets, a compile error beyond.
6. **`ExecutableMemory` is renamed `Peek`** (public API), meaning only "content readable ahead without side effects".
7. **Executability is the ISA's by region**: the Armv8-M default map's execute-never regions give IACCVIOL, a fetch
   from nothing that peeks IBUSERR; firmware sees no change.

New, for the human, each with a recommendation:
8. **The texts of `Peek`, `MemoryMapped::write`, `Ram`, and `Flash`** as drafted in [Public API](#public-api), and the
   alias `Peek<S>` written out. Recommended. Why: the study's texts, adapted to the enum; the alias would share the
   trait's name.
9. **The shape of the write's answer, measured** (the human, 2026-12-05: no closure on `Bus::write`; spike the
   returned shapes). Returned as decided, `Option<TargetId>` costs 12 to 39 host instructions per write on every map
   with many windows, three pushes on the word writes, and windows above feature 13's (10.10 % worst regret against the
   closure); a cold tail call for `Some` makes it worse (12.43 %). The cost is the join of the tree's leaves, not the
   type: an answer that carries an index out of the leaf leaves the range test after the join and changes LLVM's
   inlining there ([Speed](#speed)). A bool tested at the leaf, against the leaf's constant index, costs what the
   closure costs: the ranges in the bus (shape 2, 0.01 %) or passed to the write (shape 3, 0.38 %).
   Recommended: **shape 2, watched ranges owned by the bus**:
   `Bus::write(…) -> Result<Written, BusFault>`, `enum Written { Plain, Watched }`; `Bus::watch(addr, bytes)` widens
   the watched range of the target whose window holds the bytes, found by the same tree at translation time, and
   `Bus::unwatch_all()` empties them; the core keeps the key and calls `watch` at each fetch and `unwatch_all` at a
   wipe, `bus_mut`, and a clone. Why the bus should own it: a watched range is a debugger's data watchpoint, a fact
   about where writes land, not an item of translation; the bus holds plain data, no key and nothing of the
   translator; a GDB watchpoint or a second master's writes meet the same test with no hook; one copy of the ranges,
   so no invariant between the core's and the bus's. Its costs: two crate-interface methods that only the engine
   calls until a debugger does, and 4 KB of state in the bus that a clone starts empty and `==` ignores. With it,
   `TargetId` (Decision 5) and the invariant `target-id-is-the-index` are not needed: nothing leaves the bus by index.
   Shape 3 keeps the bus stateless but puts an argument on every write, host code's too, and costs 0.38 %. The
   spike set the bus's ranges by the core's index; `watch` by address differs only at translation time.

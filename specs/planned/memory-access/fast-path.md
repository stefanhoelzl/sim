# Feature 17: the fast path from the memory map

Status: built, on memory-access; agreed by the human (2026-12-06, [Decisions](#decisions), 1 to 18); its design read is
done, on the first draft (its findings in [Changes](#changes-after-the-design-read)),
and the later changes are the human's decisions, so there is
no second read ([process](../../process/README.md#a-feature)). Milestone: [memory-access](README.md). It builds on
feature 16's views ([views.md](views.md)), agreed, and on the decisions its author has taken with the human since
([Feature 16's later decisions](#feature-16s-later-decisions)); the code it cites is memory-access's at e8a27c27f with feature 16 as built.
Evidence, none of it merged: the studies' reports and result tables are in [spikes/data/](spikes/data/); their
prototypes (the branches and commits named below), scripts, logs, listings, and dumps weren't kept, and the numbers
here stand:
- the fast-path study, [fastpath-study.md](spikes/data/fastpath-study/fastpath-study.md) (its tables in
  [fps/](spikes/data/fastpath-study/fps/)): the prototypes step 1 `fastpath-step1` (0d608ab02), the map
  `fastpath-map` (aaec3e1dd), and the cache `fastpath-cache` (01b2859ba);
- the prototypes of the merge rule `fastpath-merge` (7546b4b38) and the region `fastpath-own` (69a1426f9), their
  tables in [fastpath-own/fps/](spikes/data/fastpath-own/fps/) (`vsmain-own.md`, `tables-own.md`);
- the map routine, [maproutine.md](spikes/data/maproutine/maproutine.md): the prototype `fastpath-routine`
  (089328d9f; the "pure" form at 871e6735f, the "hybrid" at 089328d9f), the full-U585 map of plain peripheral
  registers "u585p" (`rm/plainregs.rs`, firmware `fw/plainregs.c`);
- the fast miss, **this design**, [fastmiss.md](spikes/data/fastmiss/fastmiss.md): the prototype `fastmiss`
  (35ca9ff9d, on `fastpath-routine`), its tables in [fastmiss/fps/](spikes/data/fastmiss/fps/)
  (`vsmain-fastmiss.md`); its routine dumps, code sizes, translation counts, and Python tree model weren't kept;
- the fast-path profile, [fastpath-profile.md](spikes/data/fastpath-profile/fastpath-profile.md).

Oracle tests: as [feature 13's](route.md), at feature 16's commit.

## Goal
Loads and stores of plain bytes run in generated code with no call to the helper. The translator gets the chip's memory
map at translation: the plain ranges of the targets' views, each with its access, read-only or read-write, as data from
the models' declarations. A site tests the memories, the plain ranges of 64 KiB and more, itself: the first inline at
main's shape, the others in its cold path; the small plain ranges, the peripherals' registers, it reaches through one
generated routine per direction and width shared by every site, a tree over the windows of the targets that have them;
every other access calls the helper, which stays the oracle. A write stops below the code translated from its target,
so a served store never changes code; an access through the helper that changes code patches its instruction's exit.
The translator knows no kind of target. Done when:
- `Layout` carries the map, the ISA emits the site ([The site](#the-site)), and the engine writes the routines ([The
  routines](#the-routines)); no ISA or engine code names RAM, flash, or a peripheral;
- the test after every store instruction, and after every load where `Layout::reads_change`, is gone; an access through
  the helper that changes translated code patches `jmp exit` over its instruction's end and serializes ([The patched
  exit](#the-patched-exit));
- with the map empty, every benchmark, the ISA vectors, slicing, and the code-in-RAM firmware give the same
  observations as with it ([Tests](#tests-that-decide-done));
- the [targets](#speed) hold; `./x bench --write` wrote `bench/numbers.toml` anew, and `./x bench-reference --simulator
  sim` ran on a quiet machine;
- the oracle tests pass with their data and assertions unedited; the other authors' test edits are the
  [listed ones](#tests-that-decide-done);
- `./x gate` passes, and the engine's tests pass under memcheck with `--smc-check=all`.

Out: a per-site answer for callback registers beside plain ones (backlog `B-site-callback-answer`, the human); the
per-site cache ([Alternatives](#alternatives-rejected)); aarch64 hosts (R76.3); a write fast path into a target that
declares its writes as a callback; invalidation finer than feature 14's range per target.

## Feature 16's later decisions
Taken by feature 16's author with the human (2026-12-06) after views.md's agreement, and followed here:
- **`Peek` is removed**: a fetch reads the view's bytes through `sim::memory::Code { fn fetch }`, a sealed crate
  interface that only `Bus<C>` implements; a fetch in a read-callback range or past the bytes is a bus fault.
- **The model owns its size**: `MemoryView::SIZE` (the window) and `BACKED` (the bytes it backs); a target is `Target {
  base, shape: Shape::of::<M>(), read, write }` with no `size` field; sim-model-bench's `Ram<N>`, `Flash<N>`, and
  `Absent<N>`. The map's plain ranges come from `Target::shape`.
- **`Bus::read` answers `(u32, Option<Change>)`**: a read callback's record reaches the core as a write's does.
- **A load that changes translated code is tested only where `Layout::reads_change`**: the chip has a target with
  `BACKED > 0` and a read-callback range. The test after such a load, and the test after every store, are what this
  feature's patched exit replaces.

## Public API
`MemoryView`'s `# Speed` section ([views.md](views.md#public-api)) gets this paragraph after its first sentence, word
for word as the human agrees it:

```rust
/// A range of a view's bytes with no callback of a direction is plain for it. The translator reads the chip's plain
/// ranges at translation, from the models' types: ranges adjacent in guest addresses with the same access are one.
/// Generated code reads the bytes of a range plain for reads, and writes those of a range plain for both directions,
/// without calling the bus. A range of 64 KiB or more, a memory, costs about 5 host instructions where the code tests it
/// first (the ranges plain for both directions first, then the larger before the smaller) and about 4 more per range
/// tested before it. A smaller range, such as a plain register, costs about 30: the code finds it in a search over the
/// windows of the targets that have such ranges, then over the target's own ranges. Any other access calls the bus,
/// about 20 more and the bus's own path; in a target with small plain ranges, a callback register pays the search
/// first, about 28 more. A write at or above the lowest byte of the target that the core has run code from calls the
/// bus; the first run of code below that byte discards the translated code once. So a RAM is plain bytes, a flash plain
/// for reads with a callback for writes, and a peripheral's registers that need no callback are plain bytes of its view.
```

Nothing else public changes.

## Interfaces
Crate interfaces:

```rust
// sim::memory: a target's plain ranges, from its shape (feature 16's `Shape::of::<M>()`), and the offset of its bytes
// in the bus's region, a constant of the chip's type.
pub struct Plain { pub start: u32, pub end: u32, pub access: MapAccess }   // offsets in the target's window
pub enum MapAccess { Read, ReadWrite }                                      // plain for reads; for both
impl Shape { pub fn plain(&self) -> impl Iterator<Item = Plain>; }        // at the translator's creation
impl<C: Chip> Bus<C> {
    pub fn region_mut(&mut self) -> &mut [u8];         // the engine takes its address at an entry
    pub const fn at(index: usize) -> usize;            // the offset of target `index`'s bytes in the region
}

// sim::exec
pub struct Layout { /* … */ pub map: Vec<MapRange>, pub routines: Option<RoutineSlots>, pub region: i32 }
pub struct MapRange {                // a memory: a merged plain range of 64 KiB or more, tested at the site
    pub base: u32, pub len: u32, pub access: MapAccess, pub at: u32,
    pub read_limit: [i32; 3], pub write_limit: [i32; 3],     // context offsets of the u32 limits per width
}
pub struct RoutineSlots { pub read: [i32; 3], pub write: [i32; 3] }   // context offsets of the routines' addresses
impl BlockOut {
    pub fn map(&self) -> &[MapRange];
    pub fn routines(&self) -> Option<RoutineSlots>;
    pub const fn context_at(&self, offset: i32) -> i32;
    pub fn changed_exit(&mut self, pc: u32, cycles: u32, word: u32) -> DynamicLabel;
    pub fn access_then(&mut self, form: AccessForm, fault: FaultExit, then: DynamicLabel);   // a store, a reads_change load
}
```

Private (sim-engine): `routine.rs`, the routines' writer (the tree over windows, its leaves, every jump to a dynasm
label); the routines' table, 32 bytes per small range after the routines in the arena (host address, read and write
limits per width), read rip-relative; `Context.region`, `Context.map: [MapWords; MEMORIES]`, `Context.routines`,
`Context.exit`, `code_write` and `code_run`; `Chipset { access, memories, small, refresh }`; `sources::<C>()`,
`refresh::<I, C>`; `Code::below(id, base)`; `patch_exit`. The helpers keep their five arguments. Private
(sim-isa-armv8m): translate/memory.rs's site and `memory_map::normal(base, len)`.

`MEMORIES`, the context's slots for the memories, is 8 (the prototype's); the chips of the seven maps and u585p have at
most 2 after the merge (flash, SRAM). A chip of more memories sends the rest to the routine, as small ranges, where they
are still served (Decision 16). There is no limit on small ranges: u585p has 303.

## Today, and what it becomes
| Today (feature 16's tip) | Becomes | Crate |
|---|---|---|
| every load and store calls the helper (translate/memory.rs:83-120) | the first memory inline, the others in the cold path, then the routine's `call`, then the helper | sim-isa-armv8m |
| `cmp byte [rsp + changed], 0; jne` after each store instruction (emitter.rs:226-235, block.rs:1052, `Cold::Changed` :1099) and after each load where `Layout::reads_change` (feature 16) | none; the access's call passes its exit through the context (`changed_exit`, `access_then`, `Cold::ChangedAt`) | sim-isa-armv8m, sim |
| `Layout` with the helpers only | `Layout::map`, `routines`, `region` | sim |
| `Shape` without plain ranges | `Shape::plain`; `Bus::region_mut`, `Bus::at` | sim |
| `Context` of 65 632 bytes (native.rs:78, :822) | `region`, `map`, `routines`, `exit`, `code_write`, `code_run` | sim-engine |
| `Engine.access: AccessTable` | `Chipset`; the routines written with the stubs; the refresh | sim-engine |
| `wiped`, `write_cold`, and feature 16's load-change path: `changed`, fresh key, ranges emptied | the same, then `patch_exit` | sim-engine |
| `enter` (native.rs:374), its SAFETY: the code doesn't change while it runs | a site of `patched-exit`, its SAFETY rewritten | sim-engine |

## How it works
```text
 translation ──► plain ranges from every Target::shape, merged by guest address and access
                    ├► memories (>= 64 KiB): read-write first, largest first ──► Layout::map, tested at the site
                    └► small ranges ──► the routines: per direction and width, a tree over windows, written once
 entry (core, key, or blocks changed) ──► refresh: the region's address; limits of the memories and the table entries
                                          whose targets may hold code, only where they moved
 load  ──► memory 0 inline ──hit──► value
             │ miss
             ▼ cold path: memories 1.. ──hit──► value, jmp back
                 └► call routine[read, w] ──CF set──► value, jmp back
                        └► CF clear ──► call read<FORM> (the helper)
 store ──► the same with write limits; through the helper the exit in the context; a change of code
           ──► patch jmp exit at the instruction's end, CPUID; the instruction completes and leaves with CodeChanged
```

**The plain ranges.** `Shape::plain` gives a target's plain ranges from its model's type: its backed bytes outside every
range with a callback of a direction are plain for it; a range plain for reads alone is `Read` (the flash, whose writes
are a callback), one plain for both `ReadWrite`; a range plain for writes alone is left out. The engine, at the
translator's creation, merges plain ranges adjacent in guest addresses with the same access: their bytes are adjacent
in the region by construction (feature 16 lays the targets' bytes out in guest-address order with no gap), so the
merge is exact. A merged range of 64 KiB or more is a memory; the rest are small. The rule reads lengths and accesses,
never a kind of target (the human's rule, Decision 2).

### The site
The memories in the human's order: read-write first, then largest first. A word load, RAM at 0x2000_0000 inline at
region offset `A`, flash at 0x0800_0000 in the cold path at `F`, a chip with small ranges (`D` is the context's depth):

```text
      lea ecx, [rax - 0x20000000]
      cmp ecx, dword [rsp + D + map[0].read_limit[w]]   ; the range's bytes - 3
      jae cold
      mov rdx, qword [rsp + D + region]
      mov eax, dword [rdx + rcx + A]
back: ...
cold: lea ecx, [rax - 0x08000000] ; cmp ecx, [rsp + D + map[1].read_limit[w]] ; jae small
      mov rdx, [rsp + D + region] ; mov eax, [rdx + rcx + F] ; jmp back
small: call qword [rsp + D + routines.read[w]]          ; 7 bytes; only on a chip with small ranges
      jb back                                            ; CF set: served, the value in eax
slow: 6 pushes; mov esi, eax; mov edx, word; lea rdi, [rsp + N]; mov r8, r15; mov rax, read<6>; call rax
      6 pops; bt rax, 32; jc fault; jmp back
```

A store: the same with the write limits and the value in edx; its slow path writes the exit into the context before
the call (`lea r9, [exit_i]; mov [rsp + N + exit], r9`, r9 being saved). A load where `Layout::reads_change` passes its
exit the same way. A `Natural` form tests alignment first; an unaligned access is served inline only where the range is
Normal memory in the default map. A chip with no small range has no routine, and its sites have no `call`: the
generated code of the seven maps and the CPU-only machine is the region prototype's.

### The routines
One routine per direction and width, six in all, written once per translator after the stubs, outside every run; the
site calls it through a context word, so block code stays position-independent.
- **The tree over windows**: its leaves are the windows of the targets that have small ranges and the gaps of 64 KiB or
  more between them; it is split by weight, a window weighing its range count and a gap 16. A gap leaf is a miss at
  once. A window leaf tests alignment once where the window is Device memory, then a balanced tree over the target's
  own ranges, each leaf the range's test. An address in a smaller gap goes on to the window below it and misses in a
  range's limit test; an address below a leaf's base wraps past every limit, so no lower bound is tested.
- **A range's leaf** (read): `lea ecx, [rax - base]; cmp ecx, [rip + entry.read[w]]; jae miss; mov rdx, [rip +
  entry.host]; mov eax, [rdx + rcx]; ret`; a write's stores edx at `[rax + rcx]` after `mov rax, [rip + entry.host]`.
- **Short jumps by the assembler** (Decision 15): every jump is written to a dynasm label, and the assembler resolves
  it; no byte is counted by hand. A jump inside a leaf, to the leaf's own `ret` or miss, and a tree jump over a subtree
  of at most a few leaves (`SHORT_LEAVES`, a constant of the writer) are written in their short form (`BYTE`); every
  other jump is rel32. A short jump whose target lies out of range is the assembler's error when the routines are
  written, an error of the translator's creation, never wrong code. Labels can't express one thing: dynasm doesn't
  choose a jump's size by its distance, so `SHORT_LEAVES` is the writer's choice; the synthetic maps and u585p write
  their routines at every translator's creation, and a choice too large fails there.
- **The calling convention**: in, the address in eax and a store's value in edx; it clobbers rax, rcx, rdx, which every
  access already clobbers, and the flags, which the site spilled before; out, CF set where served (a load's value in
  eax), CF clear where not, eax and edx as they came in. A hit's CF comes from its leaf's `cmp` and survives the `mov`s;
  every miss ends in a failed `cmp` or `test`, CF clear, and a `ret`.
- **The table** of the small ranges, 32 bytes each after the routines, rip-relative: the host address (the region's
  address plus the range's offset) and the limits per width, a write's below its target's translated code.
- **The refresh** writes the context's words and the table at an entry where the core, its code key, or the compiled
  blocks changed; after a translation it visits only the writable ranges whose targets may hold code and writes
  nothing where their "bytes below the translated range" didn't move.

### The patched exit
A served access can't change code, so only an access through the helper can. The access's slow path writes, into the
context's `exit`, the address of its instruction's changed-exit, cold code written after a `jmp` to the instruction's
end that never runs. Where `wiped`, `write_cold`'s split, or feature 16's load-change path finds that the access changed
translated code, it does feature 14's work (`changed`, a fresh key, every range emptied), then `patch_exit`: it reads
the boundary from the never-run `jmp`'s displacement, writes `jmp exit_i` over the 5 bytes at the boundary through the
arena's write map, and runs `CPUID`, since the code is written at another address than it runs at. The instruction
completes its remaining transfers (the stale limits only lower), reaches the jump, and leaves with `CodeChanged`; the
flush drops the block. A change of code takes effect at the next instruction.
- **The boundary inside a block**: every encoding's `no_jump_into_a_patch` checks that no jump lands inside the 5 bytes,
  in a block and in its stepping version, whose boundary's stores and check follow the instruction there
  (sim-isa-armv8m src/translate/tests/stops.rs:310; [stepping-version.md](../exceptions/stepping-version.md)).
- **The end of a block's last instruction**: the block's exit follows, `give_back`'s `add r15, imm` (4 or 7 bytes, or
  none) and the chainable `jmp` (5 bytes), whose `after` label lies past it. The check is extended to every
  changed-exit boundary; a block that ends in such an access is tested. A chained jump is never patched into a block
  that left by `CodeChanged`, since the flush drops it first.
- **The host flags**: `code_changed` writes the flags held only in EFLAGS to their words before the boundary
  (emitter.rs:232-235), so the exit's `add r15` clobbers no guest flag; tested with a flag-setting instruction before a
  code-changing store.
- **`enter`** (native.rs:374): its SAFETY comment names the patch, made on the same thread, between the access's call
  and its return, at a boundary the running code reaches only after the return.

## Invariants
- Instants, transfers and their order, faults at the access's address, and values masked both ways: a served access is
  a plain range's bytes, which feature 16's bus reads and writes the same way, at no instant; every other access is the
  helper's, unchanged. Determinism: the words, the table, and the routines are functions of the chip, the core, and its
  code; a patch and its `CPUID` are invisible to firmware.
- **The map is the description's**: computed from `C::TARGETS` and their shapes at the translator's creation.
- **A served access can't fault**: its last byte lies inside a plain range of its direction.
- **The region's address by structure**: feature 16's region doesn't move while a run borrows the core; a new one comes
  only with a fresh code key, which the entry's refresh sees.

### Invariants not enforced by types
- **`write-below-code`**, as feature 18 rewrote it ([site-layout.md](site-layout.md#invariants)): every write limit an
  immediate in the code of a translator, in a block or a routine, lies at or below the lowest byte of its range's
  targets in the hull of the ranges the core has translated. No type carries it: numbers in machine code, from `Code`'s
  hulls. Sites: `Engine::translate`, the fold after each block's fetches and the lowering before `place`; `check`, the
  limits from the core's code at every fresh key; `rewrite_routines`, the patch of the routines' immediates; the emitter's
  `write_limit`. Exit: a block written with a limit above code translated later, a store served into translated code,
  stale code running. Tests from outside: the code-in-RAM firmware at every slicing (oracle), the `flushes` test (3 and
  80), a store just below and one at the limit after a lowering, in a memory and in a small range, and two translators
  of one core (a test chip each).
- **`routine-carry`**, new: a routine sets CF exactly where it served the access and leaves eax and edx as they came
  where it didn't. No type carries it: generated code. Sites: `routine.rs`'s leaves and gap leaves, the site's `jb`.
  Exit: a missed access taken as served returns garbage, or a served one is made twice by the helper. Tests from
  outside: the ISA vectors on a chip whose data lies in small ranges; the u585p firmware, plain and callback registers,
  against the helper alone.
- **`patched-exit`**: the 5 bytes at the end of an access's instruction in the running block are free to overwrite once
  that access changed code. No type carries it: machine code. Sites: `patch_exit` (sim-engine native.rs: the write and
  `CPUID`), `enter` (its SAFETY), `Cold::ChangedAt` (sim exec/block.rs), and the ISA's accesses that write the exit.
  Exit: a jump into the patched bytes, or a stop's later write into a dropped block, runs torn code. Tests from
  outside: the code-in-RAM firmware at every slicing, a store-multiple whose first word changes code, a load that
  changes code where `reads_change`, an access as a block's last instruction, a boundary that holds a stop's patch,
  `no_jump_into_a_patch` over every changed-exit boundary, and memcheck with `--smc-check=all`.
- **`space-is-the-core`** (bus.md) gains `refresh` and `patch_exit` as sites; **`rare-from-scratch`** (route.md):
  unchanged, the exit being in the context; feature 16's check that a target's shape is its model's covers the map,
  which reads `Target::shape`.

`unsafe` stays in the engine's module: the generated code's dereference of the region's address (the named exception
"guest memory arena / baked host pointers") and `patch_exit`'s write. sim has no `unsafe`. Its sanitizer is memcheck
with `--smc-check=all`, as feature 14's.

## Coverage
- `sources::<C>` and `refresh::<I, C>` are generic over the chip; coverage counts one instance. A test chip of the
  engine's tests reaches every arm in one: two adjacent ranges merged, one that stops short of its window's end, a
  read-only and a read-write memory, more memories than `MEMORIES`, small ranges in three targets with a gap of 64 KiB
  or more and a smaller one, and a write limit below translated code.
- `routine.rs`, `patch_exit`, `Code::below`, and the site's emitter aren't generic; the ISA's unit tests emit with maps
  of 0, 1, and 2 memories, with and without routines, read-only and read-write, `Natural` and `Any`; the engine's tests
  run each. The routines' every leaf kind (window, gap, Device alignment, range hit, range miss) runs in the engine's
  tests on the test chip, and the ISA vectors run once more on a chip whose data lies in the map's second memory and
  once on one whose data lies in small ranges.
- The helpers keep their one instance per form ([route.md](route.md#coverage)).

## Tests that decide "done"
- **Oracle tests:** as listed; no data, count, or assertion changes; all 58 benchmark tests with their stored cycles,
  the code-in-RAM firmware at every slicing, and the `flushes` test (2 and 79).
- **The fast path off** (the milestone's oracle): each benchmark test, the ISA vectors, slicing, and the code-in-RAM
  firmware run once more on a translator with an empty map and no routines (Decision 12), with the same observations
  and cycles.
- **New**, the author's: the map of a chip (merge, order, memories and small ranges, a `Read` range for a flash); a load
  and a store at each memory's and small range's first and last byte and one past it, each width; a callback register
  between plain ones and a target of callbacks only, each through the routine to the helper; a gap leaf; an unaligned
  word in Normal memory served and one in Device memory missed; a store just below the write limit and at it (the
  helper, one flush, the patched exit, the next instruction sees the new code); an `STM` whose first word changes
  code; a load that changes code where `reads_change`; an access as a block's last instruction; an `ADDS` before a
  code-changing store; a run after `bus_mut` and after a clone; the steady-state allocation test with routines; the
  ISA's test layout with two memories and routines, under which every encoding's
  `no_jump_into_a_patch`, extended to changed-exit boundaries, and the shape tests run; the u585p firmware
  (`fw/plainregs.c`, as a benchmark test, its checksums from the helper alone).
- **The synthetic maps** (Decision 17), the tests that decide "done" for the map and the routines: chips generated
  deterministically by the engine's tests, one per systematic case, not a property test:
  - no small plain range (no routine, no `call`); exactly one small range; many targets with small ranges; one target
    with many ranges;
  - a gap between two windows of small ranges just below 64 KiB and one just above (a window leaf, a gap leaf);
  - adjacent plain ranges that merge (same access, one target's end at the next's start) and ones that don't (another
    access, or a range short of its window's end);
  - a window at the top of the address space (its last byte at 0xFFFF_FFFF);
  - unaligned accesses at a range's edge, in Normal and in Device memory;
  - a callback range between plain ones, in a memory and in a small target.

  Each runs, at every address of interest (each range's first and last byte, one before, one past, and the edges'
  straddles), a load and a store of every width, aligned and not, through the fast path and through a translator with
  an empty map; the oracle is the helper: the fast path gives exactly the helper's answers, values, faults, and the
  bytes after each store.
- **Other authors' tests this feature edits** (the author drafts them uncommitted, the lead commits them):
  - **the access no longer starts with the call**, 17 of sim-isa-armv8m src/translate/tests.rs, through `assert_access`
    (:775): `a_base_or_an_index_in_a_state_word_computes_the_address_in_its_scratch`,
    `a_load_dual_with_writeback_computes_it_without_a_copy`, `a_load_from_the_stack_computes_its_address_in_eax`,
    `a_load_with_an_offset_computes_its_address_in_eax`, `a_post_indexed_load_computes_its_writeback_without_a_copy`,
    `a_post_indexed_store_computes_its_writeback_without_a_copy`,
    `a_pre_indexed_load_computes_its_address_and_its_writeback_without_a_copy`,
    `a_pre_indexed_store_computes_its_address_and_its_writeback_without_a_copy`,
    `a_store_dual_with_writeback_computes_its_addresses_without_a_copy`, `a_store_of_rax_at_rdx_swaps_them`,
    `a_store_with_an_offset_computes_its_address_in_eax`, `an_exclusive_load_with_an_offset_computes_its_address_in_eax`,
    `the_acquire_and_release_forms_take_the_base_as_the_address`, `the_literal_form_moves_its_address_into_eax`,
    `the_register_forms_compute_their_address_in_eax`, `the_table_branches_compute_their_address_in_eax`,
    `the_unprivileged_forms_compute_their_address_in_eax`: `assert_access` learns the inline head and the cold path,
    then finds the call; their claims, the address in `eax` with no copy, unchanged;
  - **the bound of cold paths**, `a_load_of_the_pc_writes_the_bound_of_cold_paths` (:304): `COLDS_PER_INSTRUCTION`
    (mod.rs:103) grows; the claim unchanged;
  - **the code test**, `a_store_and_no_load_tests_for_a_change_of_code` (:983), and feature 16's tests of the load's
    test where `reads_change`: claims that change, to "a store's call, and a load's where `reads_change`, passes its
    exit; a load's elsewhere none" (Decision 13);
  - **the context's size**, `the_table_lies_at_offset_96_a_multiple_of_its_entries` (native.rs:819-822): the literal
    grows; the offset, 96, unchanged;
  - **the arena filled once**, `a_stop_past_stale_flags_is_exact_past_the_flush_of_a_full_arena` (stops.rs:732): the
    filler count derived from the block's size, so they fill it once; its claims unchanged.
  The studies' other failures are their own layouts (the bench machine's description tests and `CpuOnly`'s tests of
  the study's region, `harness.rs:67` reading `sram.bytes()`), which feature 16 replaces; the page tests pass under
  nextest.

## Speed
**The 22 baselines** against main's translator (the window's instructions, as the gate's speed check judges), the fast
miss's run (`vsmain-fastmiss.md`), each with its margin to 2 %:

| Benchmark | main's window | % (per access) | margin |
|---|---:|---:|---:|
| coremark | 16 926 436 | +1.78 (+0.37) | **0.22** |
| embench-aha-mont64 | 10 890 659 | +0.02 (+0.03) | 1.98 |
| embench-crc32 | 16 393 439 | +0.01 (+0.00) | 1.99 |
| embench-cubic | 17 635 359 | +0.02 (+0.01) | 1.98 |
| embench-edn | 17 967 543 | +0.02 (+0.00) | 1.98 |
| embench-huffbench | 12 527 591 | +0.03 (+0.01) | 1.97 |
| embench-matmult-int | 19 169 671 | +0.02 (+0.00) | 1.98 |
| embench-minver | 15 797 655 | +0.03 (+0.01) | 1.97 |
| embench-nbody | 11 172 335 | +0.01 (+0.00) | 1.99 |
| embench-nettle-aes | 15 645 777 | +0.03 (+0.01) | 1.97 |
| embench-nettle-sha256 | 11 421 311 | +0.03 (+0.01) | 1.97 |
| embench-nsichneu | 16 034 753 | +0.04 (+0.01) | 1.96 |
| embench-picojpeg | 16 853 518 | +0.03 (+0.01) | 1.97 |
| embench-qrduino | 13 659 669 | +0.04 (+0.01) | 1.96 |
| embench-sglib-combined | 14 591 442 | +0.01 (+0.00) | 1.99 |
| embench-slre | 14 345 018 | +0.01 (+0.00) | 1.99 |
| embench-st | 14 565 702 | +0.03 (+0.02) | 1.97 |
| embench-statemate | 9 921 015 | +0.04 (+0.00) | 1.96 |
| embench-ud | 15 193 670 | +0.02 (+0.00) | 1.98 |
| embench-wikisort | 10 627 819 | +0.03 (+0.01) | 1.97 |
| membench-system | 65 397 578 | +0.03 (+0.01) | 1.97 |
| membench-arrays | 261 349 489 | -0.00 (-0.00) | 2.00 |
| **within 2 %** | | **22 of 22** | |
| the 20 together | 291.3 M | +0.13 % | |

- CoreMark is the closest: translation Rust, +0.37 per access, 0.32 of it already at df1c8ae8a; its window 17 228 365,
  9.3 k under the region prototype's, since the refresh writes only what moved; `generated` equals main's to the
  instruction (14 407 989). Translation (`Engine::block`, inclusive) +0.40 % over the region prototype.
- Against df1c8ae8a over the 55: -44.74 %.
- **The routine alone** ("pure", every flash read through it): 19 of 22, `crc32` +6.39 %, `nettle-aes` +7.53 %,
  `picojpeg` +2.07 %: a flash read pays the call. Memories at the site keep them at main's shape.

**The seven maps' worst regret** (the route maps' rule, in the group of `fastpath-map`, `fastpath-cache`,
`fastpath-merge`, `fastpath-own`, the hybrid routine, and the fast miss): **1.64 % (g0)**, the region prototype's
1.65 %, the hybrid's 1.68 %; within the group of the region prototype, the hybrid, and the fast miss, 0.00 %. None of
the seven maps has a small plain range, so their sites carry no `call`; the 1.6 % left on every map is the cache's
flash reads served inline, which the map pays 4 more for in the cold path.

**The full U585 with plain peripheral registers** (u585p: 101 peripherals of 12 word registers, six plain, 303 small
ranges and two memories, 305 in all), host instructions per access (`fastmiss.md`, table 3):

| Access | helper | fast miss |
|---|---:|---:|
| plain register read (over the same loop on SRAM) | +99.5 | **+28.3** |
| plain register write | +108.3 | **+25.3** |
| callback register in a target with plain ones (over the helper) | 0 | +28.1 read, +25.1 write |
| callback register in a target of callbacks only, the bench blocks (over the helper) | 0 | +14.3 `poll-short`, +18.9 `poll-long` |

A plain register through the routine is 3.6 times cheaper than through the helper. A callback register beside plain
ones pays the search and misses, +28 over the helper: backlog `B-site-callback-answer` (the human). On u585p the
register benchmarks fall or rise -29 % to +15 % against the region prototype, which sent every peripheral access to the
helper, and CoreMark, `arrays-dot`, and `statemate` fall 12 % to 37 %, since the prototype's cap of 8 left the flash
out there.

**The register benchmarks and `membench-code`** against their baselines: `poll-short` 83.0 M against feature 13's
first step's 240.0 M, every other register benchmark listed by the author at step 4 from that commit's
`bench/numbers.toml`; `membench-code` 109.55 M against feature 5's 956.5 M (-88.5 %), +67 % over `membench-system`, the
same kernels with code in flash: its stores at or above SRAM's translated code take the helper, accepted by the human.
On the bench machine (no small range, no routine) the register benchmarks equal the region prototype's within 0.0002 %.

**Code size**: the six routines on u585p 62 654 bytes (rel8 jumps 19.4 % of the saving, the tree over windows 6.8 %)
and the table 9 760 bytes; none on a chip with no small range. A site's cold path on u585p 13 bytes for the routine.
Generated code over the 53 CPU-only benchmarks 9.21 MB, +26 % over step 1: the inline path and the cold paths.

**Targets**, against main's translator and measured at step 5 with `./x bench` and the route maps from the author's
tree: each of the 22 within 2 %, CoreMark included (Decision 14); `generated` on CoreMark at most main's 14 407 989;
the seven maps' worst regret at most 1.7 % in the group of `fastpath-map`, `fastpath-cache`, `fastpath-merge`,
`fastpath-own`, `fastmiss`, and the tip; the synthetic maps give exactly the helper's answers (Decision 17); on u585p,
for information, a plain register at most +30 per access over the SRAM loop and a callback register at most +30 over
the helper; the register benchmarks
and `membench-code` below their baselines; the listing check. A miss goes to the lead
([principles](../../architecture/principles.md#measured-not-assumed)). Before the merge into `main`, `./x
bench-reference --simulator sim` on a quiet machine measures the wall time the counts don't see.

### The listing check
Feature 15's ([inline-models.md](inline-models.md#the-listing-check)) for the helpers: 0 pushes before the route on all
ten forms of both runners. For the generated code, the ISA's unit tests assert each form's inline head, its cold path's
`call` and `jb` where routines exist and none where not, and no test after an access; the assembler resolves every jump
of the routines.

## Steps
Commits in the author's worktree, which the lead squashes; each compiles, passes `./x check`, and is measured with
`./x bench` and the listing check.
1. `Shape::plain`, `Bus::region_mut` and `Bus::at`; the map in the engine (merge, memories and small ranges, order),
   the context's words and the refresh; the emitter unchanged, so `generated` equal.
2. The site: the first memory inline, the others in the cold path, then the helper; unaligned accesses inline in Normal
   memory; the ISA's shape tests and the vectors with data in the second memory.
3. The routines: the tree over windows, the leaves, the jumps to labels, the table and its refresh; the site's `call`;
   the synthetic maps; u585p added to the route maps' scripts as a map for information (Decision 17).
4. The patched exit through the context's `exit`, for stores and for loads where `reads_change`; the tests after
   accesses deleted; `enter`'s SAFETY; the stop, slicing, flags, last-instruction, and memcheck tests.
5. The fast path off: the oracle runs; the other authors' test edits; the seven maps and u585p, `bench/numbers.toml`;
   `./x bench-reference --simulator sim` on a quiet machine.

## Alternatives rejected
- **The map's linear chain, at most 8 ranges** (`fastpath-own`): on u585p the cap fills with SRAM and 7 peripheral
  ranges and drops the flash (CoreMark +16 %), and a plain register past the 8 costs the helper's +99.5.
- **The routine for every range, "pure"** (`fastpath-routine` 871e6735f): 19 of 22 within 2 % (`crc32` +6.39 %,
  `nettle-aes` +7.53 %), every peripheral read on the seven maps +3 (worst regret 1.91 %).
- **The hybrid routine, a tree over ranges** (`fastpath-routine` 089328d9f): CoreMark +2.03 %, 21 of 22, its Rust
  bookkeeping; a callback access to a target of callbacks only walks the whole tree, +23.6 to +28.9.
- **Every gap a leaf** (`FASTMISS_T=0`): +2.1 per plain access, nothing gained for the bench blocks.
- **rel32 jumps only**: routines 77 758 bytes against 62 654.
- **The per-site cache** (`fastpath-cache`): 22 of 22, worst regret 1.61 %, but 10 fill helpers, 22 bytes of data per
  access, patching of sites in the run, and 43 `no_jump_into_a_patch` failures.
- **The code test after every store instruction**: 17 of 22 within 2 % (`huffbench` +3.74 %, `wikisort` +2.80 %,
  `statemate` +2.66 %, CoreMark +2.32 %).
- **The range test inline** on each served write: 4 of the 20 within 2 % (est.); **the address or limits in a slot per
  site**: 2 of the 20 (est.); **fewer call-site saves, the call kept**: 0 of the 20 (est.).
- **"Largest first" without the merge**: the u585s map's worst regret 13.53 %.
- **The exit in a sixth helper argument**: `too_many_arguments` at most 5.

## Risks
- **Thin margins**: CoreMark 0.22 points under 2 %, the maps 0.06 under 1.7 %; translation Rust or the cold code can
  cross them.
- **Generated code +26 %**, the routines up to 63 KB on a chip of hundreds of plain registers, and the instruction
  cache: callgrind counts instructions, not misses; `./x bench-reference` measures the wall time.
- **A callback register beside plain ones** pays the search, +28 per access (`B-site-callback-answer`).
- **Patching a running block**: `CPUID` once per change of code (158 in the self-modifying firmware's two runs, none in
  any benchmark); a stop that restores its bytes into a dropped block (`patched-exit`'s test). One thread per machine.
- **Flash reads in the cold path**: 4 more per flash read than RAM's, within 2 % because main had the same shape.
- **Code in RAM below data**: every write at or above the target's lowest translated byte takes the helper
  (`membench-code` +67 % over `membench-system`).
- **The weights of the tree** (64 KiB, 16) are measured on u585p and the seven maps, not on a chip of many targets of
  callbacks only beside plain ones.
- **LLVM's choices** in the helper: as before; the listing check shows a frame.

## Mechanisms added, each with what it replaces
The memories at the site: the call per access for RAM and flash. The routines: the call per access for small plain
ranges. The write limits: the test after each access for served stores. The patched exit: the test of `changed` after a
store, and after a load where `reads_change`. The merge rule: none, the map's order. `Shape::plain` and the region's
offsets: the prototypes' `Chip::VIEWS` and per-target byte functions.

## What it deletes
The test after each store instruction and after each load where `reads_change` (emitter.rs:226-235, block.rs:1052
`changed`, its `Cold::Changed` use, feature 16's load test); the call at every plain access. For the lead: concept.md's
"The helper" says the map and the routines; helper.md and code-tracking.md are records of built features.

## Open points
1. **A callback register beside plain ones**: `B-site-callback-answer`, a per-site answer that remembers a miss.
2. **Flash reads inline**: a second inline range, if a workload shows it.
3. **The instruction cache**: measured by `./x bench-reference` only.
4. **A range plain for writes alone**: left out of the map; no model has one.
5. **The tree's weights on other chips**: the first U585 peripherals measure them on the real map.
6. **aarch64**: the inline shape, the routines, and the patch are x86-64's; aarch64 waits (R76.3).

## Decisions
The human's, 2026-12-06, recorded as taken:
1. **The fast path is the memory map**: the translator gets the chip's plain ranges with their access at translation;
   the site tests the memories at main's shape, the first inline, then the helper.
2. **The inline rule is general**: merge plain ranges adjacent in guest and host addresses, then writable first,
   largest first.
3. **The address comes from the context**: the region's (feature 16).
4. **No knowledge of kinds of target**: the map is data from the models' declarations.
5. **Each plain read-write range has its own write limit**: its end, lowered to the lowest byte the engine translated
   from it; writes at or above it take the helper.
6. **Flash-like targets declare writes as a callback**, so they have no write fast path.
7. **Code-in-RAM writes above the limit take the helper**, accepted; `membench-code` isn't a 2 % baseline.
8. **An access through the helper that changes translated code patches a `jmp exit`** over the end of its instruction
   in the running block and serializes (`CPUID`), in place of the test after every store, and, with feature 16's later
   decision, after every load where `reads_change`. Its named invariant is `patched-exit`.
9. **The framework owns the views' bytes** (feature 16): the region's address and constant offsets; the merge exact by
   construction.
10. **The fast-miss form of the shared map routine**: each site checks the memories, ranges of 64 KiB and more, in its
    own cold path; the small plain ranges go through one shared generated routine per direction and width, a weighted
    tree over the windows of the targets with plain ranges, gaps of 64 KiB and more as leaves, then that target's own
    ranges; rel8 jumps; the refresh only on a change. No limit on the number of ranges.
11. **A callback register beside plain ones** costs the search, about 28 over the helper: backlog
    `B-site-callback-answer`.
12. **The fast path off** is a translator with an empty map and no routines, made through the engine's test seam, the
    milestone's oracle runs.
13. **The exit through the context**, so the helpers keep five arguments; the claims that change as drafted (the code
    test's, the stop test's filler count); the page tests unedited.

14. **The targets**: every one of the 22 baselines within 2 % of main's translator, CoreMark like every other, with no
    tighter limit; the seven maps' worst regret at most 1.7 % in the group named; on u585p a plain register at most
    +30 per access over the SRAM loop, a callback register at most +30 over the helper.
15. **The routines' jumps to dynasm labels**: the assembler resolves every jump, and a short jump out of range is its
    error at emission; no hand count of bytes and no named exception or test of one. The size of a jump is the writer's
    choice (`SHORT_LEAVES`), the one thing labels don't express; the routines written for the synthetic maps and u585p
    meet a wrong choice.
16. **8 context slots for memories**; more memories are served through the routine.
17. **Two kinds of maps**: (a) the synthetic maps, generated deterministically, one per systematic case, with the helper
    as the oracle, are the tests that decide "done" ([Tests](#tests-that-decide-done)); (b) the u585p map is a
    measurement for information, outside the regret's group, with `plainregs.c` as its benchmark.
18. **The seven maps' worst regret, 5.25 % against the 1.7 % target, accepted** (the human, 2026-12-06): the register
    benchmarks pay feature 16's view check, about 5 host instructions per access to a callback register (+7 to +9 % of
    their windows), which the group's earlier variants never paid; the compute benchmarks are at or below them. The
    maps' reference is now the tip; removing the 5 instructions is the backlog's `B-site-callback-answer`.

## Changes after the design read
The design read's findings on the first draft (2026-12-06), each rewriting the section it names:
1. The framework owns the bytes: the region's address and constant offsets ([Interfaces](#interfaces)).
2. The final shape measured: first on `fastpath-own`, then, for this draft, the routine's forms on `fastpath-routine`
   and `fastmiss` ([Speed](#speed)).
3. The merge is exact and allocator-independent by construction.
4. A target over part of a view: unnecessary under the region.
5. No per-target byte functions; the map reads `Target::shape`.
6. No cap on plain ranges: memories at the site (8 slots), small ranges in the routines, unlimited.
7. The patched exit at the end of a block's last instruction, `no_jump_into_a_patch` over every changed-exit boundary,
   `enter` a site.
8. The host flags at an access's end, tested.
9. The exit through the context, five helper arguments.
10. The ISA vectors with data in the second memory and in small ranges ([Coverage](#coverage)).
11. The page tests unedited; no benchmark flushes inside its window.
12. `membench-code` and the register benchmarks judged against their baselines.
13. The public text states the order and the routine's cost.
14. The cited lines are e8a27c27f's.

The third draft, on the human's decisions of 2026-12-06: the fast-miss routine (Decision 10) in place of the cap of 8;
feature 16's later decisions ([above](#feature-16s-later-decisions)): `Code::fetch` in place of `Peek`, `Shape` and
`BACKED`, `Bus::read`'s `Change`, the load's change test where `reads_change`, which the patched exit replaces too.
The human's decisions on the third draft's Decisions 14 to 17 (2026-12-06): CoreMark within 2 % like every baseline;
the routines' jumps to labels, the hand count and its exception gone; 8 slots; the synthetic maps as the tests that
decide "done" and u585p for information.

## Changes by the author
Each from the author's work or the diff read, 2026-12-06; the first the human accepted as a departure.
1. **A window's leaf tests alignment for every window** (the human's, departure 1): a halfword or a word tests its
   alignment once at each window's leaf, `test al, width - 1; jnz miss`, not only where the window is Device memory;
   an unaligned access to a small range goes to the helper, Normal memory or not.
2. **The 2 GiB reach rule**: a memory is a merged plain range of 64 KiB or more whose bytes lie within `i32::MAX` of
   the region's start (sim-engine map.rs, `REACH`, `Map::from_sources`), since the site reaches them at a 32-bit
   signed displacement from the region's address; a range past them goes to the routines, which hold its host
   address.
3. **No exit where no code follows**: an instruction that ends every path, such as `LDR pc`, `POP` or `LDM` with the
   pc in its list, TBB, or TBH, passes no exit of a change of code; its access writes 0 into the context's `exit`. A
   branch after an access that changed code could leave through the indirect table, which matches the pc alone, into
   a stale cached block; so `patch_exit`, where `exit` is 0, empties the indirect table: the branch misses, returns to
   the engine, and the engine's key check flushes the blocks. The change takes effect at the next instruction, as
   with a patched exit.
4. **Added interfaces**: `BlockOut::region` (the displacement of the region's address at the code's depth);
   `BlockOut::changed_ends` (the ends of the instructions with an exit of a change of code, the read-only seam of
   `no_jump_into_a_patch`); `MapRange::limit(width)` (the index of a width in the limits); `BlockOut::access_then`
   takes `Option<DynamicLabel>`, none where no code follows; `Code::translated` (sim-engine, the targets with a
   translated range in the order of their first fetch).
5. **Changed interfaces**: `Bus::at` answers the layout's `u32`; `TargetId` converts into a `u16`; the offset of the
   context's `exit` in the layout is `Layout::changed_exit`, since `Layout::exit` is the exit stub's address.
6. **The refresh visits only the ranges of translated targets**, as [The routines](#the-routines) states: the first
   build visited every read-write range and wrote every table entry at each refresh, 303 of each on u585p. `Code`
   keeps the ids of the targets with a translated range; the map keeps each target's read-write ranges; a refresh that
   isn't a full one visits only the translated targets' ranges and writes only the table entries it changed. On u585p:
   CoreMark 21.94 M to 17.50 M, `membench-code` 249.6 M to 232.5 M; `generated` equal on every benchmark.

## Commits not kept
The commits this note names that neither main nor memory-access holds (e8a27c27f, 0d608ab02, aaec3e1dd, 01b2859ba,
7546b4b38, 69a1426f9, 089328d9f, 871e6735f, 35ca9ff9d and df1c8ae8a) were prototypes, spikes, baselines, or states
before a rebase; they weren't kept, and the numbers here stand.

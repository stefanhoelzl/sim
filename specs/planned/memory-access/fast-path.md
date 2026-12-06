# Feature 17: the fast path from the memory map

Status: draft, after its design read; the human's decisions of 2026-12-06 are recorded as taken ([Decisions](#decisions),
1 to 9), the new ones wait for the human (10 to 14); the findings are in ([Changes](#changes-after-the-design-read)).
Milestone: [memory-access](README.md). It builds on feature 16's views ([views.md](views.md)), whose bytes the framework
owns in one region; the code it cites is memory-access's at e8a27c27f with feature 16 as views.md describes it. Evidence,
none of it merged, all in this repository:
- the fast-path study, `target/scratch/fastpath-study.md` of worktree `agent-add0d76e449a3feb7`, its tables and scripts
  in that worktree's `target/scratch/fps/`: step 1 `fastpath-step1` (0d608ab02), the map `fastpath-map` (aaec3e1dd: the
  shared part 708f1b96b, then 4f74d3c42 to 397603fbf), and the cache `fastpath-cache` (01b2859ba);
- measured for this note with the study's scripts, in `target/scratch/fps/` of worktree `agent-abbd3f5ccef3fd784`: the
  merge rule on the map, `fastpath-merge` (7546b4b38; `tables-merge.md`, `vsmain-merge.md`); the final shape, the merge
  rule with feature 16's ownership, every view's bytes in one region in guest-address order read at constant offsets,
  `fastpath-own` (69a1426f9; `bench-own-f.txt`, `vsmain-own.md`, `tables-own.md`, the maps' files
  `machine-maps-*-own.rs`, `run-variant.sh`);
- the fast-path profile, `target/scratch/fastpath-profile.md` of worktree `agent-ad790dfb8ec408506`.

Oracle tests: as [feature 13's](route.md), at feature 16's commit.

## Goal
Loads and stores of plain bytes run in generated code at main's shape, with no call. The translator gets the chip's
memory map at translation: the plain ranges of the targets' views, each with its access, read-only or read-write, as
data from the models' declarations. It emits one range's access inline and the others in cold code, then the call of the
helper, which stays the path of every other access and the oracle. A write stops below the code translated from its
target, so a served store never changes code; a store through the helper that changes code patches its instruction's
exit. The translator knows no kind of target. Done when:
- `Layout` carries the map, and the ISA emits main's shape for its first range, the others in cold code, then the
  helper ([How it works](#how-it-works)); no ISA or engine code names RAM, flash, or a peripheral;
- the test after every store instruction is gone; a store through the helper that changes translated code patches
  `jmp exit` over its instruction's end and serializes ([The patched exit](#the-patched-exit));
- with the map empty, every benchmark, the ISA vectors, slicing, and the code-in-RAM firmware give the same
  observations as with it ([Tests](#tests-that-decide-done));
- the [targets](#speed) hold: the 22 baselines within 2 % of main's translator, the seven maps' worst regret, the
  listing check; `./x bench --write` wrote `bench/numbers.toml` anew, and `./x bench-reference --simulator sim` ran on a
  quiet machine;
- the oracle tests pass with their data and assertions unedited; the other authors' test edits are the
  [listed ones](#tests-that-decide-done);
- `./x gate` passes, and the engine's tests pass under memcheck with `--smc-check=all`.

Out: the per-site cache ([Alternatives](#alternatives-rejected)); aarch64 hosts (R76.3); a write fast path into a
target that declares its writes as a callback; invalidation finer than feature 14's range per target.

## Public API
`MemoryView`'s `# Speed` section ([views.md](views.md#public-api)) gets this paragraph after its first sentence, word
for word as the human agrees it:

```rust
/// A range of a view's bytes with no callback of a direction is plain for it. The translator reads the chip's plain
/// ranges at translation, from the models' types and the chip's description: ranges adjacent in guest addresses with
/// the same access are one, and the code tests them in order, the ranges plain for both directions first, then the
/// larger before the smaller. Generated code reads the bytes of a range plain for reads, and writes those of a range
/// plain for both directions, without calling the bus. An access to the range the code tests first costs about 5 host
/// instructions, one to each other plain range about 4 more per range tested before it, and any other access calls the
/// bus, about 20 more and the bus's own path. A write at or above code translated from the target calls the bus. So a
/// RAM is plain bytes, a flash plain for reads with a callback for writes, and a peripheral's registers that need no
/// callback are plain bytes of its view.
```

Nothing else public changes.

## Interfaces
Crate interfaces:

```rust
// sim::memory: a target's plain ranges, computed from its literal's `ranges` (its model's RANGES) and its bytes
// (views.md, "Interfaces"), and the offset of its bytes in the bus's region, a constant of the chip's type.
pub struct Plain { pub start: u32, pub end: u32, pub access: MapAccess }   // offsets in the target's window
pub enum MapAccess { Read, ReadWrite }                                      // plain for reads; for both
impl<S> Target<S> {
    pub fn plain(&self) -> impl Iterator<Item = Plain>;   // at the translator's creation, from `ranges` and `size`
}
impl<C: Chip> Bus<C> {
    pub fn region_mut(&mut self) -> &mut [u8];         // the engine takes its address at an entry
    pub const fn at(index: usize) -> usize;            // the offset of target `index`'s bytes in the region
}

// sim::exec
pub struct Layout { /* … */ pub map: Vec<MapRange>, pub region: i32 }   // the context offset of the region's address
pub struct MapRange {
    pub base: u32, pub len: u32, pub access: MapAccess,
    pub at: u32,                      // the offset of the range's first byte in the region
    pub read_limit: [i32; 3],         // the context offsets of the u32 limits per width: an access at offset o is
    pub write_limit: [i32; 3],        // inside where o < limit; a write's below the targets' translated code
}
impl BlockOut {
    pub fn map(&self) -> &[MapRange];
    pub const fn context_at(&self, offset: i32) -> i32;      // the context's byte at the depth written next
    pub fn changed_exit(&mut self, pc: u32, cycles: u32, word: u32) -> DynamicLabel;
    pub fn write_then(&mut self, width: Width, align: Align, fault: FaultExit, then: DynamicLabel);
}
```

Private (sim-engine): `Context.region: u64`, the region's address; `Context.map: [MapWords; 8]`, `MapWords { read: [u32;
3], write: [u32; 3] }`; `Context.exit: u64`, the exit a store's call passes; `code_write` and `code_run` (where the
arena's bytes are written and where they run); `Chipset { access, map, refresh }`; `sources::<C>()`, `refresh::<I,
C>`; `Code::below(id, base)`, the bytes from `base` below the target's translated range; `patch_exit`. The helpers keep
their five arguments (Decision 12). Private (sim-isa-armv8m): translate/memory.rs's inline access, its cold path of the
other ranges, and `memory_map::normal(base, len)`, whether a range is Normal memory in the default map.

**Provenance.** With the region the bus's field, the map needs no function per target: one address, the region's, which
the engine takes from `Bus::region_mut` at each entry through `entered`'s core (`space-is-the-core`), and constant
offsets. The region doesn't move while a run borrows the core ([views.md](views.md#interfaces)), so the address stays
valid for the run by structure; the prototype's per-range host words and their refresh after a callback (this note's
first draft, Decision 9 there) go.

## Today, and what it becomes
| Today (feature 16's tip) | Becomes | Crate |
|---|---|---|
| every load and store calls the helper (translate/memory.rs:83-120) | the map's first range inline, the others in cold code, then the call | sim-isa-armv8m |
| `cmp byte [rsp + changed], 0; jne` after each store instruction (emitter.rs:226-235, block.rs:1052, `Cold::Changed` :1099) | none; a store's call passes its exit through the context (`changed_exit`, `write_then`, `Cold::ChangedAt`) | sim-isa-armv8m, sim |
| `Layout` with the helpers only | `Layout::map`, `Layout::region` | sim |
| `Target` without plain ranges | `Target::plain` from the literal's `ranges`; `Bus::region_mut`, `Bus::at` | sim |
| `Context` of 65 632 bytes (native.rs:78, :822) | `region`, `map: [MapWords; 8]`, `exit`, `code_write`, `code_run` | sim-engine |
| `Engine.access: AccessTable` | `Chipset`, refreshed at an entry where the core, its code key, or the blocks changed | sim-engine |
| `wiped`, `write_cold`: `changed`, fresh key, ranges emptied | the same, then `patch_exit` | sim-engine |
| `enter` (native.rs:374), its SAFETY: the code doesn't change while it runs | a site of `patched-exit`, its SAFETY rewritten | sim-engine |

## How it works
```text
 translation ──► Layout::map: the chip's plain ranges, merged, read-write first, largest first (at most 8)
 entry (core, key, or blocks changed) ──► refresh: the region's address; per range its limits
                                                   write limit = min(its bytes, below its targets' translated code)
 load  ──► range 0 inline: offset < read limit? ──yes──► region + at + offset ──► value
              │ no
              ▼ cold: ranges 1.. the same, each ──► value, jmp back
                  └► none ──► call read<FORM> (the helper, as today)
 store ──► range 0 inline: offset < write limit? ──yes──► region + at + offset ◄── value   (no code test)
              │ no
              ▼ cold: the other read-write ranges, then the exit into the context and call write<FORM>
                  └► the helper's write changed code (wiped, or the split's) ──► patch jmp exit at the
                     instruction's end, CPUID; the instruction completes, jumps, leaves with CodeChanged
```

**The map.** `Target::plain` computes a target's plain ranges from its `ranges`, its model's: the target's bytes outside every range
with a callback of a direction are plain for it; a range plain for reads alone is `Read` (the flash, whose writes are a
callback), one plain for both `ReadWrite`; a range plain for writes alone is left out. A target has as many plain
ranges as its type gives; the cap is the map's. The engine, at the translator's creation, takes every target's plain
ranges as guest ranges and applies the inline rule (the human, 2026-12-06; [Speed](#speed) measures it):
1. **merge** plain ranges adjacent in guest addresses with the same access. Their bytes are adjacent in the region by
   construction: the region lays the targets' bytes out in guest-address order with no gap, and a range that ends at
   its target's window's end ends at its bytes' end. So the merge is exact and doesn't depend on an allocator;
2. **order**: read-write first, then largest first; at most 8, the rest through the helper, which serves every access.

The rule reads lengths and accesses, never a kind of target. The translator gets the ranges' guest bases, lengths, and
region offsets, and the context offsets of their words; nothing else.

**The words.** The context holds the region's address and, per range and width, a read limit and a write limit: an
access at offset `o` in the range is inside where `o < limit`, its last byte inside the range, and a write's below the
lowest byte translated from its targets (`Code::below`, feature 14's range per target, over a merged range's parts in
order). The engine writes them at an entry where the core's address, its code key, or the count of compiled blocks
changed: only a translation lowers a write limit, and only a wipe, a `bus_mut`, or a clone changes the key or the
region; within a run a limit can only be lower than its range allows, which is exact for the store that takes the
helper.

**The emitted code**, RAM at 0x2000_0000 inline at region offset `A`, flash at 0x0800_0000 in cold code at offset `F`
(`D` is the context's depth). A word load, `LDR` (form 6, `Align::Any`; a `Natural` form first has `test eax, 3; jnz
slow`):

```text
      lea ecx, [rax - 0x20000000]
      cmp ecx, dword [rsp + D + map[0].read_limit[w]]   ; the range's bytes - 3
      jae cold
      mov rdx, qword [rsp + D + region]
      mov eax, dword [rdx + rcx + A]
back: ...
cold: lea ecx, [rax - 0x08000000] ; cmp ecx, [rsp + D + map[1].read_limit[w]] ; jae slow
      mov rdx, [rsp + D + region] ; mov eax, [rdx + rcx + F] ; jmp back
slow: 6 pushes; mov esi, eax; mov edx, word; lea rdi, [rsp + N]; mov r8, r15; mov rax, read<6>; call rax
      6 pops; bt rax, 32; jc fault; jmp back
```

A word store, `STR` (form 8):

```text
      lea ecx, [rax - 0x20000000]
      cmp ecx, dword [rsp + D + map[0].write_limit[w]]  ; min(bytes, start of translated code) - 3
      jae cold
      mov rax, qword [rsp + D + region]
      mov dword [rax + rcx + A], edx
back: ...                                              ; no code test after the instruction
cold: mov ecx, edx; 6 pushes; lea r9, [exit_i]; mov [rsp + N + exit], r9; mov esi, eax; mov edx, word
      lea rdi, [rsp + N]; mov r8, r15; mov rax, write<8>; call rax; 6 pops; bt rax, 32; jc fault; jmp back
      ...
      jmp boundary_i                                   ; never runs: the access reads its displacement
exit_i: mov [rsp + word], w; add r15, back_cycles; mov [rsp + pc], next; mov [rsp + reason], CodeChanged; jmp exit
```

The inline path is main's: `lea`, `cmp`, `jae`, the address, the access, 5 instructions; main compared with an
immediate and took a per-memory base, the map compares with a context word and adds the range's offset in the
displacement, one instruction either way. An unaligned access is served inline where the range is Normal memory in the
default map (`memory_map::normal`): its transfers in order with no fault, as one host access gives them; a range in
Device memory serves aligned accesses only, and a refused unaligned access reaches the helper. The ownership prototype
kept a host word per range in place of the region's address and an offset: the same instructions.

### The patched exit
A served store can't change code, so only a store through the helper can. The store's cold path writes, into the
context's `exit`, the address of its instruction's changed-exit, cold code written after a `jmp` to the instruction's
end that never runs. Where `wiped`, or `write_cold`'s split, finds that the write changed translated code, it does
feature 14's work (`changed`, a fresh key, every range emptied), then `patch_exit`: it reads the boundary from the
never-run `jmp`'s displacement, writes `jmp exit_i` over the 5 bytes at the boundary through the arena's write map, and
runs `CPUID`, since the code is written at another address than it runs at. The instruction completes its remaining
transfers (an `STM`'s or `PUSH`'s later words, the stale limits only lower), reaches the jump, and leaves with
`CodeChanged`; the flush drops the block, so the bytes written over never run again. A write into translated code takes
effect at the next instruction, as the milestone requires.
- **The boundary inside a block**: the engine's stops patch the same 5 bytes at a boundary, and every encoding's
  `no_jump_into_a_patch` checks that no jump of a block lands inside them (sim-isa-armv8m src/translate/tests/stops.rs:257).
- **The end of a block's last instruction**: no stop boundary lies there, so the check doesn't see it today. The code
  after it is the block's exit: `give_back`'s `add r15, imm` (4 or 7 bytes, or none) and the chainable `jmp` (5
  bytes), whose `after` label lies past the jump; at least 5 bytes, no jump target inside them. The check is extended to
  every changed-exit boundary, the last instruction's included, and a block that ends in a store is tested. A chained
  jump is never patched into a block that left by `CodeChanged`, since the flush drops it first.
- **The host flags**: `code_changed` writes the flags held only in EFLAGS to their words before the boundary
  (emitter.rs:232-235, `clobber`), as it did for the test; so the exit's `add r15` clobbers no guest flag. Tested: a
  flag-setting instruction before a store that changes code, the flags read at the new code.
- **`enter`** (native.rs:374) runs generated code while the helper, called from it, rewrites bytes of the running block:
  its SAFETY comment names the patch, made on the same thread, between the store's call and its return, at a boundary
  the running code reaches only after the return.

## Invariants
- Instants, transfers and their order, faults at the access's address, and values masked both ways: a served access is
  a plain range's bytes, which feature 16's bus reads and writes the same way, at no instant (a plain range asks for
  none); every other access is the helper's, unchanged. Determinism: the words are a function of the core and its code;
  a patch and its `CPUID` are invisible to firmware.
- **The map is the description's**: computed from `C::TARGETS` and the models' `RANGES` by the compiler and the engine
  at the translator's creation; no table to keep apart from them.
- **A served access can't fault**: its last byte lies inside its range, and its range is plain for its direction.
- **The region's address by structure**: the region is the bus's private field and doesn't move while a run borrows the
  core; `Bus::new`, a clone, and `bus_mut` make a new one, and each gives a fresh code key, which the entry's refresh
  sees. No model code can reach the region but through a `View`, which can't replace it. So no named exception for the
  address: the first draft's `view-words-current` goes.

### Invariants not enforced by types
- **`write-below-code`**, new: every write limit lies at or below the lowest byte translated from its targets since the
  last wipe. No type carries it: a number in the context derived from `Code`'s ranges. Sites: `refresh`'s limit from
  `Code::below`; translation runs only between entries, and a wipe only raises a range's start. Exit: a served store
  into translated code leaves stale code running, observable. Tests from outside: the code-in-RAM firmware at every
  slicing (oracle), the `flushes` test (2 and 79), a store just below and one at the limit.
- **`patched-exit`**, new: the 5 bytes at the end of a store's instruction in the running block are free to overwrite
  once that store changed code. No type carries it: machine code. Sites: `patch_exit` (sim-engine native.rs: the write
  and `CPUID`), `enter` (its SAFETY), `Cold::ChangedAt` (sim exec/block.rs: the never-run `jmp` whose displacement
  names the boundary), and the ISA's store that writes the exit into the context. Exit: a jump into the patched bytes,
  or a stop's later write into a dropped block, runs torn code. Tests from outside: the code-in-RAM firmware at every
  slicing, a store-multiple whose first word changes code, a store as a block's last instruction, a store whose boundary
  holds a stop's patch, `no_jump_into_a_patch` over every changed-exit boundary, and memcheck with `--smc-check=all`.
- **`space-is-the-core`** (bus.md) gains `refresh` and `patch_exit` as sites; **`rare-from-scratch`** (route.md):
  unchanged, the exit being in the context; **`ranges-are-the-model-s`** (views.md) gains the map as a reader: a
  target whose `ranges` aren't its model's would have callback bytes served inline.

A served store is a plain write into a range with no callback, below the write limit, so feature 16's code tracking by
the view's record ([views.md](views.md#code-tracking)) changes nothing on it: a callback range is never in the map, and
a callback's writes reach the core through the helper and the record.

`unsafe` stays in the engine's module: the generated code's dereference of the region's address (the named exception
"guest memory arena / baked host pointers") and `patch_exit`'s write; the prototype's `assert_eq!` on the opcode goes,
the invariant being named. sim has no `unsafe`. Its sanitizer is memcheck with `--smc-check=all`, as feature 14's.

## Coverage
- `sources::<C>` and `refresh::<I, C>` are generic over the chip; coverage counts one instance. A test chip of the
  engine's tests reaches every arm in one: two adjacent ranges merged, a range that stops short of its window's end and
  so doesn't merge with the next, a read-only and a read-write range, a range under 4 bytes left out, more than 8
  ranges and a target with more than 8 plain ranges (the rest through the helper), and a write limit below translated
  code.
- `patch_exit`, `Code::below`, and the emitter (translate/memory.rs, exec/block.rs) aren't generic; the ISA's unit tests
  emit with maps of 0, 1, and 2 ranges, read-only and read-write, `Natural` and `Any`, and the engine's tests run each.
  The ISA vectors run once more on a chip whose data lies in the map's second range, so that the cold ranges' code runs
  on every encoding.
- The helpers keep their one instance per form ([route.md](route.md#coverage)).

## Tests that decide "done"
- **Oracle tests:** as listed; no data, count, or assertion changes; all 58 benchmark tests with their stored cycles,
  the code-in-RAM firmware at every slicing, and the `flushes` test (2 and 79).
- **The fast path off** (the milestone's oracle): each benchmark test, the ISA vectors, slicing, and the code-in-RAM
  firmware run once more on a translator with an empty map (Decision 11), with the same observations and cycles.
- **New**, the author's: the map of a chip (merge, order, the cap, a `Read` range for a flash, a target of 9 plain
  ranges); a load and a store at each range's first and last byte and one past it, each width; a store just below the
  write limit (served, no flush) and at it (the helper, one flush, the patched exit, the next instruction sees the new
  code); an `STM` whose first word changes code; a store as a block's last instruction; an `ADDS` before a
  code-changing store, its flags read at the new code; an unaligned word in Normal memory served and one in Device
  memory refused through the helper; a run after `bus_mut` and after a clone reads the new region; the steady-state
  allocation test with the map (`refresh` allocates nothing); the ISA's test layout with a map of two ranges, under which
  every encoding's `no_jump_into_a_patch`, extended to changed-exit boundaries, and the shape tests run; the ISA vectors
  with data in range 1.
- **Other authors' tests this feature edits**: of the 24 that failed on `fastpath-map` in the study's run, 21 by cause
  (the author drafts them uncommitted, the lead commits them); the three page tests aren't among them:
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
    `the_unprivileged_forms_compute_their_address_in_eax`: `assert_access` learns the inline head with the test
    layout's map, then finds the call in the cold path; their claims, the address in `eax` with no copy, unchanged;
  - **the bound of cold paths**, `a_load_of_the_pc_writes_the_bound_of_cold_paths` (:304): an access adds its inline
    path's cold path, so `COLDS_PER_INSTRUCTION` (mod.rs:103) grows, 1 to 17 in the prototype; the claim, that this
    encoding writes the bound, unchanged;
  - **the code test**, `a_store_and_no_load_tests_for_a_change_of_code` (:983): a claim that changes, from "a store
    tests `changed`" to "a store's call passes its exit, a load's passes none" (Decision 13);
  - **the context's size**, sim-engine native.rs's `the_table_lies_at_offset_96_a_multiple_of_its_entries` (:819-822):
    `size_of::<Context>()`'s literal grows by the map's words; the table's offset, 96, unchanged;
  - **the arena filled once**, sim-engine tests/unit/stops.rs's
    `a_stop_past_stale_flags_is_exact_past_the_flush_of_a_full_arena` (:732): 256 fillers now fill the 256 KiB arena
    twice (it fails under nextest too); the count derived from the block's size, so they fill it once, its claims
    unchanged.
- **The page tests** (`a_translator_costs_only_the_pages_it_uses` and two others, sim-engine tests/unit/main.rs:815-877)
  pass on `fastpath-own` run alone and under nextest, one process per test as their doc requires; the 4.5 to 13 MB the
  study saw, and 9.2 MB here, come from `cargo test` running every test of the binary in one process. No edit; `COLDS`
  (17 per instruction, about 50 KB of the stack while a block is written, est.) and `BlockOut`'s reserves (unchanged, 128 KiB
  of code) touch no page the bound counts.
- **No benchmark flushes inside its window**: `./x bench` refuses a flush there ("the block map isn't whole"), and it ran
  on `fastpath-map`, `fastpath-merge`, and `fastpath-own` with every benchmark.

## Speed
Window against main's translator, % (per access), the 2 % target: the fast-path study's table 2 and this note's runs
(`vsmain-merge.md`, `vsmain-own.md`):

| Benchmark | main's window | map | cache | map, merge rule | **final shape, the region** |
|---|---:|---:|---:|---:|---:|
| coremark | 16 926 436 | +1.79 (+0.37) | +1.14 (+0.24) | +1.82 (+0.38) | **+1.84 (+0.39)** |
| embench-crc32 | 16 393 439 | +0.01 (+0.00) | -12.73 (-2.40) | +0.01 (+0.00) | +0.01 (+0.00) |
| embench-nettle-aes | 15 645 777 | +0.03 (+0.01) | -14.96 (-2.46) | +0.03 (+0.01) | +0.04 (+0.01) |
| embench-nsichneu | 16 034 753 | +0.04 (+0.01) | +0.05 (+0.01) | +0.04 (+0.01) | +0.04 (+0.01) |
| embench-statemate | 9 921 015 | +0.04 (+0.00) | -0.59 (-0.06) | +0.04 (+0.00) | +0.04 (+0.00) |
| the other 15 Embench kernels | | +0.01 to +0.04 | -2.79 to +0.02 | +0.01 to +0.04 | +0.01 to +0.04 |
| membench-system | 65 397 578 | +0.03 (+0.01) | -1.71 (-0.36) | +0.07 (+0.01) | +0.08 (+0.02) |
| membench-arrays | 261 349 489 | -0.01 (-0.00) | -1.02 (-0.52) | -0.00 (-0.00) | -0.00 (-0.00) |
| **within 2 %** | | **22 of 22** | **22 of 22** | **22 of 22** | **22 of 22** |
| the 20 together | 291.3 M | +0.13 % | -2.21 % | +0.13 % | +0.13 % |

- **The margins of the final shape**: CoreMark +1.84 %, 0.16 points under the bound: translation Rust, +0.39 per
  access, 0.32 of it already at df1c8ae8a; every other benchmark at or below +0.08 %. `generated` equals main's to the
  instruction on CoreMark (14 407 989) and within 0.04 % elsewhere.
- Against df1c8ae8a over the 55: 1 980.3 M, -44.73 %; `generated` -29.9 %, Rust -69.3 %.
- **The register benchmarks**, judged against their baseline, feature 13's first step (route.md): `poll-short` 83.0 M
  against 240.0 M, every other one below its baseline as well, which the author lists from that commit's
  `bench/numbers.toml` at step 4. Against df1c8ae8a a peripheral read pays the failed inline check and the failed cold
  check before the call: `poll-long` +5.97 per access (+7.55 % of its window), `poll-short` +2.25 (+2.96 %); every
  other one falls (`items` -35.31).
- **`membench-code`**, judged against its baseline, feature 5's 956.5 M: 109.6 M, -88.5 %; -31.9 % against
  df1c8ae8a; but +44.1 M, +67 %, over `membench-system`'s 65.4 M, the same kernels with their code in flash: its writes
  at or above SRAM's translated code take the helper. The human accepted this cost (2026-12-06).

**The seven maps** (the route maps' rule: per map, the mean over 12 benchmarks of window / best window - 1, in the
group of the four; `tables-own.md`):

| Scheme | u585 | u585s | nrf | rp | g0 | bench | synth | **worst** |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| map ("largest first" alone) | 1.50 % | 13.53 % | 1.57 % | 1.59 % | 1.64 % | 1.60 % | 1.55 % | **13.53 %** (u585s) |
| cache | 1.52 % | 0.91 % | 1.61 % | 1.60 % | 1.59 % | 1.58 % | 1.55 % | **1.61 %** (nrf) |
| map, merge rule | 1.51 % | 1.56 % | 1.57 % | 1.60 % | 1.64 % | 1.60 % | 1.56 % | **1.64 %** (g0) |
| **final shape, the region** | 1.51 % | 1.54 % | 1.58 % | 1.60 % | 1.65 % | 1.61 % | 1.56 % | **1.65 %** (g0) |

With the region, the U585's SRAM1 to SRAM3 are three targets of three RAM models whose bytes lie side by side, and the
merge joins them into one inline range: the u585s map's 12 windows -9.04 % against "largest first" alone. On the other
six maps and the CPU-only machine the windows equal the map's within 0.01 per access; `membench-code` -0.25. The 1.5 %
that remains on every map is the cache's: it serves flash reads inline at sites that hit the flash, where the map pays 4
more in cold code. The frames stay 0 before the route on all ten forms of every map; the helpers are 1 196 bytes on the
CPU-only machine.

**Code size**: generated code over the 55, 7.29 MB at step 1, 9.21 MB with the map (+26 %): the inline path and each
access's cold code. `.text` of the CPU-only runner 585 453 bytes at step 1, 608 269 in the final shape.

Targets, against main's translator and measured at step 4 with `./x bench` and the seven maps from the author's tree:
the 22 baselines each within 2 % (the window's instructions, as the gate's speed check judges), CoreMark at most
+1.90 %; `generated` on CoreMark at most main's 14 407 989; the seven maps' worst regret at most 1.7 % in the group of
`fastpath-map`, `fastpath-cache`, `fastpath-own`, and the tip; the register benchmarks and `membench-code` below their
baselines; the listing check. The margins are thin, 0.16 points on CoreMark and 0.05 on the maps: a miss goes to the
lead ([principles](../../architecture/principles.md#measured-not-assumed)). Before the merge into `main`, `./x
bench-reference --simulator sim` on a quiet machine measures the wall time the counts don't see ([Risks](#risks)).

### The listing check
Feature 15's ([inline-models.md](inline-models.md#the-listing-check)) for the helpers: 0 pushes before the route on all
ten forms of both runners. For the generated code, the ISA's unit tests assert the inline head of each form (the 5
instructions above, a `Natural` form's `test`/`jnz` first) and the absence of a test after a store; `./x bench`'s
`generated` on CoreMark against main's shows a longer path.

## Steps
Commits in the author's worktree, which the lead squashes; each compiles, passes `./x check`, and is measured with
`./x bench` and the listing check.
1. `Target::plain`, `Bus::region_mut` and `Bus::at`; the map in the engine (`sources`, the merge rule, the order, the
   cap), the context's words and their refresh, `Layout::map`; the emitter unchanged, so `generated` equal.
2. The emitter: main's shape for the first range, the others in cold code, then the helper; unaligned accesses inline in
   Normal memory; the ISA's shape tests and the vectors with data in range 1.
3. The patched exit through the context's `exit`; the test after a store deleted; `enter`'s SAFETY; the stop, slicing,
   flags, last-instruction, and memcheck tests.
4. The fast path off: the oracle runs; the other authors' test edits; the seven maps, `bench/numbers.toml`; `./x
   bench-reference --simulator sim` on a quiet machine.

## Alternatives rejected
The fast-path study's numbers unless named:
- **The per-site cache** (`fastpath-cache`): 22 of 22 within 2 %, the 20 together -2.21 % (flash-heavy kernels 12 to
  15 % below main), worst regret 1.61 %; but 10 fill helpers (+8.6 KB), 22 bytes of data per access, a fill at each
  site's first access, +5.8 per peripheral write, patching of sites in the run, and 43 `no_jump_into_a_patch` failures:
  a site can start at a boundary that a stop overwrites. The human chose the map: simpler, at main's shape exactly.
- **The code test after every store instruction** (`cmp byte [rsp + changed]; jne`), main's shape otherwise: 17 of 22
  within 2 %; `huffbench` +3.74 %, `wikisort` +2.80 %, `statemate` +2.66 %, CoreMark +2.32 %, `sha256` +2.28 %: two
  per instruction after `PUSH`, `STM`, and `STRD`. The test moved into the store's cold path where the store is the
  instruction's last code: the same misses.
- **The code test only while a target that may accept writes holds translated code**, the cache flushed at the change:
  a flush inside a window, which `./x bench` refuses, and more flushes.
- **The range test inline** (`sub`/`cmp`/`jb` on each served write, 3 more per write): 4 of the 20 within 2 %,
  `statemate` +18.5 % (est., the profile's table 4).
- **The address or the limits in a slot per site** (in memory): 1 to 2 more per access; +1 leaves 2 of the 20 within
  2 % (`statemate` +9.6 %, est.).
- **Fewer call-site saves, the call kept** (the profile's candidate b): 0 of the 20 within 2 %, +17 % to +195 % (est.).
- **"Largest first" without the merge** (`fastpath-map`): the u585s map's worst regret 13.53 %.
- **The bytes in the models, a host word per range refreshed after each callback** (this note's first draft, Decision
  9 there): about 2 per range on each access through the helper (est.), and the merge rule dependent on the allocator;
  the region makes both unnecessary.
- **A target over part of a model's view** (the first draft's Decision 10): with the region, three SRAM models' bytes
  are adjacent, and the merge joins them (u585s 1.54 %); the public macro needs no offset form, and two windows over one
  model's bytes, an alias, stay out of scope (`A-code-marks-aliases`).
- **The exit in a sixth helper argument** (the prototype, r9): `too_many_arguments` at most 5; through the context it
  costs one instruction more on each store through the helper.

## Risks
- **Generated code +26 %**, and the instruction cache: callgrind counts instructions, not misses. `./x bench-reference
  --simulator sim` on a quiet machine before the merge measures the wall time.
- **Thin margins**: CoreMark 0.16 points under 2 %, the maps 0.05 under 1.7 %; a later change to translation Rust or
  the cold code can cross them.
- **Patching a running block**: written through the arena's write map and run through its run map, so `CPUID`
  serializes after each patch; hundreds of cycles, once per change of code (158 in the self-modifying firmware's two
  runs, none in any benchmark). A stop whose patch lies at the boundary is overwritten in a block that the flush drops;
  a stop that later restores its bytes must not write into the dropped block's space after the arena reuses it
  (`patched-exit`'s test). One thread per machine: no other thread runs the block.
- **Flash reads in cold code**: 4 more per flash read than RAM's; `crc32` and `nettle-aes` read 60 % from flash and stay
  within 2 % because main had the same shape. The cache served them 12 to 15 % below main.
- **Code in RAM below data**: every write at or above the target's lowest translated byte takes the helper
  (`membench-code` +67 % over `membench-system`); a range per target is feature 14's hull
  ([code-tracking.md](code-tracking.md#open-points), 1).
- **LLVM's choices** in the helper: as before; the listing check shows a frame.

## Mechanisms added, each with what it replaces
The map and its inline path: the call per access for plain bytes (the helper stays every other access's path and the
oracle). The write limits: the test after each store instruction for served stores. The patched exit: the test of
`changed` after a store instruction. The merge rule: none, the order of the map. `Target::plain` and the region's
offsets: the prototype's `Chip::VIEWS` and per-target byte functions.

## What it deletes
The test after each store instruction (emitter.rs:226-235, block.rs:1052 `changed`, its `Cold::Changed` use there);
the call at every plain access. For the lead: concept.md's "The helper" says the map; helper.md and code-tracking.md are
records of built features.

## Open points
1. **Flash reads inline**: a second inline range, or the cache for flash-heavy firmware, if a workload shows it.
2. **The instruction cache**: measured by `./x bench-reference` only; a smaller cold path (one shared call per block
   and width) if it shows.
3. **A range plain for writes alone**: left out of the map; no model has one.
4. **aarch64**: the inline shape and the patch are x86-64's; aarch64 waits (R76.3).

## Decisions
The human's, 2026-12-06, recorded as taken:
1. **The fast path is the memory map**: the translator gets the chip's plain ranges with their access, read-only or
   read-write, at translation, and emits main's shape for one range inline, the others in cold code, then the helper.
2. **The inline rule is general**, not tuned to a machine: merge plain ranges adjacent in guest and host addresses,
   then writable first, largest first.
3. **The address comes from the context**: with Decision 9, the region's.
4. **No knowledge of kinds of target**: the map is data from the models' declarations.
5. **Each plain read-write range has its own write limit in the context**: its end, lowered to the lowest byte the
   engine translated from it; writes at or above it take the helper, feature 14's exact range test and wipe.
6. **Flash-like targets declare writes as a callback**, so they have no write fast path.
7. **Code-in-RAM writes above the limit take the helper**, accepted: `membench-code` isn't a 2 % baseline; its cost is
   measured ([Speed](#speed)).
8. **A store through the helper that changes translated code patches a `jmp exit`** over the end of its guest
   instruction in the running block and serializes (`CPUID`), in place of the test after every store. Recommended by
   the study; the human agreed to proceed on it. Its named invariant is `patched-exit`, its sites `patch_exit`, `enter`,
   `Cold::ChangedAt`, and the ISA's store ([Invariants](#invariants-not-enforced-by-types)).
9. **The framework owns the views' bytes** (feature 16's Decision 9, after the design read): the region's address and
   constant offsets replace the per-range host words; the merge is exact by construction.

New, for the human, each with its recommendation:
10. **The final shape's margins**: CoreMark +1.84 % against the 2 % bound, the seven maps' worst regret 1.65 % against
    1.7 %, measured on `fastpath-own`. Recommended: build it with these targets. Why: every one of the 22 within 2 %,
    the u585s map no longer an outlier; the flash's cold path is the remaining 1.5 % on the maps, which the cache would
    take at its cost ([Alternatives](#alternatives-rejected)).
11. **The fast path off** is a translator whose map is empty, made through the engine's test seam (`__private`), never
    a run-time switch of the product: the milestone's oracle runs. Recommended. Why: the coding guidelines' oracles are
    tests that compare independent results from outside; an empty map is the helper alone, feature 16's path.
12. **The exit through the context** (`Context.exit`, written by a store's cold path before its call), so the helpers
    keep five arguments. Recommended. Why: `too_many_arguments` at most 5; one instruction more on each store through
    the helper, none on a served one.
13. **The claims that change**: `a_store_and_no_load_tests_for_a_change_of_code` as above, and the stop test's filler
    count. Recommended as drafted. The page tests need no edit.
14. **At most 8 ranges in the map**, the rest through the helper; unaligned accesses inline in Normal memory only.
    Recommended. Why: 24 bytes of limits per range, and no chip of the seven maps has more than 4 plain ranges before
    the merge; main served unaligned accesses inline, and without it `membench-arrays-dot` stays about +64 % above main
    (report 2).

## Changes after the design read
The design read's findings (2026-12-06), each rewriting the section it names; 1 the human's:
1. The framework owns the bytes: one address, the region's, and constant offsets; `view-words-current` and the first
   draft's Decision 9 go ([Interfaces](#interfaces), [Invariants](#invariants)).
2. The final shape measured on a prototype with the region, `fastpath-own`: CoreMark +1.84 %, worst regret 1.65 %
   (Decision 10, [Speed](#speed)).
3. The merge is exact and allocator-independent by construction ([How it works](#how-it-works)).
4. The first draft's Decision 10, a target over part of a view, is unnecessary under the region; aliases stay out
   ([Alternatives](#alternatives-rejected)).
5. No `Target::bytes` and no provenance through `Reach`: the engine takes the region's address from `Bus::region_mut`;
   a `no_peek` target's plain ranges are in the map as any other's, peek being only the fetch's.
6. A target's plain ranges have no cap; the map's cap of 8 sends the rest through the helper, tested.
7. The patched exit at the end of a block's last instruction, `no_jump_into_a_patch` over every changed-exit boundary,
   and `enter` a site with its SAFETY rewritten ([The patched exit](#the-patched-exit)).
8. The host flags at a store's end: `code_changed` stores them before the boundary; a test.
9. The exit through the context, five helper arguments (Decision 12).
10. The ISA vectors on a chip whose data lies in the map's second range ([Coverage](#coverage)).
11. The page tests: their failures are the study's one-process run; they pass alone and under nextest; no edit. No
    benchmark flushes inside its window ([Tests](#tests-that-decide-done)).
12. `membench-code` and the register benchmarks judged against their baselines ([Speed](#speed)).
13. The public text states the inline order, read-write first, then the larger.
14. The cited lines are e8a27c27f's.

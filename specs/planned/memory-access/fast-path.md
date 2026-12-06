# Feature 17: the fast path from the memory map

Status: draft; the human's decisions of 2026-12-06 are recorded as taken ([Decisions](#decisions), 1 to 8), the new
ones wait for the human (9 to 14). Milestone: [memory-access](README.md). It builds on feature 16's views
([views.md](views.md)); the code it cites is memory-access's at e8a27c27f with feature 16 as views.md describes it.
Evidence, none of it merged, all in this repository:
- the fast-path study, `target/scratch/fastpath-study.md` of worktree `agent-add0d76e449a3feb7`, its tables and scripts
  in that worktree's `target/scratch/fps/`: step 1 `fastpath-step1` (0d608ab02, feature 16's shape), the map
  `fastpath-map` (aaec3e1dd: the shared part 708f1b96b, then 4f74d3c42 to 397603fbf), and the cache `fastpath-cache`
  (01b2859ba);
- the merge rule on the map, branch `fastpath-merge` (7546b4b38, on `fastpath-map`), measured for this note with the
  same scripts: `target/scratch/fps/` of worktree `agent-abbd3f5ccef3fd784` (`tables-merge.md`, `vsmain-merge.md`,
  `bench-merge-f.txt`, `run-variant.sh`);
- the fast-path profile, `target/scratch/fastpath-profile.md` of worktree `agent-ad790dfb8ec408506`: where an access's
  host instructions go at df1c8ae8a, and the gap to main per benchmark;
- the view study, `target/scratch/view-study.md` of worktree `agent-a3b01d71d42fb4299`, for the views it builds on.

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
/// A range of the view's bytes with no callback of a direction is plain for it. The translator reads the chip's plain
/// ranges at translation, from the models' types: generated code reads the bytes of a range plain for reads, and writes
/// those of a range plain for both directions, without calling the bus. An access to the range the code tests first
/// costs about 5 host instructions, one to each other plain range about 4 more per range tested before it, and any
/// other access calls the bus, about 20 more and the bus's own path. A write at or above code translated from the
/// target calls the bus. So a RAM is plain bytes, a flash plain for reads with a callback for writes, and a peripheral's
/// registers that need no callback are plain bytes of its view.
```

`View`'s doc already says why its bytes never move ([views.md](views.md#public-api)). Nothing else public changes.

## Interfaces
Crate interfaces:

```rust
// sim::memory: each target carries its plain ranges, computed by Target::of from M::RANGES and N, and its bytes.
pub struct Plain { pub start: u32, pub end: u32, pub access: MapAccess }   // offsets in the target's window
pub enum MapAccess { Read, ReadWrite }                                      // plain for reads; for both
impl<S> Target<S> {
    pub const fn plain(&self) -> &[Plain];             // at most 8 per target, from the view's offsets 0 to N
    pub fn bytes(&self, state: &mut S) -> Option<&mut [u8]>;   // the view's bytes; None for `absent`
}

// sim::exec
pub struct Layout { /* … */ pub map: Vec<MapRange> }   // merged, writable first, largest first, at most 8
pub struct MapRange {
    pub base: u32, pub len: u32, pub access: MapAccess,
    pub host: i32,                    // the context offset of the u64 host address of the range's first byte
    pub read_limit: [i32; 3],         // the context offsets of the u32 limits per width: an access at offset o is
    pub write_limit: [i32; 3],        // inside where o < limit; a write's below the target's translated code
}
impl BlockOut {
    pub fn map(&self) -> &[MapRange];
    pub const fn context_at(&self, offset: i32) -> i32;      // the context's byte at the depth written next
    pub fn changed_exit(&mut self, pc: u32, cycles: u32, word: u32) -> DynamicLabel;
    pub fn write_then(&mut self, width: Width, align: Align, fault: FaultExit, then: DynamicLabel);
}
```

Private (sim-engine): `Context.map: [MapWords; 8]`, `MapWords { host: u64, read: [u32; 3], write: [u32; 3] }`,
`code_write` and `code_run` (where the arena's bytes are written and where they run); `Chipset { access, sources,
refresh }`; `Source { parts, layout }`, `Part { target, start, base, len, id }`; `sources::<C>()`, `refresh::<I, C>`;
`Code::below(id, base)`, the bytes from `base` below the target's translated range; `patch_exit`; the helpers' sixth
argument, the store's exit (0 for a load). Private (sim-isa-armv8m): translate/memory.rs's inline access, its cold path
of the other ranges, and `memory_map::normal(base, len)`, whether a range is Normal memory in the default map.

## Today, and what it becomes
| Today (feature 16's tip) | Becomes | Crate |
|---|---|---|
| every load and store calls the helper (translate/memory.rs) | the map's first range inline, the others in cold code, then the call | sim-isa-armv8m |
| `cmp byte [rsp + changed], 0; jne` after each store instruction (emitter.rs:215, `Cold::Changed`) | none; a store's call passes its exit in r9 (`changed_exit`, `write_then`, `Cold::ChangedAt`) | sim-isa-armv8m, sim |
| `Layout` with the helpers only | `Layout::map`, the context offsets of the words | sim |
| `Target` without plain ranges | `Target::plain`, `Target::bytes` from `Target::of` | sim |
| `Context` of 65 632 bytes | `map: [MapWords; 8]`, `code_write`, `code_run` | sim-engine |
| `Engine.access: AccessTable` | `Chipset`, refreshed at an entry where the core, its code key, or the blocks changed | sim-engine |
| `wiped`, `write_cold`: `changed`, fresh key, ranges emptied | the same, then `patch_exit` | sim-engine |
| `read`, `write` and their cold functions: five arguments | six: the store's exit | sim-engine |

## How it works
```text
 translation ──► Layout::map: the chip's plain ranges, merged, writable first, largest first (at most 8)
 entry (core, key, or blocks changed) ──► refresh: per range, the host address of its bytes and its limits
                                                    write limit = min(its bytes, below its targets' translated code)
 load  ──► range 0 inline: offset < read limit? ──yes──► host + offset ──► value
              │ no
              ▼ cold: ranges 1.. the same, each ──► value, jmp back
                  └► none ──► call read<FORM> (the helper, as today)
 store ──► range 0 inline: offset < write limit? ──yes──► host + offset ◄── value   (no code test)
              │ no
              ▼ cold: the other read-write ranges, then call write<FORM>, the exit in r9
                  └► the helper's write changed code (wiped, or the split's) ──► patch jmp exit at the
                     instruction's end, CPUID; the instruction completes, jumps, leaves with CodeChanged
```

**The map.** `Target::of` computes a target's plain ranges from its model's type: the view's offsets 0 to `N` outside
every range with a callback of a direction are plain for it; a range plain for reads alone is `Read` (the flash, whose
writes are a callback), one plain for both `ReadWrite`; a range plain for writes alone is left out. The engine, at the
translator's creation, takes every target's plain ranges as guest ranges and applies the inline rule (the human,
2026-12-06; [Speed](#speed) measures it):
1. **merge** plain ranges adjacent in guest addresses with the same access; the refresh takes a merged range's parts
   in order while each part's bytes follow the previous part's on the host, so the range's limits end at the first
   host gap, exactly;
2. **order**: read-write first, then largest first; at most 8, the rest through the helper.

The rule is general: it reads lengths and accesses, never a kind of target. The translator gets the ranges' guest bases
and lengths and the context offsets of their words; nothing else.

**The words.** Per range, the context holds the host address of its first byte and, per width, a read limit and a write
limit: an access at offset `o` in the range is inside where `o < limit`, its last byte inside the bytes, and a write's
below the lowest byte translated from its target (`Code::below`, feature 14's range). The engine writes them at an entry
where the core's address, its code key, or the count of compiled blocks changed, since only a translation lowers a
write limit and only a wipe, a `bus_mut`, or a clone changes the key; within a run a limit can only be lower than its
range allows, which is exact for the store that takes the helper.

**The emitted code**, RAM at 0x2000_0000 inline, flash at 0x0800_0000 in cold code (`D` is the context's depth). A word
load, `LDR` (form 6, `Align::Any`; a `Natural` form first has `test eax, 3; jnz slow`):

```text
      lea ecx, [rax - 0x20000000]
      cmp ecx, dword [rsp + D + map[0].read_limit[w]]   ; the range's bytes - 3
      jae cold
      mov rdx, qword [rsp + D + map[0].host]
      mov eax, dword [rdx + rcx]
back: ...
cold: lea ecx, [rax - 0x08000000] ; cmp ecx, [rsp + D + map[1].read_limit[w]] ; jae slow
      mov rdx, [rsp + D + map[1].host] ; mov eax, [rdx + rcx] ; jmp back
slow: 6 pushes; mov esi, eax; mov edx, word; lea rdi, [rsp + N]; mov r8, r15; mov rax, read<6>; call rax
      6 pops; bt rax, 32; jc fault; jmp back
```

A word store, `STR` (form 8):

```text
      lea ecx, [rax - 0x20000000]
      cmp ecx, dword [rsp + D + map[0].write_limit[w]]  ; min(bytes, start of translated code) - 3
      jae cold
      mov rax, qword [rsp + D + map[0].host]
      mov dword [rax + rcx], edx
back: ...                                              ; no code test after the instruction
cold: mov ecx, edx; 6 pushes; mov esi, eax; mov edx, word; lea r9, [exit_i]; lea rdi, [rsp + N]; mov r8, r15
      mov rax, write<8>; call rax; 6 pops; bt rax, 32; jc fault; jmp back
      ...
      jmp boundary_i                                   ; never runs: the access reads its displacement
exit_i: mov [rsp + word], w; add r15, back_cycles; mov [rsp + pc], next; mov [rsp + reason], CodeChanged; jmp exit
```

The inline path is main's: `lea`, `cmp`, `jae`, the host address, the access, 5 instructions; main compared with an
immediate, the map with a context word, one instruction either way. An unaligned access is served inline where the
range is Normal memory in the default map (`memory_map::normal`): its transfers in order with no fault, as one host
access gives them; a range in Device memory serves aligned accesses only, and a refused unaligned access reaches the
helper.

### The patched exit
A served store can't change code, so only a store through the helper can. The store's call passes in r9 the label of
its instruction's changed-exit, cold code written after a `jmp` to the instruction's end that never runs. Where `wiped`,
or `write_cold`'s split, finds that the write changed translated code, it does feature 14's work (`changed`, a fresh
key, every range emptied), then `patch_exit`: it reads the boundary from the never-run `jmp`'s displacement, writes
`jmp exit_i` over the 5 bytes at the boundary through the arena's write map, and runs `CPUID`, since the code is written
at another address than it runs at. The instruction completes its remaining transfers (an `STM`'s or `PUSH`'s later
words, the stale limits only lower), reaches the jump, and leaves with `CodeChanged`; the flush drops the block, so the
bytes written over the next instruction never run. A write into translated code takes effect at the next instruction,
as the milestone requires. The engine's stops patch the same 5 bytes at a boundary, and every encoding's
`no_jump_into_a_patch` checks that no jump of a block lands inside them (sim-isa-armv8m
src/translate/tests/stops.rs:257), so no path enters the patched bytes but at the boundary. Its test layout has an empty
map today; the check runs with a map of two ranges, so that the inline paths' labels are checked too.

## Invariants
- Instants, transfers and their order, faults at the access's address, and values masked both ways: a served access is
  a plain range's bytes, which feature 16's bus reads and writes the same way, at no instant (a plain range asks for
  none); every other access is the helper's, unchanged. Determinism: the words are a function of the core and its code;
  a patch and its `CPUID` are invisible to firmware.
- **The map is the description's**: computed from `C::TARGETS` and the models' `RANGES` by the compiler and the engine
  at the translator's creation; no table to keep apart from them.
- **A served access can't fault**: its last byte lies inside its range, and its range is plain for its direction.

### Invariants not enforced by types
- **`view-words-current`**, new: whenever generated code runs, each map range's host word is the address of its parts'
  bytes, and its limits lie inside them. No type carries it: generated code holds a raw address in the context,
  outside Rust's borrows. The view's length is its type's (`View<N>`), so the limits can't outgrow the bytes; the
  address changes only where a `View` is replaced. Sites: `refresh` at the entry (sim-engine `execute`), the inline
  access in the ISA's translate/memory.rs, and the helper's rewrite after a bus access (Decision 9). Exit: a stale word
  reads or writes freed memory, undefined behavior ([FAILED_APPROACHES.md](../../../FAILED_APPROACHES.md), "`&mut` access
  to a code module lets modules be swapped under baked pointers"). Tests from outside: a host that replaces a model's
  view between runs (`bus_mut`, a clone) and one whose callback replaces it during a run, each followed by served loads
  of the new bytes, under memcheck.
- **`write-below-code`**, new: every write limit lies at or below the lowest byte translated from its target since the
  last wipe. No type carries it: a number in the context derived from `Code`'s ranges. Sites: `refresh`'s limit from
  `Code::below`; translation runs only between entries, and a wipe only raises a range's start. Exit: a served store
  into translated code leaves stale code running, observable. Tests from outside: the code-in-RAM firmware at every
  slicing (oracle), the `flushes` test (2 and 79), a store just below and one at the limit.
- **`patched-exit`**, new: the 5 bytes at the end of a store's instruction in the running block are free to overwrite
  once that store changed code. No type carries it: machine code. Sites: `patch_exit` (sim-engine native.rs: the write
  and `CPUID`), `Cold::ChangedAt` (sim exec/block.rs: the never-run `jmp` whose displacement names the boundary), and
  the ISA's store that passes its exit. Exit: a jump into the patched bytes, or a stop's later write into a dropped
  block, runs torn code. Tests from outside: the code-in-RAM firmware at every slicing, a store-multiple whose first word
  changes code, a store as a block's last instruction, a store whose boundary holds a stop's patch, the stops'
  `no_jump_into_a_patch`, and memcheck with `--smc-check=all`.
- **`space-is-the-core`** (bus.md) gains `refresh` and `patch_exit` as sites; **`rare-from-scratch`** (route.md) passes
  the sixth argument unchanged to the cold functions; **`ignored-keeps-content`**, `even-ends` (or its compile-time
  check, feature 16): unchanged.

`unsafe` stays in the engine's module: the generated code's dereference of the host word (the named exception "guest
memory arena / baked host pointers") and `patch_exit`'s write; the prototype's `assert_eq!` on the opcode goes, the
invariant being named. sim has no `unsafe`. Its sanitizer is memcheck with `--smc-check=all`, as feature 14's.

## Coverage
- `sources::<C>` and `refresh::<I, C>` are generic over the chip; coverage counts one instance. A test chip of the
  engine's tests reaches every arm in one: two ranges merged whose bytes follow each other, two merged whose bytes don't
  (the limit at the first part's end), a read-only and a read-write range, a range under 4 bytes left out, more than 8
  ranges (the rest through the helper), and a write limit below translated code.
- `patch_exit`, `Code::below`, and the emitter (translate/memory.rs, exec/block.rs) aren't generic; the ISA's unit tests
  emit with maps of 0, 1, and 2 ranges, read-only and read-write, `Natural` and `Any`, and the engine's tests run each.
- The helpers keep their one instance per form ([route.md](route.md#coverage)); the sixth argument adds no branch.

## Tests that decide "done"
- **Oracle tests:** as listed; no data, count, or assertion changes; all 58 benchmark tests with their stored cycles,
  the code-in-RAM firmware at every slicing, and the `flushes` test (2 and 79).
- **The fast path off** (the milestone's oracle): each benchmark test, the ISA vectors, slicing, and the code-in-RAM
  firmware run once more on a translator with an empty map (Decision 11), with the same observations and cycles.
- **New**, the author's: the map of a chip (merge by guest and host, order, the cap, a `Read` range for a flash); a load
  and a store at each range's first and last byte and one past it, each width; a store just below the write limit
  (served, no flush) and at it (the helper, one flush, the patched exit, the next instruction sees the new code); an
  `STM` whose first word changes code; a store as a block's last instruction; an unaligned word in Normal memory served
  and one in Device memory refused through the helper; the words after `bus_mut`, a clone, and a callback that replaces
  its view; the steady-state allocation test with the map (`refresh` allocates nothing); the ISA's test layout with
  a map of two ranges, under which every encoding's `no_jump_into_a_patch` and shape tests run.
- **Other authors' tests this feature edits**: the 24 that fail on `fastpath-map`, by cause (the author drafts them
  uncommitted, the lead commits them):
  - **the access no longer starts with the call**, 17 of sim-isa-armv8m src/translate/tests.rs, through
    `assert_access` (:792): `a_base_or_an_index_in_a_state_word_computes_the_address_in_its_scratch`,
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
  - **the bound of cold paths**, `a_load_of_the_pc_writes_the_bound_of_cold_paths` (:310): an access adds its inline
    path's cold path, so `COLDS_PER_INSTRUCTION` grows; the claim, that this encoding writes the bound, unchanged;
  - **the code test**, `a_store_and_no_load_tests_for_a_change_of_code` (:994): a claim that changes, from "a store
    tests `changed`" to "a store's call passes its exit in r9, a load's passes none" (Decision 13);
  - **the context's size**, sim-engine native.rs's `the_table_lies_at_offset_96_a_multiple_of_its_entries`
    (:1004): `size_of::<Context>()`'s literal grows by the map's words; the table's offset, 96, unchanged;
  - **the pages a translator uses**, sim-engine tests/unit/main.rs's `a_translator_costs_only_the_pages_it_uses`
    (:823), `a_translator_made_on_a_used_heap_costs_only_the_pages_it_uses` (:864), and
    `a_flushed_translator_costs_only_the_pages_it_uses` (:877): 4.5 to 13 MB against their bound of 4 MB. The study
    names larger blocks, which the code's +26 % doesn't explain; the author finds the cause before any edit, and a new
    bound is the human's (Decision 13);
  - **the arena filled once**, sim-engine tests/unit/stops.rs's
    `a_stop_past_stale_flags_is_exact_past_the_flush_of_a_full_arena` (:732): 256 fillers now fill the 256 KiB arena
    twice; the count derived from the block's size, so they fill it once, its claims unchanged.

## Speed
Window against main's translator, % (per access), the 2 % target: the fast-path study's table 2 and this note's merge
run (`vsmain-merge.md`):

| Benchmark | main's window | map | cache | **map with the merge rule** |
|---|---:|---:|---:|---:|
| coremark | 16 926 436 | +1.79 (+0.37) | +1.14 (+0.24) | **+1.82 (+0.38)** |
| embench-crc32 | 16 393 439 | +0.01 (+0.00) | -12.73 (-2.40) | +0.01 (+0.00) |
| embench-nettle-aes | 15 645 777 | +0.03 (+0.01) | -14.96 (-2.46) | +0.03 (+0.01) |
| embench-nsichneu | 16 034 753 | +0.04 (+0.01) | +0.05 (+0.01) | +0.04 (+0.01) |
| embench-statemate | 9 921 015 | +0.04 (+0.00) | -0.59 (-0.06) | +0.04 (+0.00) |
| the other 15 Embench kernels | | +0.01 to +0.04 | -2.79 to +0.02 | +0.01 to +0.04 |
| membench-system | 65 397 578 | +0.03 (+0.01) | -1.71 (-0.36) | +0.07 (+0.01) |
| membench-arrays | 261 349 489 | -0.01 (-0.00) | -1.02 (-0.52) | -0.00 (-0.00) |
| **within 2 %** | | **22 of 22** | **22 of 22** | **22 of 22** |
| the 20 together | 291.3 M | +0.13 % | -2.21 % | +0.13 % |

- `generated` equals main's to the instruction on CoreMark (14 407 989) and within 0.04 % elsewhere; the rest is Rust.
  CoreMark is the closest to the bound: translation Rust, +0.37 per access, 0.32 of it already at df1c8ae8a.
- Against df1c8ae8a over the 55: 1 983.7 M, -44.64 %; `generated` -29.9 %, Rust -69.1 %.
- **The register benchmarks** (no main baseline; feature 13's first step, 240 M for `poll-short`, is far above): per
  access against df1c8ae8a, a peripheral read pays the failed inline check and the failed cold check before the call:
  `poll-long` +5.97 (+7.55 % of its window), `poll-short` +2.25 (+2.96 %); every other one falls (`items` -35.31).
- **`membench-code`** (code in RAM, its baseline feature 5's 956.5 M): 110.7 M, -31.2 % against df1c8ae8a, but +45.3 M,
  +69 %, over `membench-system`'s 65.4 M, the same kernels with their code in flash: its writes at or above SRAM's
  translated code take the helper. The human accepted this cost (2026-12-06).

**The seven maps** (the route maps' rule: per map, the mean over 12 benchmarks of window / best window - 1, in the
group of the three; `tables-merge.md`):

| Scheme | u585 | u585s | nrf | rp | g0 | bench | synth | **worst** |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| map ("largest first" alone) | 1.50 % | 13.51 % | 1.57 % | 1.59 % | 1.64 % | 1.60 % | 1.55 % | **13.51 %** (u585s) |
| cache | 1.52 % | 0.90 % | 1.61 % | 1.60 % | 1.59 % | 1.58 % | 1.55 % | **1.61 %** (nrf) |
| **map with the merge rule** | 1.51 % | 1.54 % | 1.57 % | 1.60 % | 1.64 % | 1.60 % | 1.56 % | **1.64 %** (g0) |

The merge joins the U585's SRAM1 to SRAM3, three targets over one RAM's bytes on the u585s map, into one inline range:
its 12 windows -9.02 % against "largest first" alone; on the other six maps and the CPU-only machine the windows equal
the map's within 0.01 per access (the refresh's loop over parts). Against the map alone its worst regret is 0.01 %. The
1.5 % that remains on every map is the cache's: it serves flash reads inline at sites that hit the flash, where the map
pays 4 more in cold code. The frames stay 0 before the route on all ten forms of every map.

**Code size**: generated code over the 55, 7.29 MB at step 1, 9.21 MB with the map (+26 %): the inline path and each
access's cold code. `.text` of the CPU-only runner 585 453 bytes at step 1, 608 221 with the merge; helpers 1 234 bytes
on the CPU-only machine, 4 521 on the bench machine.

Targets, against main's translator and measured at step 4 with `./x bench` and the seven maps from the author's tree:
the 22 baselines each within 2 % (the window's instructions, as the gate's speed check judges); `generated` on CoreMark
at most main's 14 407 989; the seven maps' worst regret at most 1.7 % in the group of `fastpath-map`, `fastpath-cache`,
and the tip; the listing check. The register benchmarks and `membench-code` are reported, not judged. A miss goes to
the lead ([principles](../../architecture/principles.md#measured-not-assumed)). Before the merge into `main`, `./x
bench-reference --simulator sim` on a quiet machine measures the wall time the counts don't see
([Risks](#risks)).

### The listing check
Feature 15's ([inline-models.md](inline-models.md#the-listing-check)) for the helpers: 0 pushes before the route on all
ten forms of both runners. For the generated code, the ISA's unit tests assert the inline head of each form (the 5
instructions above, a `Natural` form's `test`/`jnz` first) and the absence of a test after a store; `./x bench`'s
`generated` on CoreMark against main's shows a longer path.

## Steps
Commits in the author's worktree, which the lead squashes; each compiles, passes `./x check`, and is measured with
`./x bench` and the listing check.
1. `Target::plain` and `Target::bytes` from `Target::of`; the map in the engine (`sources`, the merge rule, the order,
   the cap), the context's words and their refresh, `Layout::map`; the emitter unchanged, so `generated` equal.
2. The emitter: main's shape for the first range, the others in cold code, then the helper; unaligned accesses inline in
   Normal memory; the ISA's shape tests.
3. The patched exit; the test after a store deleted; the words after the bus access (Decision 9); the stop, slicing,
   and memcheck tests.
4. The fast path off: the oracle runs; the other authors' test edits; the seven maps, `bench/numbers.toml`; `./x
   bench-reference --simulator sim` on a quiet machine.

## Alternatives rejected
The fast-path study's numbers unless named:
- **The per-site cache** (`fastpath-cache`): 22 of 22 within 2 %, the 20 together -2.21 % (flash-heavy kernels 12 to
  15 % below main), worst regret 1.61 %; but 10 fill helpers (+8.6 KB), 22 bytes of data per access, a fill at each
  site's first access, +5.8 per peripheral write (`write_via` decodes the exit from the site's data), patching of sites
  in the run, and 43 `no_jump_into_a_patch` failures: a site can start at a boundary that a stop overwrites. The human
  chose the map: simpler, at main's shape exactly.
- **The code test after every store instruction** (`cmp byte [rsp + changed]; jne`), main's shape otherwise: 17 of 22
  within 2 %; `huffbench` +3.74 %, `wikisort` +2.80 %, `statemate` +2.66 %, CoreMark +2.32 %, `sha256` +2.28 %: two
  per instruction after `PUSH`, `STM`, and `STRD`. The test moved into the store's cold path where the store is the
  instruction's last code: the same misses.
- **The code test only while a target that may accept writes holds translated code**, the cache flushed at the change:
  a flush inside a window, which `./x bench` refuses ("the block map isn't whole"), and more flushes.
- **The range test inline** (`sub`/`cmp`/`jb` of the target's translated range on each served write, 3 more per write):
  4 of the 20 within 2 %, `statemate` +18.5 % (est., the profile's table 4).
- **The host address or the limits in a slot per site** (in memory): 1 to 2 more per access; +1 leaves 2 of the 20
  within 2 % (`statemate` +9.6 %, est.).
- **Fewer call-site saves, the call kept** (the profile's candidate b): 0 of the 20 within 2 %, +17 % to +195 % (est.).
- **"Largest first" without the merge** (`fastpath-map`): the u585s map's worst regret 13.51 %, SRAM1 and SRAM2 in cold
  code.
- **B and the first A** as the base: feature 16's alternatives ([views.md](views.md#alternatives-rejected)).

## Risks
- **Generated code +26 %**, and the instruction cache: callgrind counts instructions, not misses. The inline path and
  each access's cold code grow every block; on a firmware larger than the benchmarks the hot blocks may evict each
  other. `./x bench-reference --simulator sim` on a quiet machine before the merge measures the wall time.
- **Patching a running block**: the code is written through the arena's write map and run through its run map, so
  `CPUID` serializes after each patch; its cost, hundreds of cycles, comes once per change of code (158 in the
  self-modifying firmware's two runs, none in any benchmark). A stop whose patch lies at the boundary is overwritten in a
  block that the flush drops; a stop that later restores its bytes must not write into the dropped block's space after
  the arena reuses it (`patched-exit`'s test). One thread per machine: no other thread runs the block.
- **Flash reads in cold code**: 4 more per flash read than RAM's; `crc32` and `nettle-aes` read 60 % from flash and stay
  within 2 % because main had the same shape. The cache served them 12 to 15 % below main.
- **Code in RAM below data**: every write at or above the target's lowest translated byte takes the helper, so a
  firmware with its code at the start of its RAM writes through the helper (`membench-code` +69 % over
  `membench-system`); a range per target is feature 14's hull ([code-tracking.md](code-tracking.md#open-points), 1).
- **RAM as separate models**: under feature 16's `sim::target!` a target is a whole model's view, so SRAM1 to SRAM3 as
  three models are three allocations, never adjacent on the host, and the merge leaves them apart: the u585s shape,
  13.5 %. The merge rule joins them where one model's bytes back the three targets (Decision 10).
- **Translation Rust**: CoreMark +1.82 % against main, the closest to the bound: each access's cold code costs
  translation time.
- **The words after a callback** (Decision 9): its cost, about 2 host instructions per map range on each access through
  the helper, is an estimate.
- **LLVM's choices** in the helper: as before; the listing check shows a frame.

## Mechanisms added, each with what it replaces
The map and its inline path: the call per access for plain bytes (the helper stays every other access's path and the
oracle). The write limits: the test of the code's range on each served write, and the test after each store
instruction. The patched exit: the test of `changed` after a store instruction. The merge rule: none, the order of the
map. `Target::plain` and `Target::bytes`: the prototype's `Chip::VIEWS`, a second list of the same targets.

## What it deletes
The test after each store instruction and the "writes memory" exit that follows it (emitter.rs:215,
effects.rs:86's use); the call at every plain access. For the lead: concept.md's "The helper" says the map; helper.md
and code-tracking.md are records of built features.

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
3. **The host address comes from the context.**
4. **No knowledge of kinds of target**: the map is data from the models' declarations.
5. **Each plain read-write range has its own write limit in the context**: its end, lowered to the lowest byte the
   engine translated from it; writes at or above it take the helper, feature 14's exact range test and wipe.
6. **Flash-like targets declare writes as a callback**, so they have no write fast path.
7. **Code-in-RAM writes above the limit take the helper**, accepted: `membench-code` isn't a 2 % baseline; its cost is
   measured ([Speed](#speed)).
8. **A store through the helper that changes translated code patches a `jmp exit`** over the end of its guest
   instruction in the running block and serializes (`CPUID`), in place of the test after every store. Recommended by
   the study; the human agreed to proceed on it. Its named invariant is `patched-exit`, its sites `patch_exit`,
   `Cold::ChangedAt`, and the ISA's store ([Invariants](#invariants-not-enforced-by-types)).

New, for the human, each with its recommendation:
9. **The view words after model code**: the helper writes each map range's host word again after its bus access,
   before generated code resumes. Recommended. Why: a callback with `&mut` to its model can replace the model's `View`
   during a run (`mem::replace`), and a stale word is undefined behavior; with the rewrite, no model code runs between
   the words' write and their use, whatever a model does, at about 2 per range on each access through the helper (est.;
   peripheral accesses and writes above the limit). Alternatives: the framework holds each view beside its model and
   hands the callbacks the bytes, which no callback can then replace (sound at no cost, but `view()` and `view_mut()`
   leave the model's trait); or the invariant named alone, its exit undefined behavior on a model's mistake, which
   FAILED_APPROACHES.md warns against.
10. **A target over part of a model's view**: `sim::target!(State, base, peek, |s| place, at, size)`, the window over
    `size` bytes of the view from offset `at`, so that a chip describes SRAM1 to SRAM3 apart as three targets of one
    RAM and the merge rule joins them. Recommended. Why: the merge rule needs bytes adjacent on the host, which separate
    models never are; measured on the u585s map, 13.51 % to 1.54 % worst regret. Alternative: one model and one target
    for the whole SRAM (the u585 map, 1.51 %), the merge rule then idle.
11. **The fast path off** is a translator whose map is empty, made through the engine's test seam (`__private`), never
    a run-time switch of the product: the oracle runs of the milestone ("with it off every benchmark gives the same
    observations"). Recommended. Why: the coding guidelines' oracles are tests that compare independent results from
    outside; an empty map is the helper alone, feature 16's path.
12. **At most 8 ranges in the map**, the rest through the helper. Recommended. Why: 32 bytes of context per range, and
    no chip of the seven maps has more than 4 plain ranges.
13. **The claims that change**: `a_store_and_no_load_tests_for_a_change_of_code` as above; the bound of the three page
    tests only after the author names their cause, with the measured pages; the stop test's filler count. Recommended:
    the first and the third as drafted; the second to the human with its cause.
14. **Unaligned accesses inline in Normal memory** by the last byte's check, as main's; Device memory's through the
    helper. Recommended. Why: `membench-arrays-dot` reads unaligned data (33 903 split reads); main served them inline,
    and without it the benchmark stays about +64 % above main (report 2).

# Feature 19: an unchained exit's patch site is a NOP

Status: done (2026-12-10): the diff read's findings fixed, the gate and a full `./x memcheck` passing, wall time within
the tool's precision of main (Speed). Agreed by the human 2026-12-09. Milestone: [memory-access](README.md). It
changes the chain of feature 17 as built ([fast-path.md](fast-path.md)); the code it cites is main's at b98ecda34.
Evidence: the [spike](spikes/nop-exit.md), its prototype (branch `nop-exit`, not kept).

Oracle tests: b98ecda34 `tests/vectors/thumb/` `crates/sim-isa-armv8m/tests/isa/main.rs`
`crates/sim-model-bench/tests/benchmarks/`.

## Goal
An unchained direct exit is `jmp rel32` to its cold exit code, run each time until the engine chains it. The host's
branch predictor learns that target for the jump's address. The chain rewrites only the rel32, so the same instruction
address keeps a stale prediction, and the decoder corrects it on every pass. In some runs this state lasts the whole
window: 10 to 30 M decoder redirects, the window +15 to +23 % on `membench-system-alloc`, `-calls`, and
`membench-code-alloc`, which translate inside the window ([the spike](spikes/nop-exit.md#the-finding)). This feature
starts the patch site as a 5-byte NOP. So, at the chain, the site has held no branch since its block was placed, but for
a stop's `divert` ([Risks](#risks)). Done when:
- an unchained exit is `nop5 ; after: ; jmp cold`, and the chain writes `jmp rel32` over the 5 bytes of the NOP;
- on this AMD Zen 4 host, every run of the three kernels counts fewer than 1 M `bp_de_redirect:u` over the whole
  process, on the firmware of 7 December, which triggers the state ([Speed](#speed), [Decisions 3 and
  7](#decisions));
- the [Speed](#speed) section's instruction bounds hold, the oracle tests pass, and `./x gate` passes.

Out: the indirect exits; the stop's and `patched-exit`'s jumps (arena.rs:115-122, fast-path.md:215-220).

## Public API
None. `Layout::patch` and `Arena::patch` are crate interfaces; their doc comments change.

## What changes
| Today (b98ecda34) | Becomes | Crate |
|---|---|---|
| `exit_direct`: `give_back ; jmp cold ; after:` (block.rs:1023-1030) | `give_back ; nop5 ; after: ; jmp cold`, the NOP one constant ([Decision 1](#decisions)) | sim |
| `Cold::Unchained`'s doc: "its jump's displacement just before the second label" (block.rs:677) | the patch site, a 5-byte NOP, just before the second label | sim |
| `Layout::patch`'s doc: "just past its jump, whose 32-bit displacement the engine patches" (block.rs:446-448) | just past the patch site, a 5-byte NOP the engine overwrites with `jmp rel32` | sim |
| `ExitReason::Unchained`'s doc: "patches the jump" (block.rs:257) | writes the jump over the NOP | sim |
| `Arena::patch(field, target)` writes the 4 bytes at `field` (arena.rs:108-113); `divert` (:119-120) and `patch_exit` (native.rs:791-795) build `[0xE9, rel32]` | `Arena::patch(site, target)` takes the site's start; one jump writer, `jump(at, target) -> [u8; JUMP]` in arena.rs, builds the bytes for `patch`, `divert`, and `patch_exit` | sim-engine |
| `chain`: `field = patch - 4`, "the displacement is the jump's last 4 bytes" (lib.rs:973-974) | `site = patch - 5`, the patch site's start | sim-engine |

`Cold::Unchained`'s code (block.rs:1202-1210) keeps `lea rax, [=>after]`: `after` now lies past the NOP. Once chained,
the `jmp cold` after `after` never runs; it stays, 5 bytes per direct exit.

The NOP is Intel's recommended 5-byte NOP, `NOP DWORD ptr [EAX + EAX*1 + 00H]`, `0F 1F 44 00 00` (Intel SDM 325462-093,
vol. 2B, NOP, the table "Recommended Multi-Byte Sequence of NOP Instruction", PDF page 1449).

## Invariants not enforced by types
- **`nop-exit`**: the 5 bytes before an unchained exit's `after` are `0F 1F 44 00 00` until `chain` writes `E9` and
  the rel32 over all 5, except while a stop's `divert` holds a `jmp stop` there, which `restore` writes back exactly
  before `exited` (lib.rs:926-939). After the chain, only a flush, which drops the block, or a stop's `divert` and
  `restore` changes them. No type carries it: machine code. Sites: `exit_direct`, `Cold::Unchained`, `chain`, and
  `Arena::patch`, which names it in an `invariant-not-enforced: nop-exit` comment as `patch_exit` names
  `patched-exit` (native.rs:782). Since 2026-12-10 it covers a partial exit's patch site too (the exceptions
  milestone's [stepping-version.md](../exceptions/stepping-version.md#the-partial-exits-nop)): the 5 bytes before its
  `after`, at the start of its cold code, where the block's check `js` leads, are the NOP until `stepped` writes the
  jump to the stepping version over all 5 through `patch_to` and `Arena::patch`; the `js` is never written. Its sites:
  `Cold::Partial` in `write_cold` and `stepped`. Exit: a patch 1 byte off writes into the instruction before the site, or a rel32
  after a NOP's opcode runs torn code. Tests: [below](#tests-that-decide-done).
- **No concurrent execution.** `chain` patches from Rust after the run has left the generated code (`exited`,
  lib.rs:949-964): no code of the arena runs while it writes, on any thread, since `enter` borrows the code memory by
  `&mut` (native.rs:407-430) and the patch takes the arena by `&mut`. So the 5-byte write needs no atomicity, as the
  4-byte one needed none. The write sets `written`, and the next `enter` runs `CPUID` before the changed code
  (native.rs:408-410), as for every write through the second mapping (native.rs:285-289).
- **`patched-exit`** at a block's last instruction may write over part of the NOP (fast-path.md:223-226); that block
  leaves by `CodeChanged` and the flush drops it, so no chain reaches the site.

## Tests that decide "done"
- **Oracle tests**: unedited; the ISA vectors, the benchmarks' checksums and cycles.
- **New**, the author's, each failing on main:
  - the listing of an unchained exit (block.rs's tests, beside `an_indirect_target_moves_into_eax`): `give_back`, the
    5 NOP bytes, then `E9` to the cold code, whose `lea` leads to the byte after the NOP;
  - `Arena::patch` writes `E9` and the rel32 at the site's start, the target reached from the site's end, the bytes
    on either side unchanged (as `a_diverted_jump_leads_to_its_target_and_is_written_back`, arena.rs:188).
- **Approved by the human** ([Decision 5](#decisions)), a test of another author extended, its claims kept:
  `the_stubs_and_a_patch_set_the_written_flag_and_an_entry_clears_it` (lib.rs:1232) asserts that the back edge's site
  reads the NOP's 5 bytes before the first `enter` (this fails on main) and `E9` with the rel32 to `block` after it.
- `arena::tests::a_patch_sets_the_written_flag` (arena.rs:167-173) passes unedited: it patches at `base`, now the
  site's start.

## Speed
- **Instructions**, the bound: the project's 2 % rule (R14), one bound for the window and for Rust: on each benchmark
  the window and its Rust within 2 % of main ([Decision 2](#decisions)). The prototype: `generated` +0.00 %, windows up to
  +0.27 % (`membench-system-packets`), Rust +1.10 to +1.96 % on every benchmark of the CPU-only machine, +0.15 to
  +0.66 % on `membench-code`, 0.00 % on `membench-registers`.
- **The redirect state**, the decisive check, over the whole process: `./x perf stat -e bp_de_redirect:u` of the
  runner on each of the three kernels, 10 runs each; every run on the branch below 1 M ([Decision 3](#decisions)).
  The spike's whole-process runs ([the spike](spikes/nop-exit.md#the-whole-process)): the prototype about 0.02 M in
  every run, one disturbed run at 0.107 M; main 25 of 30 runs over 1 M, the medians 12 to 15 M, the slow runs 10 to
  30 M, the fast 0 to 0.7 M. The author's runs, pinned to CPU 10, the runner `profile` (`target/rise/` of the
  author's worktree), at a load of 9 to 18: on the firmware of 7 December, the branch 0.02 to 0.22 M in 30 of 30
  runs, main 1 M or more in 27 of 30, up to 34 M; on today's firmware, the branch about 0.01 M and main 0.04 to
  0.09 M in every run, since its layout doesn't trigger the state ([Decision 7](#decisions)).
- **Wall time**, the coarse check (site-layout.md, Decision 4): `./x bench-reference --simulator sim --force` on the
  three kernels and `embench-cubic`, on main and on the branch; no benchmark slower than main's beyond the tool's
  precision. Measured 2026-12-10 on a quiet machine, one gated run each with the pause, the branch against main's runner
  (`--sim-runner`): aha-mont64 +1.1 %, cubic +1.8 %, nbody +0.9 %, statemate -1.4 %, membench-system-alloc -2.5 %,
  membench-system-calls -6.5 %, membench-code-alloc -2.9 %; median -1.4 %, none beyond the tool's precision. The
  profile's medians (system-alloc 0.466 to 0.433 s, code-alloc 0.737 to 0.677 s) are evidence only.

## Steps
1. The tests, with the approved assertions.
2. `jump`, `Arena::patch` at the site's start, `divert` and `patch_exit` on `jump`; `exit_direct`; the doc comments.
3. The cause of the prototype's Rust rise (+1.1 to +2.0 %) found by the method of `FAILED_APPROACHES.md`'s "A row
   moved in code the change didn't touch":
   per-function self Ir of base and head, the inlining of shared functions first, the release profile compared.
4. `./x bench --write`; the redirect check; `./x bench-reference` on both trees; the ruled-out causes into
   `FAILED_APPROACHES.md`.

## Risks
- **A stop at the site**: at depth 0, an exit that costs the block's max gives back nothing (block.rs:893-903,
  970-975), so a boundary can lie at the NOP. A stop's `divert` there writes `jmp stop` over it (lib.rs:926-928), and
  after the chain every stop at that boundary swaps the target of a jump the host has run. The redirect check settles
  whether it matters.
- **A flush reuses the arena's addresses** (`reset`, arena.rs:140-143): a new block's NOP can lie where an old block
  had a branch, whose prediction may survive. The redirect check settles this too.
- **The Rust cost's cause is unknown.** Its pattern doesn't fit the NOP's emission: it is about +1.5 % of every
  CPU-only benchmark's Rust, also where the window translates nothing, lowest where it translates most
  (`membench-code`), and none on the bench machine. A codegen change of the CPU-only machine's monomorphized run loop
  fits better.
  Found by the author: the NOP extended into the assembler by value made fat LTO stop inlining dynasmrt's
  `write_value` into `VecAssembler::drain`; extended by reference, the Rust is -0.2 to +0.7 % of main's
  (`FAILED_APPROACHES.md`, `[jit-hot-path]`).
- **`embench-cubic`** about +1.8 % in the spike's medians, unexplained, inside its own spread; `./x bench-reference`'s
  coarse check decides it ([Decision 4](#decisions)).
- **The 1 M threshold** lies between the prototype's runs, 0.107 M at most, and main's slow runs, 10 M at least; a
  run of main's fast state, 0 to 0.7 M, passes it too, so 10 runs a kernel catch the stale state, not one run
  ([the spike](spikes/nop-exit.md#the-whole-process)).
- **5 bytes per direct exit**: the arena fills a little sooner; no test of the prototype counted a different flush.
- **Other hosts**: the profile is one AMD Zen 4 host; the cause is generic to predicted direct jumps, the event name
  is AMD's.

## Mechanisms added, each with what it replaces
The NOP patch site and the 5-byte patch: the `jmp` to the cold code at the site and the 4-byte rel32 patch. The one
jump writer: the three places that build `[0xE9, rel32]`.

## What it deletes
The rel32-only patch, and the `[0xE9, rel32]` arrays of `divert` and `patch_exit`.

## Decisions
The human's, 2026-12-09, recorded as taken:
1. **The NOP is one constant**, `NOP5 = [0x0F, 0x1F, 0x44, 0x00, 0x00]`, written with one `extend`, its bytes checked
   by the listing test. Why: one place states the bytes the contract names.
2. **The Rust bound is the project's 2 % rule (R14)**, one bound for the window and for Rust, not +0.5 %; the author
   still finds the cause of the prototype's +1.1 to +2.0 % by the method of `FAILED_APPROACHES.md`'s "A row moved in
   code the change didn't touch".
3. **Done is decided on this AMD Zen 4 host** by whole-process `bp_de_redirect:u` through `./x perf stat`: every run of
   `membench-system-alloc`, `membench-system-calls`, and `membench-code-alloc` below 1 M (the human, 2026-12-09,
   replacing 0.05 M). Why: the stale state costs 10 to 30 M, and the prototype's runs counted 0.107 M at most.
4. **`embench-cubic`'s about +1.8 %** is left to `./x bench-reference`'s coarse wall-time check.
5. **The drafted assertions** in `the_stubs_and_a_patch_set_the_written_flag_and_an_entry_clears_it` (lib.rs:1232)
   are approved.
6. **The 50 ms pause leaves `./x bench-reference`** once this feature is in. Why: with the NOP exit, cubic,
   aha-mont64, nbody, system-alloc, and code-alloc without the pause had no stale-target run in 50, and main with the
   pause stayed slow on the alloc kernels ([the spike](spikes/nop-exit.md#the-pause)). The removal is a change on the
   `bench-gates` branch, not this feature's code.
7. **No gate check of the redirects** (the human, 2026-12-09). Why: whether the kernels trigger the state depends on
   their layout. With the firmware of 7 December main counts 7 to 20 M against the branch's 0.01 to 0.02 M, with
   today's main counts 0.04 to 0.09 M, so a gate check would guard nothing. Done is decided on the old firmware;
   the deterministic tests check the site, and the counter stays in the profiling skill.

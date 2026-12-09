# Feature 20: the engine tells valgrind when it rewrites code

Status: agreed by the human (2026-12-09): option 1 of the memcheck triage, valgrind's documented interface for a JIT.
Milestone: [memory-access](README.md). The code it cites is `memcheck-slim`'s at 7e856b4cf, a state before the rebase that wasn't kept.

## Goal
Under `./x memcheck`, 12 ISA vector tests end with SIGSEGV: `sxtab`, `sxtah`, `uxtab`, and `uxtah`, each `t1`,
`off::t1`, and `second::t1` (`sim-isa-armv8m::isa`). The engine writes a new block at the address of a flushed one;
the checksum of `--smc-check=all` (`genericg_compute_checksum_8al_2`) is equal for the old and the new bytes, so
valgrind keeps the old block's translation and jumps into the middle of an instruction. The generated code is right.
Valgrind's interface for a JIT is the client request `VALGRIND_DISCARD_TRANSLATIONS(addr, len)`, which drops the
translations of a range; natively it's a sequence of instructions that changes nothing. Done when:
- every write to the arena is followed by a discard of exactly the bytes it wrote, at the address they run at;
- the 12 tests pass under `./x memcheck`, and `./x memcheck` on its default set has no failure;
- `./x bench` stays within the 2 % rule, and `./x gate` passes.

## What changes
| Today (7e856b4cf) | Becomes | Crate |
|---|---|---|
| `CodeMemory::write` copies into the write map (native.rs:368-379) | it hands the slice to `put`, which copies and then discards the range at the run map | sim-engine |
| `patch_exit` writes its `jmp` through a raw pointer (native.rs:788-796) | it hands its 5 bytes to `put` | sim-engine |
| none | `put`, the one function that writes code; `discard` and `client_request`, valgrind's request in `asm!` | sim-engine |

`put` is the only writer, so every writer of the arena (a block's placement, the stubs and routines, `Arena::patch`,
`Arena::divert` and `Arena::restore`, the write limits, the map's table, and `patch_exit`) discards by construction.
The request follows valgrind 3.22's `valgrind.h` (`/usr/include/valgrind/valgrind.h`, the amd64 section of
`VALGRIND_DO_CLIENT_REQUEST_EXPR` and `VG_USERREQ__DISCARD_TRANSLATIONS = 0x1002`): `rol rdi` by 3, 13, 61, and 51,
then `xchg rbx, rbx`, the address of six words in `rax` (the request and its five arguments), the default in `rdx`,
the result in `rdx`; flags and memory clobbered. The four rotations add up to 128, so `rdi` keeps its value.

## The `unsafe` site
A named exception for the coding guidelines' list: valgrind's client request, one `asm!` block in native.rs, the
engine's unsafe module. Why: valgrind's interface is this instruction sequence, which only inline assembly emits; the
human approved it with option 1, in place of a crate. Its `// SAFETY:` says it reads the six words and writes only
`rdx` and the flags. No new sanitizer run: `./x memcheck` runs the request.

## Invariant
`code-discarded`: every write to the code map is followed by a discard of exactly that range before the code runs
again. Structure holds it, no type: the write map is reached only through `put`, which discards after it copies.
`patch_exit` discards inside the access's call, before the code returns into the changed block.

## Tests that decide done
- The 12 tests above under `./x memcheck`: they fail without the change.
- Natively, `client_request` returns its default and changes nothing: no valgrind, no effect; under valgrind the result
  isn't the default, since valgrind takes the request; `RUNNING_ON_VALGRIND` tells the two apart.
- The compiled `client_request` holds valgrind's exact bytes, `48 C1 C7 03 48 C1 C7 0D 48 C1 C7 3D 48 C1 C7 33 48 87
  DB`: valgrind recognizes the request by them.
- `./x memcheck` on its default set; `./x bench` against `bench/numbers.toml`; `./x gate`.

## Risks
- **The cost natively:** five instructions and a six-word store per write; a block's placement costs hundreds of
  instructions, and a write happens per translation, not per guest instruction. `./x bench` measures it.
- **The cost under valgrind:** each discard searches valgrind's translation table; the run under memcheck measures it.
- **A discard inside a run:** `patch_exit` discards the translation of the block whose access is running; the access
  returns into that block, and valgrind translates it again from the return address. `--smc-check=all` stays as the
  backstop for a writer that bypasses `put` (two-maps.md, "Risks").

## Commits not kept
The commit this note names that neither main nor memory-access holds (7e856b4cf) was a prototype, spike, baseline, or
state before a rebase; it wasn't kept, and the numbers here stand.

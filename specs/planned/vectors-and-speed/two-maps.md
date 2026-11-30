# Feature 13: the arena mapped twice, no `mprotect`

Status: agreed by the human (2026-11-30), who chose two maps over memory writable and executable at once. Built before
feature 9. Milestone: [vectors-and-speed](README.md).

## Goal
Every write to the arena (a placed block, a chained jump) is two `mprotect` calls over the whole arena, 64 MiB by
default (`Arena::alter`, sim-engine arena.rs; lib.rs:59); a stop of feature 9 would be four. Feature 5's profile
counts user instructions only, so their cost isn't known; strace on the profile example (study/byte-reads, 2026-11-30)
counts 1 955 calls on the arena for CoreMark's whole run, 2 753 for nsichneu, 219 for crc32, and no other system call
but those of start and end. Done when the engine makes no system call to write code, no
address is both writable and executable (principles.md:46-47), the report gives the calls and the CPU time (user and
system) before and after, and `./x gate` passes.

## How
- **The mapping:** one anonymous file (`memfd_create`), mapped shared twice: writable and not executable, and
  executable and not writable. Both last as long as the arena. Addresses the engine uses (`base`, `at`, `next`, jump
  targets) are the executable map's; `place` and `patch` write at the same offset in the writable map.
- **Seeing the changed bytes** (one thread writes and runs):
  - AMD finds them by the physical address, "to avoid potential aliasing problems" (24593 rev. 3.23 §7.6.1, p.181);
    nothing more is needed.
  - Intel asks for a serializing instruction when the writing address differs from the fetching one (SDM vol. 3A,
    "Self-Modifying Code", read second-hand; the author reads it in the manual and cites it).
  - So the engine runs `CPUID`, serializing on both, once before entering generated code if code was written since
    the last entry. `MFENCE` serializes on AMD only. The report gives its cost.
- **A translator that moves to another thread** is serialized by the move only if the synchronization says so; the
  author checks whether `Translator` is `Send` and states why the rule above covers it.
- **References:** no Rust reference to the executable map lives across a write through the other one; `code()` hands
  out a copy, or a slice borrowed from `&self` while writes need `&mut self`. The SAFETY text says so.

## Public API
None. `Translator::new`'s error is still the mapping's. Other hosts (macOS, Windows, arm64) need their own mapping when
the engine is ported; arm64 also needs cache maintenance after a write.

## Dependencies (the human)
`libc` and `memmap2` become direct dependencies of sim-engine; both are in Cargo.lock through dynasmrt, so no new crate
enters the build. dynasmrt's `ExecutableBuffer` goes from the arena. The `unsafe` (the memfd, the two maps, the write)
stays in the one private module (native.rs; coding-guidelines.md, "unsafe").

## Tests that decide "done"
- /proc/self/maps: the arena's two maps are `r-xs` and `rw-s`, and no map of the process is writable and executable.
- A block placed over a flushed, executed one runs the new code; a chained jump patched after it ran goes to its
  target. Each fails if the write goes to the wrong offset.
- A run compiles and chains with no `mprotect` (counted as the engine's calls by a seam, or by `perf trace` in the
  report where no seam is honest).
- Every engine test, the ISA vectors, the stored cycles, and the no-allocation tests unchanged.
- **Other authors' test:** `the_code_is_executable_and_never_writable_while_it_runs` (sim-engine tests/unit/main.rs:562)
  expects `r-xp`; a shared map reads `r-xs`. The author drafts the edit, the lead commits it.
- Sanitizer: the engine's tests under valgrind, as for native.rs.

## Mechanisms
Replaces `Arena::alter` and its two `expect`s; deletes the invariant `mprotect-succeeds` (translator.md:156).

## Risks
- **The profile:** valgrind's default `--smc-check=all-non-file` ignores code changed in a file-backed map, which a
  memfd is, and overhead.py finds the generated code as anonymous addresses. overhead.py and the
  profile-performance skill pass `--smc-check=all` (the engine's memcheck runs already do), or callgrind runs old
  code silently; the report gives what it costs in time.
- A host may refuse an executable memfd (`vm.memfd_noexec`, SELinux policies); the error names the mapping.
- A stray write into the writable map changes code; today it would fault. The map is private to the module.

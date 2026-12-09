# Feature 13: the arena mapped twice, no `mprotect`

Status: agreed by the human (2026-11-30), who chose two maps over memory writable and executable at once; the design
read's thirteen findings folded in. Built before feature 9. Milestone: [vectors-and-speed](README.md).

## Goal
Every write to the arena (a placed block, a chained jump) is two `mprotect` calls over the whole arena (`Arena::alter`,
sim-engine arena.rs). strace on the profile example (study/byte-reads) counts 1 955 of them in CoreMark's whole run,
2 753 in nsichneu's, 219 in crc32's, and no other system call but those of start and end; in CoreMark's window 994
cost 6 to 7 ms against 2 ms of user time (the clock fix, e1037e705, under load). Done when writing code makes no system
call, no address is both writable and executable (principles.md:46-47), the report gives calls, page faults, and user
and system time before and after, and `./x gate` passes.

## How
- **The mapping:** one `memfd_create` file (`MFD_CLOEXEC` alone, from memfd_create(2); that page doesn't document
  `MFD_EXEC`, whose failure before Linux 6.3 is inferred from its EINVAL for unknown bits; the read's probe maps it
  executable), sized before mapping, mapped shared twice, then closed.
- **The unsafe boundary:** a type in native.rs owns both maps and offers `base`, a bounds-checked `write(offset, ..)`,
  and a checked `code(len)`; `Arena` (safe) keeps `used`, `fixed`, the unaligned end of the code, and the policy. Both
  maps are memmap2 `MmapRaw`, which hands out raw pointers only (`Mmap` derefs to a `&[u8]` over the whole map, even
  in `Debug`). `code` is a slice borrowed from `&self`; writes take `&mut self`.
- **Seeing the changed bytes:** that type holds a `written` flag which every write and each run's start set;
  `native::enter` takes it by `&mut`, runs `CPUID` (leaf 0; `__cpuid` is safe at the pinned rustc) directly before the
  stub call if the flag is set, and clears it. It runs on every x86-64 host (the human); the report gives its cost.
  - Intel asks for it where the writing address differs from the fetching one (SDM 325462-093, vol. 3A §14.6, vol. 3B
    §25.29.1); `CPUID` serializes (vol. 3A §11.3).
  - AMD flushes the lines a store hits and checks the instructions in flight by the physical address, "no special
    action" by software needed (24593 rev. 3.46, October 2026, §7.6.1, p. 208); `CPUID` serializes (§7.6.4).
- **Threads:** `Translator` is neither `Send` nor `Sync` (`Context` holds raw pointers, no `unsafe impl`); a later
  `Send` re-arms the flag. A migration in a system call between runs returns by `SYSRET`, which doesn't serialize,
  so each run's start arms the flag and its first entry runs the `CPUID` (the human). Within a run, strace on the
  profile example shows no system call after the first entry, only the `mmap`s of `BlockOut::new` (3 or 4) before
  the first run's; a buffer that grew in a compile would be followed by that compile's write, which arms the flag. A
  migration by an interrupt or a fault returns by `IRET`, which serializes (SDM 325462-093, vol. 3A §11.3), except
  where FRED returns by `ERETU` ("Risks").

## Public API
None. Linux x86-64 only for now (the human): another host fails to compile with a message that names the mapping it
needs, and a port adds one implementation of the type (write at an offset, run address, make the changes visible).

## Dependencies (the human)
`libc` and `memmap2`, pinned in `[workspace.dependencies]` at the versions dynasmrt brings (no new crate); dynasmrt
stays for the stubs, without `ExecutableBuffer` in the arena. The `unsafe` stays in native.rs.

## Tests that decide "done"
- /proc/self/maps: the arena's memfd, by name and inode, has exactly one `r-xs` and one `rw-s` map and none writable
  and executable. (Not every map of the process: valgrind's own are `rwxp`.)
- The `written` flag: set by a place, a patch (the stubs' included), and a run's start, cleared by an entry, not set by
  a steady state within a run. On AMD no other test can fail without the `CPUID`.
- A flushed, executed block's address gets a block of different code, which then runs (the existing flush tests reuse
  one program); the chained-jump tests stand.
- Out-of-bounds writes and `code` lengths are refused.
- Every engine test, the ISA vectors, stored cycles, and no-allocation tests unchanged, but for
  `the_code_is_executable_and_never_writable_while_it_runs` (tests/unit/main.rs:562), `r-xp` becoming `r-xs`: the
  author drafts it, the lead commits it (the human).
- Sanitizer: the engine's tests under valgrind's memcheck with `--smc-check=all`, and the engine's discard of each
  range it writes ([valgrind-discard.md](../memory-access/valgrind-discard.md)).
- No test counts `mprotect`: a counter of calls the code doesn't hold can't fail. The report repeats the strace runs.

## Mechanisms
Replaces `Arena::alter` and its two `expect`s; deletes the invariant `mprotect-succeeds`. Texts that follow:
translator.md:15-16, :126, :156; Cargo.toml:95-96; the headers of arena.rs and native.rs and `enter`'s SAFETY;
overhead-profile.md:27-30; early-exits.md (the stop's cost); tools/bench/reference.py's `clock_run` docstring;
deny.toml:4-5, which says the other platforms type-check.

## Risks
- **The profile:** valgrind's default `--smc-check=all-non-file` ignores changed code in a file-backed map, so
  overhead.py:45 and the profile-performance skill pass `--smc-check=all`; the author checks that callgrind's
  per-address counts are still the arena's (overhead.py:341's assert), and reports the time it costs. That check
  compares a checksum, which can miss a change: a block written at a flushed block's address may sum as the old one
  did, and valgrind then runs the old translation. The engine therefore discards each range it writes by valgrind's
  client request ([valgrind-discard.md](../memory-access/valgrind-discard.md)), and `--smc-check=all` stays as the
  backstop.
- `CPUID` traps in a virtual machine, about a microsecond or more; there the gain may vanish.
- Each arena page faults once per map; exhausted memory is a SIGBUS at a write; a forked child shares the code.
- **A migration during a run on a host that returns by `ERETU`** (FRED; accepted by the human): `ERETU` orders
  instructions as `SYSRET` does, so it doesn't serialize (SDM 325462-093, vol. 3A §8.4.2.4, §8.5.2). Stale code then
  needs the destination core to have fetched that address before the write, with nothing in the kernel's migration
  serializing. The risk is the same for both vendors: AMD needs no action on the writing thread, but a serializing
  instruction on another thread that runs the changed code (24593 rev. 3.46 §7.6.1, "Cross-Modifying Code").
- Sizing the memory file under an RLIMIT_FSIZE below the arena's size delivers SIGXFSZ, which ends the process
  by default (setrlimit(2)): the default arena's 64 MiB count against it.
- `vm.memfd_noexec=2` rejects the `memfd_create` call (Linux 7.2, userspace-api/mfd_noexec.rst); the error names the
  memory file.
- SELinux or a seccomp filter may refuse the executable map; the error names the mapping.
- A stray write into the writable map changes code; today it would fault.

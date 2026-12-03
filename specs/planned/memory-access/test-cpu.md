# Feature 8a: the tests under 100 ms

Status: agreed by the human (2026-12-03), with six fixes and three [decisions](#decisions); for the design read.
Milestone: [memory-access](README.md), before [feature 8](slow-path.md). It follows
[code in RAM](code-in-ram.md), whose code key and cache list made these tests dear. The code it cites is 60d576d39's.

## Goal
A test of the milestone uses at most 100 ms of CPU, the rule of the [fast-tests](../fast-tests/README.md) milestone, or
is over it on `main` 5e903148d too, where fast-tests fixes it. At f956157b2, 74 unit tests take over 100 ms against
`main`'s 53, and 43 cut tests against 8 in the dev profile (minimum of 3 and 2 runs, 4 threads, on a loaded host). Done
when the [tests](#tests-that-decide-done) hold and `./x gate` passes. Not in it: adopting the cache across keys, which
reverses [code in RAM, Decision 2](code-in-ram.md#decisions).

## Public API
None, and no crate interface: `TranslationCache` is private to `sim-engine`.

## The cache's memory
**The cause**, from strace, page faults, and resident memory of a process that makes translators one after another,
each dropped before the next. glibc's `calloc` skips the clearing only where it maps the allocation or takes heap
never used. A free of a mapped block raises the mapping threshold to its size, and the trim threshold to twice that.
The first drop frees the boundary records (26.7 MiB), so the second translator takes the records and the 8 MiB list
`filled` (cache.rs:109) from the heap. Its drop leaves some 35 MiB free at the heap's top, under the trim threshold of
53 MiB. The third translator's 32 MiB of slots (cache.rs:108) fit there: no `mmap` for them, and `calloc` writes them
all.

| Translator | 60d576d39 | 60d576d39, thresholds fixed | List reserves 1 024 | No reserve, as `main` | Slots mapped |
|---|---|---|---|---|---|
| third of several: page faults, resident growth | 8 220, 32.1 MiB | 31, none | 23, 88 KiB | 23, 88 KiB | 22, 84 KiB |
| first, after 40 MiB freed to the heap | 8 238, 32.6 MiB | not run | 8 247, 32.7 MiB | 8 246, 32.7 MiB | 54, 0.6 MiB |

The list is the trigger, not the fault: without it, some 27 MiB lie free, 5 MiB short of the slots. Other memory freed
to the heap brings the writing back, on `main`'s cache too.

| Option | Verdict |
|---|---|
| **A. Each slot table in an anonymous mapping** (`memmap2::MmapMut::map_anon`, a safe function) | Recommended, prototyped: zero pages whatever the heap holds. A slot is an array of 16 or 24 bytes, read through `as_chunks` and `from_ne_bytes`: no `unsafe` anywhere |
| B. A list without the 8 MiB reserve; its bound is the 2^20 blocks the arena can hold | The sum falls under 32 MiB by luck: the second row. A list that grows allocates while compiling |
| C. A bitmap of the filled slots | 256 KiB that a clear scans; the slots' `calloc` stays |
| D. A generation in each slot (pc, word, the arena's offset, the generation: 16 bytes), nothing listed | A clear is one add, and a wrap clears the table; but each lookup compares one more field, and the slots' `calloc` stays |
| E. A fixed threshold by `mallopt` | `unsafe`, and it sets the allocator of the library's user |

The list stays under A, with its reserve: an uninitialized allocation costs only the pages it lists, so compiling
allocates nothing, as today. A clear rewrites the filled slots alone, and the drop unmaps the table. Both tables are one
type: `with_capacity` returns an `io::Result`, its error named "the translation cache's mapping", through `with_tables`,
which returns one today. Measured (dev): the third translator takes 76 us to make and 44 us to drop. `./x bench` on the
prototype gives `generated`, `forwardings`, and `estimate` equal on every benchmark, and `rust` +0.00 to +0.05 %. The
lookups are Rust: generated code reads only the indirect table.

## The test fixes
| # | Fix | What stays checked |
|---|---|---|
| 2 | stops.rs: `ran_with` compares two slices and looks for bytes only where they differ; `run_from` builds its `Core` from `start`'s fields, since `..start.clone()` clones a `Soc` to drop it | every outcome; its one clone stays |
| 3 | The four users of `fill` (one_code.rs:56, maps.rs, main.rs:758, stops.rs:511) on a 256 KiB arena, the smallest | the same: `fill` runs to the full arena's flush and asserts it came |
| 4 | [The full arena](#the-full-arena) | more than today |
| 5 | `each_emitter_writes_memory_where_its_effects_say` goes: its two assertions into `check_effects`, a test per encoding; its "some instance writes" into `across_the_instances_each_effect_happens` | the same instances: `each_encoding_has_its_tests` keeps the list of encodings complete |
| 6 | conditions.rs: one pair of cores per program, the state and the budget set anew per run; no program changes its memory, which the test asserts. carry.rs, flags.rs, and programs.rs, which holds their `stops_and_resumes`: a translator and its chip as one `Side`, the RAM's bytes (`windows(&Soc)`, one per file) written back to the start's where they differ. Each asserts no flush | the same comparisons, and a warm cache at each resume again, which a flush per clone took away. main.rs stays |

Prototyped, tip to fix, interleaved at a load of 26: `a_carry_kept_across_smlabb` 452 to 74 ms, `..._pkhbt_and_pkhtb`
422 to 67, `flags_that_die_after_a_shift_or_add` 155 to 37; all 357 cut tests pass.
`conditions::compares_and_adds::eq` takes 43 ms. `Side` reads the models' slices: through `Soc::read` the first takes
259 ms.

### The full arena
`a_stop_past_stale_flags_in_a_full_arena_flushes_it_and_is_exact` (stops.rs:679) clones a core per filler, whose key
flushes: 511 flushes, none by a full arena. Two tests replace it:
- **The loop,** the filler through `run_from`: one chip, one key, and `flushes == 1`, the full arena's, at filler 136;
  the kept span's stop after it is exact. That flush is the filler's: the kept span is compiled once, so the agreed fix
  alone covers no span placed in a full arena.
- **The span.** The span's program runs to 60; fillers of 1 792 bytes run until less room is left than the span's code
  needs (7 936 bytes, measured on a second translator through `code_range`, so no filler flushes); the stop at 40 is
  exact, `flushes` goes from 0 to 1, and the span is the only block.

## Tests that decide "done"
- **The list:** every unit and cut test of the tip and of `main` 5e903148d, alone, one thread, under coverage, on a
  quiet host: user plus system CPU of its process by fast-tests' wrapper, the limit 100 ms unscaled, minimum of 5. The
  tip's list over 100 ms holds only tests of `main`'s list. A test of the tip within 10 % of the limit, or over it and
  not on `main`'s list, runs interleaved on both trees. The report holds both lists.
- **(1)** Two tests in unit/main.rs beside `a_translator_costs_only_the_pages_it_uses`, through its `resident()` and
  its 4 MiB: eight translators made, run, and dropped in turn, each measured alive against before it; and one
  translator after 24 MiB, then twice 20 MiB, reserved and freed, which stay in the heap. Resident memory, not time,
  in a process of their own: repeatable. Both fail at 60d576d39, the second under option B too. The mapping's error is
  tested as the code stack's is (native.rs:601); cache.rs's tests change only where `with_capacity` is a `Result`.
- **(4) by mutation,** each run on the prototype: `kept.clear()` moved from `flush` to the key check passes today's
  test and fails the loop; `place` flushing only where `boundaries > 0` passes today's test and the loop and fails the
  span's.
- **(5)** `writes_memory` flipped for `STRH` fails its `effects` tests. **(6)** a fresh chip per run fails the count of
  flushes.
- No guest cycle and no generated code changes: the oracle tests and the stored cycles unedited, the allocation tests
  unedited. `./x bench --write` writes `bench/numbers.toml` anew: `generated`, `forwardings`, and `estimate` equal, no
  window up over 0.1 %.

**Other authors' tests:** the edits of stops.rs, one_code.rs, maps.rs, main.rs (unit), conditions.rs, carry.rs,
flags.rs, programs.rs, and translate/tests.rs, drafted uncommitted; the lead commits them, and the diff read checks
them. The new tests of (1) and (4) are the author's first commit. No oracle test is edited.

## Risks
- fast-tests' feature 6 renames tests/props to tests/cuts; whichever lands second rebases. It splits the fixed cases
  of main.rs (601 ms, `main` 593), and its feature 5 the `rules::reads` quarters, which (1) brings from 1 578 to 1 955
  ms to about `main`'s 122 to 170: on both lists until then.
- The heap's test follows glibc's thresholds: under another allocator it passes and tests nothing.
- On a host whose transparent huge pages are `always`, a touched page of the mapping is 2 MiB, as of a `calloc` that
  maps; this host's are `madvise`.

## Mechanisms added, each with what it replaces
- The mapping and `Key::Slot`, a slot's bytes: the zeroed `Vec` of `(Parts, usize)`.
- `Side` in programs.rs: a clone of the start's chip per run.

## What it deletes
The test of (5), the assertion `flushes > 0` of (4), and the claims that a zeroed allocation writes no byte
(cache.rs:8 and `Key::Parts`' doc). `FAILED_APPROACHES.md` gains the trap: `calloc` is free of writing only while
glibc maps it.

## Decisions
The human's, 2026-12-03, each as the draft recommended:
1. **The slot tables are anonymous mappings** (option A). It replaces fast-tests' decision that the product's cache stays
   as it is because `calloc` keeps an unused table free, which isn't so from a process's third translator on.
2. **programs.rs is in (6),** beside carry.rs and flags.rs, fast-tests' lead told: their runs' clones are in it, and no
   edit of the two alone removes them.
3. **The span's test of (4):** the agreed fix gives back a full arena's flush, not the case that the test's name states.

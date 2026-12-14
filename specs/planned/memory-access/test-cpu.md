# Feature 8a: the cache's mapping and cheaper tests

Status: built; agreed by the human (2026-12-03), with six fixes and seven [decisions](#decisions); the design read's
findings are in [Changes after the design read](#changes-after-the-design-read). Milestone:
[memory-access](README.md), before [feature 8](slow-path.md). It follows [code in RAM](code-in-ram.md), whose code key and cache list made these tests
dear. The code it cites is 60d576d39's; the rebase onto main d17d639ff changes none of it.

## Goal
Every test is within the limit of the fast-tests (`specs/planned/fast-tests/README.md` at `983c36404`) milestone, checked before the merge into
`main`: 300 ms of CPU for its process under coverage, with 100 ms on a quiet host as the target ([Decision
7](#decisions)). Done when the [tests](#tests-that-decide-done) hold and
`./x gate` passes. As built, 129 of the 398 tests measured on both trees execute over 10 % more user instructions than
at `main` 5e903148d, 237 before the fixes, and the six over 500 M are the fixed cases, the second quarter of the
`rules::reads` tests, and four carry cuts. Not in it: adopting the cache across keys, which reverses [code in RAM,
Decision 2](code-in-ram.md#decisions).

The goal until then was at most 100 ms of CPU for a test; its figures stay as evidence, here and below. At f956157b2,
74 unit tests take over 100 ms against `main`'s 53, and 43 cut tests against 8 in the dev profile (minimum of 3 and 2
runs, 4 threads, on a loaded host).

## Public API
No type changes: `Translator::new` already returns an `io::Result`, and a failed mapping is its error, never a panic.
Its `# Errors` text becomes ([Decision 4](#decisions)): "[`io::ErrorKind::Unsupported`] on a host without BMI2; the
error of the mapping of the arena, of the translation cache's tables, or of the code's stack." No crate interface
changes: `TranslationCache` is private to `sim-engine`.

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
allocates nothing, as today. **A clear** writes the filled slots alone, in both tables, today and with the mapping, so
a flush touches no further page; `main`'s rewrites the whole table, and `__private::flush` runs between the ISA
vectors (sim-isa-armv8m tests/isa/main.rs:830). The drop unmaps the table.

**The shape.** Both tables are one type over a `MmapMut`. `map_table(bytes)` makes it in a function of its own, as
`map_stack` does, its error named "the translation cache's mapping". `with_capacity` returns an `io::Result` through
`with_tables`, and computes the bytes with checked arithmetic: one too large is `io::ErrorKind::InvalidInput` under
the same name, `usize::MAX` too. `Key` is `Copy + Eq` with `type Slot: Copy`, `encode(self, translation) -> Slot`,
`decode(Slot) -> (Self, usize)`, the views of the mapped bytes as slots (`as_chunks`, `as_chunks_mut`), `pc`, and
`word`. A probe ends where the decoded translation is 0 or the decoded key `==` the key; a clear writes zero bytes.
`Parts`, `parts`, and `from_parts` go, with their docs. A zero slot decodes to a key nobody reads; `Span` keeps its
count less one, so its decode can't fail.

Measured (dev): the third translator takes 76 us to make and 44 us to drop. `./x bench` on the
prototype gives `generated`, `forwardings`, and `estimate` equal on every benchmark, and `rust` +0.00 to +0.05 %. The
lookups are Rust: generated code reads only the indirect table.

## The test fixes
| # | Fix | What stays checked |
|---|---|---|
| 2 | stops.rs: `ran_with` compares two slices and looks for bytes only where they differ; `run_from` builds its `Core` from `start`'s fields, since `..start.clone()` clones a `Soc` to drop it | every outcome; its one clone stays |
| 3 | The four users of `fill` (one_code.rs:56, maps.rs, main.rs:758, stops.rs:511) on a 256 KiB arena, the smallest | the same: `fill` runs to the full arena's flush and asserts it came |
| 4 | [The full arena](#the-full-arena) | more than today |
| 5 | `each_emitter_writes_memory_where_its_effects_say` goes: its two assertions into `check_effects`, a test per encoding; its "some instance writes" into `across_the_instances_each_effect_happens` | the same instances: `each_encoding_has_its_tests` keeps the list of encodings complete |
| 6 | conditions.rs: one pair of cores per program, the state and the budget set anew per run; no program changes its memory, which the test asserts. carry.rs, flags.rs, and programs.rs, which holds their `stops_and_resumes`: a translator and its chip as one `Side`, one `Soc` kept per stop, the RAM's bytes (`windows(&Soc)`, one per file) written back to the start's where they differ. Before each run `side.chip == start.soc` is asserted (`Soc`'s equality ignores the key and the marks), so no byte is left out; each asserts no flush | the same comparisons, and a warm cache at each resume again, which a flush per clone took away. main.rs stays |

Prototyped, tip to fix, interleaved at a load of 26: `a_carry_kept_across_smlabb` 452 to 74 ms, `..._pkhbt_and_pkhtb`
422 to 67, `flags_that_die_after_a_shift_or_add` 155 to 37; all 357 cut tests pass.
`conditions::compares_and_adds::eq` takes 43 ms. `Side` reads the models' slices: through `Soc::read` the first takes
259 ms. With the kept `Soc` and the assertion, under coverage at a load of 32, interleaved with `main`: smlabb 126 ms,
`main` 116; pkhbt 119, 115; smmla 97, 92.

Three cut tests over 100 ms at the tip in dev aren't on `main`'s list: `b_t1`, `b_t2`, and
`sub_sp_minus_immediate_t2`. Under coverage, the prototype of (1) against `main`, interleaved, minimum of 9 at a load
of 37: 92 and 145, 109 and 132, 86 and 124 ms. None is slower than `main`, so they need no fix. The fixed cases take
692 and 576 ms (medians 775 and 756); splitting them stays fast-tests'.

### The full arena
`a_stop_past_stale_flags_in_a_full_arena_flushes_it_and_is_exact` (stops.rs:679) clones a core per filler, whose key
flushes: 511 flushes, none by a full arena. Two tests replace it:
- **The loop,** the filler through `run_from`: one chip, one key, and `flushes == 1`, the full arena's; the kept
  span's stop after it is exact. That flush is the filler's: the kept span is compiled once, so the agreed fix alone
  covers no span placed in a full arena.
- **The span.** The span's program runs to 60; fillers run until less room is left than the span's code needs,
  measured on a second translator through `code_range`; `flushes` is 0 before the stop, so no filler flushed; the stop
  at 40 is exact, `flushes` is 1 after it, and the span is the only block. Neither test asserts a filler's number or a
  count of bytes: the prototype's are filler 136, and 7 936 bytes for the span and 1 792 for a filler.

## Tests that decide "done"
- **The list:** user instructions of a test's process, alone, in the dev build: `./x perf stat -e
  instructions:u,task-clock -- <binary> --exact <test> -q`, before 8a (cfaf4ed0a), at the tip, and at `main`
  5e903148d; the counts repeat to some 0.001 % under any load. The tests: the ones of [The test
  fixes](#the-test-fixes), the `rules::reads` quarters, the dev cut tests, and the new ones, each split or successor
  beside the `main` test it's compared with. The report holds each test's three counts, and those over 10 % of
  `main`'s with the cause. Kernel work isn't counted and a `memset` may be few instructions, so (1)'s resident memory
  tests stay the guard of the cache.
- **(1)** Three tests in unit/main.rs beside `a_translator_costs_only_the_pages_it_uses`, through its `resident()` and
  its 4 MiB, in a process of their own:
  - eight translators made, run, and dropped in turn, each measured alive against before it;
  - one translator after 24 MiB reserved and freed, then two reservations of 20 MiB, alive at once and through
    `black_box`, freed together;
  - a translator that runs the small program and is flushed (`__private::flush`): no test bounds that today.

  They run on libtest's thread, which nextest's process spawns too, and so in a secondary glibc arena, not the `brk`
  heap of the study: recorded there. Under nextest the first fails at 60d576d39 (32 832 KiB) and the second there (33
  356 KiB) and under option B (33 440 KiB); all three pass on the prototype (at most 580 KiB); the third fails where a
  clear writes the whole table (33 172 KiB). The author records these runs before the fix's commit. The flush's bound
  can't see the kept blocks' 48 KiB; that a clear writes only listed slots there is the same code. cache.rs tests
  `map_table(usize::MAX)`'s error and `with_capacity(usize::MAX)`'s, each with its name. cache.rs's tests change only
  where `with_capacity` is a `Result`.
- **(4) by mutation,** each run on the prototype: `kept.clear()` moved from `flush` to the key check passes today's
  test and fails the loop; `place` flushing only where `boundaries > 0` passes today's test and the loop and fails the
  span's.
- **(5)** `writes_memory` flipped for `STRH` fails its `effects` tests. **(6)** a fresh chip per run fails the count
  of flushes; the write-back skipped fails 18 of the 43 tests by the assertion, and none without it; EXTRA left out of
  flags.rs's windows fails `flags_that_die_after_an_access`.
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
- `map_table` and `Key::Slot`, `encode`, and `decode`: the zeroed `Vec` of `(Parts, usize)`, `parts`, and
  `from_parts`.
- `Side` in programs.rs: a clone of the start's chip per run.

## What it deletes and rewrites
Deleted: the test of (5), the assertion `flushes > 0` of (4), `Key::Parts`. Rewritten, with the code:
- the claims that a zeroed allocation writes no byte: cache.rs's module doc (:8) and `Key::Parts`' doc;
  unit/main.rs:804-807 ("reserved zeroed"); sim-test-support/README.md:10-12;
- one_code.rs's docs of the filler and its 1 MiB, for 256 KiB (:20, :53);
- `FAILED_APPROACHES.md`:209-214, amended: `calloc` keeps pages untouched only where glibc maps the allocation or
  takes heap never used; a process's third translator wrote its 32 MiB;
- specs/planned/fast-tests/README.md:70-71 at `983c36404`, whose decision on the cache [Decision 1](#decisions) replaces, and
  counting-allocator.md:9-10, which states it; fast-tests' lead asks that this commit corrects both;
- `Translator::new`'s `# Errors` ([Decision 4](#decisions)) and coding-guidelines.md, "Runtime hygiene"
  ([Decision 5](#decisions)).

## Decisions
The human's, 2026-12-03, the first five as the draft recommended:
1. **The slot tables are anonymous mappings** (option A). It replaces fast-tests' decision that the product's cache
   stays as it is because `calloc` keeps an unused table free, which isn't so from a process's third translator on.
2. **programs.rs is in (6),** beside carry.rs and flags.rs, fast-tests' lead told: their runs' clones are in it, and
   no edit of the two alone removes them.
3. **The span's test of (4):** the agreed fix gives back a full arena's flush, not the case that the test's name
   states.
4. **`Translator::new`'s `# Errors`:** the text of [Public API](#public-api), word for word; the author edits it with
   the code.
5. **coding-guidelines.md, "Runtime hygiene":** the allocator's sentence ends "a counting allocator that writes its
   zeroed allocations makes every table allocated zeroed cost its full size in the tests.", followed by "A large table
   reserved up front is an anonymous mapping, since `calloc` clears memory it reuses."; the author edits it with the
   code.
6. **The goal (the human, 2026-12-03, in place of 100 ms of CPU):** no test of `main`'s executes over 10 % more user
   instructions than at `main` because of this milestone; this milestone's own tests are checked against fast-tests'
   instruction limit once it's set, before the merge into `main`. The CPU figures stay as evidence, with their load.
   Replaced by 7.
7. **No 10 % goal (the human, 2026-12-03, on the built feature):** every test is judged by fast-tests' limit alone
   (300 ms of CPU in the gate's parallel run, the human's, 2026-12-03, in place of an instruction limit, which misses
   zeroed memory), before the merge into `main`; the `rules::reads` tests are left to fast-tests' feature 5 and checked
   after it; the three filler tests count as this milestone's own.

## Changes by the author
Accepted by the lead (2026-12-03), and confirmed by the diff read:
- `iter` walks the list of filled slots, not the table: reading 2 Mi slots took a test of `blocks()` to
  215 ms, `main`'s 36. The list has no slot twice, and `blocks()` sorts.
- A probe decodes a slot once, and `BlockKey` encodes through a `u128`: without it the cut tests rose 11 to 16 %.
- The span's length in the full-arena test is read from `blocks()`, since `code_range` includes the padding.

## Changes after the design read
The lead's, 2026-12-03, each rewriting the section it names:
- Fix 6 asserts `side.chip == start.soc` before each run and keeps one `Soc` per stop, with the mutations of the
  write-back and of EXTRA ([The test fixes](#the-test-fixes), [Tests](#tests-that-decide-done)).
- The three dev cut tests not on `main`'s list are named and measured ([The test fixes](#the-test-fixes)).
- `Key`'s shape without `Parts`; `map_table` with its error test; no overflow in `with_capacity(usize::MAX)`; a failed
  mapping is an error, never a panic ([The cache's memory](#the-caches-memory), [Public API](#public-api)).
- The heap tests' failing runs, the two reservations alive at once, and the arena they run in; what a clear touches,
  with its test, asked by fast-tests' lead ([Tests](#tests-that-decide-done)).
- The complete list of what goes and what is rewritten ([What it deletes and
  rewrites](#what-it-deletes-and-rewrites)).
- (4) asserts flushes, exactness, and the measured length only ([The full arena](#the-full-arena)).

## Commits not kept
The commits this note names that neither main nor memory-access holds (60d576d39, d17d639ff, 5e903148d, f956157b2 and
cfaf4ed0a) were prototypes, spikes, baselines, or states before a rebase; they weren't kept, and the numbers here stand.

# Feature 18: the fast path's site at main's wall time

Status: draft, for the human's decisions ([Decisions](#decisions)); no design read yet. Milestone:
[memory-access](README.md). It builds on feature 17 as built ([fast-path.md](fast-path.md), its
[Changes by the author](fast-path.md#changes-by-the-author)); the code it cites is memory-access's at 1efde2143.
Evidence, none of it merged, all in this repository:
- the wall-time profile of feature 17, `target/scratch/wallgap.md` of worktree `agent-ac7b344f2bd9054fd` (that worktree
  is gone; its numbers are quoted from the human's brief of 2026-12-07);
- the prototype, branch `feature-18-proto` (e8fc14964; the count of lowered limits at 2755f3192): each fix behind a
  build-time switch, `SIM_F18_L` (layout), `SIM_F18_R` (reads against a constant), `SIM_F18_B` (a base word per
  memory), and the experiments `SIM_F18_W` (writes against a constant too) and `SIM_F18_D` (the write limit's load
  kept, unused); its scripts and tables in `target/scratch/` of worktree `agent-ad4ac497d8a7e7e09`: `ab.py` (A/B wall
  time of the window, interleaved, pinned, gated on a load below 1.5), `perfwin.py` (`./x perf stat --control`, the
  counters enabled at `BKPT #1` and disabled at `BKPT #2`), `wall-three.md`, `wall-all.md`, `perf-three.md`,
  `bench-LRB.txt`, `arena-*.txt` (the statemate arenas of main and the prototype, disassembled).

Oracle tests: as [feature 13's](route.md), at feature 17's commit.

## Goal
Feature 17 counts main's instructions but runs slower than main in wall time, all of it in generated code: an inline
access went from main's `cmp ecx, imm; ja; mov rdx, [rsp + 8]; mov eax, [rdx + rcx]` to `cmp ecx, [rsp + 0x10070];
jae; mov rdx, [rsp + 0x10060]; mov eax, [rdx + rcx + 0x200000]`: one more load per access, sites about 11 bytes
longer (32-bit displacements; the op cache misses 27 times as often on statemate), and the context's words 64 KiB above
the stack pointer, past the indirect table. This feature gives the site main's shape again. Done when:
- the context's words of the site lie before the indirect table, at 8-bit displacements where they fit
  ([The context](#the-context));
- a read site compares against its memory's end as an immediate; a write site keeps its limit from the context
  ([The site](#the-site)), or, on [Decision 5](#decisions), from its block's translation;
- each memory has one base word, its host address, the region's offset folded in; the site reads `[rdx + rcx]` with no
  displacement, and `Layout::region` and the 2 GiB reach rule go;
- the [targets](#speed) hold: no benchmark of the 20 and `membench-system` and `membench-arrays` more than 2 % slower
  than main in wall time (A/B, interleaved, pinned, a load below 1.5); `./x bench` no worse than feature 17's tip; the
  22 within 2 % of main in instructions; the seven maps as accepted (fast-path.md Decision 18);
- the oracle tests pass with their data and assertions unedited; the other authors' test edits are the
  [listed ones](#tests-that-decide-done); `./x gate` passes.

Out: the routines and their table (rip-relative, unchanged); the slow call's shape; `B-site-callback-answer`.

## What changes
| Today (1efde2143) | Becomes | Crate |
|---|---|---|
| `Context`: the header, the table at 96, then `region`, `map: [MapWords; 8]`, `routines`, `exit` (native.rs:81-124) | the header's `budget`, then the site's words, then the rest of the header, then the table ([The context](#the-context)) | sim-engine |
| `MapWords { read, write }` (native.rs:130-133); `limit_at`, `REGION` (:279-295) | `MapWords { host, write }`; `host_at(k)`; no `REGION` | sim-engine |
| `Map::ranges` gives limits' offsets and `at` (map.rs:214-227); `refresh` writes `region` (:233-237); `visit` the limits (:256-283) | `ranges` gives `host` and the write limits' offsets; `visit` writes `host = region + at` with the write limits; no `region` word | sim-engine |
| `REACH`, the 2 GiB rule (map.rs:29-31, :167-170) | deleted: a memory's host address is a full word | sim-engine |
| `MapRange { base, len, access, at, read_limit, write_limit }` (block.rs:486-499); `Layout::region` (:477), `BlockOut::region` (:829) | `MapRange { base, len, access, host, write_limit }`; `MapRange::read_end(width)`, the read's constant; no `region` | sim |
| `access_memory` (memory.rs:151-188): `cmp ecx, [rsp + limit]; jae`, `mov rdx, [rsp + region]`, `[rdx + rcx + at]` | a read `cmp ecx, len - bytes; ja`; a write `cmp ecx, [rsp + d8]; jae`; `mov rdx, [rsp + d8 host]`; `[rdx + rcx]` | sim-isa-armv8m |

The site, a word load from the RAM and a store to it, as the prototype writes it (`arena-LRB.txt`), next to main's:

```text
 main                              feature 18
 lea ecx, [rax - 0x20000000]       lea ecx, [rax - 0x20000000]
 cmp ecx, 0xbfffc ; ja cold        cmp ecx, 0xbfffc ; ja cold                  a read: its end, an immediate
 mov rdx, [rsp + 8]                mov rdx, [rsp + 0x10]                       the memory's base word
 mov eax, [rdx + rcx]              mov eax, [rdx + rcx]

 lea ecx, [rax - 0x20000000]       lea ecx, [rax - 0x20000000]
 cmp ecx, 0xbfffc ; ja cold        cmp ecx, [rsp + 0x20] ; jae cold            a write: its limit, the context's
 mov rax, [rsp + 8]                mov rax, [rsp + 0x10]
 mov [rax + rcx], edx              mov [rax + rcx], edx
```

The read is main's to the byte; the write is 2 bytes shorter than main's and has one load more.

## The context
The context's first 128 bytes are the ones the code reaches at an 8-bit displacement from the stack pointer at depth 0;
a stage (`BlockOut::stage`, 64 bytes, a load of several words) leaves the first 64. The site's words take them, after
the budget, which the stubs reach at an 8-bit displacement (`BUDGET`):

```text
 offset 0    budget
        8    map[0..8].host        u64 each: the memories' host addresses, the first two within 64 bytes
       72    map[0..8].write       [u32; 3] each: the write limits per width; map[0]'s at 72..84
      168    routines              u64 x 6: the routines' addresses
      216    exit, then the header's other fields (pc, reason, patch, rsp, flags, state, space, clock, end, fault,
             word, code_write, code_run)
             the indirect table, 16-aligned, its 4096 entries
```

The header's fields the code writes (`pc`, `reason`, `patch`, `word`, `exit`) are written through dynasm's 32-bit
displacements today, so their move costs no byte. The prototype placed the site's words at offset 8 behind a switch
(`Words`, native.rs of `feature-18-proto`), with the region's word first; the feature drops that word. With
[Decision 5](#decisions) taken, the write limits leave the context and the hosts stand alone at 8 to 72.

## The site
- **A read**: `lea ecx, [rax - base]; cmp ecx, len - bytes; ja cold`, then `mov rdx, [rsp + d8]; mov eax, [rdx + rcx]`
  (each width and extension as today). The immediate is the memory's end less the access's bytes: `limits(source.len)`
  (map.rs:106) is the only read limit a refresh ever writes (`visit`, map.rs:271-274), so the read limit is a constant
  of the map since feature 17.
- **A write**: `cmp ecx, [rsp + d8 write_limit]; jae cold`, then `mov rax, [rsp + d8 host]; mov [rax + rcx], edx`. The
  displacement is 8 bits where it fits at the code's depth, else 32.
- **The cold path**: the other memories the same way; the routine's `call` and the helper unchanged.
- An access's displacements come from `BlockOut::context_at`; the emitter picks the 8-bit form where the value fits an
  `i8`, through `enc` for the loads (it does already) and a `BYTE` displacement for the `cmp`.

## Invariants
- **The read limit is the range's end, a constant** (new, named `read-limit-constant`). A read never stops below
  translated code: reading bytes of translated code changes nothing, and a read callback's change of code reaches the
  core through `Bus::read`'s `Change` and the patched exit, never through the limit. The limit is `len - bytes`, a
  function of the map, which is a function of `C::TARGETS` at the translator's creation. Exit: a read past the range's
  end served from the next target's bytes. Tests: the listing check of the immediate; a read at the range's last byte
  and one past it, each width (fast-path.md's tests, unchanged).
- **The base word** (new, `base-word`): `map[k].host` is the region's address plus the memory's offset, written at every
  full refresh, which a new region always gets (feature 17's "The region's address by structure"). Exit: an access
  into an old region. Tests: a run after `bus_mut` and after a clone (fast-path.md's), and the refresh's unit test
  asserting `host`.
- **The context's layout** (`the_offsets_are_the_fields`, `the_table_lies_at_...`): every offset the layout gives is its
  field's; `BUDGET` and `map[0]` and `map[1]`'s hosts fit an `i8` from depth 64; the table 16-aligned.
- `write-below-code`, `routine-carry`, `patched-exit`: unchanged.

## Tests that decide "done"
- **Oracle tests**: as feature 17's, unedited; the fast path off (an empty map) gives the same observations.
- **New**, the author's:
  - `a_read_compares_against_the_range_end`: for each width, the site's `cmp ecx, imm32` holds `len - bytes` of the
    memory, and no read of the context precedes the `ja`; a load at the memory's last byte served and one a byte past
    it (each width) through the cold path, against the helper;
  - the refresh writes `host = region + at` per memory and no word for a read limit (map.rs's test at :446-470);
  - a memory whose bytes lie past 2 GiB from the region's start is served inline (the deleted reach rule), on the test
    chip of the engine's tests;
  - the layout's offsets: `map[0].host` and `map[1].host` below 64, `map[0].write` below 128.
- **Other authors' tests this feature edits** (the author drafts them uncommitted, the lead commits them):
  - **the listing check**, sim-isa-armv8m src/translate/tests/site.rs: `test_of` (:49-62) learns the read's immediate
    and the write's 8-bit form, `load_of` (:64-71) and the store's needle (:106-109) the base word and `[rdx + rcx]`;
    the test layout (tests.rs:238-291) gives `host` in place of `region` and `read_limit`, and its offsets of 8 bits;
    the claims unchanged;
  - **the context's size**, `the_table_lies_at_offset_96_a_multiple_of_its_entries` (native.rs:1033): the offset and
    the size change, the claim (16-aligned, the displacements' lengths) unchanged;
  - feature 17's map test (map.rs:449-470) reads `context.map[k].host` in place of `context.region`.

## Speed
**Wall time, A/B against main** (`ab.py`: the window, `BKPT #1` to `#2`, of the reference-size ELFs, each runner pinned
to one CPU, the runners' order rotated per round, a round started only at a load below 1.5; the median, and in brackets
the median of the paired ratios). `f17` is feature 17's code generation (the prototype with no switch),
`L`, `R`, `B` each fix alone, `LRB` the three, `LRBW` the three with a write's limit an immediate too
([Decision 5](#decisions)):

| benchmark | main | f17 | L | R | B | LRB | LRBW | f17 % | L % | R % | B % | LRB % | LRBW % |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| embench-statemate | 0.2827 | 0.3533 | 0.3107 | 0.3263 | 0.3233 | 0.2968 | 0.2816 | +25.0 (+24.4) | +9.9 (+9.9) | +15.4 (+14.8) | +14.3 (+13.7) | +5.0 (+4.5) | -0.4 (-0.9) |
| embench-matmult-int | 0.5392 | 0.5934 | 0.5893 | 0.5871 | 0.5918 | 0.5846 | 0.5400 | +10.1 (+10.0) | +9.3 (+9.3) | +8.9 (+9.0) | +9.8 (+9.6) | +8.4 (+8.7) | +0.2 (+0.2) |
| embench-nettle-sha256 | 0.3784 | 0.4060 | 0.3862 | 0.3875 | 0.3891 | 0.3686 | 0.3723 | +7.3 (+6.9) | +2.1 (+1.7) | +2.4 (+2.5) | +2.8 (+2.0) | -2.6 (-2.9) | -1.6 (-2.0) |


**All 22**, main, feature 17, the three fixes, and the three with Decision 5:

| benchmark | main | f17 | LRB | LRBW | f17 % | LRB % | LRBW % |
|---|---:|---:|---:|---:|---:|---:|---:|
| coremark | 0.2429 | 0.2709 | 0.2489 | 0.2461 | +11.5 (+11.3) | +2.5 (+2.3) | +1.3 (+0.8) |
| embench-aha-mont64 | 0.3788 | 0.3815 | 0.3918 | 0.3935 | +0.7 (-0.8) | +3.4 (+3.3) | +3.9 (+3.2) |
| embench-crc32 | 0.4594 | 0.4843 | 0.4590 | 0.4614 | +5.4 (+5.5) | -0.1 (-0.1) | +0.4 (+0.1) |
| embench-cubic | 0.7593 | 0.7462 | 0.7180 | 0.7424 | -1.7 (-2.0) | -5.4 (-3.7) | -2.2 (-3.8) |
| embench-edn | 0.5240 | 0.5743 | 0.5334 | 0.5223 | +9.6 (+10.1) | +1.8 (+2.0) | -0.3 (-0.1) |
| embench-huffbench | 0.4232 | 0.4392 | 0.4323 | 0.4235 | +3.8 (+4.1) | +2.2 (+2.2) | +0.1 (-0.2) |
| embench-matmult-int | 0.5398 | 0.5952 | 0.5872 | 0.5421 | +10.3 (+10.1) | +8.8 (+8.8) | +0.4 (+0.4) |
| embench-minver | 0.5809 | 0.5545 | 0.5731 | 0.5295 | -4.5 (-2.2) | -1.3 (-2.0) | -8.9 (-2.7) |
| embench-nbody | 0.4363 | 0.4352 | 0.4218 | 0.4382 | -0.2 (-0.4) | -3.3 (-3.5) | +0.4 (+0.5) |
| embench-nettle-aes | 0.4383 | 0.4603 | 0.4391 | 0.4432 | +5.0 (+5.0) | +0.2 (+0.1) | +1.1 (+1.1) |
| embench-nettle-sha256 | 0.3803 | 0.4037 | 0.3670 | 0.3743 | +6.2 (+5.7) | -3.5 (-2.9) | -1.6 (-0.5) |
| embench-nsichneu | 0.7112 | 0.7395 | 0.7076 | 0.7134 | +4.0 (+2.8) | -0.5 (-0.5) | +0.3 (+1.5) |
| embench-picojpeg | 0.5092 | 0.5392 | 0.5183 | 0.5074 | +5.9 (+6.1) | +1.8 (+2.0) | -0.3 (-0.2) |
| embench-qrduino | 0.4323 | 0.4357 | 0.4296 | 0.4359 | +0.8 (+4.6) | -0.6 (-1.1) | +0.8 (-1.1) |
| embench-sglib-combined | 0.4761 | 0.4971 | 0.4948 | 0.4910 | +4.4 (+4.2) | +3.9 (+3.9) | +3.1 (+3.0) |
| embench-slre | 0.5012 | 0.5452 | 0.5017 | 0.5031 | +8.8 (+8.8) | +0.1 (-0.1) | +0.4 (+0.1) |
| embench-st | 0.5207 | 0.5158 | 0.5337 | 0.5296 | -1.0 (-1.3) | +2.5 (+2.8) | +1.7 (+1.7) |
| embench-statemate | 0.2865 | 0.3542 | 0.3018 | 0.2846 | +23.6 (+23.1) | +5.3 (+4.5) | -0.7 (-1.1) |
| embench-ud | 0.5200 | 0.5065 | 0.5528 | 0.5181 | -2.6 (-2.7) | +6.3 (+7.6) | -0.4 (-0.4) |
| embench-wikisort | 0.3660 | 0.3529 | 0.3550 | 0.3694 | -3.6 (-4.1) | -3.0 (-2.5) | +0.9 (+2.2) |
| membench-arrays | 2.1023 | 2.1446 | 2.1190 | 2.1176 | +2.0 (+1.5) | +0.8 (+0.8) | +0.7 (+0.1) |
| membench-system | 0.4217 | 0.4374 | 0.4274 | 0.4206 | +3.7 (+3.8) | +1.4 (+1.4) | -0.3 (-0.4) |


**Window-only counters** (`perfwin.py`, one run each, under load; the instructions equal to within 4 000 everywhere):

| runner | benchmark | cycles:u | instructions:u | op_cache_hit_miss.op_cache_miss:u | ic_tag_hit_miss.instruction_cache_miss:u |
|---|---|---:|---:|---:|---:|
| main | embench-statemate | 1252778993 | 5930925599 | 3669044 | 1960800 |
| f17 | embench-statemate | 1480339467 | 5930929270 | 100792657 | 7271301 |
| L | embench-statemate | 1356660286 | 5930929263 | 61599000 | 6574828 |
| R | embench-statemate | 1503955286 | 5930929127 | 90733957 | 4510150 |
| B | embench-statemate | 1395112351 | 5930929019 | 71246663 | 12495131 |
| LRB | embench-statemate | 1303754013 | 5930929000 | 12381548 | 3356788 |
| LRBW | embench-statemate | 1235066506 | 5930928979 | 14177851 | 3916101 |
| main | embench-matmult-int | 2517900335 | 11480147297 | 126370 | 77953 |
| f17 | embench-matmult-int | 2762410628 | 11480150785 | 174113 | 131481 |
| L | embench-matmult-int | 2745440907 | 11480150657 | 94051 | 67074 |
| R | embench-matmult-int | 2743991896 | 11480150658 | 157123 | 111110 |
| B | embench-matmult-int | 2753636150 | 11480150623 | 134963 | 93027 |
| LRB | embench-matmult-int | 2737287345 | 11480150438 | 105364 | 75399 |
| LRBW | embench-matmult-int | 2512626221 | 11480150396 | 83741 | 60957 |
| main | embench-nettle-sha256 | 1779404713 | 6831488018 | 252045826 | 109989844 |
| f17 | embench-nettle-sha256 | 1789689101 | 6831491604 | 254015669 | 110224485 |
| L | embench-nettle-sha256 | 1821589696 | 6831491594 | 222464174 | 128484955 |
| R | embench-nettle-sha256 | 1682096185 | 6831491412 | 227705815 | 92678879 |
| B | embench-nettle-sha256 | 1724122152 | 6831491078 | 227389921 | 110895873 |
| LRB | embench-nettle-sha256 | 1652937412 | 6831491290 | 214372317 | 115714883 |
| LRBW | embench-nettle-sha256 | 1605403639 | 6831491302 | 207294197 | 108882641 |


The three benchmarks ran 11 rounds, the 22 five rounds; the guest cycles were equal on every run of every runner.
- **Within 2 % of main, by the medians**: feature 17 11 of 22; the three fixes (`LRB`) 15 of 22 (CoreMark +2.5,
  `aha-mont64` +3.4, `matmult-int` +8.8, `sglib-combined` +3.9, `st` +2.5, `statemate` +5.3, `ud` +6.3); with Decision 5
  (`LRBW`) 20 of 22, `aha-mont64` +3.9 and `sglib-combined` +3.1 left over. Neither is an access cost the counters show:
  feature 17 had `aha-mont64` at +0.7, and the step 6 run, ten rounds or more, decides them; a miss goes to the lead.
- The three fixes together bring the op cache's misses on statemate from 27 times main's to 3 to 4 times, and its cycles
  from +18 % to +4 %; reads against a constant alone change little (statemate's misses -10 %), the layout alone the
  most (-39 %); each fix alone leaves statemate 8 to 20 % slower.
- **The write limit's load is what is left**: on matmult-int the three fixes leave +8.7 % of cycles, with the op cache
  at main's; a write site's limit as an immediate (`LRBW`) takes it to main's (-0.2 %), and the same code with the
  limit's load kept and its result unused (`SIM_F18_D`) is slower again (matmult-int +18 %, paired +9 %, five rounds
  under load): the load itself costs, not the compare. Main's `cmp byte [rsp + changed], 0` after each store didn't
  cost the same; the prototype doesn't say why (the memory dependence predictor is a guess, not measured).
- **Instructions** (`./x bench` with the three, `bench-LRB.txt`, against feature 17's `bench/numbers.toml`): `generated`
  equal on every benchmark; Rust +0.12 % over all, +0.2 to +1.3 % per benchmark, the window +0.00 to +0.15 % (CoreMark
  +0.13 %: its margin to 2 % of main from 0.22 to 0.09 points). The prototype carries both places of the words and a
  larger `MapRange`; the feature, with a smaller `MapRange` and one place, must show "no worse than feature 17's tip",
  and the author finds the Rust instructions per function where it doesn't.

## Steps
Commits in the author's worktree, which the lead squashes; each passes `./x check` and is measured with `./x bench`.
1. The tests: the listing check's new needles, the read limit's test, the refresh's, the layout's.
2. The context's layout: the site's words after the budget; the offsets; the size test.
3. The base word: `MapWords::host`, `host_at`, the refresh; `MapRange::host`; the site's `[rdx + rcx]`; `Layout::region`
   and `REACH` deleted.
4. Reads against the range's end; `read_limit` and `MapWords::read` deleted.
5. On Decision 5, the write limit from the translation ([Decision 5](#decisions)).
6. The A/B wall time of the 22 against main on a quiet machine, `./x bench --write`, and `./x bench-reference
   --simulator sim`.

## Risks
- **Wall time is the target, and it is noisy**: the 2 % target sits within the spread of a loaded host; the A/B runs
  only at a load below 1.5, interleaved and pinned, and a benchmark near 2 % is run again.
- **The write limit's load** keeps matmult-int and statemate above 2 % without Decision 5 ([Speed](#speed)).
- **Code alignment**: the cold paths and the patched-exit stubs keep the arena 14 % larger than main's on statemate
  (100 100 bytes against 87 428); the hot code is main's, but a block's start in its 64-byte line is not.
- **Rust per translation** (+0.8 % on CoreMark's Rust in the prototype): the margin to 2 % of main is thin.

## Mechanisms added, each with what it replaces
The base word per memory: the region's word and the 32-bit displacement of the memory's offset. The read's immediate:
the context's read limits. The layout: the words past the table. On Decision 5, the write limit of the translation and
the wipe on its lowering: the context's write limits of the memories.

## What it deletes
`Context::region`, `Layout::region`, `BlockOut::region`, `MapRange::at` and `read_limit`, `MapWords::read`,
`limit_at`'s read arm, `REACH` and its rule (fast-path.md, Changes by the author, 2); on Decision 5,
`MapRange::write_limit` and `MapWords::write`.

## Decisions
The human's, 2026-12-07, recorded as taken:
1. **The layout**: the site's context words before the indirect table, near the stack pointer, at 8-bit displacements
   where they fit. Why: the profile's op cache misses and 32-bit displacements.
2. **Reads against a constant limit**: a read site compares against its range's end as an immediate; only write sites
   keep the limit from the context, since it drops below translated code.
3. **One base word per memory**, the region's offset folded in, so the access has no displacement.
4. **The target**: no benchmark of the 20 and `membench-system` and `membench-arrays` more than 2 % slower
   than main in wall time, A/B, interleaved, pinned, on a quiet machine; `./x bench` no worse than feature 17's tip; the
   22 within 2 % of main in instructions; the seven maps as accepted.

New, for the human, with the author's recommendation:
5. **A write's limit as an immediate of its block's translation** (recommended). The three decided fixes leave
   7 of the 22 above 2 % in wall time (matmult-int +8.8 %, statemate +5.3 %), the write limit's load; with this,
   20 of 22. A write site compares against
   its memory's write limit as it stands when the block is translated; a translation that lowers a memory's write limit
   (it translates code below every byte translated from it so far) wipes the blocks translated before, as feature 14's
   flush does, and the limit per memory only falls (a low-water mark kept across wipes, so the blocks translated after
   the wipe keep it). It costs a wipe per new lowest translated byte of a writable memory: 4 on `membench-code`'s whole
   run, 3 on `code-ram-loaded` (the prototype's count, `SIM_F18_COUNT`), none on the 22 and the seven maps, which run no
   code from RAM. `write-below-code` then reads "every write site's limit lies at or below the lowest byte translated
   from its targets", its site the translation. Alternatives: (a) patching each write site's immediate at a lowering,
   between runs (a list of sites per memory; feature 17 rejected patching sites for the per-site cache); (b) the
   decided form, the limit in the context, which misses the target on matmult-int and statemate. Why: the only form
   measured near main's wall time.
6. **The low-water mark across a code change** (with 5): a wipe for a change of code keeps the mark, so writes at or
   above it take the helper until the translator's next creation (recommended), against resetting it at every wipe,
   which costs a wipe more per retranslated lowest block.

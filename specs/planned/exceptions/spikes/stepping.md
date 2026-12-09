# Spike: a stepping version of a block in place of patching

Status: done (2026-12-03), first on cfaf4ed0a, then again on 142c3b848, after memory-access feature 8; ported to
40a41fa19, exceptions feature 1 (2026-12-09). Study code on 40a41fa19, not merged: [stepping.diff](stepping/stepping.diff),
the runner [steps.rs](stepping/steps.rs), the scripts beside it, and the numbers in [results.txt](stepping/results.txt).
`SIM_STEP` chooses the mode: 0 patching, 1 variant A, 2 variant B.

## On exceptions feature 1's code
The port carries the idea of the study code on feature 8 over to 40a41fa19, after memory-access's features 9 to 18 and
exceptions feature 1:
- `Translate::translate_steps` writes the stepping version through the core's `Fetch`, as `translate` writes a block.
  `Emitter::step` stores every flag and ITSTATE, then `BlockOut::step` writes the boundary's check.
- The check is `cmp r15, imm` and `jl rel32`, 10 or 13 bytes. A patched exit of memory-access
  ([fast-path.md](../../memory-access/fast-path.md#the-patched-exit)) at the end of an instruction overwrites the
  first 5 bytes of the next boundary's check, so `native.rs` needs no change.
- The engine's table of the stepping boundaries is a `TranslationCache` keyed by `BlockKey`, with room for one
  boundary per 16 bytes of arena; a full table flushes the arena.
- With `SIM_STEP_TRANSLATE` set, `translate` writes stepping versions too: the seam that runs the ISA's tests over
  them.

The runner steps on the ELFs of `tools/bench/build.py --bench cpu-only`; their stop counts are the earlier runs'. Under
callgrind it needs `--smc-check=all`: the engine writes the arena through a second mapping, which valgrind doesn't see,
so without it valgrind runs stale code and the product makes about 130 patches per stop.

Host instructions per stop, without generated code and accesses, a stop every 1 000 cycles, about 20 000 stops. The
product is the unmodified build of 40a41fa19:

| | coremark | aha-mont64 | statemate | wikisort |
|---|---:|---:|---:|---:|
| the product | 2 328 | 2 461 | 2 664 | 2 558 |
| A | 814 | 749 | 743 | 803 |
| B | 536 | 477 | 474 | 529 |

- The product costs 737 to 849 more per stop than on feature 8's code, B 92 to 100 more; B costs 4.3 to 5.6 times
  less than the product.
- Of the product's, the resume's search (`resumed`) takes 879 to 1 021, `Boundaries::at` 251 to 344, the cache's
  probe 293 to 638, and `memcpy` 176 to 199.
- Of B's, `Engine::run` takes 163 to 165, the probe 105 to 108, `execute` 81 to 82, the key check `check` 47 to 49,
  the runner's loop 42, and `exited` 27 to 29.
- No access helper runs in these windows: the fast path serves every access.
- B's generated code runs 17 to 36 instructions fewer per stop than the product's, A's 18 to 35 more.
- The study build's mode 0 costs 25 to 31 more than the product.

Wall time per stop at a stop every 100 cycles, 50 000 stops, the median of 15 rounds, under a load average of about
22 on 16 cores, in nanoseconds (product, A, B; no stops per 100 cycles): coremark 380, 154, 129 (27); aha-mont64 389,
134, 111 (24); statemate 352, 133, 115 (21); wikisort 404, 159, 138 (34).

### Compile cost
- A stepping version, with its placement, costs 9 455 (nsichneu) to 29 960 (statemate) host instructions; coremark
  14 994, aha-mont64 23 538, wikisort 14 909, picojpeg 17 902.
- B saves 1 792 to 2 190 per stop against the product on the four benchmarks above, so a version pays off after
  about 7 (wikisort) to 14 (statemate) stops in its block.
- The whole, compiles included, is cheaper than patching after 1 000 to 2 000 stops on coremark and before 1 000 on
  aha-mont64, statemate, wikisort, and picojpeg. nsichneu, where 620 of 642 blocks get a version, still costs 1 395
  more per stop after 2 000.
- The arena's code grows by 1.74 (coremark), 1.59 (aha-mont64), 1.95 (statemate), 1.99 (wikisort), and 2.27 times
  (nsichneu).

### Correctness
- The cycles and the registers at every stop of the product, mode 0, A, and B are equal on the gate's 55 images, a stop
  every 7, 97, and 1 009 cycles from `BKPT #1` to `BKPT #2`: 330 comparisons of A and B with the product, 55.5 million
  stops each.
- The tests of `sim-engine`, `sim-isa-armv8m`, and `sim-model-cortex-m` without the benchmarks, 5 448 and one ignored,
  pass under mode 0. Under mode 2, 5 424 pass and 24 of `sim-engine` fail; no test times out, `compile_rules` among
  them, on a loaded machine.
- In 18 of the 24 the failed assertion is a count of blocks, entries, patches, or flushes. Of the other 6, two assert
  the kept spans, one the block map, one the written flag (B's stop writes no code), and one what `enter` returns (a
  step's exit leaves the end to the run's loop). One asserts that the longest block takes under half of the smallest
  arena: with its stepping version it takes 247 KiB of the 256 KiB. No exactness assertion failed; the allocation
  tests fail on their block counts first.
- With `SIM_STEP_TRANSLATE` set and mode 2, every block is a stepping version. The ISA vectors (`tests/isa`, 1 035),
  the cuts' properties (367), and the 309 tests of `no_jump_into_a_patch` pass. The failures are the same
  24 of `sim-engine` and 342 of `sim-isa-armv8m`'s unit tests, which assert the code and the boundary words of normal
  blocks.

## On feature 8's code
The figures that count: host instructions per stop, without generated code and accesses, a stop every 1 000 cycles, about
20 000 stops. The product is unchanged code, not the study build's mode 0.

| | coremark | aha-mont64 | statemate | wikisort |
|---|---:|---:|---:|---:|
| the product | 1 563 | 1 681 | 1 927 | 1 709 |
| A | 709 | 648 | 644 | 698 |
| B | 436 | 382 | 382 | 430 |

The cycles and the registers at every stop equal the product's in 92 comparisons (23 images, a stop every 97 and 1 009
cycles, A and B). Wall time, the break-even, and the compile cost below are from cfaf4ed0a, not measured again.

## The cost on cfaf4ed0a
A stop and its resume, stops every 1 000 cycles, host instructions per stop without generated code and accesses:

| | coremark | aha-mont64 | statemate | wikisort |
|---|---:|---:|---:|---:|
| the resume's search (`holding`, `resumed`) | 556 | 666 | 1 108 | 753 |
| a block's record (`Boundaries::at`) | 344 | 318 | 251 | 329 |
| `memcpy`, mostly `BlockOut` | 234 | 235 | 233 | 238 |
| the rest | 615 | 647 | 569 | 591 |
| total | 1 749 | 1 866 | 2 161 | 1 911 |

A stop also serializes; a `CPUID` takes about 54 ns on the measuring machine, and the counts don't show its time.

## The variants
A: the engine finds the stepping version at each failed check. B: as A, and the check's `js` is patched once.

| Instructions per stop | coremark | aha-mont64 | statemate | wikisort |
|---|---:|---:|---:|---:|
| A | 781 | 724 | 722 | 773 |
| B | 583 | 530 | 530 | 577 |

Time per stop, under load, patching against A against B in nanoseconds: coremark 442, 248, 206; aha-mont64 443, 177, 139;
statemate 448, 198, 200; wikisort 431, 201, 174. B's generated code runs 20 to 54 instructions fewer per stop than
patching's.

The table of the cost on cfaf4ed0a is the unchanged product. The study build's mode 0 reads 1 610, 1 690, 1 805, and 1 705: its
compiler inlines differently.

## Compile cost
A version costs 8 971 (nsichneu) to 27 226 (statemate) host instructions; at most 22 to 28 % of it is fetch, decode, and
plan, which a compile of both versions at once could share. After 2 000 stops 24 to 57 % of the blocks of six benchmarks
had one, so compiling both at once costs more on each. The whole is cheaper than patching after about 1 000 to 2 500
stops.

## The product's tests
- 138 comparisons of the cycles and the registers at every stop (23 images, a stop every 7, 97, and 1 009 cycles, A and
  B against patching) are equal.
- The tests of `sim-engine`, `sim-isa-armv8m`, and `sim-model-cortex-m` without the benchmarks, 4 163, under mode 0: 4 162
  pass and one times out on the loaded machine. Under mode 2 `compile_rules` times out.
- Under mode 2 they found two defects, fixed in the diff: a block with EPSR.T 0 had no check, and a boundary with
  saturated cycles was entered; each made a run endless. The benchmark numbers predate these fixes.
- On 142c3b848, with both fixes, 4 226 of 4 252 pass under mode 2, `compile_rules` times out, and 25 fail. The failed
  assertion is in each a count of blocks, entries, patches, or flushes, the block map, the written flag or the internal
  result of a step, or the code's layout; no exactness assertion failed. One asserts that the longest block fits the
  smallest arena. An assertion after the failed one in the same test did not run.

## Limits
Periodic stops, no handler; memory not compared; the allocation tests fail on their block counts, so they say nothing
about allocations.

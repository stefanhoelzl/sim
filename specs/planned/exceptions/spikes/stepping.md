# Spike: a stepping version of a block in place of patching

Status: done (2026-12-03), first on cfaf4ed0a, then again on 142c3b848, after memory-access feature 8. Study code on the
latter, not merged: [stepping.diff](stepping/stepping.diff), the runner
[steps.rs](stepping/steps.rs), the scripts beside it, and the numbers in [results.txt](stepping/results.txt). `SIM_STEP`
chooses the mode: 0 patching, 1 variant A, 2 variant B.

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

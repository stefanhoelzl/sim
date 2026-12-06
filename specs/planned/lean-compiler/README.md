# Milestone: a leaner compiler

Status: done, merged into main (the human, 2026-12-03); feature 2 at 6.84 % of the base for a bar of 7 %. The features
were first built and read on [memory-access](../memory-access/README.md)'s branch; the human had them moved onto `main`,
since they need nothing of it. The milestone read ran after the notes, before any code.
The human decides each design note's public API and architecture choices.

## Goal
The translator compiles a block with fewer host instructions, writing the same code. On the base, d17d639ff, compiling
costs 53 142 510 host instructions over the 20 benchmarks (CoreMark and Embench): 4 752 blocks, 26 208 guest
instructions, 11 183 per block and 2 028 per guest instruction.

Done when:
- the compile instructions of the 20 benchmarks are at least 12 % below the base's, measured on the commit the
  milestone stands on, with both sides built by the same compiler: feature 1 at least 5 % of the base, feature 2
  at least 7 % more; and none of the 20 is above its base (the human, 2026-12-03);
- every block's code in [the runs compared](#the-measurement) is byte for byte its base's, host addresses apart;
- `bench/numbers.toml` is current, with `generated`, `forwardings`, and `estimate` equal to the base's file and no
  window more than 0.1 % above it;
- `./x gate` passes on the tip.

Compile instructions decide; the share of compiling in a cold run's wall time is measured once on a quiet machine before
the merge, for information (the human, 2026-12-03).

Out of scope, since each changes what memory-access changes (the human, 2026-12-03); the shares are of compiling on that
branch, at 5de55440d:
- stubs for the exits, in `Layout`, `Context`, and the engine's stubs: -3.7 % of the compile instructions and -26 % of
  the code bytes in a prototype on 5de55440d;
- the fetch of a block, 7.8 %: `Soc::fetch` routes, peeks, and marks each halfword;
- the call site of an access, 9.1 %, which memory-access's fast path redesigns;
- a label and relocation store in place of dynasm's, whose `drain` takes 5.0 %: it replaces `BlockOut`'s assembler.

## Features
| # | Feature | Status |
|---|---|---|
| 1 | [The places of the flags as bytes](flag-places.md) | done |
| 2 | [Leaner block formation](block-formation.md), built beside feature 1, squashed and measured after it | done |

## The measurement
The compile instructions are callgrind's in `Translator::block` and what it calls: the cache's lookup, the translation,
`finish`, and the placement, but not a stop's blocks. The sum is of the `totals:` lines over the 20 benchmarks, with the
profile example built in the release profile (`./x cargo build --release -p sim-model-cortex-m --example profile
--features testing`, with line tables; since memory-access feature 14 `-p sim-model-bench --example profile`) on
the ELFs of `uv run --no-project tools/bench/build.py`. Both sides must compile
the same 4 752 blocks. Per benchmark, in a directory of its own:

```text
valgrind -q --tool=callgrind --smc-check=all --collect-atstart=no \
  --toggle-collect='*Translator<*>>::block' --callgrind-out-file=block.out profile <ELF> map
```

The code compares through the `block` lines of the maps, each block's pc and bytes, over the benchmarks of
`bench/numbers.toml`. Only the operand of a `mov` whose value is the same function of both builds is masked, at the same
offsets on both sides.

The prototypes, on memory-access's 5de55440d:

| On 5de55440d, cumulative | Compile instructions | Against the base |
|---|---:|---:|
| the base | 49 988 526 | |
| feature 1's prototype | 47 068 711 | -5.8 % |
| feature 2's prototype, its fast path in `plan` | 43 065 780 | -13.8 % |
| feature 2 without `emitter.rs`, its fast path in `instance_verdict` | 45 133 013 | -9.7 % |

All 4 752 blocks compared equal in the second and the third prototype, the second with a further change: the costs as
`u32` in a table and one pass for a block's max, which saved 0.1 % and is not built. The tests of `sim-isa-armv8m`
passed on both. The gate, clippy, and the other crates' tests did not run, and the prototypes are no commits.

## Where it meets memory-access
Whoever of the two lands second resolves it. On memory-access's branch, `Emitter::instruction` has the code test after
a store: it goes behind `advance` and reads `effects.writes_memory`; `quiet` and one test value gain that field, which
the compiler reports. `bench/numbers.toml` is written anew. Trial merges into that branch's studies (860e32ee7,
2055577b7) were clean and compiled.

## Measured
On `main` d17d639ff (336c57399, 08946d3c2): 53 142 510 compile instructions to 50 391 221 with feature 1 (-5.18 %) and
46 756 544 with both (-12.02 %); feature 2 saves 6.84 % of the base, **0.16 points below its 7 %**, a bar set on
memory-access's smaller base, where it saved 7.69 %. Each of the 20 benchmarks falls, 10.5 % (nsichneu) to 14.9 %
(nettle-sha256). All 4 752 blocks are equal, the addresses of the slow paths apart; `generated`, `forwardings`, and
`estimate` are equal, and Rust's instructions in the 20 windows fall 11.7 %. Each commit's `bench/numbers.toml` is current
from 08946d3c2 on. `./x gate` passes on 2527c29e5 (167 s).

On memory-access's branch (28b404d1d): 49 988 526 to 42 898 343 (-14.18 %), all 13 746 blocks of 55 benchmarks equal, the
two code-in-RAM firmwares not compared, since their runs write no map.

Diff read of feature 1: two text findings, fixed; of feature 2: the gate, no finding on the code; of the port to `main`:
none on the code, twelve on these docs, fixed. The mutation run had nothing to mutate: no mutant group holds the ISA
crate.

Wall time, for information, on a quiet machine (load 1.8 to 2.0; six rounds, the base beside a copy of itself and the tip,
the order turned each round; timers in the code): compiling takes 8.13 ms of a cold run's 32.06 ms over the 20 benchmarks
(25.4 %), against 8.54 ms of 32.27 ms and 8.83 ms of 32.63 ms of the two equal bases. That is 4.8 % and 8.0 % less, with an
A/A of 3.5 %; a cold run as a whole is within its A/A.

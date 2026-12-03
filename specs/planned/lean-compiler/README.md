# Milestone: a leaner compiler

Status: features 1 and 2 built; a green gate, the wall-time measurement, and the rebase onto memory-access's tip before
the merge are open. The human agreed the scope, the targets, and both notes (2026-12-03). The milestone read ran after the
notes, before any code; its findings are in. It is built on [memory-access](../memory-access/README.md)'s branch; it
rebases onto that branch's tip before its gate and merges into `main` after it. The human decides each design note's
public API and architecture choices.

## Goal
The translator compiles a block with fewer host instructions, writing the same code. On the base, 5de55440d, compiling
costs 49 988 526 host instructions over the 20 benchmarks (CoreMark and Embench): 4 752 blocks, 26 208 guest
instructions, 10 519 per block and 1 907 per guest instruction.

Done when:
- the compile instructions of the 20 benchmarks are at least 12 % below the base's, measured anew on the commit the
  milestone is rebased onto, with both sides built by the same compiler: feature 1 at least 5 % of the base, feature 2
  at least 7 % more; and none of the 20 is above its base (the human, 2026-12-03);
- every block's code in [the runs compared](#the-measurement) is byte for byte its base's, host addresses apart;
- `bench/numbers.toml` is current, with `generated`, `forwardings`, and `estimate` equal to the base's file and no
  window more than 0.1 % above it;
- `./x gate` passes on the tip.

Compile instructions decide; the share of compiling in a cold run's wall time is measured once on a quiet machine before
the merge, for information (the human, 2026-12-03).

Out of scope, since each changes what memory-access changes (the human, 2026-12-03):
- stubs for the exits, in `Layout`, `Context`, and the engine's stubs: -3.7 % of the compile instructions and -26 % of
  the code bytes in a prototype on 5de55440d;
- the fetch of a block, 7.8 %: `Soc::fetch` routes, peeks, and marks each halfword;
- the call site of an access, 9.1 %, which memory-access's fast path redesigns;
- a label and relocation store in place of dynasm's, whose `drain` takes 5.0 %: it replaces `BlockOut`'s assembler.

## Features
| # | Feature | Status |
|---|---|---|
| 1 | [The places of the flags as bytes](flag-places.md) | built, diff read done |
| 2 | [Leaner block formation](block-formation.md), built beside feature 1, squashed and measured after it | built, diff read done |

## The measurement
The compile instructions are callgrind's in `Translator::block` and what it calls: the cache's lookup, the translation,
`finish`, and the placement, but not a stop's blocks. The sum is of the `totals:` lines over the 20 benchmarks, with the
profile example built in the release profile (`./x cargo build --release -p sim-model-cortex-m --example profile
--features testing`, with line tables) on the ELFs of `uv run --no-project tools/bench/build.py`. Both sides must compile
the same 4 752 blocks. Per benchmark, in a directory of its own:

```text
valgrind -q --tool=callgrind --smc-check=all --collect-atstart=no \
  --toggle-collect='*Translator<*>>::block' --callgrind-out-file=block.out profile <ELF> map
```

The code compares through the `block` lines of the maps, each block's pc and bytes, over the 55 benchmarks of
`bench/numbers.toml` (the bench machine's through `bench-machine-profile`) and the test firmware of code in RAM, where a
runner writes its map. Only the operand of a `mov` whose value is that build's exit stub or an access helper is masked,
at the same offsets on both sides.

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
Feature 1 stays in `translate/flags.rs`. Feature 2 changes `Emitter::instruction`, which holds the code test after a
store, and `translate/tests.rs`; trial merges of both into memory-access and its studies (860e32ee7, 2055577b7) are
clean and compile. A conflict there is a few lines; `bench/numbers.toml` conflicts whenever both write it, and the one
that lands second writes it anew.

## Measured
On the squashed features (28b404d1d, base b135d0de1 with 5de55440d's crates): 49 988 526 compile instructions to
46 743 704 with feature 1 (-6.49 %) and 42 898 343 with both (-14.18 %; feature 2 -7.69 % of the base); each of the 20
benchmarks falls, 12.8 % (`embench-nsichneu`) to 16.9 % (`embench-nettle-sha256`). All 13 746 blocks of the 55 benchmarks
are equal, the helpers' addresses apart; the two code-in-RAM firmwares were not compared, since their runs flush the
cache and write no map. Diff read of feature 1: two text findings, fixed; of feature 2: the gate, no finding on the code.
The mutation run had nothing to mutate: no mutant group holds the ISA crate.

`./x gate` fails on c7076467c in `coverage .` alone: at a load of 8 to 21, two `sim-vectors` tests of 4 384 time out at
10 s. Run one by one under coverage at a load of about 20, three times each, both pass, in 6.3 to 8.2 s; with their data
added to the other 4 382 tests', every file of the tested crates is at 100 % regions by the gate's own verdict. A green
run of the whole gate is open.

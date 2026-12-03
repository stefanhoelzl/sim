# Milestone: a leaner compiler

Status: planning; the human agreed the scope (2026-12-03). It builds on [memory-access](../memory-access/README.md)'s
branch, whose commits it needs on `main` first. The human decides each design note's public API and architecture choices.

## Goal
The translator compiles a block with fewer host instructions, writing the same code. Compiling costs 49 988 526 host
instructions over the 20 benchmarks (CoreMark and Embench) on 5de55440d: 4 752 blocks, 26 208 guest instructions, 10 519
per block and 1 907 per guest instruction. On main d17d639ff, where every access has its inline path, compiling is
53.1 M and 26 % of a cold run's wall time (a busy machine, so a rough figure).

Done when:
- features 1 and 2 are built, each with the compile instructions of all 20 benchmarks below its base's, and the two
  together at or below 43.6 M, the prototype's 43.07 M plus 1 %;
- every block's code is byte for byte its base's, the addresses of the helpers and the exit stub apart;
- `bench/numbers.toml` is current, with no window of it higher, and `generated`, `forwardings`, and `estimate` equal;
- `./x gate` passes on the tip.

Out of scope, since each changes what memory-access changes (the human, 2026-12-03):
- stubs for the exits, in `Layout`, `Context`, and the engine's stubs: -3.7 % of the compile instructions and -26 % of
  the code bytes in a prototype on 5de55440d;
- the fetch of a block, 7.8 %: `Soc::fetch` routes, peeks, and marks each halfword;
- the call site of an access, 9.1 %, which memory-access's fast path redesigns;
- a label and relocation store in place of dynasm's, whose `drain` takes 5.0 %: it replaces `BlockOut`'s assembler.

## Features
| # | Feature | Status |
|---|---|---|
| 1 | [The places of the flags as bytes](flag-places.md) | note agreed, the design read open |
| 2 | [Leaner block formation](block-formation.md) | note agreed, the design read open |

## The measurement
The compile instructions are callgrind's in `Translator::block` and what it calls, summed over the 20 benchmarks, with
the profile example built in the release profile; nothing counts them in the gate. Per benchmark, in a directory of its
own:

```text
valgrind -q --tool=callgrind --smc-check=all --collect-atstart=no \
  --toggle-collect='*Translator<*>>::block' --callgrind-out-file=block.out profile <ELF> map
```

The sum is of the `totals:` lines. The code compares through the `block` lines of the maps: the pc and the bytes, with
the 8 bytes after `48 b8` and `48 b9` (the `mov` of a host address) masked.

| On 5de55440d, cumulative | Compile instructions | Against the base |
|---|---:|---:|
| the base | 49 988 526 | |
| feature 1's prototype | 47 068 711 | -5.8 % |
| feature 2's prototype | 43 065 780 | -13.8 % |

All 4 752 blocks compared equal with both prototypes, and a third change below, and the tests of `sim-isa-armv8m`
passed. The gate, clippy, and the other crates' tests did not run on them, and no wall time was measured.

A third change, the costs as `u32` in a table and one pass for a block's max, saved 0.1 % and is not built.

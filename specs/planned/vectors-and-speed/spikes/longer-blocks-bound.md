# Feature 10: the bound of blocks across direct branches

Status: the bound before any code of [feature 10](../longer-blocks.md). Evidence: the scripts and their output; no
product code changes. Every number is a count on 776766ed3 (feature 9), from the commands below.

The longer blocks make the bench window's generated code cheaper: B and BL by 1.36 % of the window over all 20,
conditionals too by 6.01 % with rule (a). Compiling gets dearer: the blocks overlap, so the translator compiles 32 %
and 155 % more guest instructions, and compiling costs 1 581 host instructions for each, 1 048 for a block. With
compiling, the window changes by -0.63 % and -4.73 %, the gate build's whole run by +1.99 % and +11.68 %.
[Rules against compiling the same code twice](#rules-against-compiling-the-same-code-twice) keep part of that: the
one that keeps most for its growth, d3, compiles 10 % and 49 % more, gains 1.07 % and 3.68 % of the window's generated code, and
makes the whole run +0.01 % and +2.15 %.

## Files and commands
| File | Holds |
|---|---|
| [`longer-blocks-bound.py`](longer-blocks-bound.py) | the script, on [overhead.py](../overhead/overhead.py)'s classes; `collect` and `report` |
| [`longer-blocks-bound.txt`](longer-blocks-bound.txt) | the output of `report`: every number below without another source, per benchmark |
| [`longer-blocks-bound.patch`](longer-blocks-bound.patch) | the throwaway seam: block cap and trace for the example `profile`, the blocks' instructions and flag places |

```text
./x cargo build --release -p sim-model-cortex-m --example profile --features testing
E=$(uv run --no-project tools/bench/build.py)    # the gate build, key e33c2fad7
D=specs/planned/vectors-and-speed
uv run --no-project $D/overhead/overhead.py collect target/native/release/examples/profile $E target/profile
git apply $D/spikes/longer-blocks-bound.patch
B="./x cargo build --release -p sim-model-cortex-m --example profile --features testing"
$B --target-dir target/seam ; SIM_ITEMS=1 $B --target-dir target/seam-items
git checkout -- crates
X=$D/spikes/longer-blocks-bound.py
uv run --no-project $X collect target/seam/release/examples/profile \
  target/seam-items/release/examples/profile $E target/seam-out
uv run --no-project $X report target/profile target/seam-out $E > $D/spikes/longer-blocks-bound.txt
```

**The collection** (`--smc-check=all`) agrees with speed-baseline.toml: 299 765 353 host instructions in the 20 windows
against 299 771 264 (-0.002 %); the largest difference is CoreMark's 0.015 %. The whole runs are 403 510 430. By
`overhead.py report target/profile`, the budget is 7.3 % of the window's generated code, the direct exits' jumps
2.9 %, and the flag stores before an exit 6.5 %.

## What the code does
The bench window (the whole run differs by at most a point over all 20):

| | CoreMark | aha-mont64 | nsichneu | st | all 20 |
|---|---|---|---|---|---|
| exits: B / BL | 4.6 / 2.5 % | 0.1 / 0.3 % | 0 / 0 % | 6.5 / 7.9 % | 7.3 / 5.9 % |
| conditional taken / not | 51.2 / 26.4 % | 72.2 / 27.0 % | 40.5 / 59.5 % | 31.9 / 37.9 % | 46.1 / 29.5 % |
| CBZ, CBNZ taken / not | 0.6 / 8.8 % | 0 / 0 % | 0 / 0 % | 0 / 0 % | 0.8 / 1.6 % |
| branch in an IT block / the cap / indirect | 0 / 1.0 / 5.0 % | 0 / 0 / 0.3 % | 0 / 0 / 0 % | 2.3 / 0 / 13.4 % | 0.4 / 1.0 / 7.4 % |
| blocks executed | 592 088 | 383 666 | 769 381 | 403 344 | 9 243 633 |
| the static guess is right (a perfect static one) | 84.8 % (92.9 %) | 72.6 % (77.9 %) | 60.6 % (100 %) | 65.2 % (87.9 %) | 72.2 % (88.9 %) |
| back edges whose cycle is one block | 40.9 % | 0 % | 0 % | 0 % | 41.8 % |
| several blocks, to 48 / 49 to 96 instructions | 43.8 / 0.0 % | 99.8 / 0 % | 0 / 0 % | 68.9 / 0 % | 39.2 / 1.6 % |
| longer / none (a call or a return in between) | 0 / 15.2 % | 0 / 0.2 % | 100 / 0 % | 0 / 31.1 % | 4.7 / 12.7 % |

- **The guess,** by direction over all 20: backward 81.8 % right, forward 62.0 %, CBZ and CBNZ 66.7 %.
- **The flags,** by what the successor does first. All 20: a B or BL edge makes 548 590 stores, 177 283 of which go. A
  conditional edge along the guess makes 11 578 422 stores: 4 118 684 before a successor that overwrites all four
  first, 6 253 322 before an access, where they move, 859 284 before a clobber, 299 804 before a test of a flag.
  4 356 074 go from the hot path (38 %); the side exits keep theirs. nsichneu's 3.08 M stores all meet an access first.
- **Flag computation** that liveness through B and BL removes: 74 067 host instructions (0.02 %).
- **Loop heads,** blocks of variant 3 with rule (a) at cap 48: of 4.96 M entries, 2.26 M are of blocks that close a
  loop at their start and 0.64 M of blocks that close one inside.

## The model
- **Blocks:** the script forms the blocks from today's heads that an indirect exit or the engine enters, and from each
  exit's target in turn: an IT block's branch, an indirect exit, the cap, or the loop rule ends one. The guest
  instructions, their cycles, effects, and flag places come from the seam, the branches from the ELF.
- **Cost of one entry:** feature 9's code. `sub` and `js` at the entry (2); at each exit 1 `jmp`, 1 `add` where it
  costs
  less than the block's max, and the flags not in their words, stored; a side exit the same from its snapshot. The
  tests
  of a flag in its word and flag computation that B and BL drop count too. Rule (b) adds the charge (2) and, where it
  costs less, the give-back, at a head inside, and stores the flags there. The other code stays as it is.
- **On today's blocks it gives** charges, give-backs, and jumps exactly as measured, and 38 527 072 flag stores against
  38 851 644 (-0.8 %; CoreMark and nsichneu exactly).
- **Entries:** independent edges (each branch's measured probability); and the exact order, from a trace of each whole
  run, one instruction at a time. The generated code differs by at most 0.02 points over all 20, so independence is
  harmless there. It is not for compiling: it invents paths, hence heads (nettle-sha256's compiling in the window).
- **Compiling:** least squares over the 20 at the caps 1, 3, 8, 16, and 48: 1 048 host instructions a block, 1 581 an
  instruction, 663 more for an access, 213 a direct exit (each point within 8.5 %; today's total 52.53 M against
  52.95 M measured). Dispatch: 708 a block, 263 a chained edge. Almost nothing is per block, so 39 % fewer blocks
  save little.
- **Best:** each conditional guessed as its majority goes, independent edges, side exits' give-backs and stores free,
  compiling as today. **Realistic:** the static guess, the trace's order, compiling and dispatch counted.

## The net
Percent of the host instructions. B and BL alone form no loop: the three rules are equal there. The independent-edge
realistic rows and the per-benchmark tables are in the output.

| variant, rule, cap | CoreMark: best / realistic | nsichneu | all 20: best / realistic | realistic, independent | generated code alone, in order |
|---|---|---|---|---|---|
| **window:** B, BL, 48 | -0.74 / +10.03 | 0.00 / +0.01 | -1.36 / **-0.63** | -0.63 | -1.36 |
| B, BL, 96 | -0.79 / +13.31 | 0.00 / +0.01 | -1.43 / -0.50 | -0.45 | -1.43 |
| conditionals (a), 48 | -8.63 / +10.62 | -15.73 / -9.30 | -8.01 / **-4.73** | +1.83 | -6.01 |
| conditionals (a), 96 | -8.68 / +13.85 | -16.50 / -8.73 | -8.13 / -4.58 | +1.44 | -6.07 |
| conditionals (b), 48 | -8.51 / +9.57 | -15.73 / -9.30 | -7.94 / -4.49 | +2.00 | -5.69 |
| conditionals (b), 96 | -8.56 / +12.79 | -16.50 / -8.73 | -8.04 / -4.31 | +1.64 | -5.72 |
| conditionals (c), 48 | -12.42 / +40.32 | -15.73 / -9.30 | -10.56 / -4.52 | +9.25 | -7.83 |
| conditionals (c), 96 | -12.85 / +61.63 | -16.50 / -8.73 | -11.04 / -3.37 | +16.87 | -8.22 |
| **whole run:** B, BL, 48 | -0.64 / +11.57 | 0.00 / -0.12 | -1.18 / **+1.99** | +2.02 | -1.18 |
| B, BL, 96 | -0.69 / +15.83 | 0.00 / -0.12 | -1.23 / +2.14 | +2.17 | -1.23 |
| conditionals (a), 48 | -7.41 / +19.95 | -11.01 / +69.97 | -6.69 / **+11.68** | +17.34 | -5.05 |
| conditionals (a), 96 | -7.45 / +24.37 | -11.51 / +168.21 | -6.77 / +16.15 | +21.26 | -5.10 |
| conditionals (b), 48 | -7.31 / +18.13 | -11.01 / +69.87 | -6.61 / +10.94 | +16.43 | -4.78 |
| conditionals (b), 96 | -7.35 / +22.34 | -11.51 / +168.10 | -6.68 / +15.12 | +20.02 | -4.80 |
| conditionals (c), 48 | -10.67 / +68.32 | -11.03 / +73.47 | -8.75 / +27.08 | +40.28 | -6.53 |
| conditionals (c), 96 | -11.05 / +117.90 | -11.53 / +176.93 | -9.15 / +50.72 | +70.15 | -6.84 |

aha-mont64 and st, conditionals (a), 48, realistic: window -11.46 and -5.25, whole run -7.22 and +6.27. In the window
19 of 20 benchmarks gain, CoreMark doesn't (its one pass compiles inside it); the whole run gets cheaper for six.

Where the window's instructions go, all 20, conditionals (a), 48, in order: block entries 9.24 M to 4.96 M, charges
-8.57 M, jumps -4.29 M, flag stores -4.25 M, give-backs -0.71 M, flag loads -0.13 M, dropped computation
-0.07 M: 18.02 M.
1.85 M side exits are in it, each with a give-back (1.85 M) and 5.76 M flag stores in all, which today's exits make
too. Give-backs fall all the same, since the not-taken edges that go on need none.

**The growth,** whole run, all 20, in order (`windows`: how many windows' gain pays the growth; a gate run has one):

| | blocks | instructions | compiling | code bytes | windows |
|---|---|---|---|---|---|
| today | 4 752 | 26 208 | 52.95 M | 2.98 MB | |
| B, BL, 48 | -12.9 % | +31.7 % | +25.3 % | +19.0 % | 3.1 |
| conditionals (a), 48 / 96 | -38.6 / -41.9 % | +154.5 / +191.2 % | +130.9 / +165.5 % | +111.0 / +149.2 % | 3.7 / 4.7 |
| conditionals (b), 48 / 96 | -42.4 / -45.9 % | +147.1 / +181.3 % | +123.6 / +155.9 % | +101.0 / +136.8 % | 3.7 / 4.7 |
| conditionals (c), 48 / 96 | -33.4 / -39.4 % | +297.6 / +502.2 % | +258.8 / +441.9 % | +231.7 / +409.4 % | 5.8 / 9.4 |

Only 4.1 % of the instructions with (a) at 48 are never executed: the growth is code compiled again behind another
head (side exits' targets, callees behind each call). nsichneu: +388 %, 11.4 windows; CoreMark: +138 %, 4.1. The bench
build runs far longer (176.8 G host instructions over the 20 in
[state-fields-bound-bench.json](state-fields-bound-bench.json), about 580 gate windows), where (a)'s growth
is below 0.1 % and the generated code's gain is what stays.

## What the bound says about the four questions
1. **The static guess.** It carries 4.65 of the 6.01 points of the generated code, and most of the growth (+131 %
   against +25 %). Always going on to the next instruction gives -4.55 % and each conditional's majority -7.28 %
   (independent edges, -6.03 % for the static guess). What decides: the whole run on the gate build gets dearer with
   conditionals (+11.68 %), and with B and BL alone (+1.99 %); both pay only where a run repeats its code.
2. **Rule (b).** No benchmark's generated code gains over (a); over all 20 it is 0.32 points dearer. Rule (a) gives an
   inside head a block of its own after the first iteration, which then costs the same `sub`, `js`, and `jmp` an
   iteration; (b) adds a charge at each loop's entry. A charge on the back edge instead would at most equal (a). What
   (b) saves is compiling: 3.9 M over the 20 whole runs (0.74 points of the whole run's net).
3. **96.** 0.06 points of generated code with (a), 0.39 with (c), against 18.4 M and 96.9 M more compiling; 1.6 % of
   the back edges have a cycle of 49 to 96 instructions. The cap ends 1.0 % of today's entries,
   11.1 % with (a) at 48, 7.0 % at 96.
4. **Granules,** blocks executed in the whole runs. Today a block has 1.83 granules of 16 bytes (90 % at most 3,
   most 12); with B and BL 2.63 (5, 12); conditionals (a) 5.45 (10, 14), at 96 6.10 (15, 23). In several blocks: 64.1,
   69.1, 68.6, and 68.4 % of the granules. Blocks on a granule: 1.97 on average and 6 at most today, 2.47 and 153 with
   B and BL, 3.47 and 167 with (a): a callee behind every call site.

## Rules against compiling the same code twice
The human's extension, at cap 48 with loop rule (a); rule (b) and 96 are gone.
[`longer-blocks-rules.py`](longer-blocks-rules.py) forms each block in the trace's compile order, with the model,
data, and fit above;
[`longer-blocks-rules.txt`](longer-blocks-rules.txt) is its output. Its (a) gives the numbers above exactly (34 525 and
66 693 instructions, -4 081 304 and -18 016 274 in the window).

```text
uv run --no-project $D/spikes/longer-blocks-rules.py target/profile target/seam-out $E > $D/spikes/longer-blocks-rules.txt
```

A block goes on across a direct branch, else it ends there and chains:
- **d1:** where no block starts at the target. **d2:** d1, and no compiled block holds the target.
- **d3** (added): d1, and at most one compiled block holds the target: a second copy is allowed, a third is not.
- **d4** (added, the human's example): d1, and not along a backward branch (a call is none).

Each edge tried costs a cache lookup (67 host instructions: 6 300 over 94, early-exits.md, Risks), each instruction
under d2 and d3 a mark (assumed 10); both are in the growth.

All 20. `gen`: the generated code in the window, the gain of a long run; `left`: of (a)'s 6.01 %; `1 window`: the
window's
net and the whole run's; `10`: the whole run with ten windows; `even`: windows until the growth is paid.

| rule, variant | instructions compiled | copies | compiling | gen | left | 1 window: window / whole | 10 | even | granules: mean, 90 %, most |
|---|---|---|---|---|---|---|---|---|---|
| today | 26 208 | 1.19 | 52.95 M | | | | | | 1.83, 3, 12 |
| (a), B and BL | +31.7 % | 1.56 | +25.3 % | -1.36 % | 23 % | -0.63 / +1.99 % | -0.94 % | 3.1 | 2.63, 5, 12 |
| (a), static guess | +154.5 % | 2.80 | +130.9 % | -6.01 % | 100 % | -4.73 / +11.68 % | -3.75 % | 3.7 | 5.45, 10, 14 |
| (a), fall-through | +165.5 % | 2.65 | +140.0 % | -4.55 % | 76 % | -2.71 / +14.03 % | -2.15 % | 5.3 | 6.13, 10, 14 |
| d1, B and BL | +30.4 % | 1.55 | +24.2 % | -1.31 % | 22 % | -0.61 / +1.91 % | -0.90 % | 3.1 | 2.60, 5, 12 |
| d1, static guess | +147.4 % | 2.72 | +124.7 % | -5.81 % | 97 % | -4.60 / +11.22 % | -3.64 % | 3.7 | 5.34, 10, 14 |
| d1, fall-through | +154.3 % | 2.54 | +130.2 % | -4.45 % | 74 % | -2.85 / +12.98 % | -2.21 % | 5.1 | 5.92, 10, 14 |
| d2, B and BL | +6.3 % | 1.26 | +4.4 % | -0.36 % | 6 % | +0.01 / +0.27 % | -0.28 % | 2.2 | 2.09, 4, 12 |
| d2, static guess | +28.0 % | 1.41 | +22.6 % | -1.18 % | 20 % | -0.59 / +1.96 % | -0.78 % | 3.4 | 2.44, 5, 12 |
| d2, fall-through | +44.3 % | 1.45 | +37.4 % | -1.36 % | 23 % | -0.86 / +3.77 % | -0.70 % | 4.8 | 2.71, 6, 13 |
| **d3, B and BL** | +9.9 % | 1.30 | +7.2 % | -1.07 % | 18 % | -0.53 / **+0.01 %** | -0.94 % | 1.2 | 2.21, 4, 12 |
| **d3, static guess** | +49.3 % | 1.64 | +40.3 % | -3.68 % | 61 % | -2.92 / **+2.15 %** | -2.95 % | 1.9 | 2.94, 7, 12 |
| d3, fall-through | +67.3 % | 1.67 | +56.5 % | -2.34 % | 39 % | -1.56 / +5.37 % | -1.35 % | 4.2 | 3.34, 8, 13 |
| d4, B and BL | +28.8 % | 1.53 | +23.2 % | -0.65 % | 11 % | -0.04 / +2.43 % | -0.25 % | 6.1 | 2.46, 5, 12 |
| d4, static guess | +89.3 % | 2.10 | +73.8 % | -3.78 % | 63 % | -3.06 / +6.28 % | -2.50 % | 3.4 | 3.73, 8, 12 |
| d4, fall-through | +126.3 % | 2.26 | +105.4 % | -3.81 % | 63 % | -2.72 / +10.30 % | -2.00 % | 4.8 | 5.03, 10, 13 |

Per benchmark, gen / whole run net / windows until even (fall-through, d4, and the other columns are in the output):

| rule, variant | CoreMark | nsichneu | aha-mont64 | st |
|---|---|---|---|---|
| (a), static guess | -7.48 / +19.95 / 4.1 | -9.72 / +69.97 / 11.4 | -11.87 / -7.22 / 0.3 | -5.35 / +6.27 / 2.6 |
| d1, B and BL | -0.62 / +11.18 / 22.3 | 0.00 / -0.12 / none | -0.04 / +0.84 / 26.1 | -1.13 / +3.00 / 4.5 |
| d1, static guess | -7.36 / +18.89 / 4.0 | -9.72 / +70.99 / 11.5 | -11.87 / -7.18 / 0.3 | -5.28 / +6.31 / 2.6 |
| d2, B and BL | -0.21 / +4.06 / 23.3 | 0.00 / +0.01 / 902 | -0.02 / +0.53 / 32.7 | -0.58 / +0.24 / 1.6 |
| d2, static guess | -1.73 / +5.34 / 4.6 | -0.65 / +9.19 / 21.3 | -0.02 / +2.38 / 144 | -0.72 / +1.81 / 4.3 |
| d3, B and BL | -0.42 / +6.66 / 19.5 | 0.00 / -0.01 / none | -0.03 / +0.91 / 37.2 | -0.67 / +0.74 / 2.5 |
| d3, static guess | -6.22 / +6.21 / 2.2 | -1.30 / +17.95 / 20.8 | -10.28 / -5.65 / 0.4 | -2.55 / +1.98 / 2.1 |

- **d1** hardly helps (97 % of the gain, 96 % of the growth): the second copy arises the other way around. A block
  runs over
  a join or a loop's head before any block starts there, and the head's own block then compiles the code again.
- **d2** stops that, but the head's own block ends at its first branch, since the first block holds what follows. It
  refuses 1.19 M forward conditional and 1.02 M backward conditional edges of the window because a block holds the
  target. aha-mont64 keeps nothing.
- **d3** lets the head's own block go on once more: 61 % of the gain for 31 % of the growth. The whole run still gets
  dearer by 2.15 %, seven benchmarks cheaper; with B and BL alone it is even (+0.01 %, twelve cheaper, CoreMark +6.66
  %).
- **Fall-through** costs more than it keeps: under (a) to d3 it compiles more than the static guess, and gains less
  (except d2, 1.36 against 1.18 %). It goes past a loop's exit into code that runs once.

**Where the order is bad.** The window's refusals are what the real order costs: under d3 with the static guess 1.86 M
executed edges. 0.70 M are forward and 0.36 M backward conditionals whose target two blocks hold, 0.18 M and 0.16 M
those whose target starts a block (a loop's head the entry path reached first, or a join), 0.22 M calls whose callee
another caller compiled first, and 0.24 M B.
Two other orders, the generated code in the window, all 20:

| static guess | in order | nothing compiled at the window's start (a flush there) | a block at every one of today's heads first, last address first |
|---|---|---|---|
| d1 | -5.81 % | -5.81 % | -4.24 % |
| d2 | -1.18 % | -1.19 % | -2.23 % |
| d3 | -3.68 % | -3.69 % | -3.11 % |
| d4 | -3.78 % | -3.78 % | -0.38 % |

The warm-up compiles the hot code in the window's order, so a flush there changes at most 0.7 points of a benchmark
(nettle-aes, fall-through). In the last column most forward targets start a block already: d1 keeps 71 % of (a), st
1.49 of 5.28 points, d4 almost nothing; d1 with fall-through keeps 1.30 of 4.45 points. B and BL keep 0.85, 0.59,
0.79, and
0.16 %. The gain of a program depends on what ran before, and no rule recompiles a block once its hot path
is known. That order isn't the worst for every rule: d2 gains more there than in order.

**Stops, resumes, flushes.** The same program with the same stop times compiles the same way; the blocks depend on
the order of first entries alone. A deadline inside a block patches and resumes there, and compiles nothing only if the
resume finds the block: the lookup today tries the 188 bytes before the pc, which a block past a branch doesn't cover.
Then the resume compiles a block at the pc, a start no branch leads to, and under d1 to d4 later blocks end at it or
count
its copies: other stop times give other blocks, other cost, the same guest behavior. A lookup over the blocks' ranges
avoids that. The block compiled once for a stop isn't kept and must not count. A flush forgets starts and marks with
the blocks; the code compiled after it starts from the pc of the flush, in the order reached then.

**Uncertain here:** the lookup's and the mark's cost; the marks are 0.39 M (10 for each of 39 118 instructions) of
d3's 21.0 M
growth with the static guess. d3's count of copies per instruction needs a table beside the cache.

## What it can't see
- **Cycles.** An `add` to memory weighs as much as a `setcc`; give-backs chain through the budget word, a removed jump
  may have cost no cycle, and larger code misses the host's caches more.
- **The emitted code:** the compile fit extrapolates to blocks of 96 instructions and to snapshots of side exits,
  boundary records included only as far as today's cap shows them. Rules against overlap
  are modeled only in the section above.
- **Stops:** blocks compiled per stop and the longer blocks a resume has to look back for.
- Flag places inside an IT block are approximate (part of the 0.8 % of flag stores above). A head's ITSTATE is one per
  pc; three heads of qrduino are inside an IT block.
- Best has no compile growth at all, which no scheme that duplicates code reaches.

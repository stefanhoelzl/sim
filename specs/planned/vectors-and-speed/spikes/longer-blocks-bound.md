# Feature 10: the bound of blocks across direct branches

Status: the bound before any code of [feature 10](../longer-blocks.md). Evidence: the scripts and their output; no
product code changes. Every number is a count on 776766ed3 (feature 9), from the commands below.

The longer blocks make the bench window's generated code cheaper: B and BL by 1.36 % of the window over all 20,
conditionals too by 6.01 % with rule (a). Compiling pays for it: the blocks overlap, so the translator compiles 32 %
and 155 % more guest instructions, and compiling costs 1 581 host instructions for each, 1 048 for a block. With
compiling, the window changes by -0.63 % and -4.73 %, the gate build's whole run by +1.99 % and +11.68 %.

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
  first, 6 253 322 before an access, where they move, 859 284 before a clobber, 299 804 before a test of a flag. 4 356 074
  go from the hot path (38 %); the side exits keep theirs. nsichneu's 3.08 M stores all meet an access first.
- **Flag computation** that liveness through B and BL removes: 74 067 host instructions (0.02 %).
- **Loop heads,** blocks of variant 3 with rule (a) at cap 48: of 4.96 M entries, 2.26 M are of blocks that close a
  loop at their start and 0.64 M of blocks that close one inside.

## The model
- **Blocks:** the script forms the blocks from today's heads that an indirect exit or the engine enters, and from each
  exit's target in turn: an IT block's branch, an indirect exit, the cap, or the loop rule ends one. The guest
  instructions, their cycles, effects, and flag places come from the seam, the branches from the ELF.
- **Cost of one entry:** feature 9's code. `sub` and `js` at the entry (2); at each exit 1 `jmp`, 1 `add` where it costs
  less than the block's max, and the flags not in their words, stored; a side exit the same from its snapshot. The tests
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
-8.57 M, jumps -4.29 M, flag stores -4.25 M, give-backs -0.71 M, flag loads -0.13 M, dropped computation -0.07 M: 18.02 M.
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
   the back edges have a cycle of 49 to 96 instructions. The cap ends 1.0 % of today's entries, 11.1 % with (a) at 48, 7.0 % at 96.
4. **Granules,** blocks executed in the whole runs. Today a block has 1.83 granules of 16 bytes (90 % at most 3,
   most 12); with B and BL 2.63 (5, 12); conditionals (a) 5.45 (10, 14), at 96 6.10 (15, 23). In several blocks: 64.1,
   69.1, 68.6, and 68.4 % of the granules. Blocks on a granule: 1.97 on average and 6 at most today, 2.47 and 153 with
   B and BL, 3.47 and 167 with (a): a callee behind every call site.

## What it can't see
- **Cycles.** An `add` to memory weighs as much as a `setcc`; give-backs chain through the budget word, a removed jump
  may have cost no cycle, and larger code misses the host's caches more.
- **The emitted code:** the compile fit extrapolates to blocks of 96 instructions and to snapshots of side exits,
  boundary records included only as far as today's cap shows them. No new rule against overlap is modeled.
- **Stops:** blocks compiled per stop and the longer blocks a resume has to look back for.
- Flag places inside an IT block are approximate (part of the 0.8 % of flag stores above). A head's ITSTATE is one per
  pc; three heads of qrduino are inside an IT block.
- Best has no compile growth at all, which no scheme that duplicates code reaches.

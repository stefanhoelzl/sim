# Inlining the bench peripherals' model into the access helpers, measured

Measurement only, on branch `inline-model` = 3386e0c41 (memory-access tip), the variant in the working tree
uncommitted; nothing merged. `./x bench 3386e0c41` per variant, each alone against 3386e0c41. Its baseline run equals
3386e0c41's `bench/numbers.toml` exactly (all 55). Raw files are in `target/scratch/im/` (see "Files").

## Instructions per access

The change is the window's change over the benchmark's peripheral (P) accesses. CoreMark's is over all its accesses
(CoreMark runs on the CPU-only machine, which the change doesn't touch). "Per access" is the profile's figure
(`registers-profile.md`) plus the change. `generated` is equal on all 55 in every variant. No window outside the 8
register benchmarks changed in any variant.

| Benchmark | P accesses | Base per access | V1a: model `#[inline(always)]` only | V1: + target fn `#[inline(always)]` | V2: both `#[inline]` | V3: V1 + cold `BenchCounter::write` | V3 per access |
|---|---:|---:|---:|---:|---:|---:|---:|
| `mix` (`membench-registers`) | 999 968 | 86.1 | 0 | −6.24 | 0 | −6.26 | 79.8 |
| `poll-short` | 982 600 | 86.1 | 0 | −6.20 | 0 | −6.20 | 79.9 |
| `poll-long` | 1 008 794 | 85.0 | 0 | −6.00 | 0 | −6.00 | 79.0 |
| `timebase` | 987 000 | 78.8 | 0 | −4.73 | 0 | −4.71 | 74.1 |
| `status` | 960 000 | 87.9 | 0 | −6.98 | 0 | −6.98 | 80.9 |
| `items` | 1 026 000 | 82.0 | 0 | −7.78 | 0 | −7.78 | 74.2 |
| `writes` | 1 001 000 | 96.9 | 0 | −5.02 | 0 | −6.02 | 90.9 |
| `config` | 1 048 800 | 88.2 | 0 | −5.17 | 0 | −5.10 | 83.1 |
| `coremark` | 807 554 (all) | 60.4 | 0 | 0 | 0 | 0 | 60.4 |
| **Sum over 55, window** | | 5 008 966 072 | +0 | −48 185 213 (−0.962 %) | +0 | −49 113 797 (−0.981 %) | |

Window change per benchmark, in host instructions (V1 / V3): mix −6 241 927 / −6 258 511; poll-short −6 096 200 /
−6 096 200; poll-long −6 056 186 / −6 056 186; timebase −4 665 000 / −4 647 000; status −6 700 000 / −6 700 000; items
−7 982 000 / −7 982 000; writes −5 023 200 / −6 021 600; config −5 420 700 / −5 352 300. In percent of the window:
−4.4, −5.7, −5.8, −2.9, −3.6, −1.9, −4.0 / −4.7, −2.2. Full tables: `im/variant-tables.md`.

## Sizes, bytes (bench machine runner `bench-machine-profile`, release)

| Function | Base | V1a | V1 | V2 | V3 |
|---|---:|---:|---:|---:|---:|
| `read::<0>` (byte) | 221 | 221 | 221 | 221 | 221 |
| `read::<2>`, `<3>` (halfword) | 339, 342 | same | same | same | same |
| `read::<6>`, `<7>` (word) | 360, 363 | 360, 363 | **1 073, 1 076** | 360, 363 | **1 073, 1 076** |
| `write::<1>` (byte) | 631 | 631 | 614 | 631 | 614 |
| `write::<4>`, `<5>` (halfword) | 754, 757 | same | 729, 732 | same | 729, 732 |
| `write::<8>`, `<9>` (word) | 763, 766 | 763, 766 | **1 376, 1 379** | 763, 766 | **1 180, 1 183** |
| model `read` / `write` (own functions) | 581 / 556 | in target fn: 598 + 602 / 578 + 582 (two copies each) | gone | as V1a | gone; `BenchCounter::write` 130 |
| `.text` | 594 541 | 595 645 (+1 104) | 598 573 (+4 032) | 595 645 (+1 104) | 597 981 (+3 440) |

The CPU-only runner (`profile`, CoreMark's) is byte-identical in `.text` (591 517) in every variant.

## Findings

- **V1 as briefed (V1a) changes nothing.** `#[inline(always)]` on `BenchPeripherals`' `read`/`write` inlines the
  model into the machine's target closure (`machine.rs`'s `read: |m, access| m.peripherals.read(access)`). The
  helper then calls that closure, a function of the same size. Before, it was a thin forwarder, so the helper called
  the model directly. The count is identical to the instruction. The boundary LLVM declines is the `Target`'s
  `fn` pointer, a constant it devirtualizes but doesn't inline at that size. **V1 below** names the two target
  functions (`peripherals_read`/`peripherals_write` in `machine.rs`) and marks them `#[inline(always)]` too. That is
  what inlines the model into the helpers.
- **V2 (`#[inline]` on both): LLVM does not take the hint.** Same code and counts as V1a, and as the base apart from
  where the model sits.
- **V1 removes 5 to 7.8 per P access (mix 6.2), not the estimated 10 to 11.** The call, `ret`, the layout `jmp`, the
  state pointer and width moves, and the model's width test go. Three things stay:
  - the helper's frame (12 saves on a read, 14 on a write);
  - the `Result` preset and re-test (`mov eax,1` … `xor eax,eax` … `cmp eax,1; je`). The peripheral arm and the
    RAM/flash arms merge into one result tail.
  - a jump to that tail (`xor ecx,ecx; jmp`).
- **V3's rare part: `BenchCounter::write`** (CTRL and RELOAD with the `/` and `%` by `RELOAD + 1`). At most 3 000 counter
  writes in a benchmark (timebase 3 000 of 987 000 P accesses, mix 168), against 160 000 to 998 400 writes to the
  other blocks. Nothing else qualifies:
  - flag `START` is once per poll (1 in about 33 accesses in poll-short);
  - the counter's `VALUE`/`STATUS` division is 15 % of timebase's reads;
  - the FIFO and port arms are a few instructions each.
  Marking it `#[cold] #[inline(never)]` shrinks each word write helper by 196 bytes. It takes one more instruction off
  `writes`' write (−6.02 against −5.02 per access), costs 6 more per counter write (timebase +18 000 = 3 000 × 6), and
  config +0.07 per access. The sum is 0.93 M instructions better than V1.

## The split of a peripheral access, V3 against the base

| Benchmark | Per access base / V3 | Site | Helper base / V3 | Model plumbing base / V3 | Model own work base / V3 (V3: decode, tick, reg. match, reg. logic) |
|---|---:|---:|---:|---:|---:|
| `mix` | 86.1 / 79.8 | 20.6 | 35.0 / 31.3 | 6.5 / 1.1 | 24.0 / 26.9 (9.1, 3.7, 5.0, 9.2) |
| `poll-short` | 86.1 / 79.9 | 20.4 | 34.3 / 30.9 | 6.8 / 1.0 | 24.6 / 27.6 (9.1, 3.9, 5.0, 9.5) |
| `poll-long` | 85.0 / 79.0 | 20.0 | 33.0 / 30.0 | 7.0 / 1.0 | 25.0 / 28.0 (9.0, 4.0, 5.0, 10.0) |
| `timebase` | 78.8 / 74.1 | 20.0 | 33.1 / 29.5 | 5.2 / 1.0 | 20.5 / 23.6 (9.0, 4.0, 5.0, 5.6) |
| `status` | 87.9 / 80.9 | 20.6 | 35.6 / 31.0 | 6.3 / 1.0 | 25.4 / 28.3 (9.2, 4.0, 5.0, 10.1) |
| `items` | 82.0 / 74.2 | 21.0 | 36.9 / 31.0 | 5.7 / 1.0 | 18.4 / 21.3 (9.5, 1.0, 5.0, 5.8) |
| `writes` | 96.9 / 90.9 | 24.0 | 47.9 / 42.9 | 5.0 / 2.0 | 20.0 / 22.0 (8.0, 1.0, 5.0, 8.0) |
| `config` | 88.2 / 83.1 | 22.6 | 42.3 / 38.3 | 5.4 / 2.2 | 17.9 / 20.0 (7.8, 1.0, 4.3, 7.0) |

How the columns were measured:
- **Site:** the generated code is unchanged (`generated` equal), so this is the profile's (saves, call, moves, code
  test).
- **Model:** the instructions whose inline chain reaches the model's files (`peripherals.rs`, `peripherals/*.rs`,
  `machine.rs`'s target functions), counted from a line-table build of V3. Its helpers are the plain build's
  instruction for instruction, apart from the jump tables' symbol names.
- **Helper:** the rest: the profile's figure plus the measured change, less site and model.

What moved:
- **Plumbing falls from 5 to 7 to 1 to 2.** What is left is the `Err` preset folded into decode (`mov eax,1` /
  `mov al,2`) and the block's state offset on a write.
- **The model's own work rises by about 3 (decode +1, logic +2).** That is the inlined code's shape, not more work:
  - the offset's `& 0xFFF` became `mov edx; and edx,0xffc` (2 for 1);
  - the read's value now goes to the merge point by `xor ecx,ecx; jmp`, which the chain puts in the model's lines.
- **The helper falls by about 4 to 6.** The call, its argument moves, `ret` and `jmp` are gone, but the frame stays.

Hot paths in V3 (listings in `im/runs/membench-registers-poll-short/annotate-read6.txt`, `…-writes/annotate-write8.txt`):
- `poll-short`'s `STATUS` read while pending is **79 instructions** (base 85):
  - site 20;
  - helper frame 6 + 7, entry 3, alignment 2, route 5, window 3, `Err` preset 1;
  - decode 8 + offset 2, tick 3 + `Ok` 1, register match 6, `settle` 7, value and jump 2;
  - result re-test 3.
- `writes`' `SETCLR` write is **91** (base 97):
  - site 24;
  - frame 7 + 8, entry 4, alignment 2, route 5, window 3, instant 5, `Access` spill 3, marks 2;
  - decode 9, state offset 1, tick 1, port pointer 1, register match 5, logic 6, `Ok` and jump 2;
  - result 3.

## Which forms grew, and the narrow forms

- **Only the word forms grew:**
  - V1: `read::<6>`/`<7>` +713 bytes each (360 to 1 073), `write::<8>`/`<9>` +613 (763 to 1 376).
  - V3: the word writes grow +417 (to 1 180).
- **The byte and halfword forms fold to the fault.** Base already: `read::<0>`, `<2>`, `<3>` never call the model.
  The narrow writes `write::<1>`, `<4>`, `<5>` call it in the base and lose that call in V1 and V3 (bytes 631 to 614,
  754 to 729, 757 to 732). Their only callees are `write_rare`, `write_marked`, `bus_fault`, `unaligned` and `split`,
  so the model's width test folded to `Err` at compile time.
- **`.text`:** +4 032 bytes (V1) and +3 440 (V3) on a 594 541-byte binary.

## Pick

**V3, or V1 if a `#[cold]` in a model is unwanted.**
- Both take 6.2 off a mix peripheral access (86.1 to 79.8, −7 %) and −0.96 % to −0.98 % off the sum over 55.
  Nothing outside the register benchmarks changes.
- V3 is 592 bytes smaller than V1 (the two word write helpers −196 each, plus a 130-byte cold function and the rest of
  `.text`). It is 1.0 per access better on the write-heavy `writes`. The price is 6 instructions per counter
  `CTRL`/`RELOAD` write, which no benchmark does often.
- What makes it pay at all is the target function's `#[inline(always)]`, not the model's. LLVM ignores `#[inline]`
  here (V2), and an attribute on the model alone only moves the model into the closure (V1a).
- The gain is about 6, not the 10 to 11 estimated. The helper's frame (12 to 14) and the `Result` merge tail (3 to 4)
  survive inlining. Taking those needs the frameless helper (the profile's candidate 2), which the inlined model now
  makes possible: nothing on the peripheral hot path calls out any more.

## Method
```sh
git checkout -b inline-model 3386e0c41
./x bench 3386e0c41                       # base, then each variant edited alone into the tree (im/variant.sh NAME)
im/sizes.sh BINARY                        # nm -S sizes of the helpers and the model, size -A .text
uv run --no-project python -I im/tables.py im v1a v1 v2 v3
CARGO_TARGET_DIR=target/scratch/t-lines CARGO_PROFILE_RELEASE_DEBUG=line-tables-only \
  ./x cargo build --release -p sim-model-bench --example bench-machine-profile   # V3, helpers equal to the plain build
im/runall.sh                              # the profile's run.sh on the 8 register ELFs (bench dir 1919aa34…)
uv run --no-project python -I im/rp/regsplit-v3.py im/runs/B im/bin/v3-lines   # the profile's regsplit.py, adapted
uv run --no-project python -I im/parts.py im
```

`regsplit-v3.py` is the profile's script, changed in three ways:
- the model's line numbers moved (`peripherals.rs`'s blocks 142 to 146 and 156 to 160, `counter.rs`'s match 124);
- an instruction is model if its chain reaches the model's files, since the model no longer has a function of its
  own;
- a helper's P count is the block decode's executions, since the tick and the arm lines now merge with the RAM/flash
  arms.

Its P counts equal the profile's on all 8. Its site classes are off on `write::<8>` in 4 of 8, because an inlined P
write can fall under its 60-per-call threshold. That is why the split above takes the sites from the profile and the
totals from `./x bench`, and only the model parts from the split.

## Files (`target/scratch/im/`)
- `bench-{base,v1a,v1,v2,v3}.txt`: `./x bench` output.
- `sizes-*.txt`, `patch-*.diff`: each variant's diff against 3386e0c41.
- `variant-tables.md`, `parts.md`, `regsplit-all.txt`.
- `runs/<benchmark>/`: callgrind, `regsplit.json`, the annotated listings.
- `bin/`: the runners per variant.
- Scripts: `variant.sh`, `sizes.sh`, `helpers.sh`, `tables.py`, `parts.py`, `runall.sh`, `rp/`.

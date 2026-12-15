# Spike: the general path by a tail call

Status: the spike the human asked for (2026-12-14) on [feature 7's first measurement](../bench-models-report.md),
measured the same day on the branch `connections-feature-7` from feature 7's first measurement, with the scratch
machine of [bench-models-shape.patch](bench-models-shape.patch) applied. The spike's code is its own commit on that
branch; the machine stays a scratch. Milestone: [connections](../README.md).

## Question
Can the engine's access helpers reach the general path of a watched or wired leaf by a tail call, so that no helper
keeps a frame on a plain access, and does that bring the 59 benchmarks on feature 7's machine back near c1b1c9a04's?

## Short answer
- **Yes.** The helpers are frameless again, the SRAM store of `write::<Armv8m, BenchMachine, 9>` costs
  26 host instructions, as at c1b1c9a04 (59 on the machine without the spike), and on the note's machine all 59
  rise +1.50 % against c1b1c9a04's file (+14.68 % without the spike) and +2.75 % against `main`'s.
- **`membench-code` is back:** +0.26 % to +2.39 % against c1b1c9a04 (+17.89 % to +39.53 % before); only
  `membench-code-packets` is over 2 %, by 0.39 points.
- **`membench-registers` is near, not back:** `membench-registers-writes` +0.02 %, its other seven +1.95 % to
  +5.56 % (+17.92 % to +36.74 % before). Of that, the six targets alone, the route's depth, are +0.88 % to +3.51 % with
  the spike, and the load's stored sum below about 1 to 2 points more on the polling windows (`poll-short` +3.32 % to
  +5.39 %). The route's depth is the human's open question; the spike doesn't take it.
- **What the spike found:** a bare "general" answer is not enough for loads. The tail call needs the access word and
  the budget, so they stay live through the whole route, and the membench blocks' divisions then push them into
  callee-saved registers, a frame again. Their sum, the only form the instant uses, stored in the context before the
  route (one add and one store per load, on a chip with models or connections) frees them.
- **Exact:** `./x check` and the benchmark tests (the four checks of the one pattern, slicing included) pass, with the
  spike alone and with the scratch machine; `./x memcheck -p sim-engine` passes, 906 of 906. A scratch break of the stored sum
  fails four of `sim-model-cortex-m`'s agenda tests, so the general load's instant is tested.
- **One test of another author changes:** the context grows 16 bytes, `native.rs:1366`'s size assertion from 65 872
  to 65 888, drafted and not committed; the checks above ran with it applied.
- **The spike's commit holds the limited `FRESH`** of the first measurement's scratch, the human's decision, which the
  numbers include.

## How it works
- **`sim`:** `Bus::read_quick` and `Bus::write_quick` route as `Bus::read` and `Bus::write`, but a leaf whose target
  is watched or wired (`Leaf::WATCHED`, `Leaf::WIRED`) answers `Err(General)` and does nothing: no instant, no callback,
  no call. Plain leaves are `read_plain` and `write_plain` as before. `Bus::read` and `Bus::write` stay for host code
  and for the general path.
- **`sim-engine`:** `read` and `write` call the quick forms; on `General` they jump to the cold `read_general` and
  `write_general`, with the helper's five arguments, which redo the access through `Bus::read` and `Bus::write`, as
  `write_cold` and `refused` do (rare-from-scratch: the quick form changed nothing). `write`'s answer handling moved
  into an inline `wrote`, shared by both.
- **The load's instant:** `read` stores `budget + word` in a new field of the context, `before`, and `read_general`
  takes the instant from it. The spike stored it only on a chip with models or connections; in d5d46e234 every load
  stores it, and before its alignment check (the diff read's fixes), so that its unaligned path goes through
  `read_general` too. The store's helper needs no such field: its value is live through its route anyway, and its
  frame was gone without it.

## Numbers
Host instructions of the window under callgrind, by `./x bench main` on all 59 and the same table against
c1b1c9a04's file; T, M, C, and the note's machine as in [the first measurement](../bench-models-report.md#the-machines-measured).

| Machine, the spike applied | `code-calls` | `regs-writes` | `poll-short` | CoreMark |
|---|---:|---:|---:|---:|
| c1b1c9a04's file | 46 151 597 | 76 308 381 | 87 742 101 | 17 327 165 |
| T: the six targets only | +0.03 % | +2.62 % | +3.32 % | 0.00 % |
| M: T and the five models | +0.26 % | +2.64 % | +5.39 % | +1.16 % |
| C: T and the 21 connections | +0.03 % | +2.63 % | +5.37 % | 0.00 % |
| **the note's machine** | **+0.26 %** | **+0.02 %** | **+5.39 %** | **+1.16 %** |
| the note's machine without the spike | +39.53 % | +36.74 % | +30.32 % | +1.16 % |

M and C were measured before the stored sum became conditional; on T it folds away, on M, C, and the note's machine it
is there, so their numbers stand.

On all 59, the note's machine: +1.50 % against c1b1c9a04 and +2.75 % against `main` (T: +0.94 % and +2.18 %); generated
code equal. Over 2 %
against c1b1c9a04: `membench-registers-poll-long` +5.56 %, `-poll-short` +5.39 %, `-status` +4.27 %, `-timebase`
+2.73 %, `-config` +2.34 %, `membench-code-packets` +2.39 %; CoreMark +1.16 % (the block writer's cold paths of a chip
that ends runs, as the profile found). Against `main`, `membench-code`'s nine stay at their accepted +5.37 % to
+10.90 %.

`regs-writes` is lower on the note's machine than on T, M, and C: there the sig blocks' views are plain leaves whose
callbacks the write helpers inline; on the note's machine they are `General` leaves of no code.

### The forms tried
On `membench-registers-poll-short` against c1b1c9a04's 87 742 101, the note's machine:

| Form | `poll-short` | `code-calls` | the read helper |
|---|---:|---:|---|
| no spike | 114 343 551 | 64 395 665 | frame, the leaf on the stack |
| a bare `General`, the word and the budget live | 96 959 351 | 46 269 722 | 3 pushes |
| the same, their sum live | 96 061 751 | | 3 pushes |
| the instant computed in the general leaf | 100 029 551 | 53 960 416 | calls in the leaves |
| the continuations called in the leaf | 124 812 151 | 46 269 722 | frame of 0xd0 bytes |
| the hull of the general windows tested first | 94 521 551 | 47 904 575 | frameless, 3 instructions per access |
| **the sum stored in the context** | **92 471 351** | **46 269 722** | **frameless** |

## Commands
From the tree's root at the spike's commit, which holds the limited `FRESH` already, `git apply
--include='crates/sim-model-bench/*' specs/planned/connections/spikes/bench-models-shape.patch` for the note's machine; T, M, and C drop `Chip::CONNECTIONS`, `Chip::MODELS`, or both from it.

```sh
./x bench main     # the table against main; c1b1c9a04's from that commit's bench/numbers.toml
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only ./x cargo build --release -p sim-model-bench --example profile \
    --target-dir target/prof/dbg
valgrind -q --tool=callgrind --smc-check=all --dump-instr=yes --toggle-collect='*profile::window*' \
    --callgrind-out-file=cg.out target/prof/dbg/release/examples/profile "$ELFS/membench-code-calls.elf" map
callgrind_annotate --inclusive=no cg.out    # write::<Armv8m, BenchMachine, 9> per store
./x check
SIM_BENCH="$ELFS" ./x cargo test --release -p sim-model-bench --test benchmarks
./x memcheck -p sim-engine
```

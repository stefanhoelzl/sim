# The connections milestone's profile: where the host instructions go, and what saves some

Status: measured 2026-12-14 on the branch `connections-profile-2`, from feature 6c's tree before the profile's
candidates (6c's first tree below; feature 6c's commit c1b1c9a04 holds it with candidates 1 and 6), against `main`
(983c36404), in host instructions under callgrind. The prototypes were commits on that branch, since deleted;
candidates 1 and 6 are folded into c1b1c9a04, the rest is not merged.
Milestone: [connections](README.md).

## Short answer
- **The rise against `main` is the route over 53 targets.** On `membench-code-calls`, 4.38 M of the window's 4.43 M
  host instructions more (99 %) are four compares more in the write helper, eight host instructions on each of its
  543 k stores into SRAM's translated range. CoreMark's +0.42 % is half the same route at translation (+34.9 k) and
  half feature 5's run loop and block writer (+37.9 k).
- **The instant, `Bus::FRESH`, the end bit, and the watched leaves cost nothing at 6c's first tree:** the bench machine
  has no model and no connection, so each compiles away. Feature 7 gives it both; measured on scratch chips of that
  shape, they cost up to +10.5 % (`membench-registers-writes`), almost all of it a frame that a call on the helpers'
  fault path forces onto every access.
- **Two prototypes stay within the designs:** the fault path by a tail call removes that frame (feature 7's shape:
  `membench-code-calls` +8.55 % to +0.22 %, `membench-registers-writes` +10.50 % to +0.01 %; equal today), and
  `execute` and `exited` inline (CoreMark -0.06 %).
- **The largest saving today needs the human:** a split of the route's tree weighted by window size takes
  `membench-code` -5.6 % and CoreMark -0.19 %, and costs `membench-registers` +0.9 %; route.md's Decision 2 judges a
  route on the seven maps.

## How it was measured
- **Windows:** `./x bench main` and `./x bench` (against 6c's first tree's file) at each step; the per-feature split
  from the committed `bench/numbers.toml` of 9048b9488 (feature 3), c394fc63d (4), 5d9180466 (5), and 6c's first tree.
- **Per function and per instruction:** the runner `profile` built with `CARGO_PROFILE_RELEASE_DEBUG=line-tables-only`
  (the same counts as the bench's build, debug info changes no code) at `main`, at 5d9180466, and at 6c's first tree,
  run under `valgrind --tool=callgrind --smc-check=all --dump-instr=yes --toggle-collect='*profile::window*'` on the
  representative set; `callgrind_annotate --inclusive=no` per function, and the helpers' listings with each
  instruction's count. `main`'s runner is `CpuOnly`'s, the others `BenchMachine`'s; the ELFs are the same.
- **Feature 7's shape**, scratch changes to `BenchMachine`, not committed: S1 adds one model of no target
  (`Bus::ENDS_RUNS` true, no watched leaf among membench's targets); S2 adds instead one connection from host code
  into the core (`ENDS_RUNS` true and `FRESH` emptying).

## Per mechanism
Host instructions of the window against `main`, at 6c's first tree.

| Mechanism | Feature | `code-calls` | `code-queue` | `system-calls` | CoreMark | `nbody` | `crc32` | `svc-call` | `regs-writes` |
|---|---|---:|---:|---:|---:|---:|---:|---:|---:|
| the route over 53 targets, the helpers | 6c | +4 379 k | +2 340 k | 0 | 0 | 0 | 0 | 0 | 0 |
| the route over 53 targets, the translator's fetch | 6c | +39 k | +24 k | +11.4 k | +34.9 k | +102 | +153 | +1.7 k | 0 |
| the run loop and the block writer | 5 | +15 k | +9 k | +15 k | +37.9 k | +490 | +666 | +1.8 k | +1.5 k |
| signals and the wiring | 4 | +127 | +82 | +127 | +258 | +36 | +37 | +50 | +72 |
| exact clocks | 3 | +98 | +73 | +98 | +104 | +65 | +65 | +74 | +67 |
| the instant, `FRESH`, the end bit, the watched leaves | 3, 4, 5 | 0 | 0 | 0 | 0 | 0 | 0 | 0 | 0 |
| **window** | | **+10.63 %** | **+9.13 %** | **+0.13 %** | **+0.42 %** | **+0.01 %** | **+0.01 %** | **+0.01 %** | **+0.00 %** |

- **The route in the helpers.** `write::<…, BenchMachine, 9>` is 26 host instructions per store into SRAM's
  translated range against `CpuOnly`'s 18 on `main`: the tree compares with `0x4001_3800`, `0x4000_4C00`,
  `0x4000_0400`, `0x2000_0000`, and `0x4000_0000` before SRAM's window check, where `CpuOnly`'s compares once. Form 9
  runs 421 740 times in `membench-code-calls`' window, form 8 121 231 times: 8 × 542 971 = 4.34 M of the 4.38 M. The
  frame stays empty. `membench-registers`' route was already the 53 targets' at `main`.
- **The route at translation.** Each fetched halfword walks the tree twice, `Bus::fetch` and then `TargetId::holding`
  for the code tracking's range (`code.rs:312-316`), each about 7 to 8 compares more than `CpuOnly`'s: CoreMark's 2 054
  fetches +14.4 k in the fetch and +16.4 k in `holding`.
- **The run loop.** Feature 5's `resume` calls `execute` and `exited` as `enter` does, so both left the loop for calls
  of their own: CoreMark's `Engine::run` 65.8 k becomes `exited` 41.7 k, `execute` 26.1 k, `run_until` 13.1 k, and
  `check` 6.4 k, +21.5 k over 601 exits, 36 per exit.
- **The block writer.** The emitter's work per access grew (`Emitter::access`, `into_out`, `write_block`,
  `BlockOut::call`: +56 k on CoreMark), while LLVM inlined dynasm's `X64Relocation::write_value` into `drain`
  (-39.5 k). That inlining is LLVM's choice and flips with unrelated changes ([One walk per
  fetch](#one-walk-per-fetch)).
- **The instant** is computed by no benchmark: no target reads it, and the optimizer drops it
  ([clocks-report.md](clocks-report.md)). **`FRESH`** is `kept` on a chip without connections, **the end bit** folds
  away where `ENDS_RUNS` is false, and **the watched leaves** exist only for targets with a model or a connection.

### Feature 7's shape
The window against 6c's first tree's file, the two prototypes below not applied unless named.

| Scratch chip | `code-calls` | `code-queue` | `system-calls` | CoreMark | `svc-call` | `regs-writes` | `poll-short` | all 59 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| S1, a model of no target | +8.55 % | +7.46 % | +0.50 % | +1.10 % | +0.02 % | +10.50 % | +7.86 % | +3.75 % |
| S1 with [the refused tail call](#candidates) | +0.22 % | +0.16 % | +0.50 % | +1.10 % | +0.02 % | +0.01 % | +0.02 % | +0.24 % |
| S2, a connection into the core, with the tail call | +2.60 % | +2.24 % | +0.50 % | +1.10 % | +0.02 % | +2.64 % | +2.26 % | +1.23 % |

- **The frame.** With `ENDS_RUNS`, `Faults::REACTED` is a real call on the fault branch, followed by `faulted` with
  the helper's `address`: LLVM keeps `address` in `rbx` and pushes `r14`, `rbx`, and `rax` on every access, seven
  host instructions with their pops. The end bit's own test folds away on a plain leaf's answer.
- **`FRESH`** (S2 against S1 with the tail call): 2.0 host instructions per helper access, `code-calls` +1.10 M and
  `membench-registers-writes` +2.00 M, the record's store of 16 bytes.
- **The block writer's cold paths:** with `ENDS_RUNS`, every access has a path to the engine in its cold path
  (agenda.md, Risks): CoreMark's `Engine::compile` +149 k and dynasm's `drain` +40 k, generated code equal.

## Candidates
Ranked by the saving on the windows they reach. "Design" says whether it stays within the agreed designs.

| Rank | Candidate | Saving | Design | Commit |
|---|---|---|---|---|
| 1 | **The refused transfer by a tail call**: the helpers' fault branch jumps to a cold `refused` with the helper's five arguments, which runs `Faults::REACTED` and `faulted`, as `wiped` does | measured: 7 per helper access on a chip that ends runs; feature 7's shape `code-calls` -3.84 M (-8.3 %), `regs-writes` -8.0 M (-10.5 %), `membench-registers` -7.2 %, all 59 -3.5 %; 0 today | within route.md's frameless helper (Decision 5); the engine's tests under memcheck before a merge, since `native.rs` changes | folded into c1b1c9a04 |
| 2 | **The tree's split weighted by window size**: the split point where the sizes below and above differ least, ties to the middle by count; flash and SRAM at depth 1 and 2 | measured: `code-calls` -3.32 M (-7.18 %), `membench-code` -5.59 %, CoreMark -0.19 %, all 59 -0.61 %; `membench-registers` +0.91 % (`writes` +2.62 %, `poll-short` +1.15 %, `timebase` -1.00 %, `items` -0.53 %) | the human: Route C still, but route.md's split point, and Decision 2 judges a route on the seven maps (the route maps' `maps.rs`, [route.md](../memory-access/route.md)) | a prototype on the deleted branch, reverted there |
| 3 | **`FRESH` only where a target delivers**, a faulted plain access then seeing an earlier record | estimated from S2 less S1: 2 per helper access on a chip with connections; `code-calls` -1.10 M (-2.4 %), `regs-writes` -2.00 M (-2.6 %) | the human's choice, kept open by [bench-models.md](bench-models.md#what-membenchs-callbacks-pay) | none |
| 4 | **A split limited to the balanced depth**: weighted, but no window deeper than ceil(log2 n), so SRAM at depth 4 of 6 and no peripheral deeper | estimated: 2 per SRAM store, `code-calls` -1.1 M (-2.4 %), `membench-registers` unchanged | the human, as 2 | none |
| 5 | **The cold path per access, cheaper on a chip that ends runs**, for example one tail per block for the end | estimated: up to half of +189 k, CoreMark -0.5 %, `system-calls` -0.25 % | the lead: agenda.md's cold path | none |
| 6 | **`execute` and `exited` inline** in the run loop, `#[inline(always)]` with the measured reason | measured: CoreMark -9.8 k (-0.06 %), `system-calls` -3.8 k, all 59 -229 k (-0.01 %) | within feature 5's design | folded into c1b1c9a04 |
| 7 | **One walk per fetch**: `Code::fetch_held`, the word and its target from one leaf, in place of `Bus::fetch` and `TargetId::holding` | measured: the fetch -17.1 k on CoreMark, but LLVM then left dynasm's `write_value` out of `drain` (+39.6 k): net +25.7 k (+0.15 %) | the lead: a crate interface of `sim`; `Code::new`'s chip parameter goes, an edit of other authors' tests | none |
| 8 | **The memories compared first** (route.md's C-x) | estimated: as 2 on SRAM, peripherals +2 window checks, about 6 per register access | the human: rejected in route.md (Alternatives, Decision 3) | none |

### One walk per fetch
The prototype's numbers show a trap of the Rust column: dynasm's `X64Relocation::write_value`, 69.7 k on CoreMark, is
inlined into `drain` at 5d9180466 and 6c's first tree and not at `main`, nor with candidate 7. A change near the block
writer moves CoreMark's Rust by ±40 k for that reason alone; a comparison of such a change reads `drain` and
`write_value` together.

## Commands
From the tree's root; `ELFS` is the directory `uv run --no-project python -I tools/bench/build.py` prints.

```sh
CARGO_PROFILE_RELEASE_DEBUG=line-tables-only ./x cargo build --release -p sim-model-bench --example profile \
    --target-dir target/prof/dbg-head
cd target/prof/cg-head/membench-code-calls && valgrind -q --tool=callgrind --smc-check=all --dump-instr=yes \
    --dump-line=yes --toggle-collect='*profile::window*' --callgrind-out-file=cg.out \
    ../../dbg-head/release/examples/profile "$ELFS/membench-code-calls.elf" map
callgrind_annotate --inclusive=no --auto=no cg.out
./x bench main     # the windows against main
./x bench          # against 6c's first tree's file, the prototypes and S1 and S2
```

The worktrees of `main` and 5d9180466 were built the same way, each with its own `--target-dir`.

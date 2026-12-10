# Spike: an unchained exit's patch site as a NOP

The evidence of feature 19's design note ([nop-exit.md](../nop-exit.md)): a wall-time profile of the slow runs of the
benchmarks that translate inside their window, and the prototype that removes their cause. Prototype: branch `nop-exit`
(949680ce9, off main b98ecda34); the experiment's switches on branch `pred-state` (b9888afa1); scripts, raw runs, and
logs in `target/scratch/` of worktree `agent-a9d88a614a14d8694`. Measured with ad-hoc scripts (`prof3.sh`, `runs.py`,
`sum.py`: the window between `BKPT #1` and `#2`, interleaved, pinned to one CPU, the AMD performance counters of group
A, `PMCx091` among them), on one AMD Zen 4 host; not measurements of record, which `./x bench-reference` gives.

## The finding
On `membench-system-alloc`, `membench-system-calls`, and `membench-code-alloc`, some runs keep 10 to 30 M decoder
redirects (`bp_de_redirect`, "the decoder corrects the predicted target") for the whole window, and those runs take
15 to 23 % longer. An unchained direct exit is `jmp rel32` to cold exit code, hot until its chain; the host's branch
target buffer learns the cold target. The chain rewrites only the rel32, so the jump at the same address keeps the
stale prediction, which the decoder corrects at each pass for as long as the entry survives.

Ruled out on the way, each a variant of the same runs whose redirect state stayed: the SMC clears, the memfd's dual
mapping (`rwx`, one mapping), the code's layout and aliasing (`page`), and batching the patches (`defer`).
`q2.log`:

| variant | system-alloc median | spread | code-alloc median | spread |
|---|---:|---:|---:|---:|
| base | 0.483 s | +25.4 % | 0.707 s | +8.7 % |
| `rwx` | 0.499 s | +22.0 % | 0.732 s | +21.3 % |
| `page` | 0.616 s | +19.1 % | 0.859 s | +18.4 % |
| `defer` | 0.517 s | +23.3 % | 17.660 s | +2.0 % |

## The prototype
`exit_direct` emits `nop5 ; after: ; jmp cold` (`NOP5`, `0F 1F 44 00 00`, written with `.bytes`); `Arena::patch`
writes `E9` and the rel32 at `field - 1`. Two files, 10 lines.

**Redirects** (`q4.log`, 20 runs per kernel and variant, the window's `PMCx091` in millions): the base from 0.1 to
31.3 M on code-alloc and 0.1 to 29.9 M on system-alloc; the prototype 0.0 M in 40 of 40 runs. `embench-cubic`, which
translates nothing in its window, 0.2 M on both.

**Wall time** (`q5.log`, 20 interleaved runs each, main's runner against the prototype's):

| benchmark | main median | spread | prototype median | spread |
|---|---:|---:|---:|---:|
| `membench-system-alloc` | 0.466 s | +23.1 % | 0.433 s | +9.4 % |
| `membench-code-alloc` | 0.737 s | +21.1 % | 0.677 s | +7.3 % |
| `embench-cubic` | 0.634 s | +7.2 % | 0.644 s | +7.6 % |

`embench-cubic`'s +1.6 % lies inside its spread and stays unexplained.

## The whole process
The design note's redirect check counts the whole process, which `./x perf stat` gives without the profile's window
control. Two sets, 10 interleaved runs per kernel and runner, of `bp_de_redirect:u` over the whole process:
- `s2.jsonl` (worktree `agent-a9d88a614a14d8694`), main's runner against the prototype's, the set the human's
  threshold of 0.05 M comes from;
- `redirects.csv` (worktree `agent-a27946bd337c162e7`, for the design read): `./x perf stat -x, -e bp_de_redirect:u`
  of the profile's runners `main2-bench` and `nop-bench`, pinned to CPU 6.

| kernel | `s2` main | `s2` prototype | design read's main | design read's prototype |
|---|---|---|---|---|
| `membench-system-alloc` | 0.11 to 38.32 M, 7 over 1 M | 0.02 M every run | 0.4 to 40.1 M, 8 over 1 M | 0.01 to 0.04 M |
| `membench-system-calls` | 0.16 to 16.75 M, 8 over 1 M | 0.02 M every run | 0.1 to 17.0 M, 8 over 1 M | 0.01 to 0.03 M |
| `membench-code-alloc` | 1.59 to 33.36 M, 10 over 1 M | 0.02 M every run | 0.1 to 33.7 M, 9 over 1 M | 0.01 to 0.11 M |

The design read's set had one prototype run of `membench-code-alloc` at 107 228, above the threshold of 0.05 M; the
other 29 counted at most 43 440.

## The pause
`./x bench-reference` idles 50 ms before the window, because without it cubic, aha-mont64, and nbody fell into a slow
state on main ([site-layout.md](../site-layout.md#speed)). `s1.jsonl` (worktree `agent-a9d88a614a14d8694`): 10
interleaved runs per kernel, runner, and pause, the window's `PMCx091`; a stale-target run counts over 1 M redirects
in the window.

| kernel | main, no pause | main, pause | prototype, no pause | prototype, pause |
|---|---|---|---|---|
| `embench-cubic` | 0.687 s, 10 stale | 0.627 s, 0 | 0.638 s, 0 | 0.640 s, 0 |
| `embench-aha-mont64` | 0.388 s, 8 | 0.368 s, 0 | 0.368 s, 0 | 0.368 s, 0 |
| `embench-nbody` | 0.408 s, 8 | 0.356 s, 0 | 0.360 s, 0 | 0.361 s, 0 |
| `membench-system-alloc` | 0.475 s, 7 | 0.522 s, 8 | 0.434 s, 0 | 0.431 s, 0 |
| `membench-code-alloc` | 0.728 s, 9 | 0.715 s, 8 | 0.671 s, 0 | 0.675 s, 0 |

The medians of the window, and the stale-target runs of 10. With the NOP exit and no pause: 0 stale-target runs in
50. Main with the pause stays slow on the alloc kernels, which the pause doesn't reach, since they translate inside the
window. `embench-cubic`'s prototype keeps 0.21 to 0.24 M redirects with or without the pause, as main's with it, and
its median lies about 1.8 % above main's with the pause.

## Instructions
`./x bench` against main (`xbench-nopexit.log`): `generated` +0.00 % on every benchmark; the windows from 0.00 to
+0.27 % (`membench-system-packets`), all +0.05 %; Rust +1.10 to +1.96 % on every benchmark of the CPU-only machine,
+0.15 to +0.66 % on `membench-code`, 0.00 % on `membench-registers`, all +0.23 %. The Rust rise is about the same
share of every CPU-only benchmark's Rust, also where the window translates nothing, so the NOP's emission alone doesn't
explain it; the prototype didn't look further.

## Tests
`./x check` on the prototype (`check-nop.log`): one failure, `arena::tests::a_patch_sets_the_written_flag`, which
patches at the arena's first byte, where no opcode byte lies before the field.

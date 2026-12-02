# The memory benchmarks

Status: planning. Milestone: [memory-access](README.md). CoreMark and the Embench kernels are compute benchmarks, and
no recognized benchmark covers memory access on a microcontroller, so this milestone defines its own: per part, one
benchmark per kernel and one mix of them.

## Benchmarks, not probes
| | A benchmark | A probe |
|---|---|---|
| Content | patterns of open firmware, self-contained, like CoreMark | one mechanism, isolated |
| Design | independent of our implementation and of the fast path | to explain a cost of ours |
| Change | frozen and versioned; numbers comparable over time | as a spike needs |
| Result | one validated run; a checksum decides it | what the spike measures |
| Runs in | `./x bench`, `./x bench-reference`, every simulator | spikes and feature 7's study, unmerged |

## The benchmarks
| Benchmark | Part | Feature | Its baseline |
|---|---|---|---|
| `membench-system` | what RTOS, driver, protocol, and interpreter code does with data in RAM and flash | 2 | today's translator |
| `membench-arrays` | what library code does over arrays | 2 | today's translator |
| `membench-code` | `membench-system`'s kernels copied to RAM at start-up and run there | 5 | its first slow-path implementation |
| `membench-registers` | peripheral registers, of the bench peripherals only | 6 | its first slow-path implementation |

- The parts are those of [feature 1's report](study/report.md#parts), agreed by the human. The kernels and their
  proportions come from the study; each benchmark's design note cites the patterns it compiles. No benchmark depends
  on a project, an RTOS, a HAL, or a peripheral, except `membench-registers` on the bench peripherals.
- Each is version 1 once built; a change makes version 2, with its own numbers and baseline.
- Its kernels are written from the study's patterns, not from the access path's design or the fast path's ideas: a
  fresh agent writes them from a brief that names only those.
- Per part, as Embench: one ELF per kernel, `membench-<part>-<kernel>`, and one mix, `membench-<part>`, which runs the
  same kernels in the study's proportions. A kernel gives its own cost and its own 2 % target; the mix keeps what only
  code run together shows (one site reaching several targets, many sites live at once) and the firmware-like whole.
  Each is a firmware of `bench/firmware/`, with the triggers and the output of `bench.h`, ending in `BKPT #0`. Its run
  prints one checksum; the expected value is the one QEMU, Renode, and Unicorn agree on, as CoreMark's crcfinal for
  3000 iterations (`tools/bench/coremark-crcfinal.toml`).
- Two sizes, as the Embench kernels: the gate's build within a few million cycles, the competitor build sized for
  `./x bench-reference`. The data fits the smallest platform, Renode's STM32L552 with 192 KB of RAM.

## The competitors
| Benchmark | QEMU | QEMU `-icount` | Renode | Unicorn |
|---|---|---|---|---|
| `membench-system`, `membench-arrays`, `membench-code` | yes | yes | yes | yes |
| `membench-registers` without time | yes | yes | yes | yes |
| `membench-registers` with time | per poll only | yes | yes | no clock |

- The comparison is only `./x bench-reference`'s, in wall time.
- Each competitor gets the bench peripherals in its own way, in feature 6: QEMU a C device (GPL, accepted by the
  human), Renode a C# model loaded with the platform, Unicorn callbacks in its C runner. None of it has been tried;
  building the QEMU device gets a spike first.
- Each platform layer places the bench peripherals where its board has room: on QEMU's `mps2-an505` the APB
  peripherals start at `0x4000_0000`.
- With time, the number of polls differs between simulators, because their guest timing does: the comparison is wall
  time per poll, with the number of polls beside it. QEMU without `-icount` uses the host's time, so its polls differ
  from run to run. A checksum covers only what holds on every simulator.
- Only sim gives each access its exact instant; a competitor may be faster because it does less. The results say so.
- To verify in feature 6: that QEMU `-icount` and Renode give repeatable runs.

## The report
Feature 7 reports, per benchmark, CoreMark and the Embench kernels included, from study code on a branch that isn't
merged (backlog `B-profiling-mode` is the lasting form):
- host instructions per access, split into the call, the alignment test, the lookup, the target's function, the
  instant, the flag stores, and the register saves;
- per access site, the number of targets and how often it switches; per target and register, the number of accesses;
  the number of writes into translated code;
- the same numbers of today's translator, from the earlier `bench/numbers.toml` through `./x bench REF`;
- the cost outside the accesses, the bound of any fast path;
- `./x bench-reference`'s wall-time ratios to the competitors;
- probes, where the benchmarks leave a cost unexplained.

The report and its scripts are committed to this directory; the counting code and the probes aren't.

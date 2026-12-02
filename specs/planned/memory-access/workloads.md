# The memory workloads

Status: planning. Milestone: [memory-access](README.md). The 20 benchmarks are compute kernels; these workloads cover
the memory paths. Each checks its own result. They run in `./x bench`, whose host instructions per access measure our
simulator over time, and in `./x bench-reference`, the only comparison with the competitors, in wall time.

## The workloads
| Group | Workload | What it exercises |
|---|---|---|
| plain memory | word and byte copy, and fill | streaming accesses |
| | a linked list walked in random order | addresses a site can't predict |
| | deep calls | `PUSH` and `POP`, several words per instruction |
| | table lookups in flash | constant data |
| | one function given flash pointers, then RAM pointers | one site, several targets |
| | packed structs | unaligned accesses |
| code in RAM | a hot function with its data beside it | stores near translated code |
| | a function loaded again every N calls | the cost of a flush |
| peripherals without time | a storage write; an acting write | writes that don't and do need model code |
| | a FIFO that always has data, popped | a read with a side effect |
| | one driver on two instances | one site, several targets |
| | a receive loop: poll, pop, store in a RAM ring, parse | a mix as in firmware |
| time, fixed number of accesses | a counter read; a status flag read | values that change with time |
| time, real behavior | a poll until a flag rises, then a data write; a FIFO that fills at a rate | waiting for an event |

The peripherals are those of [bench-board.md](bench-board.md) that need no interrupt, DMA, cache, or MPU:
`BenchMarker`, `BenchFlag`, `BenchCounter`, `BenchFifo` without its wires and with a mode whose data is always ready,
and two instances of `BenchPort`, with `PCLK` fixed ([In the memory-access
milestone](bench-board.md#in-the-memory-access-milestone)). A run ends by semihosting, as the benchmarks' does, not by
`BenchMarker.EXIT`.

## The competitors
| Group | QEMU | QEMU `-icount` | Renode | Unicorn |
|---|---|---|---|---|
| plain memory, code in RAM | yes | yes | yes | yes |
| peripherals without time | yes | yes | yes | yes |
| time, fixed number of accesses | yes | yes | yes | no clock |
| time, real behavior | per poll only | yes | yes | no clock |

- Each competitor gets the bench peripherals in its own way, in feature 5: QEMU a C device (GPL, accepted by the human),
  Renode a C# model loaded with the platform, Unicorn callbacks in its C runner. None of it has been tried; building the
  QEMU device gets a spike first.
- Each platform layer places the bench peripherals where its board has room: on QEMU's `mps2-an505` the APB
  peripherals start at `0x4000_0000`.
- With time, the number of polls differs between simulators, because their guest timing does: the comparison is wall
  time per poll, with the number of polls beside it. QEMU without `-icount` uses the host's time, so its polls differ
  from run to run.
- The self-check of a value that depends on time tests only what holds on every simulator.
- Only sim gives each access its exact instant; a competitor may be faster because it does less. The results say so.
- To verify in feature 5: that QEMU `-icount` and Renode give repeatable runs.

## The report
Feature 6 reports, per workload and for the 20 benchmarks, from study code on a branch that isn't merged (backlog
`B-profiling-mode` is the lasting form):
- host instructions per access, split into the call, the alignment test, the lookup, the target's function, the
  instant, the flag stores, and the register saves;
- per access site, the number of targets and how often it switches; per target and register, the number of accesses;
  the number of writes into translated code;
- the same numbers of today's translator, from feature 1's `bench/numbers.toml` through `./x bench REF`;
- the cost outside the accesses, the bound of any fast path;
- `./x bench-reference`'s wall-time ratios to the competitors.

The report and its scripts are committed to this directory; the counting code isn't.

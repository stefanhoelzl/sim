# The eager kernels on the built base

Step 1 of feature 11's author ([the note](../../lazy-transfers.md#the-design-read)). Base 63e32f270; host instructions of
the window under callgrind, `./x bench`'s own count, by [windows](../interceptors/engine-author-windows.py) and
`callgrind_annotate`. **[M]** measured, **[E]** an estimate.

**L0** is the built tree with [the patch](../interceptors/engine-author-listed.patch) that lists `BenchDma`, whose
interceptor sets no range. **P0** is the same tree with the prototype: its `sim::memory` and its `BenchDma`
([bench-dma.patch](bench-dma.patch), then [described.patch](described.patch)), without the prototype's engine, which
feature 10 replaced. **N0** is the built tree, which lists none.

| Window **[M]** | L0 | N0 | P0 |
|---|---:|---:|---:|
| `periph` | 122 467 828 | -0.72 % | **+3.91 %** |
| `head` | 13 339 508 | -1.52 % | **+2.94 %** |
| `message-irq` | 186 661 007 | -0.79 % | **+2.61 %** |
| `list` | 64 037 435 | -0.82 % | **+2.41 %** |
| `ring-in` | 6 880 140 | -0.79 % | **+2.02 %** |
| `message-poll` | 473 313 778 | -1.47 % | +1.90 % |
| `ring-out` | 75 940 916 | -0.42 % | +0.84 % |
| `copy`; `2d-poll`; `2d-irq` | 1 177.0 M; 2 070.2 M; 1 232.0 M | +0.07; -0.68; -0.48 % | -99.30; -75.29; -96.51 % |
| `membench-registers`; `membench-code`; `coremark` | 104.0 M; 127.5 M; 17.5 M | -2.89; -2.84; -0.08 % | 0.00 % |

The target is +2 % over L0 for each kernel that stays eager: five of the seven miss it.

**Where P0's instructions go,** in percent of L0's window **[M]**:

| Function | `periph` | `head` | `message-irq` | `list` | `message-poll` |
|---|---:|---:|---:|---:|---:|
| `beat_shown`, out of line, and `answer`, which held it | +1.57 | +0.70 | +1.11 | +0.94 | +0.78 |
| `go_on` | +1.87 | +0.62 | +0.86 | +0.91 | +0.57 |
| the start: `tell`, `Transfers::start`, `describe`, `planned`, `conflict`, less `begin` | +0.48 | +0.79 | +0.24 | +0.16 | +0.02 |
| the register read, which adds `moved` | 0.00 | +0.48 | 0.00 | 0.00 | +0.27 |
| `waves` and the rest | -0.01 | +0.35 | +0.40 | +0.40 | +0.26 |

- **Per beat, not per transfer:** `beat_shown` serves an eager beat and a lazy block's flags, so the compiler calls it, and
  each eager beat asks whether its channel is late. `go_on` asks the same of each running channel, of the 2D unit twice,
  and of two words at its end.
- **What it says for the design:** nothing of it changes. The framework's own part is 0.1 to 0.3 %; the rest is the shape
  of `BenchDma`. A lazy block as a phase of its own, beside `Beat`, takes every question off the eager beat, and its flags
  go to a cold function; one word at `go_on`'s end says whether a transfer began or ended. An eager start needs the
  conflicts with the lazy transfers alone, none in these kernels.
- **Expected [E]:** what is left is the start, under 0.5 % in `periph` and `head`, and the register read.

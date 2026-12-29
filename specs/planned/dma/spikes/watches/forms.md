# How a watch reaches the generated code: the three forms measured

**The human chose form 1 on 2026-12-28,** for its simplicity, after form 2 had been the design for a day. Its numbers on the
code of `dma` are in [the engine's note](../../watches-engine.md#goal) and in [results.txt](results.txt), round 8. This file
stays as it was measured, on an older prototype.

The evidence behind [the engine's note](../../watches-engine.md#decisions): what each form of a watch costs, measured on
feature 5's prototype merged with 25e6e8baf, not on 5a1 as committed nor on 5a2. The raw numbers, the patches, and the
scripts are in [results.txt](results.txt), rounds 1 and 2. **[M]** marks what was measured, **[E]** an estimate. Costs
are host instructions under callgrind, but where they are cycles. Every `file:line` is at d9c5a44e6; `lib.rs` is
`crates/sim-engine/src/lib.rs`.

The prototype runs 3e's real `dmabench` ELFs. `BenchDma` has a lazy stand-in: a block between memories and each 2D
operation run lazily, with a wake-up at the mark, the half, and the end. In all three forms the ten kernels print their
expected lines in the eager run's cycles, and the random programs [of the
note](../../watches-engine.md#tests-that-decide-done) equal their eager runs **[M]**.

| Form | What it is |
|---|---|
| 1, limits in the context (chosen) | every site compares with a limit in the context, `cmp ecx, [rsp + d]`, one instruction as today; a watch sets it to 0, so the site's own cold path and helper take the access |
| 2, the slow version (not taken) | while a watch stands every block's budget test fails and leads to its stepping version, whose accesses all go through a helper that tests the watches |
| 3, the second engine | the note's first draft: a second translation of everything, without the fast path, in an arena of its own |

**No watch stands,** a lazy master listed, against the same tree with none:

| | Form 1 | Form 2 | Form 3 |
|---|---:|---:|---:|
| CoreMark, host instructions **[M]** | +0.5 % | +0.1 % | +0.1 % |
| Embench's 19, host instructions **[M]** | 0.0 % | 0.0 % | 0.0 % |
| CoreMark, **host cycles** **[M]** | +3.1 % | +0.1 % | not measured; its blocks are the same |
| Embench's 19, **host cycles**, the median **[M]** | +2.4 % | -0.2 % | as above |
| the 8 programs whose runs differed by under 1 %, host cycles **[M]** | +2.7 to +10.3 % | -0.3 to +0.8 % | as above |
| `membench-code`, instructions **[M]** | +4.2 % | 0.0 % | 0.0 % |
| `irqbench`'s worst, `systick-wfi` **[M]** | +5.2 % | +1.1 % | +1.6 % |
| `irqbench-systick-preempt` **[M]** | +1.6 % | +1.2 % | +0.5 % |

**A watch stands or stood,** against the same lazy transfers with nothing watched **[M]**:

| | Bound | Form 1 | Form 2 | Form 3 |
|---|---:|---:|---:|---:|
| `copy`, 570 transfers | 7.72 M | +8.6 % | +3.0 % | +5.4 % |
| `2d-poll`, 250 operations | 257.8 M | +0.1 % | +2.2 % | +3.2 % |
| `2d-irq`, 100 operations | 138.8 M | +35.6 % | +23.4 % | +21.3 % |
| the seven eager kernels: more stepping, in one tree | | | 0.0 to +0.6 % | 0.0 % |
| the mix, in one tree | 3 449 M | 0.0 % | +0.3 % | +0.1 % |

| One event, form 2 | Host instructions **[M]** |
|---|---:|
| an access while no watch stands | 0; in a stepping version, the helper in place of the inline access |
| a register's access while a watch stands | 9 more, its instruction's check of the deadline among them |
| a store beside a watch, inside the watches' hull | 100 more, with the four instructions around it |
| a hit, without the bytes' move and the access | about 360, 230 of them the stand-in's search of its channels |
| a set, a release | 52, 59 |
| a transfer of `copy`: two sets, a release, its handler under the watch | 405 |

| | Form 1 | Form 2 | Form 3 |
|---|---|---|---|
| new | a second kind of limit; the leaf's test of the watches on every chip with a lazy master | a word in the context, two instructions a version, a second table of helpers | a second engine: arena, tables, stack, context |
| reused | the cold path, the helper | the stepping version, its patch, its table of boundaries, its flush | `without_fast_path` |
| the runner's binary **[M]** | +53 KB | +45 KB | +45 KB |
| resident memory on `copy` **[M]** | | +0.2 MB | +0.2 MB, and 66 MB reserved |

### Where the numbers disagree with form 1
**By instructions form 1 is free, by time it isn't.** Outside `irqbench` and code in RAM it stays under 1 % of the
instructions, the bound under which it was to be the design. But CoreMark takes 3.1 % more cycles and Embench 2.4 % in
the median, `matmult-int` 8.6 %, `statemate` 5 to 7 %, and `edn` 10.3 % **[M]**, whether or not the program has a DMA.
- **Why:** the site's compare and its jump are one operation in the processor while the limit is an immediate. With the
  limit in memory they are two and a load.
- **It was measured before.** Feature 17 of memory-access had both limits in the context, and three benchmarks ran 7 to
  25 % slower than `main`, two of them still 5 and 8 % slower with everything but the write limit fixed; so feature 18
  made the limits immediates ([its spike](../../../../architecture/access-site.md#decisions),
  `specs/planned/memory-access/spikes/site-layout.md` at `53b89502d`). Nothing that mattered then differs now: the same
  site, the same processor family. What is new is what the load buys.
- **Other shapes don't help [M]:** the limit loaded into a register first, then compared, +0 to +7 % instructions and as
  many cycles; the immediates kept and the memory's host address made negative by a watch, `add rcx, [host] ; js`, +1 to
  +10 % instructions, and CoreMark 3.5 % more cycles. A register kept for a limit holds one, where the site has one per
  memory, direction, and width; and all ten that the code can map hold guest registers **[E]**.
- **Compiled only for chips with a lazy master** it costs others nothing. But the bench machine lists one from feature 7
  on, and so will every chip with a DMA; and two kinds of limit are two mechanisms.
- **The write limit's lowering** would lose its flush: `Engine::relimit` (`lib.rs:673`) would write a word. No benchmark
  would show it: `membench-code` flushes four times in its whole run and never in its window, the others never (the same
  spike).

### Also measured or rejected
- **The second engine** (form 3) saves 0.7 % against form 2 in one benchmark, `irqbench-systick-preempt`, and at most
  0.6 % in the eager kernels. It duplicates what the stepping version has: a second code for a block, its own entry, its
  own table.
- **The slow version with its fast path,** where a watch makes the memory's host address negative and each site tests
  its sign: 1.0 % less in `irqbench-systick-preempt`, up to 1.2 % more in the lazy kernels, and one mechanism more
  **[M]**. It showed with an eager DMA, whose runs end inside blocks: so the stepping version now has its inline access,
  behind one test of the context's bias ([slow-version.patch](slow-version.patch)).
- **A third version of a block,** only for watches, in the same arena. It would save stepping's rise, at the price of a
  patch site and a table of boundaries of its own; since stepping barely rises, it wasn't built **[E]**.
- **A flush per watch** costs 54 000 instructions and 14 000 for each block that runs again: `copy` takes 26 times as
  long. **A flag or the watches' hull tested at each site** costs CoreMark 9.6 and 18.9 % **[M]**.
- **Patching every immediate** grows with the code; **the route** is one table per chip type and process; **the code
  tracking** tests after a write, too late, and sees no load.

### Weighed by firmware's counts
LVGL starts 30 to 120 2D operations a second and Zephyr's copy test 16 blocks ([weights](../../dma-report.md#weights)),
and a watch stands about 1 % of LVGL's guest time **[E]**. What the core does then runs about four times slower **[E]**,
for the rest of the time as before. No firmware touches the buffer but NimBLE's CCM, so a hit's cost doesn't count.


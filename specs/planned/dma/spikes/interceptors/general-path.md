# The general path with configured ranges: what the concept costs

The evidence for [the interceptors' design](../../interceptors.md#the-spike-before-the-design): what an access on the
general path costs where a target's callback ranges are data of the bus (change A), and where each access first tests
whether an interceptor of the whole address space configured something on its page (change B). **[M]** marks what was
measured, **[E]** an estimate. The base is `0e1799ab5`. The raw numbers are in [results.txt](results.txt), the
prototypes in [ranges.patch](ranges.patch) (A) and, on top of it, [interceptors.patch](interceptors.patch) (B, and the
later forms of A). None of it is for merging.

**In short.** A as data costs a register access of the bench machine up to 6 instructions, and the register kernels 1 to
9 % of their cycles, one of them 54 %. B costs one instruction and no measurable cycles as a mark in the page table's
entry. The same mark can say that a target's ranges differ from its declaration, so that A costs nothing until a model
changes one.

## What was built
The build's variables pick the form: `SPIKE_RANGES`, `SPIKE_INTERCEPT`, and `SPIKE_INTERCEPTORS`, 0 to 2.

- **A.** The bus holds each target's ranges, initialized from `M::RANGES`. The leaf looks up the range, loads or stores
  plain bytes itself, and calls the target's function only for a callback. A call replaces a target's ranges at run
  time; a check shows that a plain register then runs a callback and the reverse **[M]**.
- **B.** The helpers, `Bus::read` and `Bus::write`, the quick access, and a master's step make the test. An access that
  meets something configured counts itself in a cold function and goes on. A check configures one page: accesses of
  these ways to it count, and those to the next page don't, but in the forms of one word; a master's step is checked for
  `word`, `byte`, `field`, and `row` **[M]**.
- **The controls.** Without a form, or with no interceptor listed, all 80 benchmarks have the base's counts to 0.01 %,
  and the prototype without a form passes the 4 983 unit tests of the five crates it touches **[M]**.

## A: the ranges as data
Host instructions of the window against the base **[M]**:

| Form | What an access does | `membench-registers`, its kernels | `sigbench` | `dmabench` | `membench-code` |
|---|---|---:|---:|---:|---:|
| `list` | scans the target's sorted list | +21.4 %, +16 to +43 % | +15.7 % | +2.8 % | +13.6 % |
| `bitmap` | tests a bit per word and direction | +23.1 %, +10 to +36 % | +18.5 % | +3.2 % | +13.6 % |
| `tag-list` | reads a byte per target and direction (all plain, all callback, mixed), then the list | +7.7 %, +3 to +9 % | +7.3 % | +1.0 % | +7.8 % |
| `tag-bitmap` | the tag, then the bit | +5.8 %, +1 to +7 % | +7.8 % | +1.2 % | +7.8 % |
| `tag` | the tag; a mixed target takes the bus's full access | +9.7 %, +5 to +11 % | +9.4 % | +1.1 % | +9.7 % |
| `bytes` | reads a byte per word and direction: 0 for plain, else the range's index plus 1 | +3.5 %, +2 to +6 % | +4.1 % | +1.0 % | +9.7 % |
| `tag-bytes` | the tag, then the byte | +3.1 %, +1 to +5 % | +5.1 % | +0.9 % | +9.7 % |
| `rows` | nothing: the declared ranges stay constants, and a target that changed its own has a second row in the table of functions, which scans the list | +0.1 %, 0 to +0.5 % | +0.5 % | +0.2 % | 0.0 % |

One access by the helper, in host instructions with the loop's share, on a test chip **[M]**:

| Register, read / write | Base | `list` | `bytes` | `tag-bytes` | `rows` | `rows`, ranges changed |
|---|---:|---:|---:|---:|---:|---:|
| a callback over the whole window | 50 / 48 | 73 / 64 | 56 / 50 | 56 / 47 | 55 / 48 | 87 / 69 |
| the first of eight callback registers | 57 / 54 | 71 / 72 | 55 / 52 | 61 / 58 | 57 / 56 | 88 / 79 |
| the last of the eight | 70 / 67 | 120 / 121 | 55 / 52 | 61 / 58 | 70 / 69 | 137 / 128 |
| a plain register after them | 68 / 73 | 120 / 129 | 58 / 63 | 63 / 68 | 68 / 77 | 133 / 133 |
| SRAM | 51 / 57 | 67 / 71 | 63 / 67 | 63 / 67 | 51 / 57 | 82 / 100 |

- **A mixed peripheral gets cheaper with `bytes`,** by 2 to 15 instructions, since today's scan compares once or twice
  per range. The bench machine doesn't show it: each of its peripherals is one callback range.
- **`rows` with the general path** as the changed target's row (`rows-general`) costs a changed target 44 to 111
  instructions more an access than the base, and saves 0.28 of the 1.75 MB **[M]**.
- **Memory.** `bytes` takes two bytes per word of a mixed window; the prototype shares one array between plain ones.
  Windows over 64 KB have only the tag.

## B: the test for an interceptor of the whole space
Instructions an access costs more with nothing configured, for a plain register and a callback alike **[M]**:

| Form | 1 listed | 2 listed | `membench-registers`, 2 listed | `sigbench` | `dmabench` | More code, 2 listed |
|---|---:|---:|---:|---:|---:|---:|
| `word`, one word for all | 2 | 2 | +2.0 % | +1.0 % | +0.6 % | 2 KB |
| `each`, a word each | as `word` | 4 | +4.0 % | +1.9 % | +1.1 % | 1 KB |
| `byte`, a table with a byte per 1 KB page, a bit each | 3 | 3 | +3.0 % | +1.4 % | +0.8 % | 1 KB |
| `byte-each`, a table each | as `byte` | 6 | +5.9 % | +2.8 % | +1.3 % | 2 KB |
| `field`, the spare bits of the route's entry | 1 | 1 | +1.0 % | +0.5 % | +0.5 % | 2 KB |
| `row`, a route of its own for a configured page | 0 | 0 | 0.0 % | 0.0 % | 0.0 % | 719 KB |

- `field` and `row` need a page table of the bus's own. The bus shares the chip type's until the first change, then
  copies it, so a bus with nothing configured keeps today's memory.
- `word` sends every access to the walk once anything is configured anywhere, so it only fits in front of another form.

## Host cycles
The placement of functions alone moves cycles: two binaries with the base's instructions differ from it by up to 9 % in
a register kernel. So each form was linked five times with its functions in a random order. The table has the median of
the five against the base's median, and their range **[M]**. Whole runs of the competitor build's ELFs, user cycles, 7
rounds, 5 for `sigbench` and `dmabench-copy` in the first two columns, interleaved, one run at a time. One binary's runs
have a quartile distance of 0.6 to 1.8 %, but 7 to 11 % in `config`.

| | Base's range | `bytes` | `bytes` and `row` | `field` | `rows` and `row` |
|---|---:|---:|---:|---:|---:|
| `membench-registers` | -0.4 to +4.1 | +7.8 [+7.3, +8.8] | +7.3 [+3.3, +8.5] | +0.1 [0.0, +4.3] | +0.9 [+0.1, +6.8] |
| `-poll-short` | -4.6 to +4.7 | +8.8 [+4.8, +9.5] | +4.9 [-0.3, +9.2] | -0.4 [-4.4, +4.4] | +0.8 [-0.2, +8.9] |
| `-timebase` | -0.3 to +2.9 | +3.8 [+3.6, +4.4] | +3.9 [+3.7, +4.0] | -0.1 [-0.1, +2.7] | +3.0 [+0.3, +3.4] |
| `-status` | -0.3 to +0.4 | +4.4 [+3.9, +4.8] | +4.5 [+4.4, +4.6] | +0.2 [-0.2, +0.6] | +0.5 [+0.2, +2.0] |
| `-items` | -0.3 to +0.6 | +4.3 [+3.9, +4.6] | +4.5 [+3.9, +4.6] | -0.3 [-0.4, +0.6] | +1.8 [+1.5, +2.3] |
| `-writes` | -0.5 to +7.1 | +1.3 [+0.5, +7.4] | +0.9 [+0.6, +8.1] | -0.5 [-7.3, +6.6] | +0.9 [+0.5, +7.2] |
| `-config` | -8.3 to +21.2 | **+54.3 [+33.5, +57.1]** | +55.8 [+39.1, +60.1] | -2.1 [-2.5, -0.4] | -1.3 [-9.2, +3.4] |
| `sigbench` | -0.6 to +2.7 | +2.4 [+1.9, +3.4] | +2.2 [+1.8, +3.0] | +0.6 [-0.2, +0.9] | +1.7 [+1.1, +3.3] |
| `dmabench-copy` | -0.6 to +4.1 | +1.1 [+0.7, +1.5] | +1.8 [+1.0, +2.2] | -0.7 [-1.1, -0.3] | +5.1 [+2.6, +6.1] |
| CoreMark | -0.1 to +0.5 | -0.1 | +0.1 | +0.1 | +0.3 |

- **`config`'s 54 % is indirect mispredictions:** 2 to 4 million in place of 0.3 to 0.6 million, at 4 % more
  instructions **[M]**. `tag-bytes` has 40 %. The kernel's stores alternate between targets at one jump, the limit that
  [the route](../../../../architecture/route.md#limits) names; why a lookup makes the processor lose it is open.
- **`row` and `rows` pay with code:** `rows` grows the runner by 1.75 MB, from 2.96 MB, and its build from 37 to 62 s of
  CPU **[M]**; the pair takes 5 % more cycles in `dmabench-copy`, which **[E]** is the code's size.

## What stays constant
- **Stays:** the windows, the layout, the tables of functions, a target's functions, the choice of a quick access, which
  reads no range, and `KEYS`'s checks of the declared ranges. A change at run time needs the same checks: sorted, apart,
  on words, and nothing past `BACKED` left plain.
- **Must read data where a target changed its ranges:** `Bus::fetch` (`fetch_at`), which refuses a read callback's
  bytes; `Map::of`, whose memories and small ranges come from `Shape::plain`, once per translator; and the routines,
  whose bounds are immediates, so that a plain register that becomes a callback must leave them.
- **Must assume the worst:** `Bus::READS_CHANGE`, a constant of the generated loads. A target that backs bytes and may
  configure a read callback counts as one that has it.
- **Changes its meaning:** `Target::read` and `Target::write`, called on every access today. With the leaf's own plain
  access 50 existing tests fail, on chips whose functions record each access or that take the RAM's callback, which the
  prototype changed. Calling the function for a plain access too, all pass **[M]**.

## Not measured
- A configured page: the walk, a fixed result, a callback, and a change's own cost. A change writes an entry per page of
  1 KB; an MPU's enable writes about 3 000 on the bench machine **[E]**.
- The recommended pair in one build. Its cost at the default is `field`'s, whose test doesn't know what its bit means; a
  changed target's access costs about what `rows-general`'s does, 44 to 111 instructions more **[E]**.
- Cycles of `list`, `word`, and `rows` alone over several placements, and of mixed peripherals, which the bench machine
  lacks.

## Recommendation
- **B: `field`.** One instruction, no cycles, no code, for six marks in all; the entry still names the target, which the
  walk needs. `row` saves the instruction for 719 KB of code.
- **A: the declared ranges stay constants of the leaf, and one more bit of `field` marks the pages of a target whose
  ranges differ from them.** A marked access leaves for the walk, which finds the range in `bytes`. So one test serves
  both changes, and a chip pays for a configured range only where a model configured one.
- **If each access must look its range up,** `bytes`: the fewest instructions, the least on mixed peripherals, one path.

## Against the concept
- "One mechanism, whose cost is paid anyway" doesn't hold for A as data: the test for interceptors costs one
  instruction, the lookup of a target's own ranges up to 9 % of the cycles of register code, and more in `config`.
- A master's wake-up takes the page table by value, and one inside an access takes the chip type's (`wake_through`).
  With a table per bus, both must read the bus's at each transfer, or a change made by a callback is missed.
- The general path routes an access again after the quick path left it, so the walk needs a rule that it runs once.

## Questions for the human
1. Is a register whose range changed often read in a loop? Then 44 to 111 instructions more are too many, and the
   targets that declare a change get a second row with `bytes`, for the code's size.
2. Does a model declare in its type that it may change its ranges? Then a chip with no such model and no interceptor
   compiles to today's code. Without the declaration every chip pays the one instruction.
3. The bound: `field` fits 1.5 % of the instructions on every benchmark, and `bytes` 12 %.

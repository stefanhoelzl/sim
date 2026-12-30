# The author's first spikes of feature 9

The three mechanisms of [the note](../../interceptors-bus.md#the-authors-first-spikes), measured before any product
code. Base `4a2cb5789`; host instructions under callgrind with the flags of `./x bench`. **[M]** measured, **[E]** an
estimate, **[U]** not verified. Throwaway code: [author-table-move.patch](author-table-move.patch), then
[author-forms.patch](author-forms.patch), run by [author-micro.sh](author-micro.sh) and
[author-measure.py](author-measure.py), which expect their programs in `target/spike/bin/`.

| Spike | Result | Target | Met |
|---|---|---|---|
| 1. one load for either table | a mapping the bus owns costs +3 an access and a branch **[M]** | +1, no branch | **no** |
| 2. `Bytes::load` and `store` | 42 and 36, a word copied 71 **[M]** | none set | builds |
| 3. the table in the agenda, nothing listed | 80 benchmarks, -0.235 % to 0 %, generated code equal **[M]** | 0.25 % | yes |

## 1. One load for either table
**It can't be built as the note says.** What `memmap2` gives an owner is a slice whose length is a value at run time
(`MmapMut`: a pointer and a length). Safe code gets the table's fixed size from it only by comparing that length, at each
access, since a reference kept beside its owner is a self-reference. The type's table needs no compare because it's
leaked, and safe code can't free what it leaked. A `Box` of the fixed size comes from the allocator, the recorded dead
end. So of "owned by the bus and freed with it", "no compare", "no `unsafe`", and "no new dependency", one has to go.

An access of SRAM by the helper, the fast path off, the loop's share included **[M]**. Each form gives the same number
with the type's table and with one of its own, so none branches on which it is:

| Form | Read | Write | Over none listed |
|---|---:|---:|---:|
| none listed | 51.4 | 57.4 | |
| `&'static` or `&'static mut`, one pointer, and the mark's test | 52.4 | 58.4 | +1 |
| `&'static [u8]` or `MmapMut`, the length compared, a branch | 54.4 | 60.4 | +3 |
| the same, the pointer picked by a conditional move, no branch | 55.4 | 61.4 | +4 |
| the type's table, and a bus's own bitmap of marks in a `Box` | 62.4 | 68.4 | +11 |

On the bench machine, the helper's test compiled in and nothing marked, windows against the base **[M]**:

| Benchmark | One pointer | The length compared |
|---|---:|---:|
| `membench-registers` | +0.99 % | +2.97 % |
| `membench-registers-writes`, its worst | +1.49 % | +4.46 % |
| `membench-code` | +0.95 % | +2.85 % |
| `membench-code-calls`, its worst | +1.17 % | +3.52 % |
| `sigbench-sampling` | +0.90 % | +2.70 % |
| `irqbench-pendsv-switch` | +0.07 % | +0.20 % |
| `dmabench-message-poll` | +0.03 % | +0.31 % |
| `coremark`, `embench-edn` | 0 % | 0 % |

These hold the route's share alone: the masters' transfers read the type's table in both. A chip that lists none keeps one
load in every form, by a constant.

### The options, for the human
| Option | An access | What it changes |
|---|---|---|
| A. The length compared | +3 | the note's target of +1 and its "no branch"; listing costs three times as much |
| B. A pool: a table is leaked once, and a dropped bus clears its marks and hands it to the next bus of its chip type | +1 | "freed with the bus": the process keeps as many tables as buses had ranges at once, each 8 MB of address space, backed where windows are; a lock at a bus's first range and at its drop |
| C. The crate `yoke`, which holds an owner beside a reference into it | +1 **[E]** | a new dependency; the `unsafe` is the crate's |
| D. A small owning type of our own with `unsafe` | +1 **[E]** | a named exception to "no `unsafe` block in `sim`" |

**Recommended: C,** since the bus still owns its mapping and frees it, and only the ban on a dependency goes; then B,
which needs none. C isn't built or measured **[U]**: the permission check of the session blocked the command that would have added the crate.
Its form is one pointer, the first row's **[E]**. B's lock and its reuse aren't built either **[U]**; its access is the
measured `&'static mut` form.

## 2. `Bytes`
It works in safe code and isn't generic over the chip, as the API asks. Two forms on the bench machine, 40 000 words of
SRAM, the loop taken off **[M]**:

| Form | Load | Store | A word copied |
|---|---:|---:|---:|
| the route's function of the target, by a function pointer | 49 | 42 | 90 |
| the targets as constant data of the chip, by the route's entry; the tree's pages by a function | 42 | 36 | 71 |

Take the second. Both answer a bus fault for a range with a callback of the direction and past the target's bytes; the
faults and the shared pages have no test yet **[U]**. What it does to the kernels, whose stand-in took the raw region, is
feature 11's to measure.

## 3. The table's move into the agenda
Every benchmark falls or stays **[M]**: `copy` -0.24 %, `2d-poll` and `2d-irq` -0.21 %, `periph` -0.19 %, `list` -0.13 %,
`message-irq` -0.09 %. So the prototype's rises of up to 1.87 % with nothing listed aren't the move's; what else they
are isn't measured **[U]**.

`Agenda::new(models)` is called by the agenda's own unit tests, which the note doesn't list as changing. They can stay
as they are where the product's constructor takes the table under another name and `new` is the tests'.

## What the feature measured
Added with the code. The human chose option A.

### An access of the core by the helper
[author-micro.rs](author-micro.rs), an example of `sim-model-bench`; the loop's share included, over none listed **[M]**:

| | Read | Write | Target |
|---|---:|---:|---:|
| SRAM, none listed | 51 | 57 | the same |
| one listed, nothing on the page | +3 | +3 | +3 |
| on a range's page, beside it | +136 | +163 | 150 |
| in the range, the catch-up empty | +145 | +173 | 170 |
| a second interceptor: met too | +38 | +38 | |
| the master's own register: no range; a range | +5; +162 | | 4; 200 |

| A change **[M]** | Instructions | Target |
|---|---:|---:|
| a range set, of 1 KB or less; of 16 KB; of 256 KB | 166; 232; 383 | 350 up to 16 KB, 1 a page more |
| two ranges set; released | 352; 367 | 750; 400 |

The two writes are over their targets. They read the route twice, each time with the compare of the length, which came
after the targets were set.
The 5 of the register holds that compare too.

### A bus's own table
The first range of a bus on a chip of six windows: 1 830 instructions, 166 for each later one; in wall time 17 µs with
the kernel's mapping and page faults, and 11 µs at the bus's drop **[M]**.

### Each rule left out
[author-leave-outs.patch](author-leave-outs.patch) leaves out one rule at a time in the enumeration **[M]**: the cells that
differ from their eager run, by family, and the simplest. The families: the table, 13 860 cells; the same with the last unit
eager, 13 860; a line of the copier's own, or of a model that it wakes, in its last unit's wake-up, 21 each; a transfer
that a line's reaction starts inside one `Bus::wake`, 616; an access in a range with a master overdue, 1 694.

| Left out | Table | Last eager | Own line | Own model | Begun by a line | Overdue | The simplest |
|---|---:|---:|---:|---:|---:|---:|---|
| none left out | 0 | 0 | 0 | 0 | 0 | 0 |  |
| an access marks its instant complete | 465 | 465 | 0 | 0 | 0 | 144 | `Started(Before) InputWrite (1, 0) Nothing` |
| in the walk | 96 | 96 | 0 | 0 | 0 | 0 | `Core InputWrite (1, 0) Nothing` |
| before a delivery | 87 | 87 | 0 | 0 | 0 | 0 | `Armed LineStop (1, 0) Nothing` |
| where it ends the run | 136 | 136 | 0 | 0 | 0 | 0 | `Started(Before) InputWrite (1, 0) Nothing` |
| on the general path | 18 | 18 | 0 | 0 | 0 | 108 | `Later Count (1, 0) Nothing` |
| each wake-up marks its slot | 3590 | 3590 | 6 | 6 | 18 | 452 | `Other(Before) InputRead (0, 1) Chained(Before)` |
| a catch-up goes by the turn | 511 | 426 | 0 | 0 | 27 | 0 | `Other(Before) InputWrite (1, 0) Nothing` |
| before the master's own wake-up | 12320 | 8616 | 17 | 17 | 318 | 1614 | `Other(Before) InputRead (0, 1) Nothing` |
| the walk before the core's and host code's access | 420 | 420 | 0 | 0 | 0 | 0 | `Core InputWrite (1, 0) Nothing` |
| the walk before a master's transfer | 3951 | 3951 | 6 | 6 | 30 | 460 | `Other(Before) InputRead (0, 1) Chained(Before)` |
| nothing calls a master's catch-up while its wake-up runs | 0 | 12320 | 21 | 21 | 0 | 0 | `Other(Before) InputRead (0, 1) Nothing` |
| before its own callbacks | 831 | 831 | 0 | 0 | 24 | 180 | `Other(Before) Count (1, 1) Nothing` |
| before its reactions | 1011 | 1011 | 0 | 0 | 24 | 0 | `Other(Before) LineStop (1, 1) Nothing` |
| Bus::wake settles | 6352 | 6352 | 7 | 7 | 0 | 808 | `Other(Before) InputRead (0, 1) Nothing` |
| wake-ups due come before the walk | 0 | 0 | 0 | 0 | 0 | 192 | `Overdue(Before) InputWrite (1, 0) Nothing` |
| a range set in a round counts in it | 0 | 0 | 0 | 0 | 18 | 0 | `Other(After) InputWrite (1, 0) Nothing` |
| the test DMA: an overlap is eager | 1525 | 1525 | 0 | 0 | 0 | 284 | `Other(Before) InputRead (0, 1) Chained(After)` |
| the test DMA: an output in a target with a model is eager | 0 | 0 | 0 | 0 | 0 | 0 |  |
| the test DMA: conflicts by the ranges | 54 | 36 | 0 | 0 | 9 | 0 | `Own(Before) InputWrite (1, 0) Nothing` |
| the test DMA: by the whole flash | 18 | 12 | 0 | 0 | 3 | 0 | `Own(Before) FlashBeside (1, 0) Nothing` |
| the test DMA: by its own target | 108 | 72 | 0 | 0 | 12 | 0 | `Own(Before) Count (1, 0) Nothing` |
| the test DMA: a stopped transfer moves nothing | 120 | 84 | 0 | 0 | 6 | 0 | `Other(Before) Stop (1, 0) Nothing` |

The one test DMA's choice without a cell, an output in a target with a model, is feature 11's to test, whose 52 pairs
the note moves there.

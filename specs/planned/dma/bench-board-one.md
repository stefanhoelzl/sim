# Feature 3c: one bench board

Status: design note; design read done, its findings and the human's answers in (2026-12-25). Milestone:
[dma](README.md). Builds on [feature 3b](membench-guest-time.md), after which every bench peripheral runs on the
guest's time and sits in its slot. No public API: the C model, its adapters, `tools/`, and `sim-model-bench` are crate
interfaces. **[U]** marks what nobody verified.

## Goal
Every bench peripheral is written one way, in C and in sim, and belongs to the board and not to a benchmark. Every
benchmark runs on the one machine with all of them. A change of structure alone. Done when:
- the C model has one state, one window, and a file per peripheral on one interface; sim has a module per peripheral;
- each peripheral has one table of hand-worked cases, one C file of them, and one Rust test module;
- [bench-board.md](../../architecture/bench-board.md) has a section per peripheral, and [the planned
  board](../bench-board.md) only what isn't built;
- no expected value, stored cycle count, rate, or ELF's loaded segments change, each shown by [its
  command](#how-each-claim-is-shown);
- `membench-registers`' mix stays under 5 % with 3b's rise, against the commit before 3b; where it can't, the author
  reports before going on;
- `./x gate` passes.

Out: any new peripheral or behavior, and the outputs that no peripheral uses yet ([what the interface leaves
ready](#what-the-interface-leaves-ready)).

## How it works
```text
 host: QEMU -icount, Renode
      │ offset, instant in instructions
      ▼
 bench_board.c: instant ──► bench cycle t ──► events up to t fire ──► the slot's read or write at t
                    the ELF's rate           next, fire: in time order       │
                                                                             ▼
      flag.c  counter.c  fifo.c  port.c (2)  timer.c (4)  converter.c  clock_block.c
```
`bench_board.c` alone converts the instant, orders the events, and finds the slot; a peripheral sees bench cycles
only. A model's event at t is visible to an access at t, as today.

### The interface in C
```c
/* bench_board.h, for a host */
struct bench_board *bench_board_create(void);
void bench_board_reset(struct bench_board *b);                      /* keeps the rate */
int bench_board_rate(struct bench_board *b, uint64_t cycles, uint64_t instructions);
int bench_board_read(struct bench_board *b, uint32_t offset, uint64_t instant, uint32_t *value);
int bench_board_write(struct bench_board *b, uint32_t offset, uint64_t instant, uint32_t value);
uint64_t bench_board_events(const struct bench_board *b, int kind);
/* bench_board_internal.h, for a peripheral; next and fire are NULL where it has no event */
struct peripheral {
    void (*reset)(void *self);
    uint32_t (*read)(struct bench_board *b, void *self, uint32_t reg, uint64_t t);
    void (*write)(struct bench_board *b, void *self, uint32_t reg, uint32_t value, uint64_t t);
    uint64_t (*next)(const struct bench_board *b, const void *self);    /* its next event's cycle */
    void (*fire)(struct bench_board *b, void *self);                    /* that event */
};
```
- **Return codes:** 0; `BENCH_BOARD_UNMAPPED` for an offset that isn't a word's or lies in an empty slot;
  `BENCH_BOARD_TIME` for an earlier bench cycle than the last access's, to any slot, since `last` is the board's;
  `BENCH_BOARD_RATE` for a rate with a 0. A refused call changes nothing.
- **The slots** are one const table: offset, `struct peripheral`, and the instance in `struct bench_board`. Its
  entries use designated initializers, since `struct peripheral` gains members with the next feature and the builds
  have `-Wextra -Werror`.
- **The next event is kept,** as `sp->next` is today (`sig_peripherals.c:572-583`, `:631`): an access compares one
  number, and the board asks every `next` again only after each event it fires and after a write to a peripheral that
  has one. A read moves no event, nor does a write to a peripheral without `next`: `CLK`'s writes act at `TIM3`'s
  update.
- **The order at one instant** is a rule of its own: the converter, then `TIM0` to `TIM3`
  (`sig_peripherals.c:561-570`). The table names it.
- **`BenchFlag`** settles its flags at its own accesses. Today `flag_at` runs at every access to the five; no read can
  tell.
- **The gate:** a timer reads its `ENR` bit from the clock block in its own `read` and `write`, in place of the
  window's test (`sig_peripherals.c:594`).

### What the peripherals share in C
The peripherals reach into each other today: `tim_fire` sets the clock block's `OVR`, starts the converter, and
switches the clock; `tim_start` writes the converter's `tim0_start`; `tim_output` reads the next timer's `CTRL` and
captures into it; a timer on the bus clock counts by `bus_count` and `bus_time`. So:
- **`bench_board_internal.h`** has `struct bench_board`, each peripheral's struct, `struct peripheral`, and the
  functions that cross files: a converter's start and origin, the clock block's switch and overrun, the bus clock's
  count and time, a timer's trigger and edge. No peripheral writes another's fields.
- **`bench_clocks.c`** has the clocks' ratios (`ratio_count`, `ratio_time`).
- **Names:** these functions aren't `static` any more and link into QEMU, which has globals such as `timer_mod`,
  `clock_set`, and `board_reset`. Every external name begins `bench_board_`; QEMU 11.1.2's sources have none. The
  `static` names stay unique across the files, since `sig_traces.c` includes them all in one unit.

### Its counterpart in sim
sim gains no mechanism: `membench`'s peripherals take the form of `sigbench`'s.

| Part | C | sim |
|---|---|---|
| reads and writes at t | `read`, `write` | the peripheral's `MemoryView` (`timer.rs:508-541`) |
| the next event | `next`, `fire` | `View::wake_at` and its `Model` (`timer.rs:222-229`, `machine.rs:570-579`) |
| an effect on another | a function between files | an `Output`, a connection, a reaction (`machine.rs:545-567`) |

`BenchFlag`, `BenchCounter`, `BenchFifo`, and `BenchPort` each become a `MemoryView` with a target of their own,
without a model or a connection, so they keep the plain leaf (`agenda.md:54-55`). `Block`, `BlockView`, and
`BlockTarget` go.

### The window, the tools, and the firmware
- **The window** and its slots are [3b's](membench-guest-time.md#the-window), and no peripheral moves. `BP_BASE`,
  `SP_BASE`, and their two sizes become one base and one size.
- **The tools** keep one fact per benchmark, whether it needs guest time, which decides its simulators and that it has
  a rate: 3b's 14 ELFs.
- **The firmware** has one header, `common/bench_regs.h`, from `bench_regs.h` and `sig_regs.h`.

## What the interface leaves ready
The next feature ([dmabench-device.md](dmabench-device.md)) adds four things, each with its first user, and changes no
signature above:
- **The next event to the host:** not the kept next event, which with a DMA is each beat, but a bound on the next rise
  of a line, never later than it: a bench cycle c, as the instruction ceil(c × instructions / cycles), the first whose
  access sees an event at c. The host sets its timer to it after each access and timer.
- **`bench_board_advance(b, instant)`:** the board brought to an instant with no register access, for the host's timer.
- **The lines' levels:** a member of `struct peripheral`; the host reads them as a word. In sim, an `Output<Level>`
  and `Line<T>` ([interrupt lines](../../architecture/interrupts.md#interrupt-lines)).
- **Bus accesses:** a function that the host gives the board, with an address and a length, called inside `fire`. In
  sim, the bus of feature 4. A beat to `BenchPort` or `BenchFifo` stays inside: it goes by the slots' table to the
  peripheral's own `read` or `write` at the beat's cycle, never by `bench_board_read`, which would move `last` and
  fire events inside an event.

Renode's time base stays `ExecutedInstructions` (`BenchPeripherals.cs:85`) until then: it differs from the virtual
time only across a sleep (`renode-interrupts.md:103-104`), and no kernel here sleeps.

## How each claim is shown
| Claim | Command |
|---|---|
| no ELF of the gate's build changes; host instructions, `generated` and `rust` | `./x bench <3b's commit>`, `[elfs]` and the numbers; `./x bench <the commit before 3b>` for the 5 % of both, all 14 ELFs |
| no ELF of the competitors' builds changes | `common.elf_hash` of the 14 ELFs in `build.elf_dir(target)` of both, before and after |
| no stored cycle, line, or event changes | the benchmark tests in `./x gate`, with `cycles.rs` and both `expected.txt` untouched |
| the rates | `uv run --no-project python -I tools/bench/rates.py`, without `--write` |
| the C code, its cases, and the traces | `./x test-tools tools/bench tools/tool`; `./x check` reaches no C code |
| the lines on QEMU with `-icount` and Renode | a one-time script over `core.measure` and the two adapters, as `reference.sig_guard` runs one ELF (`reference.py:495-510`), 5 runs of each of the 14; `./x bench-reference` itself runs at the milestone's end |
| the C model behaves alike at every rate | the differential run below |

**The differential run,** once, kept with the note's evidence: 3b's `bp_*` and `sp_*` and the new board in one driver,
the same seeded accesses over all 11 slots, refused offsets and earlier instants among them, at several of the 14
rates. It compares every value, return code, and event count. Why: a kernel's lines are the same at any rate
(`test_rates.py:1-5`), so no line shows a wrong one. The same driver times both models on one stream, which is the
competitors' cost of the table's indirect calls, **[U]** until then.

**The rate through each host:** a debug build of the model prints the bench cycle and the event counts after the mix's
window (`sig_peripherals.c:542-553`). QEMU and Renode print the same before and after, so a swap of `cycles` and
`instructions` in an adapter shows.

## Tests that change
No value changes; each edit is a move or a name. The human approves the list.

| File | What changes |
|---|---|
| `test_bench_peripherals.c`, `test_sig_peripherals.c` | split into `test_<peripheral>.c`, plus the window's and the rate's, found by a glob; every access with its cycle; offsets from the one base |
| `sig_traces.c` | includes the board's files. Its stepping and its rule for dropping a trace use `struct sp`, `sp->next`, `earliest`, `tim_next`, `adc_fire`, and `tim_fire`, and are written anew on `next` and `fire`; that `sig-traces.txt` stays byte for byte is the check |
| `peripherals/tests.rs`, `sig/tests.rs` | a module per peripheral on one harness; the cases of two peripherals go to the consumer's. A module `board/tests.rs` for what belongs to none: the trace replay, the allocation test, the narrow accesses, the empty slots, the shapes |
| `tests/unit/main.rs` | one list of 11 bases for `BLOCKS` and `SIG_BLOCKS` |
| `answers.rs`, approved after the diff read (2026-12-25) | it takes the first five of the 11 bases. Why: its claim, `Ok(None)`, is true only of peripherals that schedule nothing; the test was about those five before; and `each_dummy_window_refuses_and_the_blocks_answer` writes and reads all 11 |
| `tests/benchmarks/events.rs`, `harness.rs:113`, the doctest at `machine.rs:620-629` | `BoardEvents` and `events()` for `SigEvents` and `sig_events()` |
| `tests/benchmarks/rates.rs`, `test_rates.py` | the table's name `bench/rates.toml`; the properties `cycles` and `instructions` without `sig-` |
| `test_peripherals.py`, `test_sig_peripherals.py`, `test_sig_traces.py`, `test_qemu.py` | the compile commands, the first two merged; the guard's messages; one list of the model's files |
| comments only: `crates/sim/tests/unit/agenda.rs:5`, `edges.rs:655`, `filters.rs:243` | they cite headings of `bench-board.md` that go |

**`bench/reference/reference.json`:** 259 entries go stale, all but Unicorn's 47. They run once, at the milestone's
end, with 3b's.

## The docs
- **`bench-board.md`,** 474 lines against a file's limit of about 400, splits:
  - `bench-board.md`: the bench machine, the window, the guest's time, the clocks and the rule at an instant, the C
    model and its interface, the hosts, the Rust models, overrun, events, the connections, two changes in one wave,
    tests, limits, decisions;
  - `bench-peripherals.md`: a section per peripheral, `BenchFlag`, `BenchCounter`, `BenchFifo`, `BenchPort`, the
    timers, the converter, the clock block, each its registers, its rules, and its hand-worked cases. One notation for
    the cases, `@t`, where `membench`'s take an implicit t today.
- **Its decisions:** "A C model file and a window of their own" goes; "One bench machine for every benchmark" and "One
  QEMU device" get new words, since both name two sets of blocks.
- **Links that break:** `benchmarks.md:80` and `:220`, `specs/planned/bench-board.md:8`, and
  `bench/firmware/sigbench/README.md:30` if "Events" moves. "The guest's time" keeps its heading, so
  `benchmarks.md:304`, `:356`, and `:370` hold. `specs/README.md` and `specs/architecture/README.md` list the new
  file.
- **Headings quoted in comments:** a grep for `bench-board.md` over `crates/`, `tools/`, and `bench/`, 67
  places, as a step of its own. The link check doesn't see them.
- **`specs/planned/bench-board.md`** drops every planned offset, since `BenchDma` +0x5000, `BenchRam` +0x6000 and
  +0x7000, `BenchExtMem` +0x8000, `BenchEdge` +0x9000, `BenchClock` +0xA000, `BenchMemCtl` +0xB000, and `BenchCache`
  +0xC000 lie in the new window; `BenchDma`'s slot is 3b's, any other peripheral gets one when it is built. "Their
  clock the count of the accesses" goes. The heading of `BenchDma` loses its offset, so `dmabench-competitors.md:43`
  gets the new link.

## Risks
- **The inlining is measured** (`peripherals.rs:187-191`, `machine.rs:290-309`): a new form of the targets can lose
  it, and with it the 5 %. The author keeps the attributes that pay.
- **The order at one instant** is visible in the two open rules of `bench-board.md`, "Limits". The traces and the
  differential run are the check.

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| `bench_board.c` with `struct peripheral` and the slots' table | the states, windows, and dispatch of `bp_*` and `sp_*` |
| a view and a target per peripheral | `BenchPeripherals`, `Block`, `BlockView`, `BlockTarget`, `SigPeripherals` |

## Steps
1. The C board, a file per peripheral, its cases and traces, the hosts, and the differential run. Check:
   `./x test-tools tools/bench tools/tool`.
2. sim's modules, `board/`. Check: `./x check`, and `./x bench <3b's commit>`.
3. The one header, `bench/rates.toml`, and the names. Check: `./x check`, the ELFs' hashes, `rates.py`.
4. The docs and the headings quoted in comments.

## Decisions
The human's, 2026-12-25.
- Bench peripherals are written one way and aren't divided by benchmark. Why: one can serve several.
- No list of peripherals per benchmark. Why: every benchmark runs on the one machine with all of them.
- The peripherals keep 3b's slots. Why: this feature's test is that no ELF changes.
- The 5 % covers 3b and this feature together, on all 14 ELFs, against the commit before 3b. Why: both change the same
  targets.
- Built peripherals are described in `specs/architecture/`, a section each; the human agrees the text at the diff read.
- The architecture doc splits into `bench-board.md`, the board, its interface, its clock, and its hosts, and
  `bench-peripherals.md`, a section per peripheral with its hand-worked cases in one notation (the human,
  2026-12-25). Why: one topic per file under about 400 lines, and a new peripheral adds a section without touching
  the board's file.

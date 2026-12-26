# Feature 3d: the bench DMA on the competitors

Status: design note, design read done, its findings and the human's answers in (2026-12-25). Milestone:
[dma](README.md). Builds on [feature 3c](bench-board-one.md)'s interface, at [3b](membench-guest-time.md#the-window)'s
slots, on the guest's time. The registers are
[bench-dma.md](../../architecture/bench-dma.md). No public API: the C model, its hosts, and
`tools/` are crate interfaces, and nothing of sim changes. **[U]** marks what nobody verified. QEMU is 11.1.2's
source, Renode `renode-infrastructure` at 066a7f13c.

## Goal
The board on QEMU with `-icount` and on Renode moves guest memory itself and raises interrupts at its own instants,
also while the core sleeps. Its peripherals serve any benchmark; `dmabench` is the first. Done when:
- `BenchDma` with its 2D unit, the second `BenchFifo`, the second and third `BenchCounter`, and what `BenchFifo` and
  `BenchPort` gain are in the C board, as [bench-dma.md](../../architecture/bench-dma.md) has
  them, and pass its hand-worked cases;
- both hosts give the board a bus, a timer at its next line, and ten interrupt lines, 100 to 109;
- the [probe](#the-probe) passes on both, 5 of 5 runs each, and its numbers are in the report, the guard's cost with a
  line held high among them;
- the board counts bytes, units, and events per kind, and each channel's beats;
- `membench-registers` and `sigbench` keep their lines on both hosts, and no ELF of theirs changes;
- `bench-board.md`, `bench-peripherals.md`, `bench-dma.md`, and `bench-competitors.md` describe what is built, [the
  planned board](../bench-board.md) only what isn't, and Renode's two repositories are in `sources/manifest.toml`;
- `./x gate` passes.

Out: the kernels (3e); sim's models of all this (feature 5); channels that contend, which `BenchDma`'s don't, since
firmware's patterns are paced by peripherals. Plain QEMU and Unicorn get nothing: after 3b neither reaches the window.

## How it works
```text
 the core's access ──► bench_board_read, _write ──┐
                                                  ├─► events up to t, in order: beats, pixels, items
 the host's timer ───► bench_board_advance ───────┘      │ a beat to memory
                                                         ▼
        after each: lines ──► 10 inputs of the NVIC     the host's bus function
                    next  ──► the host's timer
```
### What the interface gains
The four things [3c names](bench-board-one.md#what-the-interface-leaves-ready); no signature of 3c changes:
```c
typedef int (*bench_board_bus)(void *host, uint32_t address, void *data, uint32_t size, int write);
typedef uint32_t (*bench_board_reach)(void *host, uint32_t address, uint32_t size, int write);
void bench_board_connect(struct bench_board *b, bench_board_bus bus, bench_board_reach reach, void *host);
int bench_board_advance(struct bench_board *b, uint64_t instant);  /* no access; BENCH_BOARD_TIME */
uint32_t bench_board_lines(const struct bench_board *b);           /* bit n: line n */
uint64_t bench_board_next(const struct bench_board *b);            /* instructions; UINT64_MAX: none */
/* struct peripheral */
    uint32_t (*lines)(const void *self);
    uint64_t (*rise)(const struct bench_board *b, const void *self); /* no later than its next rise */
```
- **`reach`** answers how many of the `size` bytes from an address on the host would take, with no access made. The
  board asks at a block's start, at a descriptor's load, and per line at a 2D start, so [an error's
  instant](../../architecture/bench-dma.md#beats) is planned as the block's end is. QEMU answers by
  `address_space_access_valid`, Renode by the bus's registrations, both **[U]**.
- **The order at one instant:** the slots' table has every peripheral's own events before `BenchDma`'s beats and
  pixels ([the rule](../../architecture/bench-board.md#the-order-at-one-instant)). An access of the core comes last, as
  today. The board judges the requests of cycle t when it leaves t, at the first access or advance with a later cycle,
  not at the end of an access or of `bench_board_advance`: another access of the core may still come at t, on Renode
  every one of the same translation block. `bench_board_next` takes the requests as they stand at t, as if judged,
  without judging them; the host asks again after each access.
- **A counter's `next`** answers only while an enabled channel waits for it. Else each wrap would be an event of the
  board, also in `membench`'s counter kernels, which today have none.
- **Two next events.** Inside, `next` is as in 3c, and each beat, pixel, and arriving item is an event of it. The host
  gets less: `bench_board_next` is the smallest `rise`, as the first instruction whose access sees that cycle, ceil(c
  x instructions / cycles). Why: at every beat the host's timer would run up to a million times a guest second.
- **`rise` is a bound,** [below](#the-bound-on-a-rise).
- **Time is converted in C alone:** instructions in, instructions out.
- **A beat inside the board** goes by the slots' table to the peripheral's own `read` or `write`, never by
  `bench_board_read`.

### The bound on a rise
`rise` lies after the current cycle and never later than the instant at which a low line can rise. A host that comes
early finds the line low and asks again. It needs no dry run of the schedule (`FAILED_APPROACHES.md`, "An unbounded
dry run of a transfer schedule"). For a channel, L is the beats to its nearest enabled flag that isn't set, or to its
planned error; b is its next beat's instant where one is scheduled, else now + 1. The bound is the later of b + 4(L -
1) and:

| Request | The second bound |
|---|---|
| software | none |
| a free place, `REQ` 3, 4 | with m = L - max(free places, 1 where a beat is scheduled) above 0: 4 after the m-th arrival from now at the wire's other end |
| an item, `REQ` 1, 2 | with m = L - max(items held, 1 where a beat is scheduled) above 0: 4 after the m-th arrival from now |
| a wrap, `REQ` 5 to 7 | with m = L - the beats left of the request - those of a held one, above 0, and j = ceil(m / (`BURST` + 1)): the j-th wrap from now + 4(m - (j - 1)(`BURST` + 1)) |

- **The m-th arrival** is known for the items on their way, whose instants are fixed, and for the source, whose items
  come each `PERIOD`. Beyond them it is the last known one plus the sender's `PERIOD` for each more. With nothing on
  its way, the count starts from b for the channel that sends, and from now + 1 for one that receives.
- **`BURST` above 0** on `REQ` 1 to 4 leaves only the first bound, since a request needs one item and moves several.
- **The idle line:** the earlier of the armed instant and the next arrival + 2 `PERIOD`s, the receiver's. An armed one
  alone isn't enough: a new item with a shorter `PERIOD` ends earlier.
- **A flag that this block has passed** counts to the next lap of a circle; in a list, the block's end comes first.
- **The 2D unit** knows the instant of its last pixel, or of the one that fails.
- **None** where only a write of the core can go on: no enable, a list that waits, a counter that is off, no channel
  that could send.
- **Two events the host always gets,** since they can move every other bound: a beat that writes `CTRL` or `PERIOD` or
  `RELOAD` of a `BenchFifo` or a `BenchCounter`, and the end of a list's block, whose next descriptor isn't read yet.

**Checked** by the stepping model of
[bench-dma.md](../../architecture/bench-dma.md#the-channels-cases): two seeds of 3 000 configurations
of up to five channels, lists, the source, the wire, counters, and errors, 1 500 cycles each, with about 225 000
accesses of the core per seed to the `BenchFifo`s and a counter, the bound asked again after each. Of their 58 903
rises none came before a bound given earlier, and no bound was at or before its own cycle. Into an empty `TX` at
`PERIOD` 64, the bound at the start is `DONE`'s own instant for every length tried: 4, 32, 72, 3 336, and 25 352 for
1, 8, 9, 60, and 404 beats. An exchange of 60 or 404 costs the host two events, one per line.

### What a core sees of memory
Registers are exact at every access. Memory isn't: the board moves the beats that are due when the core accesses it or
when its timer fires. So a core that reads a destination between the two sees older bytes than on hardware, and one
that writes a source late may still change a beat that was due. sim is exact there from feature 5 on. **The rule for
firmware on the competitors,** which [3e](dmabench-kernels.md#rules) takes:
- read a buffer behind the channel only after a read of that channel's `COUNT` or `STATUS`, or after its interrupt;
- write a source ahead of the channel only after the same.

**A refusal by state:** `reach` answers for a range as it is mapped at the block's start. A target that takes the
address and refuses the access later, by a state of its own, shows its error at the board's next advance, not at its
instant; what the beat read is then gone ([the rule](../../architecture/bench-dma.md#beats)). No target of the kernels
does. `bench-competitors.md`, "Limits", says so.

### QEMU
- **The lines:** `realize` takes the IoTKit by its type and connects inputs 68 to 77 of `EXP_IRQ`, interrupts 100 to
  109 (`mps2-tz.c:362-382`; `armsse.c:1071-1085`). No board change.
- **The bus:** the CPU's own address space, `cpu_get_address_space` of the first CPU at its Secure index
  (`system/physmem.c:814`). Not the system memory: the firmware's code at `0x1000_0000` and RAM at `0x3800_0000` are
  aliases inside the IoTKit's container alone (`armsse.c:1112-1116`; `targets/qemu-an505/memory.ld`), and system
  memory has the same bytes at `0x0000_0000` and `0x2800_0000` (`mps2-tz.c:210-248`, `:578`). An access goes with
  unspecified attributes, which the memory protection controller passes as Secure (`tz-mpc.c:455-465`), as the
  firmware is.
- **The timer** is a `QEMU_CLOCK_VIRTUAL` timer at `next`, moved only when `next` changes. Under
  `shift=0,align=off,sleep=off` the vCPU's budget ends at its deadline, and a sleeping core jumps to it ([the
  competitors](dmabench-competitors.md#on-the-competitors)).

### Renode
- **Time:** at an access `ExecutedInstructions` plus the time slept so far, which is the most that
  `machine.ElapsedVirtualTime.TimeElapsed.Ticks / 10` has been ahead of `ExecutedInstructions`. The virtual time gives
  the sleep and schedules the actions. It holds for every benchmark that uses the board. This note first had
  `cpu.SyncTime()` and the virtual time alone, which [lags at some accesses](#renodes-virtual-time-lags).
- **The timer** is `machine.ScheduleAction` at an absolute instant. An action can't be taken back (`Machine.cs:591`),
  so the adapter keeps the earliest one outstanding: where `next` moves earlier it schedules another, where it moves
  later it does nothing, and the old action finds no line and schedules anew. A counter marks an action that a reset
  or an earlier one made void.
- **The lines** are ten numbered outputs, `[0-9] -> nvic@[100-109]`.
- **The bus** is `machine.SystemBus.ReadBytes` and `WriteBytes`, called from C through a delegate that the adapter
  holds for its life.
- **The guard:** a hook before each `WFI` and `WFE` schedules one empty event an instruction after it. Without it, a
  sleep entered with the interrupt pending, or at the instant of its rise, lasts to the quantum's end, up to 10 000
  instructions. This note first had an event every 10 instructions while a line is high.

### Renode's virtual time lags
Found by the comparison of the two instants that this note asked for. `tlib_execute` runs the core in several legs
where a block that the core reaches by a direct jump doesn't fit into what is left of the quantum. It adds the earlier
legs' instructions up in a local variable, so `tlib_get_executed_instructions`, which `SyncTime` reads, doesn't count
them until the call returns (tlib at 167decf91, `exports.c`, `tlib_get_executed_instructions` and `tlib_execute`). An
access in a later leg then finds a virtual time that lies back by those instructions.

| | The virtual time alone | The instant as built |
|---|---|---|
| the 14 ELFs of the board, 0.01 to 0.1 % of the accesses of each | behind `ExecutedInstructions` by up to 166 | 0 differences |
| a loop that computes 10 to 6 000 passes between two accesses | 26 of 84 000 behind, by up to 9 999 | 0 differences |
| a line after a start that follows a computation, in the probe | up to 50 instructions early, the whole block | 0 late |

- **Its cost** is none that shows: `sigbench` takes 1.01 and `sigbench-periodic` 0.99 times the wall time of
  `ExecutedInstructions` alone, where the virtual time with its `SyncTime` took 1.09 and 1.22 (medians of 5 pairs).
- **While the core never slept,** the check is of the instant against `ExecutedInstructions`, at every access: equal, so
  the virtual time never ran ahead and no lag was taken for a sleep.
- **Across a sleep** there is no second counter of Renode's to compare with, so the firmware is the reference. The probe
  starts a block, sleeps until its line rises, executes a counted loop, and reads `UP`: that must be the start, the
  block's length, and the loop's instructions, over 2 000 lengths of both. It is, at 0.
- **The scheduled actions** are exact after a computation too. A delay counts from the same reported time that it is
  computed from, so the action stands at its absolute instant, and the core returns at the end of its block. The probe's
  600 starts around the quantum's end check it.

### The guard's cost
On Renode, wall time, medians of 5 runs on a machine in use; from the second row on, times that of no guard:

| 200 M instructions | No guard | An event every 10 while a line is high | An event at each sleep |
|---|---:|---:|---:|
| a line held high, the core awake | 0.58 s | 92.3 s, 160 times | 0.40 s against 0.38 s, 1.06 times |
| an interrupt every 1 000, the core computing | 1 | 1.52 | 1.10 |
| an interrupt every 1 000, the core asleep between | 1 | 1.33 | 1.70 |
| every 12 500, computing | 1 | 0.84 | 0.76 |
| every 12 500, asleep | 1 | 1.09 | 1.22 |

The columns of no guard and of the event every 10 have the virtual time alone as their clock. A sleeping core pays more
than before at a short period, since each `WFI` schedules two events. QEMU needs no guard, since it looks at the
interrupts before it halts the core.

**For the reference run at the milestone's end:** the guard makes Renode slower on the kernels that sleep, 1.70 times
at an interrupt every 1 000 instructions and 1.22 at every 12 500. The report says so beside Renode's numbers, since a
reader would take it for Renode's own speed.

## The probe
Firmware of its own, `bench/firmware/dmaprobe/`, with its `expected.txt`, kept: it is the test of the two hosts.
`uv run --no-project python -I tools/bench/dma_probe.py [qemu-icount|renode]` builds it through `build.link` into a
scratch directory and runs it 5 times by the adapter. The author of 3d runs it, and whoever changes a host file, the C
board, or the pin of QEMU or Renode. It is in no list of benchmarks and in no gate check, since no gate check runs a
competitor.

**Its vectors** are 110 more words in a file of their own, `bench/firmware/common/vectors_lines.c`, in the section
`.vectors`, which the linker puts behind `startup.c`'s 16 (`sections.ld`, `KEEP(*(.vectors))`). Only the probe and
`dmabench` link it, so no existing ELF changes. The script checks the word at 116 x 4.

It counts lateness as the spike's `irq.S` does: the core counts its instructions, the handler's first instruction
stores the count, and the block's length says when the line rose. An `ISB` before the start makes the start exact on
Renode. One after it ends the start's translation block, so that a line that rises soon isn't held to that block's
end, up to 502 instructions ([the spike](spikes/renode-interrupts.md#exactness)); that it does is **[U]**, and the
probe also runs the short blocks without it.

| It must show | How | Bound on QEMU, on Renode |
|---|---|---|
| the bus reaches the firmware's memory | a copy from flash to RAM and one from RAM to RAM, in its ordinary buffers; a 2D fill | the bytes |
| a line's instant, the core running | blocks of 1 to 2 048 beats, an `ISB` after the start | 0, 0 |
| the same without that `ISB` | blocks of 1 to 100 beats | 0, 502 |
| the core asleep by `WFI`, masked | the same | 0 more than the unmasking, 10 |
| the core asleep by `WFE`, `SEV` in the handler | the same | the same |
| the interrupt pending before the `WFI` or `WFE` | a block of 1 beat, under PRIMASK and unmasked | 0, 60 |
| another rate | everything again at 7 cycles per 4 instructions | within one instruction more |
| ten lines | each alone; then two that rise at one instant | each handler once, the lower first |
| a timer that moves | a second channel started with an earlier end; the first stopped, so that the end moves later | both at their instants |
| code that a beat writes | a function in RAM, called, overwritten by a copy, called again | the new result |
| SysTick beside a line | 100 ticks while blocks end | the counts of both |
| a line held high | wall time of 200 M instructions with a line up and masked, against none | no bound; the report has it |

Where QEMU isn't exact, or Renode is later than its bound, the author stops and reports.

## Risks
- **QEMU's bus from a timer's callback** and Renode's from a scheduled action, both **[U]**; so is that each drops
  translated code that a beat overwrites. The probe's first run decides them.
- **Renode with ten lines,** two pending at once, and `WFE`, none of which the spike had. Its two defects stay: a
  store that raises a line in the block of an unmasked `WFI` loses the wake, and an external line sets SysTick's
  `ENABLE`. The board's own lines rise 4 cycles after a start at the earliest; the kernels' rules cover the rest.
- **Renode's other time base** ([what it found](#renodes-virtual-time-lags)) under `sigbench`: unchanged lines
  wouldn't show an error, since its kernels print nothing that depends on the instant. So once, over each of
  `sigbench`'s ELFs, a patched adapter compares both instants at every access and reports the differences, 0 expected;
  its output goes to the evidence.
- **`rise` too late** would delay an interrupt in silence. The C test steps the board cycle by cycle beside a second
  one that jumps from bound to bound, over seeded configurations, a `PERIOD` written between and two channels on one
  `BenchFifo` among them, and compares the lines' instants. Both broke the first formulas tried here.
- **The size:** one author. If it must split, the 2D unit is the clean cut, after the channels, the hosts, and the
  probe. As planned it stays one feature.

## `membench` and `sim` under it
- **`membench`'s kernels and cases stay.** Its kernels set `BenchFifo`'s `READY`, under which the new side stands
  still; its case of `BenchFifo`'s bits has `READY` set too; `BenchCounter` gains no register; `BenchPort`'s two are
  at offsets that no case and no test of sim names. So no expected value changes, and nothing here goes to the human
  for that.
- **One test of another author changes,** approved by the human after the design read (2026-12-26): in
  `test_window.c`, the three accesses at +0xB000 and +0xE000 that expect `BENCH_BOARD_UNMAPPED` move to +0xF000. Why:
  the agreed register map fills slots 11 and 14. The claims stay, that the first address past the filled slots and an
  address that names no peripheral are refused.
- **One word of another author's text changes,** approved after the diff read (2026-12-26): the docstring of
  `test_peripherals.py` says that the board's check covers an access, no longer a write alone. No assertion changes.
- **sim until feature 5** has the old behavior: slots 11 to 14 are bus errors, and `BenchFifo` has no time.
  `bench-board.md`, "Limits", says so. No ELF of sim's list reaches the difference.

## Mechanisms, and what goes
| Added | Replaces |
|---|---|
| the bus function, `advance`, the lines, `bench_board_next` | nothing: the board acted only inside an access |
| QEMU's timer, Renode's scheduled action and guard | nothing |
| `ExecutedInstructions` with the time slept | `ExecutedInstructions` alone, for every benchmark on the board |
| the kinds of bytes, units, and events | nothing; they join `bench_board_events` |
| the draft `BenchDma` of `specs/planned/bench-board.md` | goes, with the added parts of `BenchFifo` and `BenchCounter` |

## Steps
1. `dma.c`, `dma_2d.c`, the additions to `fifo.c`, `counter.c`, `port.c`, and the interface, with `test_dma.c`,
   `test_dma_2d.c`, and the cases added to the others. The new files join the one list of the model's files, from
   which `qemu.py`, `bench_peripherals.py`, and `renode.py` build and hash. Check:
   `./x test-tools tools/bench tools/tool`.
2. The two hosts, and the probe's first run on each, before anything is polished.
3. The comparison of Renode's instants; `sigbench`'s and `membench-registers`' lines on both hosts; the whole probe
   and its numbers.
4. The docs: `bench-board.md` (the order at one instant, the lines), `bench-competitors.md` (the interface, the hosts,
   the probe, their limits), `bench-peripherals.md`, and [bench-dma.md](../../architecture/bench-dma.md)), into which
   the register specification moved, the planned board;
   [dmabench-competitors.md](dmabench-competitors.md#on-the-competitors), whose text says that nothing was built and
   holds the bullets from before the spike; `sources/manifest.toml` with `renode-infrastructure` 066a7f13c and `tlib`
   167decf91.

**Tests that decide "done":** the hand-worked cases, the bound's test, the probe, the lines of the 14 ELFs on both
hosts, `./x gate`. The seeded traces for the Rust models are feature 5's: their reader is written there, and it
decides how a trace holds memory.

**`bench/reference/reference.json`:** QEMU's and Renode's entries are stale already since 3b, and run once, at the
milestone's end.

## From feature 3c's diff read
Two rules of the built board that this feature must keep true:
- **The kept next event.** The board finds its next event anew only after a write to a peripheral that has a `next`
  of its own, and after no read: "a write to a peripheral without `next` moves no other's next event" and "a read
  changes no peripheral's next event" hold for the peripherals built. Both stop holding with a channel that waits on
  `BenchFifo`: a core's read of `RX` takes the item the channel waits for, and a write of `TX` or of `BenchCounter`
  moves a paced channel's next beat. The board finds the next event anew after such an access too; the board's
  check of the kept event fails on a peripheral that breaks the rule.
  As built, no such access moves an event, since the board judges the levels of the `BenchFifo`s when it leaves their
  cycle: the two rules hold for every peripheral, and the board's check covers reads too.
- **The order at one instant.** A slot's `order` defaults to 0, the converter's place: each slot that gains a `next`
  here (`BenchDma`, `BenchFifo`, `BenchCounter`) sets it.

## For feature 5
**A limit of the order at one instant:** one instruction can make several accesses at one instant. In sim a master
runs after the access that starts it, before the next access of a register or at the instruction's end. So a later
plain access of the same instruction, the second word of a store of several, doesn't see what the DMA did at t, and
the DMA sees that word. The C model isn't the same there: it loads the descriptor inside the write, before the second
word. No firmware can tell on `BenchDma`: at a start it only reads, and the words beside `CTRL` are registers, not
plain memory.

## Decisions
The human's, 2026-12-25.
- `dmabench`'s peripherals are the board's, at 3b's slots, usable by any benchmark; `BenchFifo`, `BenchCounter`, and
  `BenchPort` are extended, not copied. Why: one bench board.
- An event, and a unit moved, at t is visible to a core access at t, and a peripheral's own change at t to a beat at t.
  Why: it is the agenda's rule, and hardware's.
- An error's instant is planned at the block's start; a refusal by a target's state is a limit. Why: its interrupt then
  comes at its instant.
- Ten lines: eight channels, the 2D unit, the idle event.
- Renode's guard stays, its cost measured and stated. Why: without it a pending interrupt wakes the core up to 10 000
  instructions late. From 2026-12-26 only where the core falls asleep. Why: an event every 10 instructions cost 160
  times the wall time while a line stayed high, and an awake core needs none; its cost is [above](#the-guards-cost),
  and the slower sleep is accepted, stated beside Renode's numbers in the reference report.
- Renode's instant at an access is the executed instructions and the time slept (2026-12-26). Why: the virtual time
  alone differed at 0.01 to 0.1 % of the accesses, by up to a quantum; as built it differs at none.
- The board counts the bytes moved. Why: the mix's shares are bytes.
- `BenchDma`'s channels don't contend; the framework's support for DMAs whose channels do is features 5 and 7's, on a
  test DMA. Why: firmware's patterns are paced by peripherals.
- Interrupts 100 to 109 on every platform, and the register rules of
  [bench-dma.md](../../architecture/bench-dma.md#decisions).
- Built peripherals are described in `specs/architecture/`, the human agreeing the text at the diff read, in four
  files, a topic each (2026-12-26): the board, the peripherals, the bench DMA, and the board on the competitors. Why:
  two files had passed 500 lines.
- Renode's source is in the manifest. Why: this feature rests on it.
- The board counts each channel's beats beside the sum (2026-12-26). Why: feature 5c compares counts between the
  simulators, and in `periph` the endless tables' beats depend on when `main` stops them. Not the bytes: `periph` and
  `list` move words alone, so a channel's bytes are its beats times 4.
- A descriptor's status word that its target refuses by its state sets `ERR` in place of `DONE`, and a 2D address is
  taken modulo 2^32 (2026-12-26). Why: the specification left both silent, and the Rust model needs one rule. The C
  model set `DONE` beside `ERR` before; its 2D addresses were modulo 2^32 already.

# The bench board on the competitors

Crates: none (`tools/bench/`, `tools/tool/`, and the firmware `bench/firmware/dmaprobe/`)
Read first: [the bench board](bench-board.md), its window, its clock, and its order at one instant

QEMU with `-icount` and Renode present [the bench board](bench-board.md) to the firmware by one C model of it. Each host
adds to the model what a simulator alone knows: the instant of an access, a timer at the board's next instant, the
interrupt inputs, and the machine's bus. This file is the model's interface, how each host fills it, and the probe that
tests the hosts.

```text
 the core's access ──► bench_board_read, _write ──┐
                                                  ├─► events up to t, in order: beats, pixels, items
 the host's timer ───► bench_board_advance ───────┘      │ a beat to memory
                                                         ▼
        after each: lines ──► the interrupt inputs   the host's bus function
                    next  ──► the host's timer
```

## The competitors' model
The C model is `tools/bench/peripherals/bench_board.h` and the files behind it, without dependencies: one state, the
board's, one window, and a file per peripheral.

### Its interface for a host
- `bench_board_create` makes the board at reset; `bench_board_reset` puts it back at reset in place, its time at 0 and
  its rate kept (a simulator's reset of the machine); `bench_board_rate` sets [the
  rate](bench-board.md#the-guests-time), and refuses a 0 with `BENCH_BOARD_RATE`.
- `bench_board_read` and `bench_board_write` take a word's offset from the base and the access's instant in
  instructions. They return 0; `BENCH_BOARD_UNMAPPED` for an offset that isn't a word's, lies in an empty slot, or is a
  register of [the port](bench-peripherals.md#the-gpio-port) that the model leaves out; or `BENCH_BOARD_TIME` for an
  instant in an earlier bench cycle than the previous access's, to any slot. A refused access changes nothing.
- `bench_board_events` returns the count of one kind of [event](bench-board.md#events). `BENCH_BOARD_BEATS` is the
  beats of all channels, and `BENCH_BOARD_CHANNEL_BEATS(n)`, n from 0 to 7, those of the channel n, of which the first
  is the sum. A channel's count compares two simulators where the sum can't: an endless channel's beats depend on when
  the core stops it, and those of a channel with a fixed length don't. It has no bytes of its own: they're its beats
  times its `SIZE`.
- `bench_board_connect` gives the board the machine's bus, as two functions of the host. The one makes an access of 1,
  2, or 4 bytes, and says whether the bus refuses it. The other, the reach, says how many of a range's bytes the bus
  would route, without an access: the board asks it at a block's start, so that it plans [an error's
  instant](bench-dma.md#beats) as it does the block's end.
- `bench_board_advance` brings the board to an instant without an access. `bench_board_lines` is the lines' levels, and
  `bench_board_next` the instant by which the host calls `bench_board_advance` again. After every access and every
  advance the host sets its interrupt inputs to the one and its timer to the other.

### A peripheral of it
A peripheral is a `struct peripheral` of seven functions and a state in `struct bench_board`. `bench_board.c` alone
turns an instant into a bench cycle, orders the events, and finds the slot; a peripheral sees bench cycles only.

| Function | Does |
|---|---|
| `reset` | puts the state at reset |
| `read`, `write` | a register's access at the bench cycle t, up to which every event has fired |
| `next` | the cycle of the peripheral's next event |
| `fire` | that event |
| `lines` | the levels of its interrupt lines |
| `rise` | [a bound](#the-bound-on-a-lines-rise) on the cycle at which a low line of it rises next |

- **A peripheral without an event of its own** has no `next` and no `fire`: a value that depends on time is a function
  of t. So are `BenchFlag`'s, nothing of `BenchPort` depends on time, and the clock block acts inside `TIM3`'s update.
  `BenchCounter`'s registers are functions of t too, and its reload is an event only while a channel waits for it.
- **The slots** are one table: per slot the peripheral, its state, and its place in the order of events at one instant,
  the converter's before those of `TIM0` to `TIM3`, then the UARTs', and every other's before the beats and pixels of
  `BenchDma`. At one instant a UART's receiver acts before the transmitter that drives its line.
- **One kept event:** the board keeps the earliest event. An access compares its cycle with that one, and the board asks
  every `next` again only after each event it fires and after a write to a peripheral that has a `next`. A read moves no
  event, and neither does a write to a peripheral without a `next`, a rule for every peripheral: `test_events.c` checks
  it, on a build that asks after every access (`BENCH_BOARD_CHECK`).
- **A level becomes a request when the board leaves its cycle,** at the first access or advance with a later one, not
  at the end of an access or of `bench_board_advance`: another access of the core may still come at that cycle, after
  the host's timer, and on Renode every one of the same translation block. So the core's read of `RX`, which takes the
  item that a channel waits for, moves no event. `bench_board_next` takes the levels as they stand, as if judged, and
  the host asks it again after each access.
- **A beat to a register** goes by the slots' table to that peripheral's `read` or `write`.
- **What one peripheral does to another** is a function of `bench_board_internal.h`: a trigger or an edge of a timer, a
  trigger or the origin of the converter, the clock block's switch and overrun, the bus clock's count and time, a
  timer's gate, and the level of a UART's receive line. No peripheral writes the fields of another.
- **Names:** every external name begins `bench_board_`, since the model links into QEMU, which has global names of its
  own.

A peripheral joins the board by its file, its state, and its slot's line in the table, and its file joins `MODEL` of
`tools/tool/qemu.py`, the one list from which QEMU's build, the library, Renode's key, and the C tests take the model.

### The bound on a line's rise
The host doesn't stop at each beat, pixel, or item, up to a million a guest second. `bench_board_next` is the smallest
`rise`, as the first instruction whose access sees that cycle, ceil(c × instructions / cycles). A `rise` lies past the
current cycle and never later than the cycle at which a low line can rise. A host that comes early finds the line low
and asks again. It needs no dry run of the schedule (`FAILED_APPROACHES.md`, "An unbounded dry run of a transfer
schedule").

For a channel, L is the beats to its nearest flag that's clear and has its enable set, or to its planned error; b is
its next beat's cycle where one stands, now + 4 where its level is high, else now + 1. The bound is the later of
b + 4(L - 1) and:

| Request | The second bound |
|---|---|
| software | none |
| a free place, `REQ` 3, 4 | with m = L - max(free places, 1 where a beat stands) over 0: 4 after the m-th arrival from now at the wire's other end |
| an item, `REQ` 1, 2 | with m = L - max(items held, 1 where a beat stands) over 0: 4 after the m-th arrival from now |
| a wrap, `REQ` 5 to 7 | with m = L - the beats left of the request - those of a held one, over 0, and j = ceil(m / (`BURST` + 1)): the j-th wrap from now + 4(m - (j - 1)(`BURST` + 1)) |

- **The m-th arrival** has a known cycle for the items on their way and for the source, whose items come
  each `PERIOD`. Beyond them it's the last known one plus the sender's `PERIOD` for each more. With nothing on its way,
  the count starts from b for the channel that sends, and from now + 1 for one that receives.
- **A `BURST` over 0** on `REQ` 1 to 4: a request needs one item or place and moves several, so with one there the first
  bound alone holds, and with none 4L after the next arrival.
- **The idle line:** the earlier of the running idle time's end and the next arrival + 2 `PERIOD`s, the receiver's. The
  first alone isn't enough: a new item with a shorter `PERIOD` ends earlier.
- **A flag that this block has passed** counts to the next lap of a circle; in a list, the block's end comes first.
- **The 2D unit** knows the cycle of its last pixel, or of the one that fails.
- **None** where only a write of the core can go on: no enable, a list that waits, a counter that's off, no channel
  that could send.
- **Two events the host always gets,** since they can move every other bound: a beat of a channel that can write `CTRL`,
  `PERIOD`, `RELOAD`, or `STATUS` of a `BenchFifo` or a `BenchCounter`, and the end of a list's block, whose next
  descriptor isn't read yet.

An exchange of 60 or 404 bytes over the wire costs the host two events, one per line.

## The hosts
- **QEMU:** `tools/bench/peripherals/qemu-bench-peripherals.c`, GPL-2.0-or-later as QEMU's files, a `TYPE_DEVICE`
  without a bus named `bench-peripherals`, which `-device bench-peripherals` adds to `mps2-an505` with no board change.
  Its `realize` maps one region over the window; it takes aligned 4-byte accesses only, passes them to the board, and
  puts the board back at reset with the machine. An access the board refuses, and every access without `-icount`, is
  `MEMTX_DECODE_ERROR`: the core takes a BusFault, escalated to HardFault, which the trigger handler reports as a
  failure. `tools/tool/qemu.py` copies the device and the C model into the source's `hw/misc/`, lists them in its
  `meson.build`, and installs into a tree keyed by their hash, `native/qemu-<version>-bench-<hash>`, so a worktree with
  another device builds its own beside it. Without `-device` the binary behaves as the archive's, so the ISA vectors'
  QEMU oracle stays as it was.
  - **The lines:** `realize` finds the AN505's IoTKit by its type and connects the inputs 68 to 77 of its `EXP_IRQ`,
    with no board change.
  - **The bus** is the first CPU's Secure address space. Not the system memory: the firmware's code at `0x1000_0000`
    and RAM at `0x3800_0000` are aliases inside the IoTKit's container alone (`armsse.c:1112-1116`). An access has
    unspecified attributes, which the memory protection controller passes as Secure (`tz-mpc.c:455-465`), as the
    firmware is. The reach is `address_space_access_valid`. A write drops the translated code it changes.
  - **The timer** is a `QEMU_CLOCK_VIRTUAL` timer, moved only when the board's next instant changes. Under
    `shift=0,align=off,sleep=off` the budget of the vCPU ends at its deadline, and a sleeping core jumps to it, so a
    line's interrupt comes at its instruction.
- **Renode:** `tools/bench/peripherals/BenchPeripherals.cs`, one `IDoubleWordPeripheral` over the window that holds no
  behavior: its constructor calls `bench_board_create`, `bench_board_rate`, and `bench_board_connect` through
  P/Invoke, its `Reset` calls `bench_board_reset`, and `ReadDoubleWord` and `WriteDoubleWord` pass their offset and
  instant to the board. The library `libbench_peripherals.so` (`tools/tool/bench_peripherals.py`) holds the C model,
  built with the host's `cc` into a directory keyed by its hash; `tools/bench/sims/renode.py` puts it on the library
  path, includes the `.cs` in each run's `.resc`, adds the peripheral at the base, and hashes the `.cs`, the model,
  and the library into its key. A refused access logs an error and pauses the machine, so the run never reaches `BKPT
  #0` and fails. Renode ignores a narrower access, which never reaches a double-word peripheral.
  - **The lines** are ten numbered outputs, `[0-9] -> nvic@[100-109]`.
  - **The bus** is `machine.SystemBus.ReadBytes` and `WriteBytes`, and the reach the ranges of the peripherals
    registered there. A write drops the translated code it changes.
  - **The time** is the executed instructions and the time slept, each instruction 10 ns, both from 0 at a machine's
    reset. The time slept is the most that the machine's virtual time has been ahead of the executed instructions,
    read at each wake (`AddHookAtWfiStateChange`) and after each `WFI` and `WFE`, where the CPU has reported all it
    executed. The virtual time alone isn't exact at an access: `tlib_execute` can run the core in several legs, and it
    keeps the instructions of the earlier ones in a local variable, which `SyncTime` can't see until the call returns
    (`tlib` `167decf91`, `exports.c`). An access in the last instructions of a quantum, in a block that the core
    reaches by a direct jump, then finds a virtual time that lags by up to a quantum.
  - **The timer** is `machine.ScheduleAction` at an absolute instant, at which Renode ends the core's block. Renode
    takes no action back, so the earliest one stays outstanding: an earlier instant schedules another and makes it
    void by a number, a later one does nothing, and the old action finds no line and schedules anew.
  - **The guard:** from a `WFI` or a `WFE` Renode's core skips to the next event of the clock or to the end of the
    quantum, 10 000 instructions, and looks at its interrupts only then. So a sleep entered with the interrupt
    pending, or at the very instant of its rise, would last that long. A hook before each `WFI` and `WFE`
    (`AddPreOpcodeExecutionHook`, on their 16-bit encodings) schedules one empty event an instruction after it, which
    ends the first skip; each later one ends at an event that raises a line. A core that's awake costs nothing,
    whatever its lines. QEMU needs no guard: it looks at the interrupts before it halts the core.
- **Unicorn:** `tools/bench/unicorn/run.c` maps no bench window: an access there finds no memory and ends the run.

## The probe
`bench/firmware/dmaprobe/` is the test of the two hosts: whether each raises the lines at their instants, lets the
board move the machine's memory, and wakes a sleeping core. `uv run --no-project python -I tools/bench/dma_probe.py
[qemu-icount|renode]` builds it and runs it 5 times by the adapters, at the rates 1 to 1 and 7 to 4, and once more at
1 to 1 after a reset of the machine that the firmware makes, the board in the middle of its work. Its lines must be
those of its `expected.txt`, and its measured numbers the same in every run. It runs after a change of a host file, of
the C model, or of the pin of QEMU or Renode; it's in no list of benchmarks and in no gate check, since no gate check
runs a competitor.

The core counts its instructions from a start to the handler's first one, and reads `BenchCounter`'s `UP`. An `ISB`
before the start makes its instant exact on Renode, and one after it ends the start's block. How late the handler may
be, in instructions, one more either way at the second rate:

| The core | QEMU | Renode |
|---|---|---|
| runs, also after a long computation, or sleeps by `WFI` or `WFE` | 0 | 0 |
| falls asleep around the rise, or masked after it | 0 | 2 |
| runs, and the line rises in the start's own block | 0 | 502, the rest of the block |
| has the interrupt pending before an unmasked `WFI` or `WFE` | 0 | 22, the rest of the case's block |

It also checks a copy from flash and from RAM, a 2D fill, an error's instant, each line alone and two at one instant,
the time after a sleep against the core's own count, a timer that moves both ways, code that a beat overwrites, and
SysTick beside the lines. Apart from these it measures what a line held high costs: 1.06 times the wall time of 200 M
instructions on each host, within the runs' spread. A `WFE` under PRIMASK isn't among the cases: an interrupt that
PRIMASK masks doesn't end it without SEVONPEND (DDI0553 rB.z §B2.1.1 p.63).

## Limits
- **A refusal by a target's state:** the reach answers for a range by the routes at the block's start. A target that
  takes the address and refuses the access later shows its error at the board's next advance, not at its instant; what
  the beat read is then gone. That holds on QEMU. The bus of Renode reports no refusal, so there such an access counts
  as taken, and the reach doesn't tell a write from a read, so a range that takes no write shows no error either. A
  [status word refused at a block's end](bench-dma.md#lists) falls under it too, which QEMU can report and Renode can't.
- **Flash is plain memory on both hosts:** the AN505 has RAM where its firmware's code lies, and Renode's `flash` is a
  `MappedMemory`. So a master's write there changes the word without an error, which the probe prints.
- **Renode is slower on firmware that sleeps,** by the guard and the wake's measurement: an interrupt every 1 000
  instructions with a `WFI` between took 1.70 times the wall time of no guard, and every 12 500 took 1.22 times. A
  comparison of wall times that has such a kernel says so beside Renode's numbers.
- **The guard's hook sees 16-bit encodings alone:** a `WFI.W` or a `WFE.W` sleeps unguarded on Renode, up to 10 000
  instructions late with the interrupt pending. Its slept time still counts, and no compiler or kernel makes one.
- **Two defects of Renode** stay, which no guard closes. A store that raises a line at once in the translation block
  of an unmasked `WFI` loses the wake: the core sleeps in the handler. A start that the board refuses does so, and an
  enable set over a flag that's up; every other line rises 4 cycles after its store at the earliest. So firmware puts
  an `ISB` between such a store and an unmasked `WFI` or `WFE`, or sleeps with PRIMASK set. And raising an external
  line sets SysTick's `ENABLE`.

## Decisions
- One C model for every competitor; Renode calls it through P/Invoke, with no C# copy of the behavior. Why: one model
  of the behavior on the competitors, and the Rust models are the independent check.
- One QEMU device, `bench-peripherals`, over the window and the one board, in a tree keyed by the device's and the
  model's hash, built in a throwaway tree; without `-icount` the window answers a bus error, and `./x bench-reference`
  checks that once per command, never a tool test. Why: a kept tree is state that can go stale, and a worktree with
  another device never rebuilds the tree of another worktree in the shared cache; both competitors, QEMU and Renode,
  then have one shape, and no tool test runs a competitor.
- Renode's guard is an event at each `WFI` and `WFE`, not one every 10 instructions while a line is high. Why: without a
  guard a pending interrupt wakes the core up to 10 000 instructions late, and only a core that falls asleep needs one;
  the other form cost 160 times the wall time while a line stayed high.
- Renode's time is the executed instructions and the time slept. Why: `ExecutedInstructions` alone stands still while
  the core sleeps, so a transfer would never end, and the virtual time alone lags at some accesses, by up to a
  quantum.
- Renode runs `sigbench` at its default block size with the block-start instant; QEMU `-icount` is the exact
  oracle. Why: exact instants need block size 1, which slows Renode 1.46 times, and the speed comparison needs only like
  work per event.

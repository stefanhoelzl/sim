# Feature 3a: the bench DMA on the competitors

Status: design note, drafted by the lead (2026-12-25). Milestone: [dma](README.md). No public API: the C model, its
adapters, and `tools/` are crate interfaces of the benchmark tools. Nothing of sim. It builds on
[the study's kernels and device](dmabench-competitors.md) and on [the Renode spike](spikes/renode-interrupts.md).

## Goal
The competitors' bench device today answers register accesses and nothing else
([the competitors](../../architecture/bench-board.md#the-competitors)). `dmabench` needs a device that moves guest
memory itself and raises interrupts at its own instants, also while the core sleeps. This feature builds that device
once, as a C model that QEMU with `-icount` and Renode host, before any kernel exists. Done when:
- `BenchDma` is in the C model as [the study's verdict](dmabench-competitors.md#benchdmas-registers) has it: eight
  channels with a line each, an enable per flag, `MARK`, `COUNT` as progress, bursts of N beats into one address,
  circular blocks, descriptor lists with an owner bit, a request from a sink with space, and the 2D unit (fill,
  blend with alpha and conversion, copy with line offsets) with the ninth line;
- `BenchFifo` has its idle flag and the tenth line, a second instance sits at the first one's wire, and `BenchPort`
  has the burst register over `CFG0` to `CFG3` ([its registers](dmabench-competitors.md#benchfifos-registers));
- the model tells its host three things beside its reads and writes: the instant of its next event, its lines'
  levels, and its bus accesses, which the host carries out on guest memory;
- on QEMU the device drives ten of the AN505's free `EXP_IRQ` inputs and arms a virtual-clock timer at the model's
  next event; on Renode it has ten numbered outputs into the NVIC, the virtual time as its time base, events by
  `ScheduleAction` at absolute instants, and the spike's guard while a line is set;
- the model's own tests pass: hand-worked cases per mechanism, as the bench blocks have
  ([hand-worked cases](../../architecture/bench-board.md#the-bench-blocks-hand-worked-cases)), run against the C model
  alone and through each host by a probe firmware that takes an interrupt asleep and awake, reads a buffer the device
  wrote, and prints what the counts fix; QEMU's and Renode's lines agree, 5 of 5 runs each;
- [specs/planned/bench-board.md](../bench-board.md) describes the device as built, and Renode's source at the pinned
  version is in `sources/manifest.toml`;
- `membench` and `sigbench` keep their output on both competitors, and `./x gate` passes.

Out: the kernels and their expected lines (feature 3b); sim's Rust model (feature 5); plain QEMU and Unicorn, which
have no guest time and don't run `dmabench`.

## How it works
```text
 a register access ─┐                                  ┌─► lines' levels ──► host: 10 interrupt outputs
                    ├─► host brings the model to now ──┼─► bus accesses ───► host: reads and writes guest memory
 the host's timer ──┘   (bench cycles from guest time) └─► next event ─────► host: timer at that instant
```
- **One model, two hosts.** The model keeps no host type: it takes the instant in bench cycles and three callbacks.
  After each access and each timer the host brings the model to the instant, carries out its bus accesses, sets the
  lines, and moves its timer.
- **The time base** is the guest's time on both hosts, as `sigbench`'s
  ([the guest's time](../../architecture/bench-board.md#the-guests-time)); on Renode it changes from
  `ExecutedInstructions` to `SyncTime` with the elapsed virtual time, which goes on while the core sleeps.
- **A beat is an access at its instant.** The model moves the beats due up to the instant, in order, so a core read
  behind a ring's count or of a packet's head sees what a real DMA has written by then.
- **Renode's guard:** while a line is set, an empty event every 10 instructions, so that a `WFI` entered with the
  interrupt pending wakes within 10 instructions and not at the quantum's end. Its cost, 15 to 34 % of wall time on
  interrupt-heavy loops, is stated beside Renode's numbers.

## Risks
- QEMU's part is read from its source, not built: the `EXP_IRQ` inputs from the device's `realize`
  (`dmabench-competitors.md`, "On the competitors"), and the timer's exactness under `-icount`. The probe firmware
  decides both first; where QEMU isn't exact, the author stops and reports.
- The spike measured one line. Ten lines, and a device that writes guest memory from a scheduled action, are
  unmeasured on Renode; the probe covers both.
- Renode's two defects ([the spike](spikes/renode-interrupts.md)): a store that raises a line with an unmasked `WFI`
  in the same block, and SysTick's enable bit set by an external interrupt. The probe sleeps with PRIMASK set and
  checks no SysTick state, and feature 3b's kernels keep both rules.
- The hash of the QEMU tree and the C model's library changes, so every QEMU and Renode entry of
  `bench/reference/reference.json` is stale until the run before the merge.
- The model is large for one file: the DMA and the 2D unit get files of their own beside `bench_peripherals.c`.

## Mechanisms it adds, each with what it replaces
The model's three callbacks and its next event: nothing, today's model has neither. Renode's time base by `SyncTime`:
`ExecutedInstructions`, for both benchmarks' windows, with `sigbench`'s expected lines unchanged as the test. The
draft `BenchDma` of bench-board.md: replaced by the built one.

## Tests that decide "done"
The C model's unit tests (`tools/bench/peripherals/test_*.c`, run by `./x test-tools`); the probe firmware's lines on
both hosts; `sigbench`'s and `membench-registers`' expected lines on both, unchanged; `./x gate`.

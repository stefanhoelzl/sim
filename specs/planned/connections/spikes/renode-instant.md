# Spike: the instant of a bus access on Renode

Status: a spike for [sigbench-competitors.md](../sigbench-competitors.md), feature 2's design note, about its
[time base](../sigbench-competitors.md#the-time-base) and memory-access's open BP-Q1
([bench-peripherals.md](../../memory-access/spikes/bench-peripherals.md#4-open-points)). Study code:
[renode-instant/](renode-instant/). Nothing in `env/`, `tools/`, or `./x` changed.

## Question
Can a Renode 1.17.0 peripheral in C#, as `tools/bench/peripherals/BenchPeripherals.cs`, take each bus access's instant
from the guest's time, deterministically and exactly per instruction? A review found that Renode's
`ElapsedVirtualTime` advances one quantum at a time, so a read in the middle of a quantum can see frozen time.

## Short answer
- **Yes, with `cpu MaximumBlockSize 1`.** With one instruction per translation block, both `cpu.ExecutedInstructions`
  and `machine.ElapsedVirtualTime` after `cpu.SyncTime()` step by exactly the instructions between two accesses: all
  2 020 008 steps of every run, in 5 of 5 identical runs each, at a quantum of 10 µs, 100 µs (the default), and 1 ms.
- **Without it, no API is exact.** The instruction counter, and so the synced time, is the count at the start of the
  access's translation block: an access later in a block sees the instructions before it in that block as not yet
  executed. Without `SyncTime`, every time API is frozen for a whole quantum (10 000 instructions).
- **The platform:** the STM32L552's CPU sets no `PerformanceInMips`, so Renode's default of 100 holds. One instruction
  is 10 ns of virtual time; `TimeInterval` has 1 ns ticks; the default quantum is 100 µs, 10 000 instructions.
- **The cost**, against the same firmware with the peripheral reading nothing, at the default block size (median of
  5 runs, a loaded machine): `SyncTime` and `ElapsedVirtualTime` add 0.49 µs per access to the peripheral's 1.29 µs
  at block size 1, and block size 1 makes code without accesses 2.6 times slower. On this firmware's mix the
  total is 1.46 times the baseline; `ExecutedInstructions` alone, 1.24 times.
- **The API to use:** `cpu MaximumBlockSize 1` in the `.resc`, and per access `cpu.SyncTime()` then
  `machine.ElapsedVirtualTime.TimeElapsed.Ticks` (ns), divided by 10 for the instruction instant
  ([Answer](#answer)).

## Setup
```text
 instant.S ──► accesses at 0x4041_0000, each with its expected distance in instructions
                                   │
                                   ▼
             InstantProbe.cs: per access, the candidates; checks each step against the distance
                                   │
                                   ▼
             report.txt: matches and misses per candidate, a hash of every record, two host-time segments
```
- **Firmware,** [instant.S](renode-instant/instant.S) with [instant.ld](renode-instant/instant.ld), built with the
  pinned `arm-none-eabi-gcc` for the Cortex-M33 at the L552's flash and SRAM1. Each access carries its distance from
  the previous one: a write in its value, a read in its offset (`0x100 + 4 * distance`). The accesses: straight-line
  `NOP` runs of 10, 100, 500, and 3000 between writes and reads, two back-to-back reads, a loop of 20 000 writes 8
  instructions apart, a gap of 200 010 instructions without access, then the access segment, a loop of 1 000 000
  rounds with a write and a read 3 and 4 instructions apart. A write to offset 8 ends the access segment; the compute
  segment follows, 32 M instructions of ALU code in 32-instruction blocks without an access; a write to offset 4
  ends the run. The whole run is 2 020 010 accesses and 39.4 M instructions.
- **Peripheral,** [InstantProbe.cs](renode-instant/InstantProbe.cs), at `0x4041_0000`, `+0x10000`, compiled by
  Renode at its start as `BenchPeripherals.cs`. Per access it reads what `$RI_MODE` names:

  | Mode | Reads per access |
  |---|---|
  | `none` | nothing: the baseline, the peripheral's own bookkeeping only |
  | `instr` | `cpu.ExecutedInstructions` |
  | `sync` | `cpu.SyncTime()`, then `machine.ElapsedVirtualTime.TimeElapsed.Ticks` |
  | `nosync` | `ExecutedInstructions`, `GetCurrentInstructionsCount()`, `ElapsedCycles`, `machine.ElapsedVirtualTime`, `machine.LocalTimeSource.ElapsedVirtualTime`, `machine.ClockSource.CurrentValue`, `PC` |
  | `syncall` | `cpu.SyncTime()`, then the same |
  | `hook` | a block-begin hook (`SetHookAtBlockBegin(Action<ulong, uint>)`) keeps the block's start address and its `ExecutedInstructions`; an access adds the Thumb instructions from the block's start to its `PC` |

  The check: an instruction count steps by the distance, a time by distance × 10 ns. The peripheral times two host
  segments with a `Stopwatch`: the access segment, first access to the lap write, and the compute segment, lap to
  end.
- **Platform:** `bench/firmware/targets/renode-l552/stm32l552-bench.repl` and `SetGlobalAdvanceImmediately true`, as
  `tools/bench/sims/renode.py` runs it, without GDB.
- **Driver,** [run.py](renode-instant/run.py): builds the ELF, starts Renode per run, waits for the report, and kills
  the Renode it started by its PID. `Emulator.Exit()` from the peripheral never returned, and Renode ignored SIGTERM
  afterwards, so the probe pauses the emulation and the driver ends the process.

```sh
uv run --no-project python -I specs/planned/connections/spikes/renode-instant/run.py target/renode-instant MODE \
    [--runs 5] [--block-size 1] [--quantum SECONDS]
```

## Results
Every run ended at the firmware's end write; no fault.

### Exactness and repeatability
A step is one access's candidate minus the previous access's; 2 020 008 accesses have an expected distance.

| Mode | Block size | Quantum | Runs, hashes | Exact steps |
|---|---|---|---|---|
| `nosync` | 10 000 (default) | 100 µs | 1 | `ExecutedInstructions`, `GetCurrentInstructionsCount`: 20 398; every time API and `ElapsedCycles`: 0 |
| `syncall` | default | 100 µs | 5, one hash | every candidate: about 20 166 to 20 398, 1 % |
| `syncall` | 1 | 100 µs | 5, one hash | every candidate: all 2 020 008 |
| `instr` | 1 | 100 µs | 5, one hash | `ExecutedInstructions`: all |
| `sync` | 1 | 100 µs | 5, one hash | `machine.ElapsedVirtualTime`: all |
| `sync` | 1 | 10 µs, 1 ms | 1 each, the 100 µs runs' hash | `machine.ElapsedVirtualTime`: all |
| `hook` | default | 100 µs | 5, `instr`'s hash | the computed count: all |

What the misses look like (records of the `nosync` and `syncall` runs at the default block size):
- **Without `SyncTime`,** the time APIs and `ElapsedCycles` stay at 0 for the first 10 000 instructions and then
  move in steps of 100 µs, the quantum: the 8-instruction loop's writes all read 1 600 000 ns, then 3 600 000 ns
  after the gap. The reviewer's finding holds.
- **With `SyncTime`,** the time equals `ExecutedInstructions` × 10 ns at every access, and `ExecutedInstructions` is
  the count at the start of the current block. The first five accesses, all in one block, read 0, 0, 0, 0, then 476
  for an expected 501. In the access segment's loop, the write and the read share one block: the read sees +0 for 4,
  and the next write +7 for 3. Only the accesses that start a block, as loop 1's writes, step exactly.
- **`PC`** is the access's own address in every record, so the CPU state is exact inside a block; only the count is
  not.

### Cost
Medians of 5 runs, in seconds of host time. The machine ran other work at a load of about 26 on 16 threads, so a
single run varies by up to 50 %; the medians are rough. Per access: the access segment over its 2 020 008 accesses.

| Mode | Block size | Access segment | Per access | Compute segment (32 M instructions) | Both | Against `none` |
|---|---|---:|---:|---:|---:|---:|
| `none` | default | 2.536 | 1.26 µs | 0.088 | 2.62 | 1.00 |
| `none` | 1 | 2.613 | 1.29 µs | 0.225 | 2.84 | 1.08 |
| `instr` | 1 | 3.014 | 1.49 µs | 0.242 | 3.26 | 1.24 |
| `sync` | 1 | 3.597 | 1.78 µs | 0.236 | 3.83 | 1.46 |
| `syncall` | 1 | 5.309 | 2.63 µs | 0.306 | 5.62 | 2.14 |
| `hook` | default | 6.896 | 3.41 µs | 0.460 | 7.36 | 2.80 |

- **Block size 1** costs code without accesses 2.6 times (0.088 s to 0.225 s, 2.7 ns to 7.0 ns per instruction).
  In the access segment the peripheral's own cost hides it.
- **`SyncTime` and `ElapsedVirtualTime`** add 0.49 µs per access over `none` at block size 1; `ExecutedInstructions`
  alone 0.20 µs.
- **The quantum** changes neither the exactness nor, within the noise, the cost: `sync` at 10 µs and 1 ms gave the
  hash of 100 µs.
- **The hook** is exact at the default block size but costs more than block size 1: a managed call per block, and a
  walk over the block's instructions per access.

## Answer
Renode gives an exact, repeatable instant per access only with `cpu MaximumBlockSize 1`. With it:
- `cpu.SyncTime()` then `machine.ElapsedVirtualTime.TimeElapsed.Ticks` is the virtual time in ns, 10 ns per
  instruction at the L552's default 100 MIPS; the instruction instant is the ticks divided by 10.
- `cpu.ExecutedInstructions` alone gives the same instants, cheaper, but counts only executed instructions.

**The API to use is `SyncTime` and `ElapsedVirtualTime`,** since the guest's time is the virtual clock, as QEMU's
under `-icount`: if a kernel sleeps in `WFI`, the virtual time moves on and the instruction count doesn't. This
spike's firmware never sleeps, so the time in a `WFI` stays unmeasured; the feature's author checks it before
relying on it. The peripheral gets the CPU with `machine.SystemBus.TryGetCurrentCPU` and casts it to
`TranslationCPU`; the `.resc` adds `cpu MaximumBlockSize 1` after the platform. The quantum stays at its default.

The price is about 1.5 times Renode's wall time on a firmware of this mix, more on code with fewer accesses, up to
2.6 times on code without any. A sigbench window on Renode then measures Renode with block size 1, a setting its
other benchmarks don't use; sigbench-competitors.md records that.

## Open points
- RI-Q1: virtual time across a `WFI` with `SetGlobalAdvanceImmediately true`, and whether `SyncTime` and
  `ElapsedVirtualTime` stay exact after a wake by an interrupt.
- RI-Q2: the costs on a quiet machine.
- RI-Q3: `Emulator.Exit()` from a peripheral never returned; the competitor runs end through GDB's `monitor quit`, so
  only a spike driver meets it.

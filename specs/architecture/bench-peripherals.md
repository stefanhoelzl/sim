# The bench peripherals

Crates: `sim-model-bench`
Read first: [the bench board](bench-board.md), their window, their clock, and their two models

The bench peripherals are the test hardware of [the bench board](bench-board.md): each holds exactly the register
behavior that a kernel of [the benchmarks](benchmarks.md) needs, and any benchmark may use any of them. This file is
their one specification: a section per peripheral, with its registers, its rules, and its hand-worked cases, which the C
model and the Rust models both keep. `BenchFlag`, `BenchCounter`, `BenchFifo`, and the two `BenchPort`s serve the
kernels of [`membench-registers`](benchmarks.md#membench), which poll a flag, read a time base, re-read a status
register, move items through a FIFO, stream set and clear writes, and reprogram a port; the four timers, the converter,
and the clock block serve [`sigbench`](benchmarks.md#sigbench), whose kernels poll their signals.

```text
 BenchFlag   BenchCounter   BenchFifo   BenchPort x 2      no connection: a function of the access's instant

 TIM0 ──update, output──► TIM1 ──update, output──► TIM2 ──update, output──► TIM3
  │ update, start                                                            │ update
  ▼                                                                          ▼
 ADC                         CLK ──bus clock, a gate each──► TIM0 to TIM3    CLK: the switch
```

`TIM0` to `TIM3` are the timers, `ADC` is the converter, and `CLK` is the clock block; [the
connections](bench-board.md#the-connections) lists each arrow.

## The rules of every peripheral
- A register is a 32-bit word. An offset inside a slot that names no register reads 0 and ignores a write.
- Every register reads 0 at reset, but those that a section names.
- Each access happens at the bench cycle t of its instant ([the guest's time](bench-board.md#the-guests-time)). Every
  rule below reads its time as t, and an access at t sees what happens at t ([one
  instant](bench-board.md#time-and-clocks)).

### The hand-worked cases
Each case starts at reset, the C model at a rate of 1 to 1. `@t W r v` writes v to the register r at the instant t, and
`@t R r` reads it; `x n` makes an access n times. A read's expected value stands in the last
column, in the order of the reads. A case of two peripherals stands at the one that consumes the other's signal, and the
cases that belong to none are [the window's](bench-board.md#the-windows-hand-worked-cases).
`tools/bench/peripherals/test_<peripheral>.c` checks each case against the C model, and `sim-model-bench`'s
`board/tests/<peripheral>.rs` against the Rust models.

## `BenchFlag`
Slot 0, +0x0000. Registers: +0x00 `CTRL`, +0x04 `START`, +0x08 `DELAY`, +0x0C `STATUS`, +0x10 `DATA`.
- `CTRL` keeps bit 0 (`IE`, which acts on nothing), `DATA` 32 bits, `DELAY` bits 24:0; `START` reads 0.
- `STATUS`: bit 0 `F` and bits 15:8 `AUX`, eight flags that set with `F`. A `START` at t clears all nine and sets them
  for every access at t + `DELAY` or later, the `DELAY` of that moment: a read at exactly t + `DELAY` sees them set,
  and `DELAY` 0 sets them at the `START` itself. A `START` while they're pending moves the moment.
- A write to `STATUS` clears the written bits already set (W1C); a bit not yet set stays pending.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@0 R` each register, a cycle apart | 0 each |
| `F` at `START` plus `DELAY` | `@0 W DELAY 3`, `@1 W START 0`, `@2 R STATUS`, `@3 R STATUS`, `@4 R STATUS` | 0, 0, `0xFF01` |
| `DELAY` 0 | `@0 W START 0`, `@1 R STATUS` | `0xFF01` |
| a W1C before `F` sets | `@0 W DELAY 3`, `@1 W START 0`, `@2 W STATUS 1`, `@3 R STATUS`, `@4 R STATUS` | 0, `0xFF01` |
| a W1C after `F` sets | `@0 W START 0`, `@1 W STATUS 0x101`, `@2 R STATUS` | `0xFE00` |
| a `START` while pending | `@0 W DELAY 2`, `@1 W START 0`, `@2 W START 0`, `@3 R STATUS`, `@4 R STATUS` | 0, `0xFF01` |
| `BenchFlag`'s bits | `@0 W CTRL 0xFFFF_FFFF`, `@1 R CTRL`, `@2 W DELAY 0xFFFF_FFFF`, `@3 R DELAY`, `@4 W DATA 0x1234_5678`, `@5 R DATA`, `@6 R START` | 1, `0x01FF_FFFF`, `0x1234_5678`, 0 |

## `BenchCounter`
Slot 1, +0x1000. Registers: +0x00 `CTRL`, +0x04 `RELOAD`, +0x08 `VALUE`, +0x0C `STATUS`, +0x10 `UP`.
- `CTRL` keeps bits 1:0: bit 0 `EN`, bit 1 `IE`, which acts on nothing.
- A restart happens at a write of `RELOAD` and at a `CTRL` write that sets `EN` from clear; a restart at w sets
  `VALUE` to `RELOAD` and clears `WRAP`.
- While `EN`, a read at t sees n = t - w steps since the restart: `VALUE` is `RELOAD` - (n mod (`RELOAD` + 1)), and a
  reload happens at each n that's a multiple of `RELOAD` + 1 greater than 0.
- A `CTRL` write that clears `EN` holds `VALUE`, and `WRAP`, at their values then; any other `CTRL` write leaves the
  counting alone.
- `STATUS` bit 0 `WRAP` reads 1 when a reload happened since the restart or since the last `STATUS` read that returned
  it set, however many; that read clears it.
- `UP` is t modulo 2^32.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@5 R CTRL`, `@6 R RELOAD`, `@7 R VALUE`, `@8 R STATUS`, `@9 R UP` | 0, 0, 0, 0, 9 |
| a reload, `WRAP` read once | `@0 W RELOAD 2`, `@1 W CTRL 1`, `@2 R VALUE`, `@3 R VALUE`, `@4 R VALUE`, `@5 R STATUS`, `@6 R STATUS` | 1, 0, 2, 1, 0 |
| two reloads, one `WRAP` read | `@0 W RELOAD 1`, `@1 W CTRL 1`, `@2 R VALUE`, `@3 R VALUE`, `@4 R VALUE`, `@5 R STATUS`, `@6 R STATUS` | 0, 1, 0, 1, 0 |
| a `RELOAD` write restarts and clears `WRAP` | `@0 W RELOAD 1`, `@1 W CTRL 1`, `@2 R VALUE`, `@3 R VALUE`, `@4 W RELOAD 5`, `@5 R STATUS`, `@6 R VALUE` | 0, 1, 0, 3 |
| `EN` held, set, and other `CTRL` writes | `@0 W RELOAD 5`, `@1 W CTRL 1`, `@2 R VALUE`, `@3 W CTRL 3`, `@4 R VALUE`, `@5 W CTRL 0`, `@6 R VALUE`, `@7 R VALUE`, `@8 W CTRL 1`, `@9 R VALUE`, `@10 R CTRL` | 4, 2, 1, 1, 4, 1 |
| `UP` modulo 2^32 | `@0xFFFF_FFFF R UP`, `@0x1_0000_0000 R UP` | `0xFFFF_FFFF`, 0 |

## `BenchFifo`
Slot 2, +0x2000. Registers: +0x00 `CTRL`, +0x04 `PERIOD`, +0x08 `RX`, +0x0C `STATUS`, +0x10 `TX`.
- `CTRL` keeps bits 4:0 and `PERIOD` 32 bits; only bit 4 `READY` acts. `CTRL` stores `SRC`, `IE`, `DMAEN`, and
  `WIRE`, bits 3:0, which act on nothing.
- While `READY` is 1, each `RX` read returns the next item of a 32-bit counting sequence and advances it, and
  `STATUS` reads `0x101` (`NE`, the level 1); while it's clear, `RX` and `STATUS` read 0 and the sequence stays. The
  sequence starts at 0, and a write of `READY` neither restarts nor advances it.
- The peripheral ignores a write to `TX`, since there is no wire, and a write to `STATUS` too, since `OVR` never sets.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@10 R` each register, a cycle apart | 0 each |
| `READY` and the sequence | `@0 R RX`, `@1 R STATUS`, `@2 W CTRL 0x10`, `@3 R STATUS`, `@4 R RX`, `@5 R RX`, `@6 W CTRL 0x10`, `@7 R RX`, `@8 W CTRL 0`, `@9 R RX`, `@10 R STATUS`, `@11 W CTRL 0x10`, `@12 R RX` | 0, 0, `0x101`, 0, 1, 2, 0, 0, 3 |
| `BenchFifo`'s bits | `@0 W CTRL 0xFFFF_FFFF`, `@1 R CTRL`, `@2 W PERIOD 0xFFFF_FFFF`, `@3 R PERIOD`, `@4 W TX 7`, `@5 W STATUS 0xFFFF_FFFF`, `@6 R STATUS`, `@7 R RX` | `0x1F`, `0xFFFF_FFFF`, `0x101`, 0 |

## `BenchPort`
Slots 3 and 4, `PORT` at +0x3000 and `PORT2` at +0x4000. Registers: +0x00 `OUT`, +0x04 `SETCLR`, +0x08 to +0x1C `CFG0`
to `CFG5`.
- `OUT` keeps bits 15:0, the pins; `SETCLR` sets the pins of its bits 15:0, then clears those of its bits 31:16, so a
  clear wins, and reads 0; `CFG0` to `CFG5` store 32 bits each.
- The two ports are apart: a write to one changes nothing of the other.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@15 R` each register of both, a cycle apart | 0 each |
| `BenchPort` | `@0 W PORT.OUT 0xFFFF_00F0`, `@1 R PORT.OUT`, `@2 W PORT.SETCLR 0x0001_0003`, `@3 R PORT.OUT`, `@4 R PORT.SETCLR`, `@5 W PORT.CFG5 0xFFFF_FFFF`, `@6 R PORT.CFG5`, `@7 R PORT2.OUT` | `0xF0`, `0xF2`, 0, `0xFFFF_FFFF`, 0 |

## The timers
Slots 5 to 8, `TIM0` to `TIM3` at +0x5000, +0x6000, +0x7000, and +0x8000. Registers: +0x00 `CTRL`, +0x04 `PSC`, +0x08
`ARR` (reset `0xFFFF_FFFF`), +0x0C `CNT`, +0x10 `SR`, +0x14 `EGR`, +0x18 `CCR`, +0x1C `CAPT`, +0x20 `CAPN`, +0x24
`BURST`, +0x40 to +0x7C `TABLE[0..15]`.
- `CTRL`: bit 0 `EN`; bits 2:1 `CKSEL`, the source (0 the bench clock, 1 32.768 kHz, 2 48 MHz, 3 the clock block's bus
  clock); bit 3 `TRGEN`, start at the previous timer's update instead of at `EN`; bits 5:4 `CAPSEL` (0 none, 1 each
  match, 2 each edge of the previous timer's output).
- `EN` falling stops the timer, `CNT` holding the count of the source it ran on, also where the same write changes
  `CKSEL`.
- The count rises by one every `PSC`+1 source ticks from the start; at `ARR`+1 an update: `CNT` back to 0, `UIF` set.
  An `ARR` write while `EN` holds 1 takes effect at the next update; while clear, at once. `EGR` bit 0 forces an update
  now without `UIF`, and triggers nothing. Firmware only reads `CNT`.
- A match is `CNT` reaching `CCR` at a tick: `CCIF` set. A `CCR` write at or below `CNT` matches after the next update.
  A `CCR` of 0 never matches.
- A compare write sets `CMPOK` at the third tick of the timer's source after the write (2 to 3 slow cycles on
  32.768 kHz).
- `SR`: bit 0 `UIF`, 1 `CCIF`, 2 `CMPOK`, 8 `OVR`; a read returns them and clears them all; writes do nothing.
- Captures go into a 32-entry FIFO: `CAPT` pops the oldest `CNT` captured (0 when empty), `CAPN` is its count.
- `BURST` n > 0: the timer loads `CCR` from `TABLE[i]` at its start and at each update, `i` from 0, and after n updates
  stops and waits for its next start. Each timer's output is high from each period's start to its match, low after and
  while stopped. `TIM0`'s update is the trigger of `TIM1` and of the converter; `TIM1`'s output is `TIM2`'s input.
- While the clock block's `ENR` bit of a timer is clear, its registers read 0 and ignore writes, and it keeps counting.

`CTRL` values of the cases: 1 `EN` on the bench clock; 3 on 32.768 kHz; 5 on 48 MHz; 7 on the bus clock.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@0 R` each register | 0, but `ARR` `0xFFFF_FFFF` |
| a wrap | `@0 W TIM0.ARR 99`, `@0 W TIM0.CTRL 1`, `@99 R TIM0.CNT`, `@100 R TIM0.CNT`, `@100 R TIM0.SR`, `@101 R TIM0.SR` | 99, 0, 1, 0 |
| an overrun | as a wrap, then `@200 R TIM0.SR` without the reads at 100 | `0x101` |
| a forced update | `@0 W TIM0.ARR 99`, `@0 W TIM0.CTRL 1`, `@50 W TIM0.ARR 9`, `@50 W TIM0.EGR 1`, `@59 R TIM0.CNT`, `@60 R TIM0.CNT`, `@60 R TIM0.SR` | 9, 0, 1 |
| 32.768 kHz | `@1000 W TIM3.CTRL 3`, `@4882 R TIM3.CNT`, `@4883 R TIM3.CNT`, `@14649 R TIM3.CNT` | 0, 1, 3 |
| `CMPOK` | `@1000 W TIM3.CTRL 3`, `@1000 W TIM3.CCR 5`, `@14648 R TIM3.SR`, `@14649 R TIM3.SR`, `@24415 R TIM3.SR` | 0, 4, 2 |
| 48 MHz, `PSC` 2 | `@0 W TIM1.PSC 2`, `@0 W TIM1.CTRL 5`, `@9 R TIM1.CNT`, `@10 R TIM1.CNT`, `@30 R TIM1.CNT` | 0, 1, 3 |
| a start between ticks | `@5 W TIM1.CTRL 5`, `@6 R TIM1.CNT`, `@7 R TIM1.CNT`, `@10 R TIM1.CNT` | 0, 1, 2 |
| a compare moved earlier | `@0 W TIM0.CTRL 0x11`, `@0 W TIM0.CCR 500`, `@10 W TIM0.CCR 300`, `@300 R TIM0.SR`, `@300 R TIM0.CAPN`, `@300 R TIM0.CAPT` | 6 (`CMPOK` and `CCIF`), 1, 300 |
| a compare moved later | `@0 W TIM0.CTRL 1`, `@0 W TIM0.CCR 300`, `@100 W TIM0.CCR 500`, `@300 R TIM0.SR`, `@500 R TIM0.SR` | 4, 2 |
| a compare behind the count | `@0 W TIM0.ARR 999`, `@0 W TIM0.CTRL 1`, `@310 W TIM0.CCR 200`, `@400 R TIM0.SR`, `@1200 R TIM0.SR` | 4, 3 |
| the chain | `@0 W TIM2.CTRL 0x25`, `@0 W TIM1.ARR 79`, `@0 W TIM1.TABLE[0] 30`, `@0 W TIM1.TABLE[1] 60`, `@0 W TIM1.BURST 2`, `@0 W TIM1.CTRL 0xD`, `@0 W TIM0.ARR 999`, `@0 W TIM0.CTRL 1`, `@1600 R TIM2.CAPN`, `@1600 R TIM2.CAPT` x 4 | 4; 300, 330, 380, 440 (edges at 1000, 1100, 1267, 1467) |
| a gate | `@0 W CLK.ENR 7`, `@0 W TIM3.ARR 5`, `@0 R TIM3.ARR`, `@0 W CLK.ENR 0xF`, `@0 R TIM3.ARR` | 0, `0xFFFF_FFFF` |
| a full capture FIFO | `@0 W TIM1.CTRL 0x21`, `@0 W TIM0.ARR 9`, `@0 W TIM0.CCR 5`, `@0 W TIM0.CTRL 1`, `@155 R TIM1.SR`, `@155 R TIM1.CAPN`, `@160 R TIM1.SR`, `@160 R TIM1.CAPN` | 0, 32, `0x100`, 32 (an edge every 5 cycles from 0: the thirty-third at 160) |
| a stop on another source | `@0 W TIM0.CTRL 5`, `@100 W TIM0.CTRL 0`, `@200 R TIM0.CNT`, `@300 W TIM0.CTRL 3`, `@14649 W TIM0.CTRL 0`, `@20000 R TIM0.CNT` | 30, 3 (the counts of 48 MHz to 100 and of 32.768 kHz to 14 649) |
| no trigger at a forced update | `@0 W TIM1.CTRL 9`, `@0 W TIM0.CTRL 1`, `@50 W TIM0.EGR 1`, `@60 R TIM1.CNT` | 0 (no trigger) |

The chain: `TIM1` starts at `TIM0`'s update at 1000, 48 MHz count 300; its match at 330 (instant 1100), its update at
380 (1267), the next match at 440 (1467), its update at 460 (1534), where its burst ends.

## The converter
Slot 9, `ADC` at +0x9000. Registers: +0x00 `CTRL` (bit 0 `EN`; bits 2:1 `MODE`: 0 a `START` write, 1 `TIM0`'s update, 2
back to back; bit 3 `LEVEL`, the input held at `LVL`), +0x04 `START`, +0x08 `DR`, +0x0C `COUNT`, +0x10 `SR`, +0x14 `LVL`
(µV).
- A conversion samples the input at its start and pushes its code into a 32-entry ring 3 721 cycles later (42 999
  results /s back to back); the converter drops a start during a conversion and sets `OVR`. `DR` pops (0 when
  empty). When `EN` clears, a conversion in flight still ends into the ring, and no more start.
- The input, unless `LEVEL`: a 64-entry table T in µV, T[j] = 50 000 × j for j < 32 and 50 000 × (64 − j) after, one
  entry per 160 000 cycles, linear between: at τ, j = (τ / 160 000) mod 64 and r = τ mod 160 000, the value is
  T[j] + floor((T[j+1] − T[j]) × r / 160 000), T[64] = T[0]. τ counts from the start of what times the samples:
  `TIM0`'s start in mode 1, the `EN` write otherwise.
- The code: floor(value × 4 096 / 3 300 000), at most 4 095.
- `SR`: bit 0 `EOC` (a code entered the ring), 1 `HALF` (the count reached 16), 2 `FULL` (32), 8 `OVR` (a code into
  a full ring, dropped); a read clears them.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@0 R` each register | 0 each |
| triggered codes | `@0 W ADC.CTRL 3`, `@0 W TIM0.ARR 7999`, `@0 W TIM0.CTRL 1`, `@11720 R ADC.COUNT`, `@19721 R ADC.COUNT`, `@19721 R ADC.DR` x 2 | 0, 2, 3, 6 |
| back to back | `@0 W ADC.CTRL 5`, `@11162 R ADC.COUNT`, `@11163 R ADC.COUNT`, `@11163 R ADC.DR` x 3 | 2, 3, 0, 1, 2 |
| a held level | `@0 W ADC.LVL 1650000`, `@0 W ADC.CTRL 9`, `@0 W ADC.START 1`, `@3721 R ADC.DR` | 2048 |
| a start during a conversion | `@0 W ADC.CTRL 1`, `@0 W ADC.START 1`, `@100 W ADC.START 1`, `@100 R ADC.SR`, `@3721 R ADC.SR`, `@3721 R ADC.COUNT` | `0x100`, 1, 1 |
| a full ring | `@0 W ADC.CTRL 5`, `@59535 R ADC.SR`, `@59536 R ADC.SR`, `@119071 R ADC.SR`, `@119072 R ADC.SR`, `@122793 R ADC.SR`, `@122793 R ADC.COUNT` | 1, 3, 1, 5, `0x100`, 32 (codes at 3 721 k: the sixteenth at 59 536, the thirty-second at 119 072, the thirty-third dropped) |
| `EN` falling | `@0 W ADC.CTRL 5`, `@100 W ADC.CTRL 0`, `@3720 R ADC.COUNT`, `@3721 R ADC.COUNT`, `@7442 R ADC.COUNT` | 0, 1, 1 |
| the clamp | `@0 W ADC.LVL 3400000`, `@0 W ADC.CTRL 9`, `@0 W ADC.START 1`, `@3721 R ADC.DR` | 4095 |
| the falling half | `@0 W ADC.CTRL 1`, `@5122420 W ADC.START 1`, `@5126141 R ADC.DR` | 1984 (τ 32 × 160 000 + 2 420: 1 600 000 + floor(−50 000 × 2 420 / 160 000) = 1 599 243 µV) |

The codes: sample k at 8 000 k is 2 500 k µV, code floor(k × 3.103); back to back, sample k at 3 721 k is 0, 1 162, and
2 325 µV.

## The clock block
Slot 10, `CLK` at +0xA000. Registers: +0x00 `SRC` (0 48 MHz, 1 120 MHz), +0x04 `DIV`, +0x08 `SR`, +0x0C `ENR` (bit n
`TIMn`'s register interface, reset 0xF).
- The bus clock is every (`DIV`+1)-th tick of the source, counted from reset. A `SRC` or `DIV` write takes effect at
  `TIM3`'s next update, the switch: the bus clock counts the old source's ticks up to the switch's instant and the
  new source's after it, on its grid.
- `SR`: bit 0 `SWF`, set at the switch; bit 1 the source in use; bit 8 `OVR`. A read clears `SWF` and `OVR`.

| Case | Accesses, in order | Reads |
|---|---|---|
| reset | `@0 R` each register | 0, but `ENR` 0xF |
| a switch | `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@50 W CLK.SRC 1`, `@99 R CLK.SR`, `@100 R CLK.SR`, `@200 R TIM0.CNT` | 0, 3, 105 (30 ticks at 48 MHz to 100, 75 at 120 MHz after) |
| a divider | `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@0 W CLK.DIV 1`, `@100 R CLK.SR`, `@200 R TIM0.CNT` | 1, 45 (30 ticks at 48 MHz to 100, then every second, 15 of 30) |
| `SWF` again | `@0 W TIM3.ARR 99`, `@0 W TIM3.CTRL 1`, `@0 W CLK.SRC 1`, `@150 W CLK.SRC 0`, `@200 R CLK.SR` | `0x101` (switches at 100 and 200) |
| a bus timer's update under `SWF` | `@0 W TIM0.ARR 29`, `@0 W TIM0.CTRL 7`, `@0 W TIM3.ARR 49`, `@0 W TIM3.CTRL 1`, `@0 W CLK.DIV 0`, `@100 R CLK.SR` | `0x101` (the switch at 50, `TIM0`'s update at 100) |

## Decisions
- One specification for both models, a section per peripheral and no list of peripherals per benchmark. Why: a
  peripheral can serve several benchmarks, and a peripheral more adds a section without a change to the others.
- `BenchFifo` stores its bits but `READY` without behavior. Why: no behavior without a kernel that reaches it.
- A stop that also changes `CKSEL` holds the count of the source the timer ran on, in both models. Why: the other
  reading mixed the new source's count with the old one's base.

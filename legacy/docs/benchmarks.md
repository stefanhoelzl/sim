# Benchmarks

How fast the simulator is, compared with QEMU, Renode and Unicorn, and what each comparison does and doesn't
tell you. Every number on this page comes from one named result file, measured on `2026-11-03` at commit `5d81dbcb`
(see [Sources](#sources)). The method is in [../tools/bench/README.md](../tools/bench/README.md). The full tables and
the history are in the old benchmarking manual at commit `922dd838`.

## Summary
- On CPU-only code sim needs fewer host cycles than QEMU almost everywhere: 0.68x on S1 CoreMark, and 0.23x to
  0.94x on 17 of the 19 S5 Embench kernels. It needs more on two kernels: nettle-sha256 (1.25x) and qrduino (1.08x).
- On device-heavy code (S2 to S4) sim does more work per step than any competitor, because it runs real
  register-level models. It still needs about 0.2x of the host cycles of QEMU on S2 and S3 (0.04x on S3-dma), and
  QEMU has no GPIO model at all.
- The real-time factor (simulated time divided by wall time) is 9.78 on S1 and 5.63 to 12.4 on S5, 1.98 to 2.43
  on timer interrupts and timer-triggered DMA, and 0.304 to 0.394 on S2, where almost every instruction is a
  device access.
- Sim is the only one of the four that models U585 devices, interrupt timing and a clock tree. The others run
  different chips (see [Fidelity](#fidelity)).

## The scenarios
Plain-language descriptions. The firmware is identical on every simulator; only the platform layer (addresses,
init) differs per chip.

| Scenario | What the guest does | What it measures |
|---|---|---|
| S1 CoreMark | Runs CoreMark for a fixed number of iterations. No devices, no start-up. | Raw CPU speed |
| S2 MMIO | Toggles GPIO pins, polls the UART status, read-modify-writes control registers; 9 device accesses per loop. `S2-const` uses fixed addresses, `S2-ptr` goes through pointers. | Cost of a device access |
| S3 IRQ/DMA/timers | A 100 kHz timer interrupt with a short handler; memory-to-memory DMA; timer-triggered DMA; several timers at once. | Cost of events, interrupts, and DMA |
| S4 Start-up | Runs 2,600 generated functions once each. | Cost of the first execution of code (translation) |
| S5 Embench | The 19 kernels of Embench-IoT 1.0, CPU only. | CPU speed on varied code |

All firmware runs the core at 160 MHz, the U585 maximum. The guest does the same work at any clock; only the
simulated time changes.

### Two things to know about S2 and S4
- **S2 checksum.** Every S2 run ends with a checksum over everything the loop read. The first version of this
  checksum was blind to the UART status value: for any constant status it came out as 0, so a simulator that
  returned a wrong status would still have passed. Since `2026-10-21` the checksum mixes every value read and the
  loop index, so a wrong status or a wrong loop count changes it. Each simulator returns its own status value
  (its own device model, or a hook), and the check uses the value that simulator gives.
- **S4 is a probe, not a user scenario.** S4 times the first execution of 2,600 generated functions. It tells you
  how expensive translation is. It doesn't define "start-up time" for your firmware: a real boot depends on its
  code size, its device set-up and how much runs twice. There is no user-side definition of S4, so read it as a
  property of the translator and don't expect it to predict your boot time.

## Results at 160 MHz
Host cycles of the simulator's SoC threads (the CPU and the device, timer, and DMA emulation), in giga-cycles
(Gc), median of 7 runs. Lower is better. "sim / x" under 1 means sim needs fewer cycles. `!` marks a cell with a
run-to-run spread over 3 % (read it as indicative).

| Scenario | QEMU | Renode | Unicorn | sim | sim / QEMU | sim / Renode |
|---|---|---|---|---|---|---|
| S1 CoreMark | 1.91 | 4.61 | 5.86 | 1.29 | 0.68x | 0.28x |
| S2-const | 5.60 | 30.60 ! | not compared | 1.27 | 0.23x | 0.04x ! |
| S2-ptr | 5.92 | 31.28 ! | not compared | 1.29 | 0.22x | 0.04x ! |
| S3-timer | 2.75 | 11.56 ! | N/A | 0.53 | 0.19x | 0.05x ! |
| S3-multitimer | 4.24 | 16.56 | N/A | 0.88 | 0.21x | 0.05x |
| S3-dma | 3.59 | N/A | N/A | 0.13 | 0.04x | N/A |
| S3-timdma | N/A | N/A | N/A | 0.50 ! | N/A | N/A |
| S4 Start-up | 0.19 | 0.29 ! | 0.12 | 0.09 ! | 0.48x ! | 0.32x ! |

- **Unicorn** is a CPU emulator only. It's used here as a CPU-only reference (S1, S4, S5). On S2 its runner
  answers device accesses with a small callback and has no device model, so a Unicorn S2 number would compare a
  bare callback with a real model; it isn't compared here. S3 needs timers and DMA, which Unicorn doesn't have.
- **N/A** means the simulator can't run the scenario: the board of QEMU has no timer DMA request, and Renode's DMA
  has no memory-to-memory mode and no timer DMA request.
- QEMU appears once in the preceding table. Its second mode, `qemu-icount` (deterministic guest time), gives nearly the same
  S2 and S4 figures and is in the full table.

### Real-time factor
Simulated time divided by wall time (over 1: faster than the real chip would run). The simulated time is the `SIM-STATS sim_ps` of sim,
the same for every simulator on the same firmware, so this column compares speed, not timing accuracy.

| Scenario | QEMU | Renode | Unicorn | sim |
|---|---|---|---|---|
| S1 CoreMark | 7.78 | 1.63 | 3.51 | 9.78 |
| S2-const | 0.109 | 0.0186 | not compared | 0.304 |
| S2-ptr | 0.143 | 0.0252 | not compared | 0.394 |
| S3-timer | 0.492 | 0.19 | N/A | 2.38 |
| S3-multitimer | 0.337 | 0.154 | N/A | 1.98 |
| S3-dma | 0.0496 | N/A | N/A | 0.178 |
| S3-timdma | N/A | N/A | N/A | 2.43 |
| S4 Start-up | 0.00204 | 0.000309 | 0.00234 | 0.00228 |

### S5 Embench, one row per kernel
Same units and marks as the first table (Gc of SoC-thread cycles, median of 7 runs, `!` = spread over 3 %).
S5 is CPU only, so Unicorn is a fair reference here. The last column is the real-time factor of sim.

| Kernel | QEMU | Renode | Unicorn | sim | sim / QEMU | sim / Renode | sim / Unicorn | rt (sim) |
|---|---|---|---|---|---|---|---|---|
| aha-mont64 | 1.25 | 3.64 | 1.65 | 0.72 | 0.58x | 0.20x | 0.44x | 8.67 |
| crc32 | 2.03 | 3.24 ! | 5.19 | 0.47 | 0.23x | 0.15x ! | 0.09x | 11.5 |
| cubic | 2.89 | 6.18 ! | 6.20 | 1.63 | 0.56x | 0.26x ! | 0.26x | 7.36 |
| edn | 1.18 | 3.07 ! | 3.96 | 0.83 | 0.70x | 0.27x ! | 0.21x | 9.55 |
| huffbench | 0.92 | 3.29 | 5.21 | 0.76 ! | 0.83x ! | 0.23x ! | 0.15x ! | 9.49 |
| matmult-int | 1.02 | 3.43 | 10.14 | 0.70 | 0.69x | 0.21x | 0.07x | 12.4 |
| minver | 2.68 | 5.51 | 6.38 | 1.26 | 0.47x | 0.23x | 0.20x | 8.37 |
| nbody | 1.30 | 3.61 | 3.03 | 0.93 | 0.71x | 0.26x | 0.31x | 6.58 |
| nettle-aes | 0.77 | 2.22 ! | 2.15 | 0.72 | 0.94x | 0.33x ! | 0.34x | 8.47 |
| nettle-sha256 | 0.85 | 2.40 ! | 5.13 | 1.06 | 1.25x | 0.44x ! | 0.21x | 6.53 |
| nsichneu | 4.37 ! | 13.42 | 5.15 ! | 1.71 | 0.39x ! | 0.13x | 0.33x ! | 7.71 |
| picojpeg | 1.34 | 3.59 ! | 9.47 | 0.97 | 0.72x | 0.27x ! | 0.10x | 9.11 |
| qrduino | 1.01 | 3.42 | 2.68 | 1.10 ! | 1.08x ! | 0.32x ! | 0.41x ! | 7.6 |
| sglib-combined | 1.46 | 4.12 ! | 6.66 | 1.09 | 0.75x | 0.26x ! | 0.16x | 7.88 |
| slre | 1.64 ! | 5.36 | 6.52 | 1.17 | 0.71x ! | 0.22x | 0.18x | 7.4 |
| st | 1.38 | 4.52 ! | 3.40 | 1.14 | 0.82x | 0.25x ! | 0.33x | 7.57 |
| statemate | 1.28 | 2.89 | 12.02 | 0.53 | 0.41x | 0.18x | 0.04x | 7.47 |
| ud | 1.26 ! | 3.81 ! | 5.79 | 1.00 | 0.79x ! | 0.26x ! | 0.17x | 8.99 |
| wikisort | 1.14 | 2.76 | 5.43 | 0.73 ! | 0.65x ! | 0.27x ! | 0.14x ! | 5.63 |

On 17 of the 19 kernels sim needs fewer host cycles than QEMU. The exceptions are nettle-sha256 (1.25x) and
qrduino (1.08x), which the section "Where sim is slower, and why" covers. Against `qemu-icount` (deterministic
guest time) sim needs fewer cycles on all 19, 0.87x on both nettle kernels. Sim is faster than Renode and
Unicorn on every kernel.

## Fidelity
A ratio is only fair if you know what each simulator models underneath. The short version
(sources: [../tools/bench/README.md](../tools/bench/README.md), section "Fidelity sources"):

| | sim | QEMU | Renode | Unicorn |
|---|---|---|---|---|
| Chip | STM32U585 | mps2-an505 (a different M33 board) | STM32L552 (closest M33) | none, CPU only |
| Guest time | cycle model with documented approximations, deterministic | none (host clock), or 1 ns per instruction with `icount` | fixed cost per instruction | none |
| Devices | register-level models of RCC, GPIOA, USART1, TIM2..4, GPDMA1 | other chip's models; no GPIO model | models of the L552; no mem-to-mem DMA, no timer DMA | none; callbacks only |
| Interrupt timing | at the first instruction boundary after the event, entry cost charged | between translation blocks | NVIC model; timer rates drift 0.35 to 0.6 % on S3 | none |
| Clock tree | RCC model drives bus and timer clocks | fixed clocks | fixed in the platform file | none |

For S2 to S4 the simulators therefore run the same code and the same number of accesses, but on different
devices. The comparison is of cost per access and per event, not of identical hardware behavior. Sim is the
only one that derives its device behavior from the U585 documentation and checks it against that documentation.

## Where sim is slower, and why
- **nettle-sha256 (S5), 1.25x of QEMU.** (0.87x of `qemu-icount`.) This code is long and almost branch-free. Before
  the block-cut fix of `2026-11-03`, the translator of sim returned to the main dispatch loop after every 32 guest
  instructions, which was about 30 % of the host work; now those blocks link to the next one and nettle-sha256 went
  from 1.76x to 1.25x. What's left is warm-up: the kernel needs many translations (2,612 in the profile) before it
  runs steadily, and it copies and clears memory byte by byte. The translated code itself is about as good as on
  the fast kernels.
- **nettle-aes** was slower than QEMU before the fix (1.43x) and isn't any more (0.94x).
- **qrduino (S5), 1.08x of QEMU.** A small gap. The code is branchy and byte-oriented. The generated code of sim needs
  only about 16 % more host instructions per guest cycle than on the fast kernels, but the host runs it at about
  half the instructions per cycle (branch mispredictions, cache misses), and 10 to 20 % of the run is warm-up.
- **S2 against Unicorn.** Unicorn needs 0.92 Gc against 1.27 Gc for sim, but it does no device work: its runner
  returns a constant for status reads and ignores most writes. Sim runs the GPIO, UART, and RCC models on every
  access. This is a difference in what's simulated, not a like-for-like gap.
- **S2 real-time factor.** About 0.3 to 0.4 for sim, because the loop is mostly device accesses (9 per
  iteration), and each one goes through a device model. QEMU is slower still (0.109 to 0.143) and Renode much
  slower (0.0186 to 0.0252).
- **S4 in absolute terms.** On this probe every simulator has a real-time factor of 0.0025 or less, because
  the run is a short burst of simulated time that's almost all translation. Sim spends most of S4 translating
  code; it's faster than QEMU and Renode on this probe, but a first run of large code is always dominated by
  translation.
- **Noise.** Cells marked `!` can move by a few percent between runs. The S4 cell of sim is the noisiest (10.1 %),
  and the qrduino cell of sim has 6.4 %, so its 1.08x is indicative.

## How to reproduce
Run everything through the pinned environment. A full comparison needs a quiet host: the bench tool pins cores
and discards runs under CPU pressure, but numbers from a busy machine aren't publishable.

```
./x bench --build                       # build the benchmark firmware only
./x bench --reps 7 --scenarios S1-coremark,S2-const,S2-ptr,S3-timer,S3-multitimer,S3-dma,S3-timdma,S4-startup,S5-embench
./x bench --ours-only                  # sim only, against a stored baseline
```

The tool writes `bench/results/<UTC time>-<commit>.json` and a `.txt` summary with the preceding tables. Method and
options: [../tools/bench/README.md](../tools/bench/README.md), sections "Method" and "Commands."

## Sources
All figures are medians of 7 repetitions from one run on a quiet host, taken on `2026-11-03`: result
`20261103T121438Z-5d81dbcb290e` (`.txt` summary), commit `5d81dbcb`. It contains the block-cut fix and the lockstep
clock. Every table on this page, including the real-time factors, comes from that file; there is no mixing of
runs. The result is the published baseline in the old benchmarking manual at commit `922dd838`, section "Published
baseline: 160 MHz." The tables of the first 160 MHz baseline (`2026-11-02`, before the block-cut fix) stay there
under "History."
The nettle and qrduino causes come from an instruction-count profile of `2026-11-02` (commit `5321e067`).

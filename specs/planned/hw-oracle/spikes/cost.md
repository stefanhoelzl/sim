# Spike report: the cost of a case

Status: a spike's report for [feature 1](../spikes.md#spike-3-the-cost-of-a-case), measured on 966ea64cd with the
spike crate uncommitted, on the attached NUCLEO-U575ZI-Q (DBGMCU_IDCODE 0x2001_6482) through its STLINK-V3E at
24 000 kHz SWD, the core on its reset clock.

## Question
What does a case cost when the debugger steps it over the STLINK-V3E, and does that hold the note's target of
under 15 ms per input (64 305 inputs in under 16 minutes)? Do the board's results match today's `expected/`? Do the
stepped LDREX and SEV give the state the inputs describe?

## What was built
- A minimal oracle loop in the crate of [the board spike](board.md) over `add-immediate` (736 inputs) and
  `strb-immediate` (431). It takes the input, expected, and result formats and the pattern from `sim-vectors` by
  path.
- Each input runs once with PRIMASK and FAULTMASK 0. Where that run completes and the input's masks aren't both 0,
  it runs once more with its own masks. Each run happens twice.
- A run, in order:
  1. Writes the bytes of the windows that differ from the debugger's image of the chip, as word runs. The windows
     hold zero but the three regions.
  2. Writes the registers that differ from the last values written or read: R0 to R12, LR, the pc, the xPSR, MSP,
     PSP, the CONTROL group, MSPLIM, PSPLIM, FPSCR, and S0 to S31.
  3. Steps once (DHCSR C_STEP with C_MASKINTS) and polls DHCSR.
  4. Reads the registers and the three regions back. After a fault it reads CFSR, HFSR, DFSR, MMFAR, and BFAR,
     then resets the core.
- The second run of a pair rewrites the three regions and every register in full.
- The monitor and the event register: a stepped LDREX of the monitor's size, or a SEV, from the spikes' area before
  the instruction. These ran on one input each of `ldrex`, `ldrexb`, `ldrexh`, `strex` (the proof: a STREX shows
  the monitor's state, a load-exclusive doesn't), and `wfe`. Each ran with the setup step and without it (a CLREX
  first, or no SEV).
- Core registers go over DCRSR and DCRDR. A read is one DCRSR write and one 12-byte read of DHCSR to DCRDR. A
  write is a DCRDR and a DCRSR write, then a DHCSR read for S_REGRDY. probe-rs 0.32.0 has no other path to the core
  registers on the STLINK; it doesn't use the probe's own register commands.

## Numbers
Transactions, measured on SRAM3 outside the windows:

| Access | Time |
|---|---|
| One 32-bit read (DHCSR) | 0.169 ms |
| 4 B write, read | 0.167 ms, 0.175 ms |
| 64 B write, read | 0.280 ms, 0.309 ms |
| 1 KiB write, read | 2.07 ms, 2.30 ms |
| 64 KiB write, read | 121 ms (527 KB/s), 138 ms (463 KB/s) |
| Core register write, S_REGRDY polled | 0.449 ms |
| Core register write, one S_REGRDY check per batch | 0.295 ms (values read back right) |
| Core register read | 0.347 ms |
| Halting step and its poll | 0.4 ms (one DHCSR read: the step ends before it) |
| Reset after a fault (halted at reset, area and vector table rewritten) | 11.6 ms |

The two classes:

| | add-immediate | strb-immediate |
|---|---|---|
| Inputs, runs | 736, 2576 | 431, 1342 |
| Wall time | 275.7 s | 157.7 s |
| Per input: mean, median, p95, max | 375, 418, 466, 490 ms | 366, 425, 529, 1401 ms |
| Per run: mean, median, p95 | 107, 129, 141 ms | 117, 121, 170 ms |
| Per input: register writes | 54.8 ms (103 writes) | 80.3 ms (104) |
| Per input: register reads | 24.1 ms (67 reads) | 29.5 ms (60) |
| Per input: window writes | 108 ms (57 KB) | 109 ms (56 KB) |
| Per input: region reads | 186 ms (86 KB) | 141 ms (64 KB) |
| Per input: steps and polls | 1.2 ms | 1.5 ms |
| Per input: fault reads, resets | 0, 0 | 0.5 ms, 6.1 ms (0.52 resets) |

- The first fill of the windows, 144 KiB of zeros, takes 273 ms once per session.
- Pairs whose runs differ: none of 1959.
- Against today's `expected/`:
  - `add-immediate`: 736 of 736 the same.
  - `strb-immediate`: 413 of 413 the same; 18 have no expected outcome.
    - The 15 `-platform` inputs raise a BusFault on the board (no MPU), BFAR the escaping address, for example
      `T2 008` at 0x2800_483F, past SRAM4.
    - The 3 `-unpredictable` inputs (`T3 039`, `T3 03a`, `T3 03c`) complete.
  - The 97 UNDEFINSTR outcomes of `strb-immediate` (a store with the pc as its base) are the ruled outcome and
    match.
- The monitor: `ldrex`, `ldrexb`, and `ldrexh` `T1 001` match `expected/` with and without the setup step; a
  load-exclusive's result doesn't depend on the monitor. `strex T1 000` with the stepped LDREX stores and gives
  status 0, its expected outcome. After a CLREX it gives status 1 and doesn't store. The LDREX's Exclusive state
  survives the debugger's register writes and the exit from Debug state.
- The event register: `wfe T1 000` completes, as expected, with the stepped SEV and without it. A second run shows
  why:
  - From a fresh reset, three stepped WFEs in a row each retire (the pc moves by 2, S_SLEEP never set): on this
    core a halting step of a WFE always retires, which DDI0553 leaves IMPLEMENTATION DEFINED
    [DDI0553 rB.z §B13.4.2 p.327, RTHTG].
  - Entering Debug state has no architecturally defined effect on the event register
    [DDI0553 rB.z §B13.4.1 p.325, RVJKX], so a stepped case can't show its state.
  - Running, not stepped, SEV, WFE, WFE sleeps on the second WFE (S_SLEEP 1, DHCSR 0x0504_0009); the halt wakes it.
  - The SEV setup step is neither needed nor observable.
- The clock: the spikes run on the reset clock; a slow HCLK breaks the probe's memory access
  ([board.md](board.md#numbers)).
- A setup step costs 3.8 ms (37.9 ms for 10): up to four register writes, the step, and an xPSR read that checks
  it.

## Verdict
- **The target doesn't hold.** A case costs 366 to 375 ms per input, 25 times the 15 ms. A full run of 64 305
  inputs at that rate takes about 6.6 hours, against the milestone's 10 to 30 minutes.
- The time goes to the memory access port: the region reads and the window writes are 79 % of an input
  (294 of 375 ms for `add-immediate`). The registers take 21 %, the step under 1 %. probe-rs on the STLINK-V3E does
  one USB round trip per transaction (0.17 ms) and moves about 500 KB/s.
- The floor of a debugger-stepped case, from these numbers:
  - Per run: about 20 changed registers written unpolled (6 ms), 19 read (6.6 ms), the three regions read back
    (24.6 KB, 53 ms), and the step (0.4 ms). That is 66 ms per run.
  - With 3.5 runs per input, 230 ms per input; dropping the second run's full rewrite doesn't change that.
  - No debugger-stepped design over this probe and probe-rs reaches 15 ms: the region reads alone exceed it.
- What an on-chip runner would save:
  - A runner in SRAM takes a batch of inputs as their compact text: registers, pattern token, and monitor, about
    200 B each. It fills the regions from the pattern itself, runs each case twice, compares the regions on chip,
    and returns only the outcomes (about 100 B each).
  - At the measured 500 KB/s and a few transactions per batch, that is about 1 ms of host traffic per input, plus
    the chip's own time, microseconds per case. A full run then takes about 1 to 5 minutes, against 6.6 hours.
  - The human decided for such a runner, with the debugger still stepping the instruction
    ([the milestone's decisions](../README.md#decisions)).
- The results are right: every input with an expected outcome matches, and no pair differs. The stepped LDREX sets
  the monitor the inputs describe. A stepped WFE always retires, so the event register needs no setup step and a
  WFE case shows nothing of it.
- The path dependency on `sim-vectors` brings `sim`, `sim-isa-armv8m`, `sim-macros`, dynasm, dynasmrt, memmap2, and
  lazy_static into the crate's lockfile, the JIT's code generation among them. A host crate in `hardware/fw/` that
  takes it would build the simulator's core; a format crate of its own would avoid that.

## First divergence
The cost: 375 ms per input for `add-immediate`, against the target of under 15 ms. No result diverges from
`expected/`. The one run that differs, `strex T1 000` without its setup step (status 1 against 0), is the control
of the monitor check, not a divergence.

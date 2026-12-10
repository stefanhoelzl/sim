# sigbench

The firmware of `sigbench`, the connections milestone's benchmark: six kernels, K1 `periodic` to K6 `clocks`, each the
polled form of signal patterns of open firmware, and their mix. The kernels come from the report's patterns and
kernels ([signal-report.md](../../../specs/planned/connections/signal-report.md#benchmarks-and-kernels)); their bench
blocks, register map, and printing rule from
[sigbench-competitors.md](../../../specs/planned/connections/sigbench-competitors.md#behavior-the-models-share). No
model has run them: they compile for every target of `tools/bench/build.py`, and the feature's author integrates them
with the build, the tools, and the competitors.

## Files
- `sig_regs.h`: the window's base `SIG_PERIPHERALS`, `0x4041_0000`, and each block's registers and bits.
- `sig_edges.h`: the matrix's edge list, once: K5 replays it, and the C model, `tools/bench/peripherals/sig_peripherals.c`,
  applies it.
- `expected.txt`: each ELF's lines, which `common.verdict` checks.
- `sigbench.h`: the kernels' entry points, membench's three per kernel, the rules every kernel keeps, and the timer
  helpers they share.
- `periodic.c`, `deadline.c`, `serial.c`, `sampling.c`, `chain.c`, `clocks.c`: K1 to K6, each with its table's items
  and the code of each in its header comment.
- `main_sigbench.c`: the mix, the six kernels in a fixed sequence with repeat counts by events.

## How they build
As irqbench's kernels: each kernel's own ELF, `sigbench-<kernel>`, is `membench/main_kernel.c` with
`MEMBENCH_ELF=sigbench_<kernel>`, its `MEMBENCH_CALLS` and `MEMBENCH_SCALE`, and the kernel's file; the mix, `sigbench`,
is `main_sigbench.c` with every kernel's file and `MEMBENCH_SCALE`. Both link `membench/membench_common.c` and
include `sigbench/`, `membench/`, and `common/`. The mix's debug build adds `-DSIGBENCH_EVENTS`.

## One call of each kernel
The estimates the mix's counts rest on, from each kernel's script; a call is the same on every platform, from any
instant, after any other kernel.

| Kernel | Its events per call ([Events](../../../specs/planned/connections/sigbench-competitors.md#events)) | Other events its models make | Guest time |
|---|---|---|---:|
| K1 `periodic` | 9 wraps of TIM0 | none | 18 ms |
| K2 `deadline` | 21 matches: 15 of TIM0, 6 of TIM3 | 1 wrap of TIM0 | 5.0 ms |
| K3 `serial` | 359 bytes: 314 in matched bursts, 45 frames of mismatched ones | none | 43 ms |
| K4 `sampling` | 116 codes | 48 wraps of TIM0, the trigger | 19 ms |
| K5 `chain` | 96 captures, 8 wraps of TIM3 | 3 wraps of TIM0, 48 of TIM1 | 14 ms |
| K6 `clocks` | 4 switches, 21 wraps of TIM0, 4 of TIM3 | none | 21 ms |

## Choices
Each choice where the specification leaves a reading open, with the line it rests on.

### Every kernel
1. A timer that needs no match gets a CCR of `0xFFFF_FFFF`, above its ARR, and so never matches. Rests on "A match is
   `CNT` reaching `CCR` at a tick" with CCR's reset value 0: whether a count starting at 0 reaches a CCR of 0 is open.
2. A kernel restarts a block by writing its CTRL to 0, then its setup, then CTRL with EN. It takes that EN write as a
   new start, with the count from 0, and it empties a timer's capture FIFO by reading CAPT CAPN times. The matrix's
   CTRL 0 then EN restarts SCANS and the keys at the edge list's start. Rests on "a block started at s counts the
   ticks of its anchored source after s" and "At each `TIM3` update after `EN`, the scan n".
3. Each call stops every block it started and checks each SR's OVR at the end; it restores CLK.ENR, and K6 restores
   SRC and DIV, so the next call of any kernel starts from the reset state of the shared blocks. Rests on "a call's
   result doesn't depend on the calls before it".
4. Every poll has an iteration limit, `SIG_TIMEOUT`, and a poll that reaches it is a failure of the self-check, as
   membench's R1 counts its timeouts. Rests on "checks itself".
5. A kernel folds its failures of the call into its checksum, beside the values it prints, so a failing call also
   changes the line. Rests on "checks itself, failing on any overrun flag".
6. The mix's debug build writes 1 to CLK's `+0xFFC` after the window. Rests on "a debug build of the C model prints its
   counts at a write to `CLK` + 0xFFC, which only a debug build of the mix's ELF makes after its window"; the value is
   not given.
7. The mix's counts make 8 755 events per sequence, shares within 0.36 points of the report's by the estimates above,
   and about 3.9 s of guest time, not the about 2 s of "Speed". Rests on "the mix's measured shares of events match
   the report's proportions within 0.5 points": K3's 359 events per call need a sequence of thousands of events for
   that, and K1's 1 ms and 10 ms periods then take 2.3 s.
8. The estimates count only the kinds the note gives each kernel. The models make events of those kinds in other
   kernels too (the table's fourth column: K4's and K5's timer wraps are wraps, as K1's and K6's), so the debug build's
   totals per kind can't split the shares by kernel; each kernel's events per call, from its own ELF, can. Rests on "A
   kernel's events are the kinds it consumes: K1 wraps; ... K6 switches and wraps".

### K1 `periodic`
9. The timer on the bus clock is TIM0 with CKSEL 3, the clock block's bus clock at its reset state, 48 MHz; K1 checks
   that CLK.SR shows the 48 MHz source. Rests on "a timer on the bus clock reloads at its period".
10. The exact check is against TIM1, free-running on the same bus clock from before TIM0's start: at each 64-bit read,
    TIM1's count minus the 64-bit time stays within 64 ticks of its first value, since the two reads are a few
    instructions apart, and a wrap missed or counted twice moves it by a period. The forced update ends a period at
    the firmware's instant, so it starts a new epoch of both. Rests on "It checks that the periods counted equal the
    counter's elapsed time over the period, exactly" and "its 64-bit time (value, flag, value) is read at its own
    instant, and checked against them".
11. A call is 8 periods of 1 ms, the forced update (ARR then EGR), and 1 period of 10 ms; the forced update sets no
    UIF, so the call prints 9 wraps and 864 000 ticks. Rests on "every N periods changes the period with a forced
    update" and "K1 prints its wraps and the sum of its periods in ticks".
12. The 64-bit reads are a busy wait of half a period after every second wrap, each pass a (value, flag, value) read,
    the form of `time-read`, K1's votes. Rests on "reads the counter wrap-safe (value, flag, value) into a 64-bit time
    every few periods".

### K2 `deadline`
13. The fast list's timer counts 20 MHz (PSC 7) with ARR `0xFFFF`, a 16-bit counter of 3.3 ms; a compare goes at most
    `0xF000` ticks past the last match, and the one deadline further than that takes an intermediate match. A call is
    about 5 ms, so its deadlines are 100 us to 3.2 ms apart, 10 000 /s to about 300 /s; the 0.5 /s floor would need a
    call of 2 s. Rests on "deadlines from 0.5 /s to 10 000 /s, at most the 16-bit range ahead" and "far ones take
    intermediate matches".
14. The slow timer is TIM3 on 32.768 kHz with ARR `0xFFFF`, a 2 s range no slow deadline of a call reaches, so it takes
    no intermediate match. Rests on "a quarter go to a second timer on a 32.768 kHz clock".
15. The order the nodes ran is printed per list. The two lists' order at nearby instants would depend on the slow
    clock's phase at the call's start, up to one slow tick, an instant the firmware picks. Rests on "K2 prints the
    captures of its matches, which equal its deadlines, and the order its nodes ran".
16. The compare moves earlier and later while armed through actions across the lists: a slow node adds a fast node
    before the fast head, a slow node cancels the fast head, a fast node adds a slow node before the slow head, and a
    fast node cancels the slow head. An action on its own list happens at a match, where the compare is written
    anyway. Each such action is at least 9 000 cycles from the deadlines it moves. Rests on "adds nearer ones (the
    compare moves earlier) and cancels (later)".
17. CMPOK's delay is measured in TIM0's ticks, from the count read before the write to the count read when CMPOK shows,
    and must be 1 216 to 2 048 ticks: 2 slow cycles are 1 220.7, 3 are 1 831.1, and the upper bound adds a fast match's
    handling. No slow compare is written while one waits for CMPOK; a change of the slow head then waits for it, as
    the LPTIM drivers do. TIM3's setup writes no CCR, so the first CMPOK is the first compare's. Rests on "`CMPOK`'s
    delay is checked, 2 to 3 slow cycles".
18. The gate clears ENR's bit 3 once the slow list is empty and no CMPOK is pending, and the kernel doesn't touch TIM3
    while it is clear; a fast node's action sets it again. Rests on "whose bus clock firmware gates off while its list
    is empty".

### K3 `serial`
19. The bursts alternate direction, each starting after the previous burst's receiver showed IDLE; the call's first
    starts after both UARTs are enabled on a high line. Rests on "it starts each burst after the receiver's `IDLE`".
20. A matched burst never reads the receiver's SR before its last byte, so IDLE and OVR stay in it; then the kernel
    polls it until IDLE, as `HAL_UARTEx_ReceiveToIdle` ends. Rests on "receives into a 16-byte FIFO by polling its count
    ... and the idle flag".
21. A mismatched burst ends two of the receiver's frames, plus 2 000 cycles, after the transmitter's TC, measured on
    TIM0; IDLE must then be set if any frame came. Rests on "IDLE, set once the line has been high for one frame of the
    receiver ... after a frame was received", which ends no burst of zero frames.
22. A mismatched burst's frames, FE, and PE are checked against `init`'s run of the receiver's rule over the
    transmitted line: a falling edge "after the stop sample" is strictly after it, and a sample at an edge's instant
    sees the new level. `init` counts any edge or sample at such an instant as ambiguous and fails the self-check; the
    script has none. The kernel checks the counts, not each received word. Rests on "checks the bytes of matching
    bursts and the error counts of the mismatched" and "The receiver, hunting, takes a falling edge at e".
23. The probes go 115 200 baud, 9 600, 500 000 with even parity, and back to 115 200 without, one side then the other;
    a reconfiguration writes CR 0, BRR, then CR. Rests on "every few bursts it changes the baud rate or format, first of
    one side, then the other" and "probes at 9 600 and 500 000 baud".
24. The gaps are 0, 100 us, 1 ms, and 250 us after the four first bursts, waited on TIM0 after the receiver's IDLE.
    Rests on "bursts of 1-256 bytes with gaps of 0-1 ms".

### K4 `sampling`
25. The kernel reads half a ring, 16 codes, once COUNT reaches 16, and HALF must have shown since the half before; FULL
    or OVR fails. The 1 000 /s phase reads one half, 16 ms; the 20 000 /s phase two; back to back four. Rests on "the
    ring's half every 16 results" and "firmware polls the count and folds the new codes".
26. A phase ends with its trigger stopped, then the converter's CTRL 0, a wait of one conversion on TIM1, and the ring
    emptied; a code converted after the phase's codes is dropped, never folded in. Rests on "prints the codes ... whose
    samples are fixed counts from their phase's start".
27. The software phase converts four held levels, 1 650 000, 0, 805 663, and 3 400 000 uV: codes 2 048, 0, 999, and 4 095.
    Rests on "the software phase, which converts a held level".

### K5 `chain`
28. A call sends three frames, the first two 1/400 s apart and the third 1/800 s after the second, an ARR write after
    the first taking effect at the second's start. The frames are DShot's: an 11-bit throttle of 48, 1 046, and 2 047,
    the telemetry bit, and the 4-bit checksum. Rests on "per frame, 400 or 800 frames /s, firmware loads a table of 16
    pulse widths".
29. Every width is folded in, the high part of each bit and the low part between bits, 31 per frame. Rests on "K5
    prints the widths of its captures, which equal the table".
30. After the scan n the kernel reads row (n - 1) mod 4, 8 scans per call. Rests on "one row per millisecond of timer
    time".
31. The edge list is this kernel's `edges`, written from the report's K5 and the note's first entries; the C model's
    table must be the same list. Rests on "The edge list is the C model's table, written by the author from the
    report's K5, which the kernel copies; its first entries are row 1, column 3 down at scan 2 and up at scan 4".

### K6 `clocks`
32. Timer A is the 1 ms tick, TIM0 on the bus clock, and the switches come every 5 ms, 5 of A's periods, 200 /s.
    "Every few hundred periods" at 200 /s would make A's period 10 us and K6's call 2 000 wraps, which by events would
    leave K6 less than one call in the mix. Timer B is TIM1 on the 48 MHz, CKSEL 2. Rests on "firmware switches the
    source every few hundred periods" against "source switches up to 200 /s, between 48 MHz and 120 MHz", and on
    "firmware recomputes only the tick".
33. The switches are 48 MHz to 120 MHz, to 60 MHz by DIV 1, to 120 MHz, and back to 48 MHz, one register write each.
    Rests on "a clock model with two sources and a divider" and the milestone's use "a divider on its source's grid".
34. TIM3 starts half of A's period after A, so A's updates stay at least 32 000 cycles from TIM3's: each interval holds
    5 of A's wraps on every platform. Rests on "K6 prints its switches and `TIM0`'s wraps between `TIM3`'s updates".
35. B's counts at A's updates are checked within 256 ticks, since the reads are at the firmware's instants: 48 000 per
    period without a switch, the switch's mixed length across one, and 16 periods from A's update before the first
    switch to its first after the last. Rests on "it checks that B's rate stays and A's follows the switch, and that A
    keeps its phase on the source's grid".

## Changes in the integration
Feature 2's author changed the kernels only where the integration needed it:
1. `chain.c`'s edge list moved into `sig_edges.h`, which `chain.c` and the C model both include, so the list the
   kernel replays and the one the model applies can't drift (the lead's decision on choice 31). The kernel's
   instructions that use it are unchanged; `edges` and `EDGE_COUNT` are now `sig_edges` and `SIG_EDGE_COUNT`.

Nothing else changed: the six kernels and the mix pass their self-checks on QEMU `-icount` and Renode as written.
The mix's counts stay as `main_sigbench.c` has them: measured per call on each kernel's own ELF, the events are the
estimates of [One call of each kernel](#one-call-of-each-kernel) but K4's, 117 codes per call, one more than 116, the
code of the back-to-back conversion in flight when the phase ends; the shares are within 0.33 points of the report's
([the report](../../../specs/planned/connections/sigbench-competitors-report.md#the-mixs-shares)).

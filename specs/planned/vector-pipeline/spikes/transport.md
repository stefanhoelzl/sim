# Spike report: QEMU's transport

Status: a spike's report for [feature 1](../spikes.md), measured on 123f4611a.

## Question
How one QEMU process per class gets the class's cases and returns their results: semihosting files, the AN505's UART
on a chardev, `-device loader` in and QMP's `pmemsave` out, or the plugin of [the stop spike](stop.md). Measured:
cases per second for a class of each size, and the RAM each needs. The note's rule: the most cases per second.

## What was built
The guest harness of [the stop spike](stop.md) with traps, in five builds (`scratch/harness/build.sh`, `TRANSPORT`),
all uncommitted:
- **semihosting, whole:** one `SYS_READ` of the inputs file into SSRAM1, one `SYS_WRITE` of the results at the end;
- **semihosting, streamed:** a `SYS_READ` per case and a `SYS_WRITE` per result;
- **UART:** the CMSDK UART0 at 0x5020_0000, polled byte by byte, on `-chardev file,path=results.bin,input-path=...`;
- **loader:** `-device loader,file=inputs.bin,addr=0x38000000`; the guest writes a done word and waits, the host polls
  it over QMP (`xp`, every 5 ms), then `pmemsave`s the results and quits;
- **plugin:** at a harness hook the plugin writes the inputs file into guest memory, at another it reads the results.

Every build but the loader's ends by semihosting `SYS_EXIT`. The inputs are the cases dumped by the stop spike's
instrumentation (`scratch/spike1/bin/<class>.bin`): per case its state, its listed traps, and the blocks it touches, a
mean of 110 bytes and at most 176; a result is 96 bytes. `scratch/harness/transports.sh` runs each build on four
classes, interleaved, five times; `scratch/harness/run.sh` times one QEMU process from start to exit.

## Numbers
`scratch/harness/transports.sh 5`, then `uv run --no-project python -I scratch/analysis/transports.py
scratch/runs/transports.txt`; load average 6 to 35. The median of five runs, in ms from QEMU's start to its exit, and
cases per second; every result matches QEMU's step as in [the stop spike](stop.md), but for the 4 `ldr-immediate`
cases that load SP, which the spike's SVC landing can't stop on any transport. The fourth class, `undefined`,
aborts QEMU at its 89th case on every transport (a lockup from the SVC landing), so it has no row.

| Transport | `bx-bxns`, 98 cases | `ldr-immediate`, 333 | `add-register`, 1 241 | RAM for inputs and results |
|---|---|---|---|---|
| loader and `pmemsave` | 94 (1 043) | 119 (2 798) | 141 (8 801) | the whole class |
| plugin | 89 (1 101) | 112 (2 973) | 128 (9 695) | the whole class |
| semihosting, whole | 169 (580) | 101 (3 297) | 151 (8 219) | the whole class |
| semihosting, streamed | 164 (598) | 169 (1 970) | 553 (2 244) | one record and one result |
| UART | 649 (151) | 1 315 (253) | 4 881 (254) | one record and one result |
| semihosting, whole, with the windows filled and compared | 119 (824) | 227 (1 467) | 638 (1 945) | the whole class |

The runs of one cell spread widely on the loaded host (semihosting, whole, on `bx-bxns`: 57 to 1 219 ms), so the
three whole-class transports tie: QEMU's start, about 0.1 s, dominates, and a case adds about 0.04 ms. A streamed
case adds about 0.3 ms (two semihosting calls), a UART case about 3.7 ms (one register access per byte). The last row
fills the three windows (196 KB) from a pattern before each case and compares them after, as inputs that carry the
pattern instead of the touched bytes need: about 0.4 ms per case, more than any transport but the UART.

RAM for the whole class: the largest class, `undefined`, has 211 KB of inputs and 188 KB of results, `add-register`
135 KB and 120 KB; a record here carries the touched blocks, where feature 2's carries the pattern's token.

Two quirks of QEMU 11.1.2 the transports needed:
- The CMSDK UART resumes the chardev's input only after a read of its data register (hw/char/cmsdk-apb-uart.c:168),
  not when the guest enables the receiver; the harness reads it once after enabling.
- `pmemsave` of the Secure alias 0x3820_0000 returns zeros; of the same RAM's Non-secure address 0x2820_0000, the
  results. QMP's `xp` reads the Secure alias.

## Verdict
The three whole-class transports tie within the host's noise; the plugin has the most cases per second on two of the
three classes, by less than the spread of the runs. Where the plugin stops the case ([the stop spike](stop.md)'s (b)),
it is already loaded and moves the data with no second mechanism. Semihosting, whole, needs no host-side client; the
loader needs a QMP client that polls. Streaming and the UART lose: about 0.3 and 3.7 ms per case against 0.04.

## Open points for the human
- The pattern fill costs more per case than the transport; feature 3 may restore only what a case wrote.
- The choice among the three whole-class transports is the human's: the plugin with (b), else semihosting.

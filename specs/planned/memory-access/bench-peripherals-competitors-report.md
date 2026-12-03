# Feature 6a's report: the bench peripherals on the competitors, and membench-registers

Status: the author's report of [feature 6a](bench-peripherals-competitors.md). It holds the measurements and the
once-checks of the note's [Tests that decide "done"](bench-peripherals-competitors.md#tests-that-decide-done), run 1's
shares for the human, and the departures. The scratch scripts that produced the numbers aren't committed.

## The verdicts
Each `membench-registers` ELF of the competitor build (`MEMBENCH_SCALE` 10) passed `common.verdict`, polls lines
included, on QEMU, QEMU `-icount`, Renode, and Unicorn, each through its adapter (`tools/bench/sims/`) and
`core.measure`; the gate's build (`MEMBENCH_SCALE` 1) passed on Unicorn. All four print the same lines, now in
`bench/firmware/membench/expected.txt`:

| ELF | Lines |
|---|---|
| `membench-registers-poll-short` | `polls: 512`, `checksum: 0x605c6935` |
| `membench-registers-timebase` | `polls: 260`, `checksum: 0x574b1059` |
| `membench-registers-status` | `polls: 256`, `checksum: 0xc0580c0e` |
| `membench-registers-items` | `checksum: 0x09175ab7` |
| `membench-registers-writes` | `checksum: 0x25aa127a` |
| `membench-registers-config` | `checksum: 0x76c8a9e7` |
| `membench-registers-poll-long`, outside the mix | `polls: 34720`, `checksum: 0x605c6935` |
| `membench-registers` | the three polls lines, then the six checksum lines, in the sequence's order |

The polls per call are the hand count: R1 16 polls of `DELAY` 32 reads (`poll-long` 2 170, the same checksum,
which leaves the reads out), R2 4 busy waits of 65 `UP` reads, R3 16
waits of `DELAY` 16 reads. Since the ELFs join `common.BENCHMARKS` only in 6b
([Decisions](bench-peripherals-competitors.md#decisions), 11), `./x bench-reference --benchmark` doesn't take them
yet; the runs went through the same adapters and `core.measure` from a scratch script, as 5a's did.

Repeatability: 5 runs of each ELF on QEMU `-icount` and on Renode gave byte-identical outputs, polls lines included
([Repeatability](#repeatability)).

## The sizes and the mix
Measured on QEMU `-icount` with the device and the spike's plugin (`window=bkpt`, `execs=on`), per call. An event is
an execution of a register access site, except a poll loop's read, which counts once through the access before the
loop (the note's [The mix](bench-peripherals-competitors.md#how-it-works)).

| Kernel | Calls per unit | Accesses per call | Events per call | Poll reads per call | Accesses, competitor build |
|---|---:|---:|---:|---:|---:|
| R1 `poll-short` | 1 700 | 578 | 66 | 512 | 9.83 M |
| R1 `poll-long`, outside the mix | 29 | 34 786 | 66 | 34 720 | 10.09 M |
| R2 `timebase` | 3 000 | 329 | 73 | 256 | 9.87 M |
| R3 `status` | 2 000 | 480 | 224 | 256 | 9.60 M |
| R4 `items` | 2 000 | 513 | 513 | 0 | 10.26 M |
| R5 `writes` | 2 600 | 385 | 385 | 0 | 10.01 M |
| R6 `config` | 5 700 | 184 | 184 | 0 | 10.49 M |
| the mix | 1 sequence | | 250 144 per sequence | | 10.00 M |

- The calls per unit size each kernel's ELF to about 1 M accesses to the bench peripherals in the gate's build and
  10 M in the competitor build (`BENCH_MEMBENCH_SCALE["registers"]`, 10 for the kernels and the mix), the note's
  bound from Renode.
- The mix's counts, `main_registers.c`: count = proportion x 250 000 events / events per call, at the report's
  **[S]** proportions, which the human kept for version 1 (the note's Decisions, 14). Its measured window: 2 501 440
  events against 2 501 440 from the counts (0.000 %), and each share within 0.07 points of its proportion: R1 32.27 %,
  R2 4.90 %, R3 28.21 %, R4 14.56 %, R5 7.85 %, R6 12.21 %. The mix's lines don't depend on the counts, so a change
  of the proportions changes only `main_registers.c`.

## The once-checks
- **One bit:** every checksum and polls line of `membench-registers` with any one bit flipped fails its verdict:
  `MembenchRegistersTest.test_each_line_changed_by_one_bit_fails` in `tools/bench/test_membench.py`.
- **A changed model changes the lines on every competitor:** a build of the C model for the test whose `RX` sequence
  skips one item after every 100th read, in a QEMU built in the scratchpad, the Unicorn runner, and Renode's library.
  On all four (QEMU, QEMU `-icount`, Renode, Unicorn), `membench-registers-items` failed its verdict (r0 0, its
  checksum `0x589739f1`), and so did the mix (its fourth checksum `0x13518dfb`, the others unchanged).
- **The model's counts equal the firmware's:** the same build counts every access per word and direction and writes
  them out at a write to `BenchFifo` + `0xFFC`, which it doesn't count. A `status` kernel ELF of 10 calls whose main
  writes it after its verify ran on each competitor. The model's counts are the same on QEMU `-icount`, Renode, and
  Unicorn: `CTRL` 1 write, `START` 170, `DELAY` 11, `STATUS` 4 000 reads and 620 writes. The plugin's count of the
  firmware's accesses in the same QEMU run, by the offset in each site's instruction, is the same, plus the one write
  to `0xFFC`.
- **The disassembly** (`arm-none-eabi-objdump -d`, `qemu-an505` build): `handler_once` reads `STATUS` (`ldr r3, [r3,
  #12]`) and then writes the W1C to the same register (`str r2, [r1, #12]`); `port_setup` takes its base as an
  argument and writes `CFG0` to `CFG5` indexed (`str.w r5, [r0, r4, lsl #2]`) and RMWs fields at constant offsets
  from it, the two bases `0x40404000` and `0x4040d000` being the literals `registers_config_init` stores into `ports`.
  Every register address is the constant base plus an offset; no symbol names the window.
- **The C model's test** (`./x test-tools tools/bench`, `test_peripherals.py`) runs the note's hand-worked cases and
  two more edges (the window's end, an unaligned offset); four mutants of the model each failed it.

## Repeatability
After the final `./x tools` (QEMU's device and the model at this commit), 5 runs of each of the seven ELFs on QEMU
`-icount` and on Renode: in each set of 5, `out.bin` was byte-identical (one sha256 per set), polls lines included,
and every run passed its verdict. QEMU and Unicorn passed once more on the same binaries, and Unicorn on the gate's
build. The wall times spread, as the spike's did: Renode's runs of one ELF took 4.7 to 14.2 s on a machine that ran
the gate meanwhile.
After R1's split (Decisions, 16) and the QEMU tree per device, all eight ELFs passed again on the four competitors
from QEMU's keyed tree, and on Unicorn in the gate's build; 5 runs of `poll-long` on QEMU `-icount` and on Renode
gave byte-identical outputs.

## Wall time
Single runs of the competitor build through the adapters, on a loaded machine (QEMU's build ran meanwhile), so the
times are rough; `./x bench-reference` measures them once the ELFs join the benchmarks in 6b.

| | QEMU | QEMU `-icount` | Renode | Unicorn |
|---|---:|---:|---:|---:|
| kernels, about 10 M accesses each | 2.1 to 3.1 s | 2.1 to 3.5 s | 6.0 to 7.9 s (`config` 19.2 s) | 0.6 to 2.1 s |
| the mix, 10.0 M accesses | 2.8 s | 3.1 s | 11.3 s | 0.9 s |
| per access, about | 0.2 to 0.3 µs | 0.2 to 0.35 µs | 0.6 to 0.8 µs | 0.06 to 0.2 µs |

Renode's P/Invoke into the library costs no more than the spike's C# model (0.755 µs per access).

## Run 1
Run 1 of [the weights that need runs](study/report.md#weights-that-need-runs) is in
[study/runs/README.md](study/runs/README.md#run-1-register-accesses-per-event): two Zephyr v4.4.2 samples on
`mps2/an521/cpu0`, a UART echo and a periodic task, built in the container and counted natively on QEMU's
`mps2-an521` with the spike's plugin between `run1_start` and `run1_stop`.
- **The board name** `mps2/an521/cpu0` is the pinned Zephyr's (`boards/arm/mps2/board.yml`), and QEMU's `-M help`
  lists `mps2-an521`. The second CPU stays powered off, so the plugin's one-CPU assumption holds.
- **The plugin's three checks** held on `mps2-an521` for both samples: two runs identical, every site's bytes equal
  its executions times its width (3 conditional instructions apart), and the whole run's total equal to
  `libmem.so`'s (136 350 and 117 117).

The measured shares of events, **[M]** for Zephyr's CMSDK drivers only, one vote per sample, beside the report's
**[S]** estimates, which the mix keeps (the note's Decisions, 14); the SCS (SysTick, the SCB's ICSR) counts as
registers, and the scheduler's ICSR writes, its PendSV set and clear, as R5 (Decisions, 15):

| Class | Echo | Periodic | Combined | Report **[S]**, the mix's |
|---|---:|---:|---:|---:|
| R1 poll | 23.4 % | 0 % | 11.7 % | 32.3 % |
| R2 time base | 6.5 % | 57.9 % | 32.2 % | 4.9 % |
| R3 ISR status | 34.1 % | 0 % | 17.0 % | 28.2 % |
| R4 data path | 34.1 % | 0 % | 17.0 % | 14.5 % |
| R5 write stream | 1.9 % | 42.1 % | 22.0 % | 7.8 % |
| R6 set-up | 0 % | 0 % | 0 % | 12.2 % |
| events in the window | 12 320 | 3 800 | | |

- Every class makes 1.00 register access per event.
- The alternative not taken, the ICSR writes left out: R1 11.9 %, R2 45.6 %, R3 17.4 %, R4 17.4 %, R5 7.7 %, R6 0 %.
- No R6 in steady state: both samples configure before the window, and neither CMSDK driver reprograms a
  peripheral per operation, as a DMA-driven driver would (facts F).
- **R1's polls per loop are not measured:** QEMU's CMSDK UART sends at the data write, so every poll loop read once
  (1.0 over 1 440 entries). On hardware a byte at 115 200 baud takes about 2 170 cycles at 25 MHz **[E]**. So R1
  splits (Decisions, 16): `poll-short`, `DELAY` 32, keeps R1's share in the mix, and `poll-long`, `DELAY` 2 170,
  has an ELF of its own outside the mix.

## Departures
- **Not in `./x bench-reference` yet.** Decision 11 keeps the ELFs out of `common.BENCHMARKS` until 6b, so
  `MEMBENCH_PARTS["registers"]` feeds a list of its own, `build.MEMBENCH_REGISTERS`, and `build.MEMBENCH` stays the
  18 data ELFs; `common.verdict` checks the new list's lines. Only one test of others changed: the mix-lines test
  (draft below).
- **The report's name** is `bench-peripherals-competitors-report.md`, after its note, not
  `bench-peripherals-report.md`, which 6b's note would take.
- **The shared behavior moved to bench-board.md**, as the note's table says; the note keeps its heading with a
  pointer, since 6b links to it.
- **`registers_items_call` writes `READY`** at its start, as the note's list names; nothing else of the kernels
  changed beyond the list, and every kernel that polls counts its calls for the polls line (Decision 10).
- **Renode** calls the C model through P/Invoke as designed; no C# copy was needed. A bus error logs and pauses the
  emulation through `IMachine.PauseAndRequestEmulationPause`, so such a run ends at the adapter's timeout.
- **QEMU's tree per device** (the lead's, after the first report): `build_qemu` installs into
  `native/qemu-<version>-bench-<hash>`, keyed by the device's and the C model's hash
  (`tools/bench/peripherals/qemu_tree.py`), beside the archive's plain `native/qemu-<version>`, so worktrees with and
  without this feature, or with another device, never rebuild each other's QEMU in the shared cache. The QEMU
  adapters run their checkout's tree, and their key holds `qemu_tree.py`'s hash; `bin/qemu-system-arm` links the
  tree of the last `./x tools`, which behaves as the archive's without `-device`. `tools/bench/test_qemu_tree.py`
  checks that each file of the device and the model keys the tree, and that `build_qemu`, its build steps stubbed,
  links the tree the adapters run. The plain `native/qemu-11.1.2` still holds this feature's earlier device build;
  the next `./x tools` of a worktree without it rebuilds it plain, once.

## The edit to another author's test
Accepted by the lead and committed: `test_a_mix_prints_its_kernels_lines_in_its_sequence`
(`tools/bench/test_membench.py`) skips a mix outside `build.MEMBENCH`, since `membench-registers`' mix prints its
polls lines first. `MembenchRegistersTest.test_the_mix_prints_its_kernels_polls_lines_then_their_checksums` checks
that mix's order: the polling kernels' polls lines in the sequence's order, then the six kernels' checksum lines in
it. The note's other drafts weren't needed: the line-count, one-bit, and 18-benchmark tests go over `build.MEMBENCH`,
which keeps the data ELFs only.

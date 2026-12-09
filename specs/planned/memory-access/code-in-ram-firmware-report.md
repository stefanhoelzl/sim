# Report: the firmware of code in RAM, on the competitors

Status: feature 5a of [memory-access](README.md), design note [code-in-ram-firmware.md](code-in-ram-firmware.md). It
records the layout of `membench-code`'s nine ELFs, their verdicts and the test firmware's lines on the competitors,
each test ELF's window, and the design note's once-checks, each with its commands.

## Summary
- **Every new ELF passes on every competitor.** The nine ELFs of `membench-code` print `membench-system`'s lines with
  `r0` 1 on QEMU, QEMU `-icount`, Renode, and Unicorn in the competitor build, and on Unicorn in the gate's build.
  `code-ram-loaded` and `code-self-modifying` print the same lines, with `r0` 1, on all four.
- **No competitor disagrees on code written, then run.** The stores of each width into code, the store into the
  instruction right after the `ISB`, the overlay, and pico's chain slot give the same results everywhere.
- **The windows are small:** 3 475 instructions for `code-ram-loaded` and 4 820 for `code-self-modifying`, under the
  note's 20 000.
- **The existing ELFs keep their bytes:** `common.elf_hash` of each of the 194 ELFs of the five builds (38 in the
  gate's, 39 in each competitor build) is the same before and after.

## How the numbers were taken
All runs from the repository root. `S` is a scratch directory; the small scripts that drove the adapters were in `S`
and aren't committed, as in [feature 2's report](membench-data-report.md#how-the-numbers-were-taken).

```sh
# the builds: the gate's, then the competitor build per platform layer
uv run --no-project python -I tools/bench/build.py
for t in cpu-only qemu-an505 renode-l552 unicorn; do uv run --no-project python -I tools/bench/build.py --bench $t; done
# the spike's plugin (spikes/qemu-access-counts.md), for the windows
I=~/.cache/sim-dev/native/qemu-11.1.2/include
P=specs/planned/memory-access/spikes/qemu-access-counts
gcc -O2 -Wall -shared -fPIC -I$I $(pkg-config --cflags glib-2.0) -o $S/libaccess-counts.so $P/access-counts.c \
    $(pkg-config --libs glib-2.0)
```

- **The runs:** each ELF once per simulator through `./x bench-reference`'s adapters (`tools/bench/sims/`: `qemu`,
  `qemu_icount`, `renode`, `unicorn`) and `core.measure`, on the ELF directory `build.elf_dir(<the adapter's
  TARGET>)`; for the gate's build, the `unicorn` adapter on `build.elf_dir()`, whose layout is the CPU-only machine's.
  `core.measure` calls `common.verdict`, which for a `membench-code` ELF checks the stops, `r0`, and the lines; the
  script recorded the stops' verdict, `r0` (`r0.bin`), and the output (`out.bin`) of every run.
- **The comparison of the test firmware**, the one `common.verdict` makes for a membench ELF: stops 1, 2, 0; `r0` 1;
  the output exactly the ELF's lines of `bench/firmware/code-in-ram/expected.txt`, in order.
- **The windows:** QEMU `-icount` (`qemu_icount`'s arguments, `shift=0`) with `-plugin
  $S/libaccess-counts.so,execs=on,out=counts.tsv` (the plugin's default `window=bkpt`, from the instruction after
  `BKPT #1` to `BKPT #2`): the executions summed over the sites. At `shift=0` an instruction is 1 ns of guest time,
  so the count is the window's guest time in ns. `-icount` alone gives no reading of guest time at the triggers: the
  stop protocol reports none, so the plugin counts what `-icount` would time.
- **The ELF hashes:** `common.elf_hash` of every ELF of the five build directories (`build.elf_dir()` and
  `build.elf_dir(<target>)` for the four targets), before the change (at bdc28e221) and after it, compared name by
  name.
- **The layout:** each `membench-code` ELF's `.map` (the line `. = ALIGN (0x1000)` and the `*fill*` before it give
  the last code byte) and its symbols (`arm-none-eabi-nm`), per build.

## membench-code
### The verdicts
| ELF | QEMU | QEMU `-icount` | Renode | Unicorn | Unicorn, gate's build |
|---|---|---|---|---|---|
| `membench-code-queue` | pass | pass | pass | pass | pass |
| `membench-code-stream` | pass | pass | pass | pass | pass |
| `membench-code-lists` | pass | pass | pass | pass | pass |
| `membench-code-alloc` | pass | pass | pass | pass | pass |
| `membench-code-packets` | pass | pass | pass | pass | pass |
| `membench-code-calls` | pass | pass | pass | pass | pass |
| `membench-code-copies` | pass | pass | pass | pass | pass |
| `membench-code-interpreter` | pass | pass | pass | pass | pass |
| `membench-code` | pass | pass | pass | pass | pass |

Every run printed exactly its lines of `bench/firmware/membench/expected.txt`, which are `membench-system`'s; `r0` is 1.

### The layout
Per build, the last byte of code and constants, the first byte of `.data` and `.bss` (a 4 KB page boundary above it),
the end of `.bss`, and whether `vectors`, `Reset_Handler`, `Exception_Handler`, `bench_exit`, and `__main_veneer` are
in flash and every other function (`nm` types `T`, `t`) in RAM. Literal pools are inside the functions' `.text`, so
in RAM with them.

| ELF | Build | Code ends | `.data`, `.bss` start | `.bss` ends | Boot in flash | Functions in RAM |
|---|---|---:|---:|---:|---|---|
| `membench-code-queue` | gate's (`cpu-only`) | 0x20000733 | 0x20001000 | 0x200042a4 | yes | all 12 |
| `membench-code-stream` | gate's (`cpu-only`) | 0x20000fa7 | 0x20001000 | 0x20002dcc | yes | all 20 |
| `membench-code-lists` | gate's (`cpu-only`) | 0x20000953 | 0x20001000 | 0x20002a80 | yes | all 14 |
| `membench-code-alloc` | gate's (`cpu-only`) | 0x20000b7f | 0x20001000 | 0x20004a04 | yes | all 19 |
| `membench-code-packets` | gate's (`cpu-only`) | 0x200016ff | 0x20002000 | 0x200057c4 | yes | all 34 |
| `membench-code-calls` | gate's (`cpu-only`) | 0x20000adb | 0x20001000 | 0x20002f14 | yes | all 39 |
| `membench-code-copies` | gate's (`cpu-only`) | 0x20000e37 | 0x20001000 | 0x20004708 | yes | all 19 |
| `membench-code-interpreter` | gate's (`cpu-only`) | 0x200013d5 | 0x20002000 | 0x20007528 | yes | all 24 |
| `membench-code` | gate's (`cpu-only`) | 0x20005a51 | 0x20006000 | 0x200177d8 | yes | all 132 |
| `membench-code-queue` | `cpu-only`, `renode-l552`, `unicorn` | 0x20000737 | 0x20001000 | 0x200042a4 | yes | all 12 |
| `membench-code-stream` | `cpu-only`, `renode-l552`, `unicorn` | 0x20000fab | 0x20001000 | 0x20002dcc | yes | all 20 |
| `membench-code-lists` | `cpu-only`, `renode-l552`, `unicorn` | 0x20000957 | 0x20001000 | 0x20002a80 | yes | all 14 |
| `membench-code-alloc` | `cpu-only`, `renode-l552`, `unicorn` | 0x20000b83 | 0x20001000 | 0x20004a04 | yes | all 19 |
| `membench-code-packets` | `cpu-only`, `renode-l552`, `unicorn` | 0x20001703 | 0x20002000 | 0x200057c4 | yes | all 34 |
| `membench-code-calls` | `cpu-only`, `renode-l552`, `unicorn` | 0x20000ae3 | 0x20001000 | 0x20002f14 | yes | all 39 |
| `membench-code-copies` | `cpu-only`, `renode-l552`, `unicorn` | 0x20000e3b | 0x20001000 | 0x20004708 | yes | all 19 |
| `membench-code-interpreter` | `cpu-only`, `renode-l552`, `unicorn` | 0x200013d9 | 0x20002000 | 0x20007528 | yes | all 24 |
| `membench-code` | `cpu-only`, `renode-l552`, `unicorn` | 0x20005a59 | 0x20006000 | 0x200177d8 | yes | all 132 |
| `membench-code-queue` | `qemu-an505` | 0x380008cb | 0x38001000 | 0x380042b0 | yes | all 13 |
| `membench-code-stream` | `qemu-an505` | 0x3800113f | 0x38002000 | 0x38003dd8 | yes | all 21 |
| `membench-code-lists` | `qemu-an505` | 0x38000aeb | 0x38001000 | 0x38002a88 | yes | all 15 |
| `membench-code-alloc` | `qemu-an505` | 0x38000d17 | 0x38001000 | 0x38004a0c | yes | all 20 |
| `membench-code-packets` | `qemu-an505` | 0x38001897 | 0x38002000 | 0x380057d0 | yes | all 35 |
| `membench-code-calls` | `qemu-an505` | 0x38000c77 | 0x38001000 | 0x38002f1c | yes | all 40 |
| `membench-code-copies` | `qemu-an505` | 0x38000fcf | 0x38001000 | 0x38004714 | yes | all 20 |
| `membench-code-interpreter` | `qemu-an505` | 0x3800156d | 0x38002000 | 0x38007530 | yes | all 25 |
| `membench-code` | `qemu-an505` | 0x38005bed | 0x38006000 | 0x380177e0 | yes | all 133 |

- **The flash part** (`.boot`, 200 bytes on `cpu-only`, `renode-l552`, and `unicorn`, 216 on `qemu-an505`): the
  vector table at the flash base, `Reset_Handler` at 0x40 above it, `Exception_Handler`, `bench_exit`, and
  `__main_veneer` (`ldr.w pc, [pc]` and `main`'s address with the Thumb bit), as the design read's trial link showed.
  `bench_exit` needs no veneer.
- **`Trigger_Handler`:** on `cpu-only` and `unicorn` it is `Exception_Handler`'s alias, in flash; on `renode-l552` it
  is in its own page `.trigger` of the flash (0x0807_F000). On `qemu-an505` it is `trigger.c`'s, in `.boot` too (the
  lead's answer, [the note's changes](code-in-ram-firmware.md#changes-by-the-author)), at 0x1000_00BC in
  `membench-code`; its call of `trigger`, in RAM, goes through the veneer `__trigger_veneer` (0x1000_00D0), so no
  vector points into RAM that isn't copied yet. `trigger` itself, its strings, and its state are in RAM, so a fault
  inside the copy loop, the one fault before the copy ends, still reaches RAM that isn't copied (the diff read's
  finding 4, accepted as a limit). In every other ELF `.boot` sits with the code, and their bytes stay
  the same. The `membench-code` ELFs of `qemu-an505` with this change passed their verdicts on QEMU and QEMU
  `-icount` again.
- **The copy loop** stays a loop at `-O2` (`arm-none-eabi-objdump -d -j .boot membench-code.elf`, `qemu-an505`):

```text
1000005a:  f853 0b04   ldr.w  r0, [r3], #4
1000005e:  428b        cmp    r3, r1
10000060:  f842 0b04   str.w  r0, [r2], #4
10000064:  d1f9        bne.n  1000005a <Reset_Handler+0x1a>
   ...
10000086:  f000 f81f   bl     100000c8 <__main_veneer>
10000090:  f000 f80e   bl     100000b0 <bench_exit>
```

- **The room in RAM:** `membench-code`, the largest, ends its `.bss` at 0x2001_77D8 on `renode-l552`, 94 KB of the
  192 KB of SRAM1; with the 8 KB of stack, about 90 KB are left.

## The test firmware
### The lines and the windows
| ELF | Lines | QEMU | QEMU `-icount` | Renode | Unicorn | Window, instructions |
|---|---:|---|---|---|---|---:|
| `code-ram-loaded` | 4 | pass | pass | pass | pass | 3 475 |
| `code-self-modifying` | 6 | pass | pass | pass | pass | 4 820 |

The four simulators printed the same lines with `r0` 1; they are `bench/firmware/code-in-ram/expected.txt`. The
lines don't depend on the RAM base: QEMU's code runs at 0x3800_0000, the others' at 0x2000_0000. The test ELFs have
no sizes, so both builds link the same code; the gate's build on Unicorn printed the same lines too. The windows are
QEMU `-icount`'s in the competitor build on `qemu-an505`, measured twice, the same each time.

### The stores into code
`arm-none-eabi-objdump -d code-self-modifying.elf` (`cpu-only`) shows each case's store and the barriers after it:
`strh` of a `MOVS` and `dsb sy; isb sy` (0x0800_03B0); `strb` into an `ADDS`'s immediate (0x0800_040E); `str` of a
word over two `MOVS`, and `str` at an address 1 above a word over three halfwords; `ldmia.w r8, {r2-r5}; stmia.w r9,
{r2-r5}` of four words of code (0x0800_054E); `strh` of the `MOVW`'s second halfword; pico's slot written by four
`strh` and a `str` of the literal. The piece `next` holds the store into the instruction after the barriers in one
straight-line block:

```text
080009e0:  8008       strh  r0, [r1, #0]
080009e2:  f3bf 8f4f  dsb   sy
080009e6:  f3bf 8f6f  isb   sy
080009ea:  2000       movs  r0, #0        <next_target>: the instruction stored
```

`code-ram-loaded`'s pieces show the `TBB` table, the `MOVW` at a halfword that isn't word aligned (offset 2), and the
`LDR` (literal) and `ADR` of its own pool; every piece starts and ends on a word.

## The once-checks
- **Each line changed by one bit fails:** for each of the 10 lines of `bench/firmware/code-in-ram/expected.txt`, each
  of its 32 bits flipped makes the comparison fail for every simulator's run (320 changes).
- **A build with one written instruction left out changes its line** (a copy of the sources in `S`, built with
  `build.link` and the same flags, run on QEMU and Unicorn):
  - `code-self-modifying` without the `STM` of four words of code: its second line is `0x071b03a7`, not `0x5444fbb4`,
    and `r0` is 0;
  - `code-ram-loaded` without the overlay's copy of the second function over the first: its fourth line is
    `0x05ec7bdd`, not `0xea4ffee9`, and `r0` is 0.
- **`membench-code` with one wrong line fails its verdict:** the tool test
  `test_membench.MembenchCodeTest.test_a_run_with_one_wrong_line_fails`.
- **The existing ELFs' bytes:** all 194 `common.elf_hash` values equal before and after, also after `qemu-an505`'s
  `Trigger_Handler` moved into `.boot`. That move changed only the nine `membench-code` ELFs of `qemu-an505`, which
  passed on QEMU and QEMU `-icount` again; the committed tree's other 240 ELFs are, by `common.elf_hash`, the ones the
  runs above used.

## Wall times on Unicorn and QEMU
The lead asked for these after the first runs, where Unicorn took 9 to 29 s per `membench-code` kernel. Three rounds
in the competitor build; in each, per pair, Unicorn ran the `membench-system` ELF, then its `membench-code` twin, then
QEMU the same two, each run through its adapter and `core.measure` (which checked the verdict), pinned to two
physical cores (`core.choose_cpus`) of an AMD Ryzen 7 7840U, beside other sessions' work. The times are the windows
between the triggers in seconds, in run order; the load is the range of the 1-minute load at the start of each of
the pair's 12 runs.

| Kernel | Unicorn, `membench-system` | Unicorn, `membench-code` | QEMU, `membench-system` | QEMU, `membench-code` | Load |
|---|---:|---:|---:|---:|---:|
| `queue` | 6.60 / 14.29 / 6.25 | 10.55 / 14.37 / 7.30 | 0.96 / 1.90 / 1.02 | 1.05 / 1.80 / 0.97 | 5.9 to 11.5 |
| `stream` | 6.13 / 12.83 / 10.27 | 11.05 / 11.09 / 6.36 | 2.47 / 1.67 / 1.14 | 2.97 / 2.55 / 1.12 | 5.7 to 12.7 |
| `lists` | 15.96 / 10.77 / 6.28 | 17.78 / 15.14 / 6.69 | 2.56 / 2.82 / 1.14 | 1.29 / 2.82 / 1.14 | 6.9 to 16.4 |
| `alloc` | 6.25 / 11.48 / 5.15 | 6.81 / 6.19 / 7.71 | 1.29 / 1.06 / 1.64 | 1.06 / 1.03 / 1.58 | 6.8 to 16.7 |
| `packets` | 6.70 / 6.45 / 8.28 | 8.35 / 7.06 / 8.08 | 1.55 / 1.24 / 1.39 | 1.55 / 1.18 / 1.82 | 7.5 to 14.8 |
| `calls` | 22.81 / 13.20 / 14.37 | 25.31 / 18.96 / 13.99 | 5.38 / 2.58 / 2.32 | 4.04 / 2.12 / 1.88 | 6.4 to 15.9 |
| `copies` | 11.39 / 6.49 / 5.93 | 13.56 / 7.02 / 6.59 | 1.41 / 0.66 / 0.64 | 1.23 / 0.67 / 0.63 | 6.2 to 14.3 |
| `interpreter` | 12.39 / 7.30 / 6.63 | 7.05 / 8.11 / 6.46 | 5.71 / 3.31 / 5.41 | 3.93 / 1.61 / 3.82 | 6.2 to 12.8 |
| the mix | 15.88 / 6.83 / 15.46 | 17.14 / 7.40 / 14.85 | 2.83 / 1.14 / 2.44 | 2.97 / 1.15 / 2.46 | 6.6 to 17.8 |

## Commits not kept
The commit this note names that neither main nor memory-access holds (bdc28e221) was a prototype, spike, baseline, or
state before a rebase; it wasn't kept, and the numbers here stand.

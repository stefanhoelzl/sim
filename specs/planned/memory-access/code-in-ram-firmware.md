# Feature 5a: the firmware of code in RAM, on the competitors

Status: built (e94386c48); the design read's nine findings folded in, accepted by the lead (2026-12-03). Milestone:
[memory-access](README.md). Concept: [concept.md](concept.md), "Code that changes". Benchmarks:
[workloads.md](workloads.md); `membench-system`: [membench-data.md](membench-data.md). Feature 5b runs this firmware
on sim ([code-in-ram.md](code-in-ram.md)).

Oracle tests: 5f1b4e87a, none of sim: the output QEMU 11.1.2, Renode 1.17.0, and Unicorn 2.1.3
(`env/versions.toml`) agree on is the verdict, as for `bench/firmware/membench/expected.txt`.

## Goal
The firmware that feature 5b needs, with its expected output, built and checked on the competitors only, so that it
runs beside feature 4 ([process](../../process/README.md) principle 8): `membench-code`, which is `membench-system`
linked to RAM, its eight kernels and its mix, and two test firmwares, one that loads code into RAM and one that
changes its own code. Done when:
- the nine ELFs of `membench-code` build in both of `tools/bench/build.py`'s builds, for every target, and pass
  their verdicts on QEMU, QEMU `-icount`, Renode, and Unicorn in the competitor build, and on Unicorn in the gate's
  build;
- `code-ram-loaded` and `code-self-modifying` build for every target and print the same lines on QEMU,
  QEMU `-icount`, Renode, and Unicorn; the lines are in `bench/firmware/code-in-ram/expected.txt`;
- the loaded segments of every existing ELF are unchanged (`common.elf_hash`), so `bench/reference/reference.json`
  stays current;
- `./x test-tools tools/bench` and `./x gate` pass. Nothing of sim changes, and `./x bench` runs the benchmarks it
  runs today.

## Public API
None.

## membench-code
- **What it is.** `membench-system`'s nine ELFs, the eight kernels and the mix, their sources, calls, counts, and
  `MEMBENCH_SCALE` unchanged, linked so that their code runs from RAM
  ([the study's report](study/report.md#membench-code)). They have no write into code (the report's Decision 4).
- **The names** follow membench's scheme, `membench-<part>-<kernel>` and `membench-<part>`, with the part `code`:
  `membench-code-queue` to `membench-code-interpreter`, and the mix `membench-code`. `build.py` lists them in
  `MEMBENCH_CODE`, built from `MEMBENCH_PARTS["system"]`, and builds them from it. `common.verdict` checks the lines
  of an ELF in `build.MEMBENCH` or `build.MEMBENCH_CODE`. `MEMBENCH_CODE` stays out of `build.MEMBENCH` and so out
  of `common.BENCHMARKS` until feature 5b.
- **Who copies, and where.** The start-up, before `main` and so before the start trigger, outside the window. A second
  section layout, `bench/firmware/common/sections-ram.ld`, places in flash only the vector table and the section
  `.boot`: the start-up's `Reset_Handler` and `Exception_Handler` (`startup.c`) and `bench_exit` (`bench.c`), all
  that runs before the copy, so that nothing reached before the copy runs from RAM. It places `.text`, the literal
  pools inside it, and `.rodata` into the `.data` output section, in RAM with its load address in flash. The pattern
  stays `*(.text .text.*)`, since `main` is in `.text.startup`. `Reset_Handler`'s existing `.data` loop copies them,
  with no change to its code. `sections.ld` matches `.boot` in the same statement as the code, `*(.boot .text
  .text.*)`, so each object's sections keep their order: `Reset_Handler` stays at 0x0800_0040 in the CPU-only build,
  `Exception_Handler` after it, and `bench_exit`, the last function of `bench.c`, after the rest of it. The existing
  ELFs keep their bytes, and `common.elf_hash` confirms it.
- **Code and data on separate pages.** `sections-ram.ld` puts `. = ALIGN(4096)` after the code and `.rodata`, before
  the writable `.data`, so `.data` and `.bss` start on a 4 KB page with no code. The map shows it. Why: Unicorn
  never marks a page with translated code dirty, so every store to it takes `notdirty_write`
  (Unicorn 2.1.3 qemu/accel/tcg/cputlb.c:1189-1215); without the gap the kernels' stores to `.bss` share a page with
  code (the design read's trial link: code ends at 0x2000_5a64 and `.bss` starts at 0x2000_5a68 on `cpu-only`).
- **The layout per target.** Each target's `memory.ld` keeps its `MEMORY` (and Renode's `.trigger`) and loses its
  `INCLUDE sections.ld`; `build.py`'s `link` passes the layout as a second `-T`, `sections.ld` for every ELF and
  `sections-ram.ld` for the nine ELFs of `membench-code`, and drops its `-L` for `bench/firmware/common`, which only
  the `INCLUDE` used. The header comments of `sections.ld` and of each `memory.ld` say so: a `memory.ld` holds
  `MEMORY` only, and `build.py` passes the layout after it. The pinned binutils link two `-T` scripts on `cpu-only`,
  `renode-l552`, and `qemu-an505` (the design read's trial link).
- **The sizes** (`arm-none-eabi-size` of today's `membench-system`, the largest of the nine, since it holds every
  kernel): `.text` 23 132 bytes on the CPU-only machine, 23 552 on `qemu-an505`; `.bss` 71 640, the output buffer
  included; the stack at least 8 KB (`sections.ld`'s check); the page gap at most 4 KB. In RAM that is about 105 KB:

| Target | RAM, its base | Code runs from | Room left |
|---|---|---|---|
| `cpu-only`, `unicorn` | 768 KB, 0x2000_0000 | 0x2000_0000 | about 663 KB |
| `qemu-an505` | SSRAM2, 2 MB, 0x3800_0000 | 0x3800_0000 | about 1.9 MB |
| `renode-l552` | SRAM1, 192 KB, 0x2000_0000 | 0x2000_0000 | about 87 KB |

  On `qemu-an505` the role of flash is SSRAM1 already (`targets/qemu-an505/memory.ld`), so `membench-system` there
  runs from RAM too; only sim and Renode tell the two regions apart.
- **Their expected lines** are `membench-system`'s, under the `code` names, in `bench/firmware/membench/expected.txt`:
  each kernel's one line as `membench-system-<kernel>`'s, and the mix's eight as `membench-system`'s, 16 lines in
  all. No result of a kernel depends on an absolute address (membench-data.md, "How the kernels are written"). The
  competitors confirm them.
- The nine ELFs join `common.BENCHMARKS`, `./x bench`, `bench/numbers.toml`, and `./x bench-reference` in feature 5b,
  since sim at 903cd57fc stops at a fetch from RAM (`StopReason::Unsupported`, cortex-m lib.rs:71). They add about a
  fifth to `./x bench` and to the gate's benchmark tests then ([Decisions](#decisions)).

## The test firmware
Two ELFs in `bench/firmware/code-in-ram/`, linked with `sections.ld`, with `bench.h`'s output, triggers around their
work, and `BKPT #0` with `r0` its verdict, so that the competitors' adapters run them as they run a benchmark.
- **How it is written.** The code that the cases copy and write is assembly, in one `.S` file per ELF, with a label
  at the start and the end of each piece; `main` copies a piece from its start label to its end label. `main`, the
  checks, and the output are C. Each RAM destination is a buffer in `.bss` whose address is congruent to its source's
  modulo 4, so literal loads, `ADR`, and the 32-bit instruction at an odd halfword keep their alignment in the copy.
  Code calls across flash and RAM through a register (`BLX`), since a `BL` from flash reaches no RAM address.
- **No result depends on an absolute address**, as membench-data.md's code rules ask: a pointer is never hashed,
  compared by value, or folded into a checksum, so the targets' RAM bases (0x2000_0000, 0x3800_0000) print the same
  lines.
- **The output.** Each ELF prints one `checksum: 0x%08x` line per case below, over every result of the case by value.
  Each case also checks what it can by itself, as membench's kernels do: the RAM copy's result equals the flash
  original's, and a rewritten `MOVS` returns the immediate written. `main` returns 0 when every check holds, and
  `Reset_Handler`'s `bench_exit(main() == 0)` sets `r0` to 1.
- **The expected file**, `bench/firmware/code-in-ram/expected.txt`, has membench's line format: one line
  `<elf> checksum: 0x%08x` per line of the ELF's output, in output order; a line starting with `#` is a comment.
  Feature 5b's test reads this file.
- **The barriers.** Each case writes into code and then runs it only after `DSB` and `ISB`, as the architecture asks
  (concept, "Code that changes"): the competitors guarantee no more, and sim's stronger rule, the next instruction,
  is feature 5b's unit tests.
- **The window.** Each window stays under about 20 000 instructions, so that 5b can slice it at every cycle; one size
  serves both builds. QEMU `-icount` measures it: at `shift=0` one instruction is 1 ns of guest time, so the window's
  time between the triggers is its count of instructions. The report gives each ELF's number.
- **`code-ram-loaded`**, the overlay and `PICO_COPY_TO_RAM` patterns of the study (H15, H16, R19), the code copied
  by `main` inside the window:
  - functions copied from flash to RAM and called: a loop, an IT block, a `TBB` table, a 32-bit instruction at a
    halfword that isn't word aligned, a literal-pool load from the RAM copy;
  - calls from RAM to flash and back;
  - one function copied to two RAM addresses and run at both;
  - an overlay: a second function copied over the first at the same address, then called; then the first again.
- **`code-self-modifying`**, the study's `code-written` (H14) and the cases the marks must see:
  - a `MOVS r0, #imm` rewritten by a halfword store, then run, for 64 values;
  - a store of each width into code: a byte into an immediate, a word over two 16-bit instructions, an unaligned
    word over three halfwords, an `STM` of four words of code, the second halfword of a 32-bit instruction alone;
  - a store into the instruction right after the `ISB`: the store, `DSB`, `ISB`, and the stored instruction in one
    straight-line block, so the first instruction after the barriers is the new one;
  - pico's interrupt-chain slot: a template of a few halfwords and a literal word, written per entry, then branched to;
  - a literal word beside the code changed, then loaded by that code: data, which the marks don't cover;
  - a store that writes the bytes already there, then the code run again.
- The ELFs aren't benchmarks: they never join `common.BENCHMARKS` or `./x bench-reference`. 5a runs them on the
  competitors once, through the adapters' run functions, with the commands in this feature's report
  ([Decisions](#decisions)); 5b runs them on sim against the same file. The report's comparison, per ELF and
  emulator, is the one `common.verdict` makes for a membench ELF: stops 1, 2, 0; `r0` 1; and the output's lines
  exactly the ELF's lines in `expected.txt`, in order.

## Tests that decide "done"
- The nine ELFs of `membench-code` on QEMU, QEMU `-icount`, Renode, and Unicorn in the competitor build, and on
  Unicorn in the gate's build: `common.verdict` against their lines.
- A tool test in `tools/bench/test_membench.py`: a `membench-code` run with one wrong line fails its verdict.
- The two test ELFs on QEMU, QEMU `-icount`, Renode, and Unicorn: the same lines on all four, written once to
  `expected.txt`; each line changed by one bit fails the report's comparison; a build with one written instruction
  left out changes its line; each window's number from QEMU `-icount`.
- Each ELF's disassembly and map (`arm-none-eabi-objdump -d`, the `.map`) in the report: in each of
  `membench-code`'s nine, the kernels and literal pools at RAM addresses, `.data` on a 4 KB page above the last code
  byte, `Reset_Handler`, `Exception_Handler`, `bench_exit`, `main`'s veneer, and the vectors in flash; the test ELFs'
  stores into code.
- `common.elf_hash` of each existing ELF in both builds, before and after: unchanged.
- `./x test-tools tools/bench`: `build.py`'s lists with the new ELFs.

## Risks
- A competitor may disagree on code written then run: QEMU's and Renode's translators invalidate translated code on
  a write and end a block at `ISB`, and Unicorn is built on QEMU; none of it is checked yet. A disagreement goes to
  the lead, not into the firmware.
- `Reset_Handler` in flash calls `main` in RAM, 384 MB away, past `BL`'s 16 MB: the linker adds the long-branch
  veneer `__main_veneer` (`ldr.w pc, [pc]`) in flash, as the design read's trial link shows. The author checks it in
  the map. `bench_exit` is in `.boot`, so it needs no veneer from flash.
- The compiler may turn the copy loop into a `memcpy` call, which would run from RAM before the copy; at `-O2` it
  doesn't today (the disassembly of `Reset_Handler`). The report shows the loop.
- Renode's 87 KB of room: a later version of `membench-system` that grows by more no longer fits on Renode.

## Mechanisms added, each with what it replaces
- `sections-ram.ld` and the `.boot` section: none replaced; `sections.ld` stays every other ELF's layout.
- The layout as a second `-T`: the `INCLUDE` in each target's `memory.ld` and `link`'s `-L`.
- `build.MEMBENCH_CODE`: none replaced; feature 5b moves it into `common.BENCHMARKS`.
- `build.CODE_IN_RAM`, the test firmware's list: none replaced.
- `bench/firmware/code-in-ram/` and its `expected.txt`: none replaced.

## What it deletes
`INCLUDE sections.ld` in each target's `memory.ld`, and `build.py`'s `-L` for `bench/firmware/common`.

## Decisions
The human's, 2026-12-02, on the draft's two questions:
1. **All nine ELFs linked to RAM**, the eight kernels of `membench-system` and its mix, named by membench's scheme
   (`membench-code-<kernel>`, `membench-code`). Why: every part of membench is one ELF per kernel and one mix (the
   study's report, Decision 3); the cost is about a fifth more of `./x bench` and of the gate's benchmark tests.
2. **The test firmware is checked on the competitors once**, with the commands in the feature's report, as feature
   2's plugin runs were. Why: the firmware is frozen like a benchmark, the expected file is its record, and a tool
   option would serve one feature (process principle 6).

## Changes after the design read
The design read's nine findings, accepted by the lead on 2026-12-03, folded into the sections above:
1. The nine ELFs get a named list, `build.MEMBENCH_CODE`, built from `MEMBENCH_PARTS["system"]`, which
   `common.verdict`'s line check covers and `common.BENCHMARKS` doesn't take until 5b; a tool test shows that a
   `membench-code` run with a wrong line fails. The draft had no list, so `verdict` checked no line of theirs
   (common.py:134).
2. The test firmware's code is assembly with labels at its bounds, linked with `sections.ld`, each destination
   congruent to its source modulo 4, and each call across flash and RAM through a register.
3. `ALIGN(4096)` between the code and the writable `.data` and `.bss` in `sections-ram.ld`, shown in the map.
4. The store into code that runs next targets the instruction after the `DSB` and `ISB`, in one straight-line
   block; the draft named the instruction right after the store, which is the `DSB`.
5. `build.py`'s `-L` for `common` goes, the comments of `sections.ld` and each `memory.ld` follow the second `-T`,
   and the veneer risk names `bench_exit`'s veneer beside `main`'s.
6. The report's comparison, the expected file's line format that 5b reads, and what sets `r0` are named.
7. membench-data.md's rule that no result depends on an absolute address holds for the test firmware.
8. QEMU `-icount` at 1 ns per instruction measures each window; the number is in the report.
9. Done-when and the tests name the same emulators: QEMU, QEMU `-icount`, Renode, and Unicorn.

The lead's, 2026-12-03: `Exception_Handler` goes into `.boot` with `Reset_Handler`, so the vector table in flash
never points into RAM that isn't copied yet.

The lead's, 2026-12-03: `bench_exit`, which both handlers call, goes into `.boot` too, so nothing reached before
the copy runs from RAM; the map check names it, and the veneer risk drops `__bench_exit_veneer`.

## Changes by the author
The author's, accepted by the lead on 2026-12-03 ([the report](code-in-ram-firmware-report.md)):
1. The study's `study/runs/runs.py` linked with `-L` for `bench/firmware/common` and `qemu-an505`'s `memory.ld`,
   which included `sections.ld`; it passes `sections.ld` as a second `-T`, as `build.py` does, so it still links.
2. Each window is counted by the spike's plugin (`execs=on`, from the instruction after `BKPT #1` to `BKPT #2`)
   under QEMU `-icount shift=0`, at 1 ns per instruction: the stop protocol reports no guest time at the triggers.
3. `build.MEMBENCH_CODE` is a dict from each `membench-code` name to the `membench-system` ELF it links, iterated and
   tested for membership as a list; the macro `BENCH_BOOT` in `bench.h` names the section `.boot`.
4. On the lead's answer: `qemu-an505`'s `Trigger_Handler` (`trigger.c`) goes into `.boot`, so that QEMU's HardFault
   vector never points into RAM not copied yet; the existing ELFs keep their bytes.

## Commits not kept
The commits this note names that neither main nor memory-access holds (e94386c48, 5f1b4e87a and 903cd57fc) were
prototypes, spikes, baselines, or states before a rebase; they weren't kept, and the numbers here stand.

# Feature 5a: the firmware of code in RAM, on the competitors

Status: draft for the design read. Milestone: [memory-access](README.md). Concept: [concept.md](concept.md),
"Code that changes". Benchmarks: [workloads.md](workloads.md); `membench-system`: [membench-data.md](membench-data.md).
Feature 5b runs this firmware on sim ([the milestone's features](README.md#features)).

Oracle tests: 8a0c6fe8a, none of sim: the output QEMU 11.1.2, Renode 1.17.0, and Unicorn 2.1.3
(`env/versions.toml`) agree on is the verdict, as for `bench/firmware/membench/expected.txt`.

## Goal
The firmware that feature 5b needs, with its expected output, built and checked on the competitors only, so that it
runs beside feature 4 ([process](../../process/README.md) principle 8): `membench-code`, which is `membench-system`
linked to RAM, and two test firmwares, one that loads code into RAM and one that changes its own code. Done when:
- `membench-code` builds in both of `tools/bench/build.py`'s builds, for every target, and passes its verdict on
  QEMU, Renode, and Unicorn in the competitor build, and on Unicorn in the gate's build;
- `code-ram-loaded` and `code-self-modifying` build for every target and print the same lines on QEMU, Renode, and
  Unicorn; the lines are in `bench/firmware/code-in-ram/expected.txt`;
- the loaded segments of every existing ELF are unchanged (`common.elf_hash`), so `bench/reference/reference.json`
  stays current;
- `./x test-tools tools/bench` and `./x gate` pass. Nothing of sim changes, and `./x bench` runs the benchmarks it
  runs today.

## Public API
None.

## membench-code
- **What it is.** The mix `membench-system`, its sources, counts, and `MEMBENCH_SCALE` unchanged, linked so that
  its code runs from RAM ([the study's report](study/report.md#membench-code)). It has no write into code
  (the report's Decision 4).
- **Who copies, and where.** The start-up, before `main` and so before the start trigger, outside the window. A second
  section layout, `bench/firmware/common/sections-ram.ld`, places in flash only the vector table and the start-up's
  `Reset_Handler`, which `startup.c` puts into a section `.boot`; it places `.text`, the literal pools inside it, and
  `.rodata` into the `.data` output section, in RAM with its load address in flash. `Reset_Handler`'s existing
  `.data` loop copies them, with no change to its code. `sections.ld` places `.boot` first after the vectors, where
  `Reset_Handler` is today (0x0800_0040 in the CPU-only build), so the existing ELFs keep their bytes.
- **The layout per target.** Each target's `memory.ld` keeps its `MEMORY` (and Renode's `.trigger`) and loses its
  `INCLUDE sections.ld`; `build.py`'s `link` passes the layout as a second `-T`, `sections.ld` for every ELF and
  `sections-ram.ld` for `membench-code`.
- **The sizes** (`arm-none-eabi-size` of today's `membench-system`): `.text` 23 132 bytes on the CPU-only machine,
  23 552 on `qemu-an505`; `.bss` 71 640, the output buffer included; the stack at least 8 KB (`sections.ld`'s
  check). In RAM that is about 101 KB:

| Target | RAM, its base | Code runs from | Room left |
|---|---|---|---|
| `cpu-only`, `unicorn` | 768 KB, 0x2000_0000 | 0x2000_0000 | about 667 KB |
| `qemu-an505` | SSRAM2, 2 MB, 0x3800_0000 | 0x3800_0000 | about 1.9 MB |
| `renode-l552` | SRAM1, 192 KB, 0x2000_0000 | 0x2000_0000 | about 91 KB |

  On `qemu-an505` the role of flash is SSRAM1 already (`targets/qemu-an505/memory.ld`), so `membench-system` there
  runs from RAM too; only sim and Renode tell the two regions apart.
- **Its expected lines** are `membench-system`'s eight, under the name `membench-code`, in
  `bench/firmware/membench/expected.txt`: no result of a kernel depends on an absolute address (membench-data.md,
  "How the kernels are written"). The competitors confirm them.
- **Only the mix.** One ELF, not eight kernels beside it ([Question 1](#questions-for-the-human)).
- `membench-code` joins `common.BENCHMARKS`, `./x bench`, `bench/numbers.toml`, and `./x bench-reference` in
  feature 5b, since sim at 903cd57fc stops at a fetch from RAM (`StopReason::Unsupported`, cortex-m lib.rs:71).

## The test firmware
Two ELFs in `bench/firmware/code-in-ram/`, with `bench.h`'s output, triggers around their work, and `BKPT #0` with
`r0` its verdict, so that the competitors' adapters run them as they run a benchmark. Each prints one
`checksum: 0x%08x` line per case below, over every result of the case by value. Each writes into code and then runs
it only after `DSB` and `ISB`, as the architecture asks (concept, "Code that changes"): the competitors guarantee no
more, and sim's stronger rule, the next instruction, is feature 5b's unit tests. Each window stays under about
20 000 instructions on Unicorn, so that 5b can slice it at every cycle; one size serves both builds.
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
  - a store into the instruction right after the store's own, in straight-line code, then `DSB`, `ISB`, and the new
    instruction;
  - pico's interrupt-chain slot: a template of a few halfwords and a literal word, written per entry, then branched to;
  - a literal word beside the code changed, then loaded by that code: data, which the marks don't cover;
  - a store that writes the bytes already there, then the code run again.
- The ELFs aren't benchmarks: they never join `common.BENCHMARKS` or `./x bench-reference`. 5a runs them on the
  competitors through the adapters' run functions, with the commands in this feature's report
  ([Question 2](#questions-for-the-human)); 5b runs them on sim against the same file.

## Tests that decide "done"
- `membench-code` on QEMU, QEMU `-icount`, Renode, and Unicorn in the competitor build, and on Unicorn in the gate's
  build: `common.verdict` against its eight lines.
- The two test ELFs on QEMU, Renode, and Unicorn: the same lines on all three, written once to `expected.txt`; each
  line changed by one bit fails its verdict; a build with one written instruction left out changes its line.
- Each ELF's disassembly and map (`arm-none-eabi-objdump -d`, the `.map`) in the report: `membench-code`'s kernels
  and literal pools at RAM addresses, `Reset_Handler` and the vectors in flash; the test ELFs' stores into code.
- `common.elf_hash` of each existing ELF in both builds, before and after: unchanged.
- `./x test-tools tools/bench`: `build.py`'s lists with the new ELFs.

## Risks
- A competitor may disagree on code written then run: QEMU's and Renode's translators invalidate translated code on
  a write and end a block at `ISB`, and Unicorn is built on QEMU; none of it is checked yet. A disagreement goes to
  the lead, not into the firmware.
- `Reset_Handler` in flash calls `main` in RAM, 384 MB away, past `BL`'s 16 MB: the linker adds a long-branch veneer.
  The author checks it in the map.
- The compiler may turn the copy loop into a `memcpy` call, which would run from RAM before the copy; at `-O2` it
  doesn't today (the disassembly of `Reset_Handler`). The report shows the loop.
- GNU ld's handling of two `-T` scripts with the pinned binutils: if it refuses, a target's `memory.ld` keeps its
  `INCLUDE`, and `sections-ram.ld` includes a target's `MEMORY` file of its own.
- Renode's 91 KB of room: a later version of `membench-system` that grows by more no longer fits on Renode.

## Mechanisms added, each with what it replaces
- `sections-ram.ld` and the `.boot` section: none replaced; `sections.ld` stays every other ELF's layout.
- The layout as a second `-T`: the `INCLUDE` in each target's `memory.ld`.
- `bench/firmware/code-in-ram/` and its `expected.txt`: none replaced.

## What it deletes
Nothing.

## Questions for the human
1. **Kernels of `membench-code`.** The mix only, or also the eight kernels linked to RAM. Recommended: the mix only.
   Why: the study defines `membench-code` as one build of `membench-system` (its report's "Parts"); the kernels'
   costs in flash are their own benchmarks already, and eight more ELFs add about a fifth to `./x bench` and to the
   gate's benchmark tests.
2. **How the competitors check the test firmware.** Once, with the commands in the feature's report, as feature 2's
   plugin runs were; or a new option of `./x bench-reference` that runs ELFs without timing them. Recommended: once,
   in the report. Why: the firmware is frozen like a benchmark, the expected file is its record, and a tool option
   would serve one feature (process principle 6).

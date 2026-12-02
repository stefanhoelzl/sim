# Feature 1: the memory patterns of open firmware

Status: draft, for the human; the design read's six findings folded in. Milestone: [memory-access](README.md). Its
result is what the `membench-<part>` benchmarks ([workloads.md](workloads.md)) are compiled from.

## Goal
The fact base [facts/firmware.md](../../facts/firmware.md) has a catalog of how firmware accesses peripherals: 15 open
projects, 579 access sites, measured counts of the corpus images' runs. It leaves gaps (its "Gaps"): no weighting of
sites by rate, no dynamic mix, STM32 only, and little on data, the stack, and code in RAM. This study fills them for
the benchmarks, so that they take their kernels from real firmware, as CoreMark takes list processing, matrices, and a
state machine, and not from the access path's design. Its raw sources (`PAT`, `SR`, `RL`) were in a session's
scratchpad and are gone; what the fact base states stays as stated, with its marks.

Done when the report in this directory has:
- **patterns:** each with where it occurs (project, file, commit) and what it does with memory, in words that name no
  mechanism of the access path or the fast path, so that the kernel writer's brief can name this section alone;
- **properties:** which properties of an access distinguish firmware's accesses, and so what the benchmarks must cover;
  the study decides them, not this note;
- **weights:** per pattern, its weight, with its mark;
- **parts:** which benchmarks there are and where their bounds lie, proposed in place of `membench-data`,
  `membench-code`, and `membench-registers` where the patterns group otherwise; per part its patterns, or "none";
- **kernels:** per benchmark, its kernels and their proportions, each traced to patterns; per kernel, whether its
  result depends on guest time, and its working set against the 192 KB of RAM of the smallest platform and the
  benchmarks' two sizes ([workloads.md](workloads.md#the-benchmarks));

and the human has agreed it. The report's last section, apart from the patterns, lists what the study met that bears
on the fast path, for feature 7.

## Weights
- A pattern's weight is its share of the dynamic accesses of a program's run, in a window after start-up: measured
  (**[M]**) where a run counts it, from source (**[S]**) where the code bounds it (a loop's trip count, a buffer's
  size), and an estimate (**[E]**) otherwise, with its derivation, as the fact base marks its facts.
- A pattern counts when it occurs in at least two projects of different kinds (an RTOS, a HAL, a stack, a library, a
  large project), or when it is a significant share of one project's accesses (a pattern only Zephyr has counts);
  the report states the share it takes as significant and why. One that does neither is reported, without a weight
  in a kernel.
- A kernel's proportion is the weights of its patterns over the programs that have them; the report shows the sum.

## The projects
Proposed, for the human to agree. Chosen by: deployed on microcontrollers in numbers (the Eclipse Foundation's 2024
IoT and embedded developer survey, to cite at its source), source readable, and one at least per kind of code. The
study reads code and copies none: the kernels are written fresh from the patterns, so a project's license limits
nothing but quoting. Each license below is to verify at the commit read. Each project is read in the subsystems its
row names, not whole.

| Kind | Project | License | Why |
|---|---|---|---|
| RTOS | FreeRTOS kernel | MIT | the most used; queues, stream buffers, lists, the heap |
| | Zephyr | Apache-2.0 | the second; `net_buf`, ring buffers, `k_msgq`, the logging subsystem |
| | Eclipse ThreadX | MIT | the third; block and byte pools, queues |
| | Apache NuttX | Apache-2.0 | POSIX on a microcontroller; its file and driver layers |
| | Embassy | MIT or Apache-2.0 | Rust: the async executor, its channels, its drivers |
| HAL | STM32Cube U5 | BSD-3-Clause | the simulated chip's own HAL and LL drivers |
| | NXP MCUXpresso SDK | BSD-3-Clause | NXP's drivers, with their transfer structs and callbacks |
| | Nordic nrfx | BSD-3-Clause | EasyDMA drivers: buffers handed to the hardware |
| | Raspberry Pi pico-sdk | BSD-3-Clause | `hardware_` drivers, code in RAM (`__not_in_flash_func`), the PIO FIFOs |
| | ESP-IDF | Apache-2.0 | `hal`/`ll` layers and IRAM functions; Xtensa and RISC-V, read for its C, not its instructions |
| | TI MSPM0 SDK | BSD-3-Clause (DriverLib) | a register-level driver library |
| Stacks | lwIP | BSD-3-Clause | packet buffers (`pbuf`), checksums, its pools |
| | TinyUSB | MIT | endpoint FIFOs, descriptors in flash |
| | Mbed TLS | Apache-2.0 | AES, SHA, bignums, the TLS record layer's buffers |
| | NimBLE | Apache-2.0 | a Bluetooth host and controller: mbufs, the link layer's timing |
| | OpenThread | BSD-3-Clause | an 802.15.4 and Thread stack: message buffers |
| | FatFs, LittleFS | BSD-1-Clause, BSD-3-Clause | sector buffers, the block cache, wear leveling |
| | coreMQTT, nanopb | MIT, zlib | serializing packed messages |
| Libraries | CMSIS-DSP | Apache-2.0 | filters and transforms over arrays, tables in flash |
| | TensorFlow Lite Micro with CMSIS-NN | Apache-2.0 | an arena, weights in flash |
| | LVGL | MIT | a frame buffer, drawing into RAM |
| Large projects | MCUboot | Apache-2.0 | flash images, hashes, the swap |
| | PX4 | BSD-3-Clause | a flight controller: sensor drivers, uORB messages, estimators |
| | ArduPilot | GPL-3.0 | the second flight controller, read only |
| | Trusted Firmware-M | BSD-3-Clause | the secure side of a Cortex-M33: its partitions and their messages |
| | MicroPython | MIT | an interpreter: its heap, its garbage collector, its bytecode |
| | ZMK | MIT | a keyboard on Zephyr: a matrix scan, a HID report |

Left out: Silicon Labs' Gecko SDK (its Master Software License Agreement), RT-Thread and RIOT (they duplicate the RTOS
row, a reason to add them would be a pattern the others lack), Mbed OS (end of life), wolfSSL and ChibiOS (Mbed TLS
and the RTOS row cover them).

## How
- **Prior work first.** The fact base is the start; outside it, no study of how microcontroller firmware accesses
  memory was found (2026-12-02). What comes nearest, each cited with its source in the report:
  - characterizations of embedded benchmarks: MiBench (2001), its instruction mix and memory accesses; BEEBS
    (arXiv 1308.5174), memory intensity per kernel on Cortex-M0 and M3; EEMBC's characterization of its suites;
  - firmware rehosting and fuzzing, which emulate peripherals without the hardware: P2IM (USENIX Security 2020) and
    Fuzzware (USENIX Security 2022) classify each register access by its code; control, status, and data registers
    recur in later work; ES-Fuzz models data registers;
  - static analysis: MINION (NDSS 2018) finds the regions each task reaches, with peripheral addresses as constants in
    the code.
- **Sources through the corpus.** Each project goes into `corpus/suites.toml`, pinned by commit, fetched and built only
  inside the dev container by `./x corpus` (downloaded code, and its build scripts, run nowhere else); a project only
  read gets a pin without a build. The papers go into `sources/manifest.toml`.
- **Reading** the subsystems each row names, for the patterns and their **[S]** bounds.
- **Runs, for [M].** On QEMU 11.1.2's `mps2-an505` (Cortex-M33), the board Zephyr and FreeRTOS support and our bench
  layer uses, with a TCG plugin that counts accesses per instruction address, region, width, and direction; QEMU has
  memory plugins, so a spike checks first that one gives these counts, and the study builds only what it lacks. Our
  simulator runs no corpus image yet (no peripherals). Projects whose programs need another board (the nRF, RP2040,
  ESP32, and NXP HALs) are read only: their weights are **[S]** or **[E]**.
- **Where things go:** the report and its scripts in this directory; the plugin, if one is built, in the scripts.
  The scripts run with `uv run --no-project`, read the corpus cache, and write nothing outside `target/` and this
  directory.
- `../benchmarks.md` (the earlier plan's pattern workloads) is replaced for this milestone by
  [workloads.md](workloads.md) and this study; its patterns are input like the fact base's.

## Public API
None.

## Tests that decide "done"
None; a study. Its checks: each pattern cites its source at a commit; each weight has its mark and, for **[M]**, its
run's command; each kernel traces to patterns; two runs of one program give the same counts.

## Risks
- The projects chosen decide the patterns: the human agrees the list first.
- A pattern taken out of its project loses its context (an RTOS's scheduling, a driver's interrupts); the report says
  what each kernel keeps of it.
- QEMU's counts follow the program on QEMU's peripherals; the number of polls depends on its timing, so polls are
  counted per event, not per second.
- The weights of read-only projects are not measured; the report keeps them apart.

## What it adds and deletes
The report and its scripts in this directory; pins in `corpus/suites.toml` and `sources/manifest.toml`; nothing in
product code or `x`.

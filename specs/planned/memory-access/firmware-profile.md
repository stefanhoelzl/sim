# Feature 1: the memory patterns of open firmware

Status: draft, for the human. Milestone: [memory-access](README.md). Its result is what the `membench-<part>`
benchmarks ([workloads.md](workloads.md)) are compiled from.

## Goal
A study of the source of open projects ([The projects](#the-projects)): RTOSes, vendor HALs, the stacks firmware is
built from, libraries, and large open embedded projects. It finds how their code accesses memory, and which patterns
recur, so that the benchmarks take their kernels from real firmware, as CoreMark takes list processing, matrices, and
a state machine, and not from the access path's design. Done when the report in this directory gives:
- the patterns, each with where it occurs (project, file, commit) and why it matters to a memory access;
- which properties of an access the study found to distinguish firmware's accesses, and so what the benchmarks must
  cover; the study decides them, not this note;
- the parts of membench: which benchmarks there are and where their bounds lie, proposed in place of `membench-data`,
  `membench-code`, and `membench-registers` where the patterns group otherwise; and per pattern, its benchmark;
- per benchmark, its kernels and their proportions, with the reasons;

and the human has agreed it.

## The projects
Proposed, for the human to agree. Chosen by: deployed on microcontrollers in numbers (the Eclipse Foundation's 2024
survey: FreeRTOS 29 %, Zephyr 21 %, ThreadX 13 % of constrained devices), source readable, and one at least per kind
of code. The study reads code and copies none: the kernels are written fresh from the patterns, so a project's license
limits nothing but quoting. Each license below is to verify at the commit read.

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

## The benchmarks it serves
- Like CoreMark: one self-contained firmware per benchmark, the patterns compiled into kernels with no dependency on a
  project, an RTOS, a HAL, or a peripheral; one checksum decides a run.
- Only the benchmark of peripheral registers (`membench-registers` until the study says otherwise) touches
  peripherals, and only the bench peripherals of [bench-board.md](bench-board.md); which of them, the study decides.

## How
- First, prior work. No study of how microcontroller firmware accesses memory was found (2026-12-02); the study builds
  on what comes nearest and adds what is missing:
  - characterizations of embedded benchmarks: MiBench (2001), its instruction mix and memory accesses; BEEBS
    (arXiv 1308.5174), memory intensity per kernel on Cortex-M0 and M3; EEMBC's characterization of its suites;
  - firmware rehosting and fuzzing, which emulate peripherals without the hardware: P2IM and Fuzzware (USENIX
    Security 2022) classify each register access by its code, and control, status, and data registers recur
    (arXiv 2608.29737); ES-Fuzz (arXiv 2403.06281) models data registers;
  - static analysis: MINION (NDSS 2018) finds the regions each task reaches, with peripheral addresses as constants in
    the code;
  - prior art for the fast path, not for the patterns: SAFIREFUZZ (USENIX Security 2023) rehosts Cortex-M firmware
    near native speed. The report passes it to feature 7.
- Reading the code: the projects' data structures, buffers and queues, drivers, protocol stacks, start-up, and what
  they place in RAM to run. Each source and its commit go into `sources/manifest.toml`.
- Where the code doesn't settle how often a pattern runs, a project's program may be run on a competitor and its
  accesses counted; that is a means of the study, not its subject.
- The projects and the programs read are in the report, each with why.

## Public API
None.

## Tests that decide "done"
None; a study. Its check: each pattern cites its source, and each benchmark's kernels trace back to patterns.

## Risks
- The projects chosen decide the patterns: the human agrees the list of projects first.
- A pattern taken out of its project loses its context (an RTOS's scheduling, a driver's interrupts); the report says
  what each kernel keeps of it.

## What it adds and deletes
The report, committed in this directory; nothing in product code or `x`.

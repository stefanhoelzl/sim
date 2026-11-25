# Feature 4: the compute benchmarks on the core, and the speed check

Status: built (R66; both reads' findings folded in by the lead). Milestone: [cortex-m-core](README.md).
Builds on [feature 3](cortex-m-model.md). No public API; deletes nothing (feature 6 deletes legacy).

## Goal
CoreMark and the 19 kernels of Embench-IoT 1.0 run on `cpu_only` to their end and pass their own self-checks, as
tests of `sim-model-cortex-m`; and `./x gate` checks the interpreter's speed on them against a committed baseline
(testing.md L5). Takes A-coremark-embench-port.

## The firmware
- `bench/firmware/`, taken back from `legacy/bench/firmware/` (R61), only what this feature uses: startup, the
  linker script, the output, `coremark-port/`, `embench-port/`, and one platform layer, `targets/cpu-only/` (the
  U585's flash and SRAM, legacy `targets/u585/memory.ld`; no peripherals, no clock setup: the core runs at its
  configured 160 MHz). Feature 5 adds the other simulators' layers.
- No semihosting: `bench_printf` writes into `bench_out` in SRAM with its length in `bench_out_len`; the run ends in
  `BKPT #0` with `r0` = 1 for success, 0 for failure. The benchmarks' triggers, `start_time`/`stop_time` (CoreMark)
  and `start_trigger`/`stop_trigger` (Embench), each run `BKPT #1` and `BKPT #2` in the ports themselves (legacy
  `core_portme.c:25-26`, `port.c:10-11`), so every target stops at the same two points (feature 5).
- CoreMark: `TOTAL_DATA_SIZE` 2000, the 2K validation run (seeds 0x3415, 0x3415, 0x66), 10 iterations. Its own
  check (`core_main.c`) is incomplete without a time base: `main` returns 0 and "Errors detected" always prints. So
  the test compares the output's lines exactly: "2K validation run parameters for coremark.", seedcrc 0x18f2,
  crclist 0xe3c1, crcmatrix 0x0747, crcstate 0x8d84 (`core_main.c:36-50`), crcfinal for 10 iterations (from a host
  build of the same commit, the oracle outside our core, its value and its derivation cited in the test,
  FAILED_APPROACHES.md:440), the 10-second ERROR line, "Errors detected", and no other line with "ERROR".
  The expected lines live in one file, `bench/firmware/coremark-port/expected.txt`, which this test and feature 5's
  harness both read.
- Embench: `CPU_MHZ` 1 (a workload, never a score; the real-time factor of feature 5 uses our guest time), each
  kernel's sources unmodified; `verify_benchmark` decides `r0`.
- Built natively with the pinned `arm-none-eabi-gcc` (R56), by `tools/bench/build.py`, taken from
  `13e771fc7:legacy/bench/build.py`: CoreMark and Embench fetched at the commits of `sources/manifest.toml` (`coremark-git`,
  `embench-iot-git`) into the source cache, the ELFs into `~/.cache/sim-dev/bench/<key>/`, the key the hash of
  `bench/firmware/`, the build script, both commits, and the compiler's version. Not the corpus: its key holds the
  container's tag, so any pin bump would break the gate until a container rebuild.

## The tests and the gate
- `crates/sim-model-cortex-m/tests/benchmarks/`: one test per benchmark loads its ELF into `cpu_only` (which
  returns the `Image`), runs to a bound of twice its measured cycles, reads `bench_out` through `address_space()`,
  and checks: the core halts at `BKPT #1`, at `BKPT #2`, and at `BKPT #0`, resumed past each trigger with
  `CortexM::resume` (feature 3); `r0`; for CoreMark, the lines above. It prints the cycles between the triggers.
- A test class of its own, `bench` (gate.py's `TEST_CLASSES`), in the `release` profile, outside coverage and
  outside `./x check`. `./x gate` builds the ELFs first (seconds once cached) and passes their directory in
  `SIM_BENCH`; without it the test fails naming `./x gate`.
- The speed check: `examples/speed.rs` runs one benchmark on `cpu_only` to a warm-up, then a window of guest
  cycles inside one `#[inline(never)] fn window`, which callgrind alone counts (`--toggle-collect`); the warm-up runs
  to `BKPT #1` and resumes, and the window lies between the triggers; a stop inside the window fails. `./x gate` runs it for coremark, crc32, matmult-int, huffbench, and nbody
  (rebuild benchmarks.md section 5) in the `release` profile and compares with `speed-baseline.toml` (the counts,
  valgrind's and rustc's versions): more than 2 % above fails (R14); below is reported. `./x speed-baseline` writes
  the file. The translation cache gets a fixed-seed hasher (foldhash, the recorded choice, reuse.md "Policy") so
  counts repeat; the spread over 5 runs is measured before the band is set, and recorded.
- Its tool test: the comparison at 1.9 % and 2.1 % above, and below (tooling-guidelines.md: a silent false pass
  otherwise).

## Tests that decide "done"
Each benchmark test passes; the speed check passes on its baseline; the tool test; measured and recorded in the
milestone file: each benchmark's cycles, the interpreter's host instructions per guest cycle, the spread of the
callgrind counts, and the gate's added time, with the targets: the benchmark class under 60 s and the speed check
under 30 s. A miss is a finding for the human, not a smaller workload.

## Risks
- The benchmarks take about 65 to 135 M guest cycles (legacy's measurements); the interpreter's speed decides
  whether the targets hold.
- A self-check is weak for some kernels (huffbench's round trip, aha-mont64's error count); a comparison with
  Unicorn on the same ELF is in the backlog (ideas.md `B-bench-unicorn-diff`).

## Mechanisms
The firmware and the build script are taken back from legacy (R61); the speed check is new, a thin wrapper over
callgrind.

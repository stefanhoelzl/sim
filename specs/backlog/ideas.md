# Milestone: ideas
Goal: not yet planned.
Concepts from the old deferred.md list (human 2026-10-30 docs-deferred-md), grouped by theme. A concept becomes work
when the human moves it under a goal milestone.

## Topic: isa-and-machines
- `B-trustzone` (hold: concept): TrustZone beyond GTZC/MPCBB (soc-boot topic memory-access): SAU, secure and non-secure states, TF-M boot; with it the core window's non-secure alias 0xE002_xxxx (privileged RAZ/WI, unprivileged BusFault): the core declares extra alias windows that the builder places and that answer by privilege (merges A-ppb-ns-alias, human 2026-10-30 board-ppb-ns-alias (a))
- `B-riscv` (hold: concept): RISC-V as a second ISA front end (sim-isa-rv)
- `B-armv6v7-machines` (hold: concept): Armv6-M and Armv7-M machines (M0/M3/M4 boards) on the same CortexMSpec
- `B-conformance` (hold: concept): Arm conformance beyond what boot needs (A-hw-checks only collects spec deviations)

## Topic: host-io
- `B-offchip-devices` (hold: concept): off-chip devices (sensors, external flash) as endpoints on the interface nets
- `B-zephyr-console` (hold: concept): Zephyr shell, an interactive console on a UART through a host bridge
- `B-host-bridges` (hold: concept): host I/O adapters: virtual COM, Ethernet TAP, USB/IP, GPIO UI (legacy/specs/planned/usage.md)
- `B-streaming` (hold: concept): streaming additions: waveform signals, lazy regions, bulk DMA, analog sources (legacy/specs/planned/pins-and-streaming.md)
- `B-pacing` (hold: concept): real-time pacing modes and lag policies (A-machine-2 S4, dropped from v1.1)
- `B-fmi-hdl` (hold: concept): FMI export and HDL co-simulation

## Topic: debug-and-trace
- `B-replay` (hold: concept): replay of the host-input log (legacy's log came with A-machine-2 S3)
- `B-reverse-debug` (hold: concept): reverse debugging on snapshots and the input log
- `B-trace-exports` (hold: concept): tracing exports (VCD, Perfetto)
- `B-itm` (hold: concept): ITM/SWO trace on the product side (the RTT reader and defmt decoder are A-firmware-suite S8)
- `B-coverage-tooling` (hold: concept): guest code coverage tooling

## Topic: users-and-api
- `B-python-bindings` (hold: concept): Python bindings (PyO3) on the Rust API (legacy/specs/planned/usage.md)
- `B-test-infra-api` (hold: concept): a test infrastructure API and report formats for firmware test users
- `A-license` (hold: concept): license decision for the project's own crates (publish = false until then; port only from permissive sources; the root `deny.toml`)

## Topic: machine-control
- `A-board-files` (hold: needs-design): component registry (decided: generated registration list, legacy/specs/planned/usage.md), derived serde Config, a TOML machine-description file, `sim run --machine` / `--gdb`; legacy's plan: archive/reviews/2026-10-30-machine-1b-plan.md at 922dd838 (human 2026-10-30, from A-machine-1b S8)
- `A-parameter-kinds` (hold: needs-design): two kinds of model parameters in a description (planned reactive-state, D3/V4): instance parameters configure which hardware variant a model is (USART `synchronous`, `smartcard`: set by the board, fixed by the chip), behavior parameters configure how the model behaves (USART `erratum_2_21_2`, model decisions); users override behavior parameters from outside a built board (machine options, the command line, a config file) without changing the board crate, instance parameters stay the board's (human 2026-11-08)
- `A-gdb-watchpoints`: GDB Z2-Z4 watchpoints on DWT comparators (model, an observer middleware on the core's master side on each interconnect input of the core's ports); open when it starts: DWT home, scope and the DDI0553 distillation (archive/reviews/2026-10-30-m5-design-questions.md at 922dd838 Q5-Q7) (human 2026-10-30 m5-watch-only)

## Topic: ci
- `CI-requirements`: gather every requirement for introducing CI: native runners for the 6 hosts (Linux, Windows, macOS on x86-64 and aarch64; aarch64-pc-windows-msvc is Cranelift Tier 3, risk accepted), A-bench-portable, the platform adapters of the JIT runtime, the aarch64 membarrier-per-install cost; macOS signing and notarization are out of scope; oracles stay Linux dev-env tools (human 2026-10-30); the gate's speed check counts with perf on hardware counters, so a CI needs a self-hosted runner on real hardware (human 2026-11-25)
- `A-bench-portable` (hold: parked): the benchmark keeps its precise Linux mode and gets a portable mode elsewhere (wall and process CPU time, peak RSS via psutil, the mode marked in results, competitors only where installed), ./x bench without podman on Windows and macOS, tests with the mode forced on Linux, benchmarking docs; parked: bench stays Linux-only until multi-platform CI exists (human 2026-10-29, 2026-10-30)

## Topic: speed-ideas
Speed ideas no milestone has planned; each is measured when a milestone needs it.

- `B-busy-poll` (hold: concept): busy-poll detection that skips idle polling loops; a poll loop that re-reads an unchanged field jumps to the instant the field changes (P1: about 2 400 reads per character); the optimization rule of [principles](../architecture/principles.md#decisions) rules how it may come (merges A-poll-fast-forward, from reactive-state)
- `B-code-cache` (hold: concept): a persistent translated-code cache across runs
- `A-pgo-bolt`: measurement: release build as release, release+PGO (cargo-pgo, llvm-profdata) and release+PGO+BOLT, trained on other workloads than the measured ones; report every bench row, the build time per variant and the Rust vs generated-code split; the gate's speed check stays without PGO; adopting it is the human's decision (human 2026-10-30 pgo-bolt)
- `A-translator-overhead`: the translator's whole run costs 4.0 to 6.7 host instructions per guest cycle and its bench window 3.2 to 4.3 (handler-tier feature 3; the spike: 2.5 to 3.9); profile CoreMark and nsichneu with callgrind, split into process start and ELF load, compiles, the flag stores before each access and each clobbering scope, and the reloads of the unmapped registers R8 to R12
- `A-state-field-types`: narrower types for the fields of `Armv8mState` (a `bool` for a flag, a `u8` for ITSTATE), measured against the speed check; the generated code writes the fields, so a type must accept every value it can write (handler-tier feature 6)
- `A-fp-P4`: A-fp P4, the native FP fast path with a QEMU-hardfloat-style guard, only on measured need
- `A-guard-arena-design` (hold: concept): guard-region arena for guest RAM: loads and stores without the 5-instruction address check, backpatch on fault, slow accesses out of host page protection; a wall-clock A/B prototype is the go rule; the hosts decision of [principles](../architecture/principles.md#decisions) rules out host faults for MMIO, and whether a RAM guard region may fault is for the design that takes it; measured on legacy (G0, 90eaeae2): Ir with the arena S1 -20.6 %, crc32 -11.1 %, matmult -22.3 %, huff -15.7 %, S4 -2.1 %, left: a disassembly diff for the gap to the study estimates and a negative test for rule 5; a guard unit after each region also removes the edge flag of the last RAM page below an unmapped page, which the initial SP at the RAM end makes hot stack frames pay (measured in reactive-state phase 1b, study branch study/reactive-state-1b-pagesize 85cb00b88: s5_huffbench 1.5 % at 4 KiB pages, +18 % at 8 and 16 KiB), so 16 KiB pages would beat 4 KiB (s3_dma -14.2 %, s4_startup -4.7 %, huffbench -1.6 %) and the page size gets re-measured with it; input: archive/reviews/2026-10-28-guard-arena-design-rev2.md at 922dd838 (a concept with its review and rev 1, its Q1-Q10 open) and archive/reviews/2026-10-28-guard-arena-study.md, -g0.md at 90eaeae2 (merges A-guard-arena-g0-2 and A-guard-arena-page-edge; human 2026-10-28 guard-arena-next (a), 2026-11-12)

## Topic: jit
- `B-jit-segment-charge` (hold: concept): a JIT keeps the budget rule (an instruction starts only before the deadline) by charging per straight-line segment: an entry test that every instruction of the segment starts before the deadline, a check after each `Charge`, and an instruction-by-instruction fallback when the deadline falls inside (now.md "rest"; feature 1 design read of cortex-m-core)
- `B-jit-it-blocks-in-unit` (hold: concept): units that span IT blocks: the key holds at a unit's entry, the lifter tracks ITSTATE through the unit, and an in-unit branch only targets an instruction lifted under the state the branch leaves; a change to feature 1's contract on `Isa::translate`, worth it only if IT blocks show up hot (cortex-m-core feature 2 design read, finding 1)
- `B-bench-unicorn-diff` (hold: concept): run each compute benchmark's cpu-only ELF on Unicorn too and compare `bench_out`, `r0`, and the end state with our core's: the benchmarks' self-checks are weak for some kernels (huffbench's round trip, aha-mont64's error count) (cortex-m-core feature 4 design read)
- `B-jit-speed-check-threads` (hold: concept): the gate's speed check counts only the emulation thread's instructions; work the JIT moves to another thread (a compile thread) would escape its 2 % band unseen: the JIT's design decides whether the check also counts all threads (cortex-m-core feature 8 diff read)
- `B-jit-idle-clock` (hold: concept): the reference's idle clock is calibrated with sim's runner (cycles:u over task-clock), whose binary isn't in the key; kernel time in a JIT would make it read low and `./x bench` mislabel runs hot: re-check when the JIT lands (cortex-m-core feature 8 diff read)

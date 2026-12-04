# Milestone: ideas
Goal: not yet planned.
Concepts from the old deferred.md list (human 2026-10-30 docs-deferred-md), grouped by theme. A concept becomes work
when the human moves it under a goal milestone.

## Topic: isa-and-machines
- `B-vectors-design-cache` (hold: concept): sim-vectors computes the covering design per plan, though it depends on the column counts alone (9 % of its lib tests); a cache by counts helps one process only, not nextest's process per test (fast-tests feature 10's generator review).
- `B-translator-unit-gaps` (hold: concept): unit tests in sim-isa-armv8m for translate/mod.rs's LONGEST, `earlier_keys`, and `form_first`'s guards, which no vector can reach (10 cargo-mutants misses, fast-tests feature 12b's diff read).
- `B-hint-numbers` (hold: concept): how PACBTI, BTI, ESB, PAC, AUT, and DBG's hint numbers (DDI0553 rB.z §C2.3.4.1 p.511) decode on armv8m.main+dsp; the vectors take them as reserved hints today (fast-tests feature 12b's diff read).
- `B-watchdog-platforms` (hold: concept): the test watchdog's thread CPU readers for Windows (`GetThreadTimes`) and macOS (`thread_info`); until then it prints there that the limits aren't enforced (fast-tests feature 6, the human 2026-12-05).
- `B-vectors-toy-encodings` (hold: concept): sim-vectors' mechanism tests (four register operands, a triple, a retry, a record) on small encodings written for the test instead of MLA or SMLAL, so they don't depend on the real rules (fast-tests feature 11, dropped).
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

## Topic: machine-control
- `A-board-files` (hold: needs-design): component registry (decided: generated registration list, legacy/specs/planned/usage.md), derived serde Config, a TOML machine-description file, `sim run --machine` / `--gdb`; legacy's plan: archive/reviews/2026-10-30-machine-1b-plan.md at 922dd838 (human 2026-10-30, from A-machine-1b S8)
- `A-parameter-kinds` (hold: needs-design): two kinds of model parameters in a description (planned reactive-state, D3/V4): instance parameters configure which hardware variant a model is (USART `synchronous`, `smartcard`: set by the board, fixed by the chip), behavior parameters configure how the model behaves (USART `erratum_2_21_2`, model decisions); users override behavior parameters from outside a built board (machine options, the command line, a config file) without changing the board crate, instance parameters stay the board's (human 2026-11-08)
- `A-gdb-watchpoints`: GDB Z2-Z4 watchpoints on DWT comparators (model, an observer middleware on the core's master side on each interconnect input of the core's ports); open when it starts: DWT home, scope and the DDI0553 distillation (archive/reviews/2026-10-30-m5-design-questions.md at 922dd838 Q5-Q7) (human 2026-10-30 m5-watch-only)

## Topic: ci
- `CI-requirements`: gather every requirement for introducing CI: native runners for the 6 hosts (Linux, Windows, macOS on x86-64 and aarch64; aarch64-pc-windows-msvc is Cranelift Tier 3, risk accepted), A-bench-portable, the platform adapters of the JIT runtime, the aarch64 membarrier-per-install cost; macOS signing and notarization are out of scope; oracles stay Linux dev-env tools (human 2026-10-30); the gate's speed check compares with numbers of one CPU model and toolchain, so CI needs that machine or numbers of its own (human 2026-12-01)
- `A-bench-portable` (hold: parked): the benchmark keeps its precise Linux mode and gets a portable mode elsewhere (wall and process CPU time, peak RSS via psutil, the mode marked in results, competitors only where installed), ./x bench without podman on Windows and macOS, tests with the mode forced on Linux, benchmarking docs; parked: bench stays Linux-only until multi-platform CI exists (human 2026-10-29, 2026-10-30)
- `B-watchdog-platforms` (hold: concept): the unit tests' watchdog (`sim-test-support`) enforces its limits on Linux only, and elsewhere its binaries say so; Windows reads a thread's CPU time with `GetThreadTimes`, macOS with `thread_info` (fast-tests feature 6, the human 2026-12-05)
- `B-vectors-toy-encodings` (hold: concept): sim-vectors' mechanism tests (four register operands, a triple, a retry, a record) on small encodings written for the test instead of MLA or SMLAL, so they don't depend on the real rules (fast-tests feature 11, dropped).

## Topic: speed-ideas
Speed ideas no milestone has planned; each is measured when a milestone needs it.
- `B-profiling-mode` (hold: concept): a profiling mode that counts what callgrind can't attribute: per access site its targets and how often they switch, accesses per target and register, the helper's cost split into its parts; the memory-access milestone's measurement feature gets these numbers from unmerged study code until then (human 2026-12-02)

- `B-busy-poll` (hold: concept): busy-poll detection that skips idle polling loops; a poll loop that re-reads an unchanged field jumps to the instant the field changes (P1: about 2 400 reads per character); the optimization rule of [principles](../architecture/principles.md#decisions) rules how it may come (merges A-poll-fast-forward, from reactive-state)
- `B-code-cache` (hold: concept): a persistent translated-code cache across runs
- `A-pgo-bolt`: measurement: release build as release, release+PGO (cargo-pgo, llvm-profdata) and release+PGO+BOLT, trained on other workloads than the measured ones; report every bench row, the build time per variant and the Rust vs generated-code split; the gate's speed check stays without PGO; adopting it is the human's decision (human 2026-10-30 pgo-bolt) — measured for PGO on memory-access 55299569d with fat LTO (the human, 2026-12-03: decide after the fast path, on its own numbers): window instructions -12.5 % in the median of 55 benchmarks (-16.4 to -3.6), held-out training as good as training on all (the benchmarks share one helper, so this says little of firmware with other models); on feature 8's prototypes -5.7 %, and nothing else (codegen-units, panic=abort, x86-64-v3, native, inline thresholds, no PLT, non-PIE) gives over 2 % alone or anything there; the profile ages with the first edit of the helper (-3.9 % against -13.8 % retrained, single benchmarks up to 5 % slower) without a warning, so train in each release build (4 to 7 s and an instrumented build, 1 to 2 minutes; a fixed environment and `setarch -R` for a reproducible profile), not from a committed profile (1.1 MB); open: a second checkout's training, BOLT, quiet wall time; a ratio against competitors says that sim is trained on the benchmarks
- `A-frameless-helper`: the access helper without a stack frame: after feature 10 of memory-access it still pushes five registers and keeps 0x50 bytes, for the `Parts` that `Translate::align` returns by value; `align` would answer the one-piece case apart from the split, a change of the `Translate` interface; its saving is measured before anyone relies on it, and it is weighed with the fast path after feature 11 (the human, 2026-12-04, from feature 10's diff read)
- `A-fp-P4`: A-fp P4, the native FP fast path with a QEMU-hardfloat-style guard, only on measured need
- `A-guard-arena-design` (hold: concept): guard-region arena for guest RAM: loads and stores without the 5-instruction address check, backpatch on fault, slow accesses out of host page protection; a wall-clock A/B prototype is the go rule; the hosts decision of [principles](../architecture/principles.md#decisions) rules out host faults for MMIO, and whether a RAM guard region may fault is for the design that takes it; measured on legacy (G0, 90eaeae2): Ir with the arena S1 -20.6 %, crc32 -11.1 %, matmult -22.3 %, huff -15.7 %, S4 -2.1 %, left: a disassembly diff for the gap to the study estimates and a negative test for rule 5; a guard unit after each region also removes the edge flag of the last RAM page below an unmapped page, which the initial SP at the RAM end makes hot stack frames pay (measured in reactive-state phase 1b, study branch study/reactive-state-1b-pagesize 85cb00b88: s5_huffbench 1.5 % at 4 KiB pages, +18 % at 8 and 16 KiB), so 16 KiB pages would beat 4 KiB (s3_dma -14.2 %, s4_startup -4.7 %, huffbench -1.6 %) and the page size gets re-measured with it; input: archive/reviews/2026-10-28-guard-arena-design-rev2.md at 922dd838 (a concept with its review and rev 1, its Q1-Q10 open) and archive/reviews/2026-10-28-guard-arena-study.md, -g0.md at 90eaeae2 (merges A-guard-arena-g0-2 and A-guard-arena-page-edge; human 2026-10-28 guard-arena-next (a), 2026-11-12)

## Topic: jit
- `B-itstate-unreachable-advance` (hold: concept): the emitter's ITSTATE advance (crates/sim-isa-armv8m/src/translate/emitter.rs:282, guard `in_block()`) differs only for an ITSTATE with IT[3:0] 0 and IT[7:5] not 0, which no IT instruction or ITAdvance produces; a cargo-mutants mutant there survives (fast-tests feature 9). Either such states are ruled out where a state is set, or the guard follows ITAdvance [DDI0553 rB.z §E2.1.268 p.2034].
- `B-jit-segment-charge` (hold: concept): a JIT keeps the budget rule (an instruction starts only before the deadline) by charging per straight-line segment: an entry test that every instruction of the segment starts before the deadline, a check after each `Charge`, and an instruction-by-instruction fallback when the deadline falls inside (now.md "rest"; feature 1 design read of cortex-m-core)
- `B-jit-it-blocks-in-unit` (hold: concept): units that span IT blocks: the key holds at a unit's entry, the lifter tracks ITSTATE through the unit, and an in-unit branch only targets an instruction lifted under the state the branch leaves; a change to feature 1's contract on `Isa::translate`, worth it only if IT blocks show up hot (cortex-m-core feature 2 design read, finding 1)
- `B-coverage-guided-fuzz` (hold: concept): coverage-guided fuzzing of the translator's cut properties beyond `./x fuzz`'s random cases: cargo-fuzz needs a nightly toolchain, afl.rs needs AFL++ in the pinned container (the human, 2026-12-03; fast-tests feature 3)
- `B-bench-unicorn-diff` (hold: concept): run each compute benchmark's cpu-only ELF on Unicorn too and compare `bench_out`, `r0`, and the end state with our core's: the benchmarks' self-checks are weak for some kernels (huffbench's round trip, aha-mont64's error count) (cortex-m-core feature 4 design read)

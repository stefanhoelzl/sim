# Milestone: ideas
Goal: not yet planned.
Concepts from the old deferred.md list (human 2026-10-30 docs-deferred-md), grouped by theme. A concept becomes work
when the human moves it under a goal milestone.

## Topic: isa-and-machines
- `B-trustzone` (hold: concept): TrustZone beyond GTZC/MPCBB (soc-boot topic memory-access): SAU, secure and non-secure states, TF-M boot
- `B-riscv` (hold: concept): RISC-V as a second ISA front end (sim-isa-rv)
- `B-armv6v7-machines` (hold: concept): Armv6-M and Armv7-M machines (M0/M3/M4 boards) on the same CortexMSpec
- `B-conformance` (hold: concept): Arm conformance beyond what boot needs (A-hw-checks only collects spec deviations)

## Topic: host-io
- `B-offchip-devices` (hold: concept): off-chip devices (sensors, external flash) as endpoints on the interface nets
- `B-zephyr-console` (hold: concept): Zephyr shell, an interactive console on a UART through a host bridge
- `B-host-bridges` (hold: concept): host I/O adapters: virtual COM, Ethernet TAP, USB/IP, GPIO UI (specs/planned/usage.md)
- `B-streaming` (hold: concept): streaming additions: waveform signals, lazy regions, bulk DMA, analog sources (specs/planned/pins-and-streaming.md)
- `B-pacing` (hold: concept): real-time pacing modes and lag policies (A-machine-2 S4, dropped from v1.1)
- `B-fmi-hdl` (hold: concept): FMI export and HDL co-simulation

## Topic: debug-and-trace
- `B-replay` (hold: concept): replay of the host-input log (the log itself came with A-machine-2 S3)
- `B-reverse-debug` (hold: concept): reverse debugging on snapshots and the input log
- `B-trace-exports` (hold: concept): tracing exports (VCD, Perfetto)
- `B-itm` (hold: concept): ITM/SWO trace on the product side (the RTT reader and defmt decoder are A-firmware-suite S8)
- `B-coverage-tooling` (hold: concept): guest code coverage tooling

## Topic: users-and-api
- `B-python-bindings` (hold: concept): Python bindings (PyO3) on the Rust API (specs/planned/usage.md)
- `B-test-infra-api` (hold: concept): a test infrastructure API and report formats for firmware test users
- `A-license` (hold: concept): license decision for our own crates (publish = false until then; port only from permissive sources; deny.toml:14)

## Topic: speed-ideas
- `B-busy-poll` (hold: concept): busy-poll detection that skips idle polling loops
- `B-code-cache` (hold: concept): a persistent translated-code cache across runs

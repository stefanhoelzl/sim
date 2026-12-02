# Feature 3: the Cortex-M33 core and the ELF loader

Status: built (R66; both reads' findings folded in by the lead). Milestone: [cortex-m-core](README.md).
Builds on [feature 1](framework-core.md) and [feature 2](armv8m-isa.md).

## Goal
`sim-model-cortex-m`: a Cortex-M33 that resets, runs until an instant, and stops as the architecture says; an ELF
loader in `sim`; the CPU-only test machine. Done when a test image loaded from an ELF runs to its `BKPT` and the test
reads the result, the stop's instant, and the cycles, the same for any slicing of the run.

## Crate interfaces (no public API)
- `CortexMConfig { clock: Freq, vtor: u32, halting_debug: bool }`: the core clock (160 MHz in the tests), the vector
  table at reset (the U585 boots from flash, `0x0800_0000`), and whether a debugger has enabled halting debug (the
  benchmarks and the end-to-end test set it; feature 2's `HaltingDebug` slot). Feature 2's `Armv8mConfig` gets the
  U585's 4 priority bits (u585-core-config.md).
- `CortexM<E: Executor<Armv8m>>`: `new(config, address_space, executor)` runs feature 2's `Armv8m::reset`, then
  sets `HaltingDebug`. A faulting vector read leaves the core in lockup, a stop at instant 0, never a Rust error
  (coding guidelines "Errors": guest errors are simulation events).
- `run_until(t: Instant) -> Instant` returns the instant the core reached: the edge of its cycle count, at or after
  `t` (the overshoot of the last instruction), or `t` for a stopped core. `stop() -> Option<Stop>`; `cycles() ->
  CycleAt`; `state()`; `address_space()`.
- `resume(return_address)`, a debugger leaving Debug state (DDI0553 §B13.6, RGGMJ, RXCCB): on a halted core it
  clears the stop and continues at the address with bit 0 clear; on another core it changes nothing and says so.
- `Stop { reason, at: Instant }`, `at` the edge after the stopping instruction's cost. Reasons: halted; sleeping
  (nothing can wake the core in this milestone); lockup; an exception this milestone can't take, with feature 2's
  kind (its number and syndrome, as raised, before escalation); unsupported, with the fault: a write to a read-only
  region or a fetch from a read-write one (the milestone's limits, not guest exceptions). Lockup is the architecture's
  (§B3.33): here only after a faulting reset.
- The cost table, `costs::m4(CostClass) -> Cycles1`, each row cited to the M4 TRM Table 3-1 (pp.3-30 to 3-34) or
  Table 3-2 (DSP, from p.3-35), tagged `approx:m4`. Where the table gives a range or no row, the stated choice of
  legacy's table (`legacy/crates/sim-isa-thumb/src/costs.rs:1-10, 106-137`): P = 2, divide 7, the barriers DMB, DSB,
  and ISB 1 (B = 0), MRS, MSR, and CPS 2, SVC and BKPT 1; each choice with its own test.
- `sim::elf::load(elf: &[u8], machine: u16, builder: &mut AddressSpaceBuilder) -> Result<Image, ElfError>`, an
  adapter at the edge (coding guidelines "Architecture"); the caller names the machine (`EM_ARM` for this core). It
  checks the header (ELF32, little-endian, `ET_EXEC`, the machine) and each `PT_LOAD` (`p_filesz` ≤ `p_memsz`),
  skips segments with no file bytes, and writes each segment's file bytes at its physical address into the region
  that holds all of it (a segment outside one region is the error). Zeroed RAM serves `.bss`; the startup code copies
  `.data` from its load address (the benchmarks' `sections.ld`: `>RAM AT>FLASH`). `Image::symbol(name)` gives a
  symbol's value with a function's Thumb bit cleared. Feature 1's builder gets `write(addr, bytes)` into a region it
  holds, and `region` takes `&mut self`.
- The CPU-only machine, `sim_model_cortex_m::testing::cpu_only(elf)` returning the core and the loaded `Image`,
  behind the crate's `testing` feature: flash
  2 MB read-only at `0x0800_0000`, SRAM 768 KB read-write at `0x2000_0000`, 160 MHz, halting debug on, the
  interpreter; feature 4's benchmark tests use it.

## How the core runs
`run_until(t)` sets the budget's deadline to the first cycle at or after `t` and calls the executor until:
- `BudgetSpent`: it returns the instant of its cycle count (`Clock::edge`; past its range, `Instant::MAX`).
- `Sync`: it reads `ExecutionState` and `Exception` through feature 2's typed readers. Running with no exception:
  continue. Halted, sleeping, lockup, or an exception: it stops with that reason.
- `Fault`: `Armv8m::exception_for` gives the kind, and the core stops with it, or with "unsupported" for the
  milestone's limits.

A stopped core's `run_until` returns `t` at once, for any `t` up to `Instant::MAX` (A-idle-run-granules), and its
stop's instant doesn't change. A BX to an EXC_RETURN value in Thread mode is an ordinary branch (DDI0553 §B3.22);
the fetch at `0xFFFF_FFFx` then faults: MemManage IACCVIOL, since the default memory map makes system space Execute
Never (feature 2's `exception_for` gives IACCVIOL for a fetch from an XN region, IBUSERR otherwise).

## Tests that decide "done"
- Reset through the core: the vector table at `vtor`, and a faulting vector read giving lockup at instant 0.
- The cost table: each row against Table 3-1 or 3-2, and each stated choice.
- `run_until`: the stop at the first boundary at or after `t` at 160 MHz (6 250 ps a cycle) and the returned
  overshoot; each stop reason with its instant: BKPT with and without halting debug, WFI, SVC, UDF, NOCP, INVSTATE,
  unaligned, a fetch and a data access to unmapped memory, a write to flash, code in SRAM, a BX to EXC_RETURN; a
  stopped core's instant unchanged by later runs, up to `Instant::MAX`; one run against runs split at every cycle.
- The ELF loader on files the tests write with `object::write::elf::Writer` (no binary fixtures): a load address
  apart from the run address, a segment across two regions, one outside every region, a segment without file bytes,
  a bad header, the wrong machine, a symbol with its Thumb bit.
- End to end on `cpu_only`: a loop summing an array in SRAM, ending in `BKPT`; its result in `r0` and its cycles
  from the cost table, each instruction's class cited.

## Invariants not enforced by types
- `m4-refill-fits`: `Armv8m::new` with the M4 table can't fail (its refill fits a `u32`); a test builds it.
- `cpu-only-map`: replaced in memory-access feature 3 by `description-sorted` and `cpu-only-clock`
  ([models.md](../memory-access/models.md#invariants-not-enforced-by-types)).
- `slot-words`: the `ExecutionState` and `Exception` slots hold only words feature 2's lowering writes, so their
  `TryFrom` can't fail; the conformance of feature 2's lowering is the test.

## Risks
- Every exception stops the core until the exception model; firmware that needs a fault handler stops there. The
  benchmarks don't.
- Feature 5's start and stop triggers need a way to stop at an address on our core; feature 5's note designs it.

## Mechanisms
New. The author may copy from legacy's loader (`13e771fc7:legacy/crates/sim-loader`) and cost table where they fit.

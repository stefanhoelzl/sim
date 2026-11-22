# Cortex-M33 timing: what is published, what is not, and the plan

Context: v1 is instruction-accurate with a per-instruction-class cost table folded into a per-block
constant; target error ~5-15% vs hardware (specs/architecture/time-model.md "Instruction costs", engine.md).
Conventions: README.md. Sections 1-4 hold no cycle numbers on purpose; section 5 lists the interim exception
cycles the core uses (Cortex-M4 values, tagged `approx:m4`).

## 1. What is NOT published
- The M33 TRM (100230 r1p0 issue 08) has no per-instruction cycle table. A full-text search for
  cycle/timing/latency/pipeline finds only: DWT counters [100230 r1p0-08 §11.1 p.76], DWT register
  list [100230 r1p0-08 §11.2 p.77], coprocessor-interface transfer widths per cycle
  [100230 r1p0-08 §7.4 p.55], and ACTLR.DISMCYCINT [100230 r1p0-08 §3.4 p.41]. The manifest entry
  trm100230-r1p0-08 records the same search result (sources/manifest.toml).
- DDI0553 (architecture) defines no instruction timing; it only defines the cycle counter and
  profiling counters (section 3 below) [DDI0553 rB.z §B14.2.8 p.372] [DDI0553 rB.z §B14.2.9 p.374].
- Per the manifest notes, no public Arm Software Optimization Guide with M33 cycle counts was found,
  and the Arm "Cortex-M33 Cycle Model User Guide" documents a simulation product, not counts
  (sources/manifest.toml, entry trm100230-r1p0-08). Not independently re-checked here.
- Source gap for the Armv8 FP additions (checked 2026-10-29 against every source in `sources/manifest.toml`: M33 TRM
  100230, M4 TRM 100166, DDI0553, PM0264): no document gives a cycle count for `VSEL`, `VMAXNM`/`VMINNM`,
  `VRINT*` or `VCVTA/N/P/M` (the M4 TRM Table 7-1 predates them). `sim_isa_thumb::costs` keeps 1 cycle for them
  (`CostClass::FpData`, `approx:m4`) as an assumption until `measured:u585` data replaces it (section 4, item 4).
- PM0264 (ST programming manual) is not available yet (manifest: blocked); UNCLEAR whether it holds
  any timing data.

## 2. Pipeline facts that ARE published (M33 TRM)
- In-order issue pipeline [100230 r1p0-08 §1.2 p.9]. Stage count is not stated in the TRM
  (UNCLEAR; do not assume 3 stages without a source).
- Limited dual-issue of common 16-bit instruction pairs [100230 r1p0-08 §1.4.1 p.13]; ACTLR.DISFOLD
  turns dual-issue off (lower performance) [100230 r1p0-08 §3.4 p.40]. Which pairs dual-issue is not
  published (UNCLEAR). DWT_FOLDCNT counts folded instructions [100230 r1p0-08 §11.1 p.76].
- Integer divider with operand-dependent early termination [100230 r1p0-08 §1.4.1 p.13] - divide
  cost depends on operand values, so a fixed class cost is an approximation.
- FP instructions may complete out of order with respect to integer instructions;
  ACTLR.DISOOFP disables this [100230 r1p0-08 §3.4 p.40].
- Multi-cycle instructions (load/store multiple, multiply/divide) are interruptible unless
  ACTLR.DISMCYCINT = 1, which raises interrupt latency [100230 r1p0-08 §3.4 p.41].
- Exception entry: vector fetch overlaps with state stacking [100230 r1p0-08 §2.7.1 p.28];
  tail-chaining and late arrival are supported [100230 r1p0-08 §1.4.4 p.14]; lazy FP stacking
  avoids FP save latency when the handler uses no FP [100230 r1p0-08 §1.4.3 p.14]
  [100230 r1p0-08 §6.2.4 p.52]. No entry/exit cycle counts are given.
- Unaligned single loads/stores become two or more aligned AHB transactions
  [100230 r1p0-08 §2.4.2 p.26] - extra cost, magnitude not published.
- Bus interfaces: code region 0x0000_0000-0x1FFF_FFFF on C-AHB; SRAM, peripheral and external
  regions on S-AHB; PPB internal or on EPPB [100230 r1p0-08 §2.4 p.24-25]. Wait states come from
  the SoC (flash latency, ART/ICACHE on STM32U585 - RM0456 needed, blocked).
- Exclusive monitor: local only, reservation granule is the whole address space
  [100230 r1p0-08 §2.5 p.26] (functional, listed because it affects STREX success timing tests).

## 3. Measurement hooks defined by the architecture
- CYCCNT: optional free-running 32-bit counter, increments once per PE clock cycle when enabled
  (DWT_CTRL.CYCCNTENA) and DEMCR.TRCENA = 1; wraps to 0 silently
  [DDI0553 rB.z §B14.2.8 p.372-373]. M33 reset value 0, present in reduced and full DWT
  [100230 r1p0-08 §11.2 p.77].
- Five 8-bit event counters FOLDCNT, LSUCNT, EXCCNT, SLEEPCNT, CPICNT; enabling one clears it; they
  wrap every 256 events; they are "broadly accurate", exact attribution at exception/sleep
  boundaries is IMPLEMENTATION DEFINED [DDI0553 rB.z §B14.2.9 p.374-375].
- M33 meaning: CPICNT = extra cycles of multi-cycle instructions and fetch stalls; LSUCNT = extra
  load/store cycles; EXCCNT = exception processing cycles; SLEEPCNT = sleep cycles
  [100230 r1p0-08 §11.1 p.76].
- Architectural identity (paraphrased): instructions executed = CYCCNT + FOLDCNT - (LSUCNT + EXCCNT +
  SLEEPCNT + CPICNT) [DDI0553 rB.z §B14.2.9 p.375]. Useful to split measured cycles into base
  1-cycle issue, memory extra and multi-cycle extra per instruction class.

## 4. Plan (to be confirmed by the architecture owner; numbers only from sources/measurements)
1. Interim table: Cortex-M4 TRM instruction timing table, used as an approximation of a similar
   in-order Armv7E-M core. Every entry is tagged `approx:m4` in the cost table so it is traceable.
   The M4 TRM is now in the manifest as `trm100166-r0p1-04` (Cortex-M4 TRM r0p1, Table 3-1); it is
   not an M33 document.
2. Measurement firmware on B-U585I-IOT02A / NUCLEO-U5 (hardware golden captures,
   specs/architecture/testing.md): per instruction class, unrolled blocks from SRAM and from
   flash, read CYCCNT and the five event counters before/after; run with ACTLR.DISFOLD = 0 and 1 to
   isolate dual-issue; vary divide operands; vary flash wait states / cache settings.
3. Exception timing: measure entry, return, tail-chain, late-arrival and lazy-FP cases with CYCCNT
   and EXCCNT (handler reads CYCCNT first instruction).
4. Replace `approx:m4` entries with `measured:u585` entries; keep the raw logs as golden data.
5. Known approximation limits to document in the model: dual-issue pairing, operand-dependent
   divide, FP out-of-order completion, bus contention, flash prefetch/cache effects.

## 5. Interim exception cycles (`approx:m4`, used by `CortexM::on_event`, `on_exit` until A-core-boundary)
- The Cortex-M4 TRM states, with zero-wait-state memory: at most 12 cycles from an asserted interrupt to the
  first handler instruction (vector fetch in parallel with the stacking); 29 cycles when an active FP context
  is stacked without lazy stacking; an interrupt return takes 10 cycles (27 with an FP frame unstacked); tail
  chaining takes 6 cycles, without stacking or unstacking [100166 r0p1-04 §3.9.2 p.3-48].
- The core charges these per exception entry (also fault entries; the lazy-FP reservation counts as no FP
  stacking), per tail chain and per exception return (`on_event` returns them, the machine adds them to the
  core's time); the reset sequence counts none (not stated). Late arrival and derived exceptions add nothing
  beyond the entry they belong to (not stated). To be replaced by measured values (section 4, step 3).

## Open points
- UNCLEAR: M33 pipeline depth, dual-issue pair rules, branch penalty, divide range, exception
  entry/exit cycles - none published in the cited sources.
- UNCLEAR: whether DWT event counters on the STM32U585 are implemented (TRM: optional with
  ITM/DWT trace [100230 r1p0-08 §1.3 p.11]); check DWT_CTRL.NOPRFCNT on hardware.
- Cortex-M4 TRM: resolved, manifest id `trm100166-r0p1-04` (needed for step 1).

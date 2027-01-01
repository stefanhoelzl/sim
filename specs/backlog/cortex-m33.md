# Milestone: cortex-m33
Goal: the peripherals inside the Cortex-M33 are complete: the SCB, the NVIC, SysTick, the MPU, the DWT, and the debug interface, each register as the architecture and the STM32U575 have it. Nothing of a chip around the core.
Depends on: floating-point

## Topic: scb
- `A-scb-registers`: the SCB's registers that aren't built, as registers: AIRCR with priority grouping, VTOR, CCR, SCR with SLEEPONEXIT and SEVONPEND, SHCSR, the fault status and address registers, and the ID registers; each with its cases on the board; with SHCSR, the FP programs that need an enabled BusFault or UsageFault, a lazy save's fault taken as itself and an entry that records BFRDY, MMRDY, or UFRDY 1 (from `A-scs-rest`, human 2026-12-23; specs/planned/interrupts.md)
- `A-scs-res0`: the RES0 answer of a privileged access to an unimplemented register of the System Control Space [DDI0553 rB.z §B8.2 p.267], in place of the bus fault (from `A-scs-rest`, human 2026-12-23)
- `A-ppb-exclusives`: the M33 TRM §C.9 rule for exclusive accesses to the PPB (cortex-m-core feature 2 diff read)
- `A-bfhfnmign-resume`: an ignored precise BusFault with CCR.BFHFNMIGN resumes after the instruction, and DDI0553 §E2.1.294 still performs the base write-back and the later beats of LDM/POP/STM, which legacy skipped: the core resumes such a bus fault mid-instruction (human 2026-10-30); needs CCR of `A-scb-registers`

## Topic: nvic
- `A-nvic-rest`: NVIC_IABRn, ICTR, STIR, and NVIC_ITNSn; the rule for a pulse on a line shorter than a processor clock cycle; each with its cases on the board (from `A-scs-rest`, human 2026-12-23)
- `A-nmi`: the NMI, with ICSR's PENDNMISET and PENDNMICLR, and its cases on the board (from `A-scs-rest`, human 2026-12-23)

## Topic: systick
- `A-systick-rest`: SYST_CALIB, SysTick's reference clock, which is the chip's and needs instants beside the core's cycles, and deep sleep; each with its cases on the board (from `A-scs-rest`, human 2026-12-23)

## Topic: mpu
- `A-mpu-enforce`: MPU enforcement, with the unprivileged accesses: LDRT and the other T forms are unprivileged in every mode [DDI0553 §E2.1.301 p.2045], which handler-tier feature 4 runs as the privileged forms while privilege changes no access, and ExclusiveMonitorsPass's ValidateAddress [DDI0553 §E2.1.125 p.1976] (the translator's STREX checks alignment, the monitor, then stores, L21); as an interceptor of the core's accesses ([design](../planned/interceptors.md); the idea's first form is in `specs/planned/memory-access/later.md` at `53b89502d`), with its open question: a guard on the region configuration, or units keyed by a configuration context id, for the reconfiguration at every RTOS context switch (human 2026-11-29); and whether MMFAR keeps the first fault's address while MMFARVALID is set, as BFAR does on the board (interrupts feature 3c), with a case of the board

## Topic: dwt
- `A-dwt-cycle-counter`: the DWT's cycle counter, `DWT_CYCCNT` with `DWT_CTRL`, enabled by DEMCR.TRCENA, by which firmware measures time: it counts the core's cycles of the time model, whose instants SysTick already uses; the DWT's other registers and the event counters are to be decided then; its cases on the board can compare no count, since the board's cycles aren't the time model's (specs/hardware/cortex-m33/ref/debug.md; human 2026-12-31)
- `A-gdb-watchpoints`: GDB Z2-Z4 watchpoints on DWT comparators (model, an observer middleware on the core's master side on each interconnect input of the core's ports); open when it starts: DWT home, scope and the DDI0553 distillation (archive/reviews/2026-10-30-m5-design-questions.md at 922dd838 Q5-Q7) (human 2026-10-30 m5-watch-only)

## Topic: debug
- `A-debug-interface`: the architecture's debug interface of the core, `DHCSR` (halt, step, status) and `DCRSR` and `DCRDR` (the core registers while halted) [DDI0553 rB.z §D1.2.34, §D1.2.39], the path a debugger takes, as the board's vector oracle does (hardware/fw/host/vectors-oracle/src/debug.rs); a debugger is a second master, which memory-access left out; the ISA vector harness and the benchmark runners move onto it, and it deletes the `testing` seam of the core's state that exceptions feature 1 adds (human 2026-12-08); with it, chip time that goes on while the core is halted, which a call on a stopped core doesn't give today (`specs/architecture/agenda.md`: a stopped core's chip stands still; the dma milestone's feature 5d only completes the time the core spent), and the freeze bits: in Debug state the core only stops executing and servicing interrupts [DDI0553 rB.z §B13.5], the GPDMA continues by default [RM0456 r7 §17.5 p.731], and a timer continues or stops by its `DBG_TIMx_STOP` [RM0456 r7 §54.3.34 p.2181]

## Topic: configuration
- `A-impdef-profile`: every IMPLEMENTATION DEFINED value and choice of the core is a field of the core's configuration, beside `CortexMConfig`, `Armv8mConfig`, and the UNPREDICTABLE table (`Armv8m::with_unpredictable`): the optional extensions (FPU single or double, Security Extension, MVE, PACBTI, CDE, Main or Baseline), the CONSTRAINED UNPREDICTABLE and IMPLEMENTATION DEFINED instruction choices (a misaligned STREX, IT firstcond 1111, MRS and MSR with an invalid SYSm, CP0 to CP7 as NOCP or UNDEFINSTR, the exclusive monitor's granule, LDM and STM resumed or restarted, late arrival, tail-chaining, partial stacking, WFE, WFI, and YIELD as hints or NOPs, UNKNOWN register values), the system register values (NSACR, SYST_CALIB, the ID registers), and the debug behavior (a stepped WFE retires, a halt ends a lockup); the STM32U5 profile from the hw-oracle captures is its first instance (specs/planned/hw-oracle/spikes/board.md at `983c36404`, tzen0.md); public API (human 2026-12-06)

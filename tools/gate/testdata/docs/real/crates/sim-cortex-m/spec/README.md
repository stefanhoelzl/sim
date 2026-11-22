# crates/sim-cortex-m/spec

Reference notes for the Cortex-M33 core model: paraphrased, every statement cited (skill `distill-reference`).
All files here are protected (add-only).

| Where | What it is about |
|---|---|
| [ref/README.md](ref/README.md) | Index of the notes below, scope and source documents |
| [ref/exception-model.md](ref/exception-model.md) | Exception numbers, priorities, entry/return, tail-chain, faults, lockup, EXC_RETURN |
| [ref/registers-and-modes.md](ref/registers-and-modes.md) | Core registers, XPSR/CONTROL, stack pointers and limits, modes, privilege |
| [ref/system-registers.md](ref/system-registers.md) | System control space: NVIC, SCB, SysTick, MPU, FPU control, DWT |
| [ref/instruction-set.md](ref/instruction-set.md) | T32 encoding structure, instruction groups, UNPREDICTABLE notes |
| [ref/timing-notes.md](ref/timing-notes.md) | What Arm publishes on M33 timing, pipeline facts, measurement plan |
| [ref/debug.md](ref/debug.md) | Debug Control Block, debug events, FPB, ROM table |
| [ref/tzen0.md](ref/tzen0.md) | STM32U585 with TZEN = 0: the core behaves as without the Security Extension |
| [ref/u585-core-config.md](ref/u585-core-config.md) | The M33 as integrated in the STM32U585 (ID values, SysTick clock, MPU, debug configuration) |

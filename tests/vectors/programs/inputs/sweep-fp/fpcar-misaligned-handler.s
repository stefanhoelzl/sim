@ FPCAR: a load and a store of each width at each place that the width doesn't divide, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    READ ldr.w, FPCAR, 1
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    WRITE str.w, FPCAR, 1, 0xB796A5
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    READ ldr.w, FPCAR, 2
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    WRITE str.w, FPCAR, 2, 0xB796
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    READ ldr.w, FPCAR, 3
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    WRITE str.w, FPCAR, 3, 0xB7
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    READ ldrh.w, FPCAR, 1
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    WRITE strh.w, FPCAR, 1, 0x96A5
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    READ ldrh.w, FPCAR, 3
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    WRITE strh.w, FPCAR, 3, 0xB7
    LOGREG FPCAR
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr

@ FPCAR: a load and a store of each width at each place that the width doesn't divide, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    SPECIAL control, 1
    READ ldr.w, FPCAR, 1
    svc #0
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    SPECIAL control, 1
    WRITE str.w, FPCAR, 1, 0xB796A5
    svc #0
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    SPECIAL control, 1
    READ ldr.w, FPCAR, 2
    svc #0
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    SPECIAL control, 1
    WRITE str.w, FPCAR, 2, 0xB796
    svc #0
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    SPECIAL control, 1
    READ ldr.w, FPCAR, 3
    svc #0
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    SPECIAL control, 1
    WRITE str.w, FPCAR, 3, 0xB7
    svc #0
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    SPECIAL control, 1
    READ ldrh.w, FPCAR, 1
    svc #0
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    SPECIAL control, 1
    WRITE strh.w, FPCAR, 1, 0x96A5
    svc #0
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    SPECIAL control, 1
    READ ldrh.w, FPCAR, 3
    svc #0
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    SPECIAL control, 1
    WRITE strh.w, FPCAR, 3, 0xB7
    svc #0
    LOGREG FPCAR
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr

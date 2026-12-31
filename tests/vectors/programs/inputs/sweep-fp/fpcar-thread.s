@ FPCAR: a load and a store of each width at each place, in privileged Thread mode.
@ Written by ./x vectors programs inputs.
    .include "fp.inc"
    PROGRAM
    cpsid i
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    READ ldr.w, FPCAR, 0
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    WRITE str.w, FPCAR, 0, 0xB796A584
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    READ ldrh.w, FPCAR, 0
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    WRITE strh.w, FPCAR, 0, 0xA584
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    READ ldrh.w, FPCAR, 2
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    WRITE strh.w, FPCAR, 2, 0xB796
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    READ ldrb.w, FPCAR, 0
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    WRITE strb.w, FPCAR, 0, 0x84
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    READ ldrb.w, FPCAR, 1
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    WRITE strb.w, FPCAR, 1, 0xA5
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    READ ldrb.w, FPCAR, 2
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    WRITE strb.w, FPCAR, 2, 0x96
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    READ ldrb.w, FPCAR, 3
    LOGREG FPCAR
    WRITE str.w, FPCAR, 0, 0x4F3E2D18
    WRITE strb.w, FPCAR, 3, 0xB7
    LOGREG FPCAR
    END 0

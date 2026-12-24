@ SYST_RVR: a load and a store of each width at each place that the width doesn't divide, in privileged Thread mode.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    cpsid i
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    READ ldr.w, SYST_RVR, 1
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    WRITE str.w, SYST_RVR, 1, 0xB796A5
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    READ ldr.w, SYST_RVR, 2
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    WRITE str.w, SYST_RVR, 2, 0xB796
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    READ ldr.w, SYST_RVR, 3
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    WRITE str.w, SYST_RVR, 3, 0xFFFFFFFF
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    READ ldrh.w, SYST_RVR, 1
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    WRITE strh.w, SYST_RVR, 1, 0x96A5
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    READ ldrh.w, SYST_RVR, 3
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    WRITE strh.w, SYST_RVR, 3, 0xFFFF
    LOGREG SYST_RVR
    END 0
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr

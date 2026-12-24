@ SYST_RVR: a load and a store of each width at each place, in SVCall's handler.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    svc #0
    END 0
    HANDLER h_svcall
    cpsid i
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    READ ldr.w, SYST_RVR, 0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    WRITE str.w, SYST_RVR, 0, 0xB796A584
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    READ ldrh.w, SYST_RVR, 0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    WRITE strh.w, SYST_RVR, 0, 0xA584
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    READ ldrh.w, SYST_RVR, 2
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    WRITE strh.w, SYST_RVR, 2, 0xB796
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    READ ldrb.w, SYST_RVR, 0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    WRITE strb.w, SYST_RVR, 0, 0x84
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    READ ldrb.w, SYST_RVR, 1
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    WRITE strb.w, SYST_RVR, 1, 0xA5
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    READ ldrb.w, SYST_RVR, 2
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    WRITE strb.w, SYST_RVR, 2, 0x96
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    READ ldrb.w, SYST_RVR, 3
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    WRITE strb.w, SYST_RVR, 3, 0xFF
    LOGREG SYST_RVR
    bx lr

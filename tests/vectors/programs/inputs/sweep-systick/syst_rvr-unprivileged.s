@ SYST_RVR: a load and a store of each width at each place, unprivileged.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    READ ldr.w, SYST_RVR, 0
    svc #0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    WRITE str.w, SYST_RVR, 0, 0xB796A584
    svc #0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    READ ldrh.w, SYST_RVR, 0
    svc #0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    WRITE strh.w, SYST_RVR, 0, 0xA584
    svc #0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    READ ldrh.w, SYST_RVR, 2
    svc #0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    WRITE strh.w, SYST_RVR, 2, 0xB796
    svc #0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    READ ldrb.w, SYST_RVR, 0
    svc #0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    WRITE strb.w, SYST_RVR, 0, 0x84
    svc #0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    READ ldrb.w, SYST_RVR, 1
    svc #0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    WRITE strb.w, SYST_RVR, 1, 0xA5
    svc #0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    READ ldrb.w, SYST_RVR, 2
    svc #0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    WRITE strb.w, SYST_RVR, 2, 0x96
    svc #0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    READ ldrb.w, SYST_RVR, 3
    svc #0
    LOGREG SYST_RVR
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    WRITE strb.w, SYST_RVR, 3, 0xFF
    svc #0
    LOGREG SYST_RVR
    END 0
    HANDLER h_svcall
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    STEP_OVER
    bx lr

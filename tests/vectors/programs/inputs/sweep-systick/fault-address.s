@ SYST_RVR: a single fault, which alone shows BFAR.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, SYST_RVR, 0, 0x3E2D1C
    SPECIAL control, 1
    READ ldr.w, SYST_RVR, 0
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

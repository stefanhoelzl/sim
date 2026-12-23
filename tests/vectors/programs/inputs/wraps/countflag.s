@ Ten wraps counted by COUNTFLAG, each read of a set flag clearing it; with TICKINT 0 no exception pends.
    .include "common.inc"
    PROGRAM
    STORE SYST_RVR, 1999
    STORE SYST_CVR, 0
    STORE SYST_CSR, 5
1:  LOAD r1, SYST_CSR
    tst r1, #0x10000
    beq 1b
    adds r0, r0, #1
    cmp r0, #10
    bne 1b
    LOG r0
    LOG r1
    LOGREG SYST_CSR
    LOGREG ICSR
    STOP_TIMER
    END 0

@ With a reload of 0 the count never leaves 0: no COUNTFLAG in 5000 reads, no exception, and the count reads 0.
    .include "common.inc"
    PROGRAM
    STORE SYST_RVR, 0
    STORE SYST_CVR, 0
    STORE SYST_CSR, 7
    VALUE r0, 5000
1:  LOAD r1, SYST_CSR
    tst r1, #0x10000
    bne 2f
    subs r0, r0, #1
    bne 1b
2:  LOG r0
    LOG r1
    LOGREG SYST_CVR
    STOP_TIMER
    END 0

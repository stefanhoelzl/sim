@ SysTick with a reload of 1: ENABLE 0.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE SYST_RVR, 0x1
    STORE SYST_CVR, 0
    STORE SYST_CSR, 0x6
    VALUE r0, 1000
    1:  LOAD r1, SYST_CSR
    tst r1, #0x10000
    bne 2f
    subs r0, r0, #1
    bne 1b
    2:  LOG r0
    LOG r1
    LOGREG SYST_CVR
    LOGREG ICSR
    STOP_TIMER
    END 0

@ A write of SYST_CVR clears COUNTFLAG, which SysTick's one wrap set and no read cleared.
    .include "common.inc"
    PROGRAM
    STORE SYST_RVR, 1999
    STORE SYST_CVR, 0
    STORE SYST_CSR, 7
1:  COUNTED r0
    cmp r0, #1
    bne 1b
    STORE SYST_CVR, 0
    LOGREG SYST_CSR
    LOGREG SYST_CVR
    STOP_TIMER
    END 0
    HANDLER h_systick
    STORE SYST_CSR, 4
    COUNT r2
    bx lr

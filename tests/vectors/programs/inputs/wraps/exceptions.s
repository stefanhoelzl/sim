@ Ten of SysTick's exceptions, counted in memory; the tenth stops the timer. The last wrap's COUNTFLAG is still set, since
@ nothing read it, and the read that sees it clears it.
    .include "common.inc"
    PROGRAM
    STORE SYST_RVR, 1999
    STORE SYST_CVR, 0
    STORE SYST_CSR, 7
1:  COUNTED r0
    cmp r0, #10
    bne 1b
    LOG r0
    LOGREG SYST_CSR
    LOGREG SYST_CSR
    STOP_TIMER
    END 0
    HANDLER h_systick
    COUNT r2
    cmp r2, #10
    bne 1f
    STORE SYST_CSR, 4
1:  bx lr

@ SysTick with a reload of 1999: its exceptions counted.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE SYST_RVR, 0x7CF
    STORE SYST_CVR, 0
    STORE SYST_CSR, 0x7
    1:  COUNTED r0
    cmp r0, #10
    bne 1b
    LOG r0
    LOGREG SYST_CSR
    LOGREG ICSR
    STOP_TIMER
    END 0
    HANDLER h_systick
    COUNT r2
    cmp r2, #10
    bne 1f
    STOP_TIMER
    1:  bx lr

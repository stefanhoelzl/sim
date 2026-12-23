@ A reload of 0 written while the timer counts lets the count end in one wrap, with its COUNTFLAG and its exception; then
@ the count stands at 0, with no flag in 5000 reads.
    .include "common.inc"
    PROGRAM
    STORE SYST_RVR, 1999
    STORE SYST_CVR, 0
    STORE SYST_CSR, 7
    STORE SYST_RVR, 0
1:  COUNTED r0
    cmp r0, #1
    bne 1b
    MARK 1
    LOGREG SYST_CSR
    VALUE r0, 5000
2:  LOAD r1, SYST_CSR
    tst r1, #0x10000
    bne 3f
    subs r0, r0, #1
    bne 2b
3:  LOG r0
    LOG r1
    LOGREG SYST_CVR
    COUNTED r0
    LOG r0
    STOP_TIMER
    END 0
    HANDLER h_systick
    MARK 0x15
    COUNT r2
    bx lr

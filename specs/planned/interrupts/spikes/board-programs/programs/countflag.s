@ Ten wraps counted by COUNTFLAG alone, TICKINT 0; then the flag's clearing by a read and by a write of CVR.
    .include "common.inc"
start:
    SET SYST_RVR, 1999
    SET SYST_CVR, 0
    LOGREG SYST_CVR                @ not recorded by a case: the count after the write (0 or a reload)
    movs r0, #0
    SET SYST_CSR, 5
1:  ldr r1, [r11, #SYST_CSR]
    tst r1, #0x10000
    beq 1b
    adds r0, #1
    cmp r0, #10
    bne 1b
    str r0, [r10], #4
    LOGREG SYST_CSR                @ cleared by the read that saw it
    ldr r0, =8000
2:  subs r0, #1
    bne 2b
    SET SYST_CVR, 0                @ clears the flag that the loop's wraps set
    LOGREG SYST_CSR
    LOGREG ICSR                    @ no exception pended with TICKINT 0
    SET SYST_CSR, 4
    bkpt #0

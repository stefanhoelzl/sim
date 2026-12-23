@ A reload of 0: written while the counter runs, it stops after its next wrap; and one that starts from 0.
    .include "common.inc"
start:
    SET SYST_RVR, 0                @ from 0 with reload 0: never a wrap
    SET SYST_CVR, 0
    SET SYST_CSR, 7
    ldr r0, =20000
1:  subs r0, #1
    bne 1b
    LOGREG SYST_CSR
    LOGREG SYST_CVR
    MARK 1
    SET SYST_CSR, 4
    SET SYST_RVR, 1999
    SET SYST_CVR, 0
    SET SYST_CSR, 7                @ TICKINT and ENABLE
    nop
    nop
    SET SYST_RVR, 0
    ldr r0, =20000
2:  subs r0, #1
    bne 2b
    MARK 2
    LOGREG SYST_CSR                @ COUNTFLAG of the one wrap
    LOGREG SYST_CSR
    LOGREG SYST_CVR
    bkpt #0
    .thumb_func
h_systick:
    MARK 0x15
    bx lr

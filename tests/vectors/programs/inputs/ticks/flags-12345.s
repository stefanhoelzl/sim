@ SysTick with a reload of 74565: its COUNTFLAGs counted, TICKINT 0.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE SYST_RVR, 0x12345
    STORE SYST_CVR, 0
    STORE SYST_CSR, 0x5
    1:  LOAD r1, SYST_CSR
    tst r1, #0x10000
    beq 1b
    adds r0, r0, #1
    cmp r0, #2
    bne 1b
    LOG r0
    LOG r1
    LOGREG ICSR
    STOP_TIMER
    END 0

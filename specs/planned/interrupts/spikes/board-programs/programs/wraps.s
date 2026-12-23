@ Ten SysTick exceptions counted by polling a counter in memory, the timer stopped by the tenth.
    .include "common.inc"
start:
    movs r0, #0
    ldr r1, =0x20018800
    str r0, [r1]
    SET SYST_RVR, 1999
    SET SYST_CVR, 0
    SET SYST_CSR, 7
1:  ldr r0, [r1]
    cmp r0, #10
    bne 1b
    str r0, [r10], #4
    LOGREG SYST_CSR
    LOGREG SYST_CSR
    bkpt #0
    .thumb_func
h_systick:
    ldr r0, =0x20018800
    ldr r2, [r0]
    adds r2, #1
    str r2, [r0]
    cmp r2, #10
    it eq
    streq.w r12, [r11, #SYST_CSR]  @ r12 is 0
    bx lr

@ A narrow write of SYST_CVR while it holds a count, and a narrow read of SYST_CSR while COUNTFLAG is set, the timer
@ stopped: a tag, whether the count was nonzero, the count after; a tag, the value read, the word after.
    .include "common.inc"
    .macro CVR tag, op, offset
    SET SYST_RVR, 0xFFFFFF
    SET SYST_CVR, 0
    SET SYST_CSR, 5
    nop
    nop
    SET SYST_CSR, 4
    MARK \tag
    ldr r2, [r11, #SYST_CVR]
    cmp r2, #0
    ite ne
    movne r2, #1
    moveq r2, #0
    str r2, [r10], #4
    ldr r2, =0xABABABAB
    \op r2, [r11, #SYST_CVR + \offset]
    dsb
    LOGREG SYST_CVR
    .endm
    .macro CSR tag, op, offset
    SET SYST_RVR, 10
    SET SYST_CVR, 0
    SET SYST_CSR, 5
    movs r0, #50
1:  subs r0, #1
    bne 1b
    SET SYST_CSR, 4
    MARK \tag
    \op r2, [r11, #SYST_CSR + \offset]
    str r2, [r10], #4
    LOGREG SYST_CSR
    .endm
start:
    CVR 0x40, str.w, 0
    CVR 0x20, strh.w, 0
    CVR 0x22, strh.w, 2
    CVR 0x10, strb.w, 0
    CVR 0x11, strb.w, 1
    CVR 0x12, strb.w, 2
    CVR 0x13, strb.w, 3
    .ltorg
    CSR 0x140, ldr.w, 0
    CSR 0x120, ldrh.w, 0
    CSR 0x122, ldrh.w, 2
    CSR 0x110, ldrb.w, 0
    CSR 0x111, ldrb.w, 1
    CSR 0x112, ldrb.w, 2
    CSR 0x113, ldrb.w, 3
    bkpt #0

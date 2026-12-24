@ WFE with interrupt 40 pended; the mask faultmask-basepri-higher; the mode handler-lower.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    CLEAR_EVENT
    STORE NVIC_IPR10, 0x80
    STORE SHPR2, 0xA0000000
    STORE NVIC_ISER1, 0x100
    MARK 0x1
    svc #0
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_svcall
    CLEAR_EVENT
    cpsid f
    SPECIAL basepri, 0x60
    STORE NVIC_ISPR1, 0x100
    MARK 0x2
    wfe
    MARK 0x3
    UNMASK f
    SPECIAL basepri, 0
    MARK 0x4
    bx lr
    HANDLER h_irq40
    MARK 0x138
    LOGREG ICSR
    bx lr

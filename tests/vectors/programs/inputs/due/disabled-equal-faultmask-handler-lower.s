@ The first exception disabled, the second equal; the mask faultmask; the mode handler-lower.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR10, 0x80
    STORE NVIC_IPR9, 0x80000000
    STORE SHPR2, 0xA0000000
    STORE NVIC_ISER1, 0x80
    MARK 0x1
    svc #0
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_svcall
    cpsid f
    STORE NVIC_ISPR1, 0x180
    MARK 0x2
    LOGREG ICSR
    UNMASK f
    MARK 0x3
    LOGREG ICSR
    bx lr
    HANDLER h_irq40
    MARK 0x138
    LOGREG ICSR
    bx lr
    HANDLER h_irq39
    MARK 0x137
    LOGREG ICSR
    bx lr

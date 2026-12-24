@ The first exception interrupt, the second equal; the mask basepri-equal; the mode handler-higher.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR10, 0x80
    STORE NVIC_IPR9, 0x80000000
    STORE SHPR2, 0x60000000
    STORE NVIC_ISER1, 0x180
    MARK 0x1
    svc #0
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_svcall
    SPECIAL basepri, 0x80
    STORE NVIC_ISPR1, 0x180
    MARK 0x2
    LOGREG ICSR
    SPECIAL basepri, 0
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

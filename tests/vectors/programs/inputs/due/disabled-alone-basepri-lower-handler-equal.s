@ The first exception disabled, the second alone; the mask basepri-lower; the mode handler-equal.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR10, 0x80
    STORE SHPR2, 0x80000000
    MARK 0x1
    svc #0
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_svcall
    SPECIAL basepri, 0xA0
    STORE NVIC_ISPR1, 0x100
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

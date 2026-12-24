@ The first exception interrupt, the second equal; the mask primask; the mode handler-higher.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR10, 0x8080
    STORE SHPR2, 0x60000000
    STORE NVIC_ISER1, 0x300
    MARK 0x1
    svc #0
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_svcall
    cpsid i
    STORE NVIC_ISPR1, 0x300
    MARK 0x2
    LOGREG ICSR
    UNMASK i
    MARK 0x3
    LOGREG ICSR
    bx lr
    HANDLER h_irq40
    MARK 0x138
    LOGREG ICSR
    bx lr
    HANDLER h_irq41
    MARK 0x139
    LOGREG ICSR
    bx lr

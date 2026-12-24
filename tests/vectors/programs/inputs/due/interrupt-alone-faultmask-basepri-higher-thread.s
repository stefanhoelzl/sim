@ The first exception interrupt, the second alone; the mask faultmask-basepri-higher; the mode thread.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR10, 0x80
    STORE NVIC_ISER1, 0x100
    MARK 0x1
    cpsid f
    SPECIAL basepri, 0x60
    STORE NVIC_ISPR1, 0x100
    MARK 0x2
    LOGREG ICSR
    UNMASK f
    SPECIAL basepri, 0
    MARK 0x3
    LOGREG ICSR
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_irq40
    MARK 0x138
    LOGREG ICSR
    bx lr

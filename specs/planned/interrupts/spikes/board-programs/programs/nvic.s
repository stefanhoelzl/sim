@ Interrupt 11 pended by NVIC_ISPR0 while disabled, then enabled by NVIC_ISER0 and taken.
    .include "common.inc"
start:
    MARK 1
    SET ISPR, 1 << 11
    LOGREG ISPR
    LOGREG ICSR
    MARK 2
    SET ISER, 1 << 11
    MARK 3
    LOGREG ISPR
    LOGREG IABR
    bkpt #0
    .thumb_func
h_irq11:
    MARK 0x1B
    LOGREG ISPR
    LOGREG IABR
    LOGREG ICSR
    bx lr

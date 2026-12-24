@ Interrupt 95: pending while disabled, taken once enabled, taken back.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR23, 0, 0x60000000
    LOGREG NVIC_IPR23
    WRITE str.w, NVIC_ISPR2, 0, 0x80000000
    MARK 1
    LOGREG NVIC_ISPR2
    LOGREG ICSR
    WRITE str.w, NVIC_ISER2, 0, 0x80000000
    MARK 2
    WRITE str.w, NVIC_ICER2, 0, 0x80000000
    LOGREG NVIC_ISER2
    WRITE str.w, NVIC_ISPR2, 0, 0x80000000
    LOGREG NVIC_ISPR2
    WRITE str.w, NVIC_ICPR2, 0, 0x80000000
    LOGREG NVIC_ISPR2
    LOGREG ICSR
    END 0
    HANDLER h_irq95
    mrs r0, ipsr
    LOG r0
    LOGREG ICSR
    LOGREG NVIC_ISPR2
    bx lr

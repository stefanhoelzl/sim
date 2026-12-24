@ Interrupt 125: pending while disabled, taken once enabled, taken back.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR31, 0, 0xC000
    LOGREG NVIC_IPR31
    WRITE str.w, NVIC_ISPR3, 0, 0x20000000
    MARK 1
    LOGREG NVIC_ISPR3
    LOGREG ICSR
    WRITE str.w, NVIC_ISER3, 0, 0x20000000
    MARK 2
    WRITE str.w, NVIC_ICER3, 0, 0x20000000
    LOGREG NVIC_ISER3
    WRITE str.w, NVIC_ISPR3, 0, 0x20000000
    LOGREG NVIC_ISPR3
    WRITE str.w, NVIC_ICPR3, 0, 0x20000000
    LOGREG NVIC_ISPR3
    LOGREG ICSR
    END 0
    HANDLER h_irq125
    mrs r0, ipsr
    LOG r0
    LOGREG ICSR
    LOGREG NVIC_ISPR3
    bx lr

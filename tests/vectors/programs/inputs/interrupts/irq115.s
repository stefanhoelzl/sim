@ Interrupt 115: pending while disabled, taken once enabled, taken back.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR28, 0, 0xF0000000
    LOGREG NVIC_IPR28
    WRITE str.w, NVIC_ISPR3, 0, 0x80000
    MARK 1
    LOGREG NVIC_ISPR3
    LOGREG ICSR
    WRITE str.w, NVIC_ISER3, 0, 0x80000
    MARK 2
    WRITE str.w, NVIC_ICER3, 0, 0x80000
    LOGREG NVIC_ISER3
    WRITE str.w, NVIC_ISPR3, 0, 0x80000
    LOGREG NVIC_ISPR3
    WRITE str.w, NVIC_ICPR3, 0, 0x80000
    LOGREG NVIC_ISPR3
    LOGREG ICSR
    END 0
    HANDLER h_irq115
    mrs r0, ipsr
    LOG r0
    LOGREG ICSR
    LOGREG NVIC_ISPR3
    bx lr

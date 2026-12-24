@ Interrupt 122: pending while disabled, taken once enabled, taken back.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR30, 0, 0x800000
    LOGREG NVIC_IPR30
    WRITE str.w, NVIC_ISPR3, 0, 0x4000000
    MARK 1
    LOGREG NVIC_ISPR3
    LOGREG ICSR
    WRITE str.w, NVIC_ISER3, 0, 0x4000000
    MARK 2
    WRITE str.w, NVIC_ICER3, 0, 0x4000000
    LOGREG NVIC_ISER3
    WRITE str.w, NVIC_ISPR3, 0, 0x4000000
    LOGREG NVIC_ISPR3
    WRITE str.w, NVIC_ICPR3, 0, 0x4000000
    LOGREG NVIC_ISPR3
    LOGREG ICSR
    END 0
    HANDLER h_irq122
    mrs r0, ipsr
    LOG r0
    LOGREG ICSR
    LOGREG NVIC_ISPR3
    bx lr

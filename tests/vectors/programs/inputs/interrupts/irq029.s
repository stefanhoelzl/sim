@ Interrupt 29: pending while disabled, taken once enabled, taken back.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR7, 0, 0x4000
    LOGREG NVIC_IPR7
    WRITE str.w, NVIC_ISPR0, 0, 0x20000000
    MARK 1
    LOGREG NVIC_ISPR0
    LOGREG ICSR
    WRITE str.w, NVIC_ISER0, 0, 0x20000000
    MARK 2
    WRITE str.w, NVIC_ICER0, 0, 0x20000000
    LOGREG NVIC_ISER0
    WRITE str.w, NVIC_ISPR0, 0, 0x20000000
    LOGREG NVIC_ISPR0
    WRITE str.w, NVIC_ICPR0, 0, 0x20000000
    LOGREG NVIC_ISPR0
    LOGREG ICSR
    END 0
    HANDLER h_irq29
    mrs r0, ipsr
    LOG r0
    LOGREG ICSR
    LOGREG NVIC_ISPR0
    bx lr

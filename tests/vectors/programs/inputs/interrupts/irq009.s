@ Interrupt 9: pending while disabled, taken once enabled, taken back.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR2, 0, 0xB000
    LOGREG NVIC_IPR2
    WRITE str.w, NVIC_ISPR0, 0, 0x200
    MARK 1
    LOGREG NVIC_ISPR0
    LOGREG ICSR
    WRITE str.w, NVIC_ISER0, 0, 0x200
    MARK 2
    WRITE str.w, NVIC_ICER0, 0, 0x200
    LOGREG NVIC_ISER0
    WRITE str.w, NVIC_ISPR0, 0, 0x200
    LOGREG NVIC_ISPR0
    WRITE str.w, NVIC_ICPR0, 0, 0x200
    LOGREG NVIC_ISPR0
    LOGREG ICSR
    END 0
    HANDLER h_irq9
    mrs r0, ipsr
    LOG r0
    LOGREG ICSR
    LOGREG NVIC_ISPR0
    bx lr

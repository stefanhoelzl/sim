@ Interrupt 48: pending while disabled, taken once enabled, taken back.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR12, 0, 0xC0
    LOGREG NVIC_IPR12
    WRITE str.w, NVIC_ISPR1, 0, 0x10000
    MARK 1
    LOGREG NVIC_ISPR1
    LOGREG ICSR
    WRITE str.w, NVIC_ISER1, 0, 0x10000
    MARK 2
    WRITE str.w, NVIC_ICER1, 0, 0x10000
    LOGREG NVIC_ISER1
    WRITE str.w, NVIC_ISPR1, 0, 0x10000
    LOGREG NVIC_ISPR1
    WRITE str.w, NVIC_ICPR1, 0, 0x10000
    LOGREG NVIC_ISPR1
    LOGREG ICSR
    END 0
    HANDLER h_irq48
    mrs r0, ipsr
    LOG r0
    LOGREG ICSR
    LOGREG NVIC_ISPR1
    bx lr

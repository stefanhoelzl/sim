@ Interrupt 39: pending while disabled, taken once enabled, taken back.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR9, 0, 0x0
    LOGREG NVIC_IPR9
    WRITE str.w, NVIC_ISPR1, 0, 0x80
    MARK 1
    LOGREG NVIC_ISPR1
    LOGREG ICSR
    WRITE str.w, NVIC_ISER1, 0, 0x80
    MARK 2
    WRITE str.w, NVIC_ICER1, 0, 0x80
    LOGREG NVIC_ISER1
    WRITE str.w, NVIC_ISPR1, 0, 0x80
    LOGREG NVIC_ISPR1
    WRITE str.w, NVIC_ICPR1, 0, 0x80
    LOGREG NVIC_ISPR1
    LOGREG ICSR
    END 0
    HANDLER h_irq39
    mrs r0, ipsr
    LOG r0
    LOGREG ICSR
    LOGREG NVIC_ISPR1
    bx lr

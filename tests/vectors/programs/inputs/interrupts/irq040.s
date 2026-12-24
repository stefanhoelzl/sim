@ Interrupt 40: pending while disabled, taken once enabled, taken back.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR10, 0, 0x20
    LOGREG NVIC_IPR10
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    MARK 1
    LOGREG NVIC_ISPR1
    LOGREG ICSR
    WRITE str.w, NVIC_ISER1, 0, 0x100
    MARK 2
    WRITE str.w, NVIC_ICER1, 0, 0x100
    LOGREG NVIC_ISER1
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    LOGREG NVIC_ISPR1
    WRITE str.w, NVIC_ICPR1, 0, 0x100
    LOGREG NVIC_ISPR1
    LOGREG ICSR
    END 0
    HANDLER h_irq40
    mrs r0, ipsr
    LOG r0
    LOGREG ICSR
    LOGREG NVIC_ISPR1
    bx lr

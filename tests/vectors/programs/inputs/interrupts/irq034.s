@ Interrupt 34: pending while disabled, taken once enabled, taken back.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR8, 0, 0xA00000
    LOGREG NVIC_IPR8
    WRITE str.w, NVIC_ISPR1, 0, 0x4
    MARK 1
    LOGREG NVIC_ISPR1
    LOGREG ICSR
    WRITE str.w, NVIC_ISER1, 0, 0x4
    MARK 2
    WRITE str.w, NVIC_ICER1, 0, 0x4
    LOGREG NVIC_ISER1
    WRITE str.w, NVIC_ISPR1, 0, 0x4
    LOGREG NVIC_ISPR1
    WRITE str.w, NVIC_ICPR1, 0, 0x4
    LOGREG NVIC_ISPR1
    LOGREG ICSR
    END 0
    HANDLER h_irq34
    mrs r0, ipsr
    LOG r0
    LOGREG ICSR
    LOGREG NVIC_ISPR1
    bx lr

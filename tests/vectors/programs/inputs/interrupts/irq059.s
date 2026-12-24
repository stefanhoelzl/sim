@ Interrupt 59: pending while disabled, taken once enabled, taken back.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_IPR14, 0, 0x90000000
    LOGREG NVIC_IPR14
    WRITE str.w, NVIC_ISPR1, 0, 0x8000000
    MARK 1
    LOGREG NVIC_ISPR1
    LOGREG ICSR
    WRITE str.w, NVIC_ISER1, 0, 0x8000000
    MARK 2
    WRITE str.w, NVIC_ICER1, 0, 0x8000000
    LOGREG NVIC_ISER1
    WRITE str.w, NVIC_ISPR1, 0, 0x8000000
    LOGREG NVIC_ISPR1
    WRITE str.w, NVIC_ICPR1, 0, 0x8000000
    LOGREG NVIC_ISPR1
    LOGREG ICSR
    END 0
    HANDLER h_irq59
    mrs r0, ipsr
    LOG r0
    LOGREG ICSR
    LOGREG NVIC_ISPR1
    bx lr

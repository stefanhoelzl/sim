@ Interrupt 11, pended while disabled, waits: ICSR shows it pending and names no exception to take. NVIC_ISER0 enables
@ it, and it is taken; the entry clears its pending bit.
    .include "common.inc"
    PROGRAM
    MARK 1
    STORE NVIC_ISPR0, 1 << 11
    MARK 2
    LOGREG NVIC_ISPR0
    LOGREG ICSR
    STORE NVIC_ISER0, 1 << 11
    MARK 3
    LOGREG NVIC_ISPR0
    LOGREG NVIC_ISER0
    END 0
    HANDLER h_irq11
    MARK 0x1B
    LOGREG NVIC_ISPR0
    LOGREG ICSR
    bx lr

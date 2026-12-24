@ The exception 56, pended in its own handler, runs again behind its return.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    WRITE str.w, NVIC_ISER1, 0, 0x100
    MARK 1
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    MARK 2
    LOGREG ICSR
    END 0
    HANDLER h_irq40
    COUNT r2
    LOG r2
    LOGREG ICSR
    COUNTED r2
    cmp r2, #1
    bne 1f
    WRITE str.w, NVIC_ISPR1, 0, 0x100
    MARK 3
    LOGREG ICSR
    1:  bx lr

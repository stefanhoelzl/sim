@ The line while its interrupt is active: a rise pends it, a clear lasts though the line is high, and the return finds the
@ line high and pends it again; the second run, by the count in R4, lowers it.
    .include "common.inc"
    PROGRAM
    STORE NVIC_ISER1, 1 << 17
    MARK 1
    LINE 1
    MARK 2
    LOGREG NVIC_ISPR1
    END 0
    HANDLER h_irq49
    adds r4, r4, #1
    MARK 0x31
    LOG r4
    cmp r4, #1
    bne 1f
    LINE 0
    LINE 1
    MARK 0x311                      @ risen while active
    LOGREG NVIC_ISPR1
    STORE NVIC_ICPR1, 1 << 17
    MARK 0x312                      @ cleared while high and active
    LOGREG NVIC_ISPR1
    bx lr
1:  LINE 0
    bx lr

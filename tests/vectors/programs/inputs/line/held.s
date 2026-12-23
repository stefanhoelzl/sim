@ A level that is still high at the handler's return runs it again; its second run, by the count in R4, lowers it.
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
    LOGREG NVIC_ISPR1
    cmp r4, #1
    beq 1f
    LINE 0
1:  bx lr

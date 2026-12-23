@ Two pulses before the handler's entry run it once; a pulse while it is active pends it again, with the line low.
    .include "common.inc"
    PROGRAM
    STORE NVIC_ISER1, 1 << 17
    cpsid i
    LINE 1
    LINE 0
    LINE 1
    LINE 0
    MARK 1
    UNMASK i
    MARK 2
    LOGREG NVIC_ISPR1
    END 0
    HANDLER h_irq49
    adds r4, r4, #1
    MARK 0x31
    LOG r4
    LOGREG NVIC_ISPR1
    cmp r4, #1
    bne 1f
    LINE 1
    LINE 0
    MARK 0x311                      @ a pulse while active
    LOGREG NVIC_ISPR1
1:  bx lr

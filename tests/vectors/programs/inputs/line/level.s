@ A level that the handler lowers before its return runs it once.
    .include "common.inc"
    PROGRAM
    STORE NVIC_ISER1, 1 << 17
    MARK 1
    LINE 1
    MARK 2
    LOGREG NVIC_ISPR1
    END 0
    HANDLER h_irq49
    MARK 0x31
    LOGREG NVIC_ISPR1               @ cleared by the entry, the line high
    LOGREG ICSR
    LINE 0
    MARK 0x311                      @ low while active
    LOGREG NVIC_ISPR1
    bx lr

@ The exception 56, active at 0x80, goes to 0xC0, with the exception 57 at 0xA0: lowered-first.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR10, 0xA080
    STORE NVIC_ISER1, 0x300
    MARK 0x1
    STORE NVIC_ISPR1, 0x100
    MARK 0x2
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_irq40
    MARK 0x138
    LOGREG ICSR
    LOG lr
    mrs r2, msp
    LOG r2
    STORE NVIC_IPR10, 0xA0C0
    MARK 0x338
    LOGREG ICSR
    STORE NVIC_ISPR1, 0x200
    MARK 0x438
    LOGREG ICSR
    bx lr
    HANDLER h_irq41
    MARK 0x139
    LOGREG ICSR
    LOG lr
    mrs r2, msp
    LOG r2
    bx lr

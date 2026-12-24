@ The exception 56, active at 0x80, goes to 0xC0, with the exception 14 at 0xA0: lowered-first.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR10, 0x80
    STORE SHPR3, 0xA00000
    STORE NVIC_ISER1, 0x100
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
    STORE NVIC_IPR10, 0xC0
    STORE SHPR3, 0xA00000
    MARK 0x338
    LOGREG ICSR
    STORE ICSR, 0x10000000
    MARK 0x438
    LOGREG ICSR
    bx lr
    HANDLER h_pendsv
    MARK 0x10E
    LOGREG ICSR
    LOG lr
    mrs r2, msp
    LOG r2
    bx lr

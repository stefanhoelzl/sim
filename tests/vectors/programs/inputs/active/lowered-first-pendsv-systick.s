@ The exception 14, active at 0x80, goes to 0xC0, with the exception 15 at 0xA0: lowered-first.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE SHPR3, 0xA0800000
    MARK 0x1
    STORE ICSR, 0x10000000
    MARK 0x2
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_pendsv
    MARK 0x10E
    LOGREG ICSR
    LOG lr
    mrs r2, msp
    LOG r2
    STORE SHPR3, 0xA0C00000
    MARK 0x30E
    LOGREG ICSR
    STORE ICSR, 0x4000000
    MARK 0x40E
    LOGREG ICSR
    bx lr
    HANDLER h_systick
    MARK 0x10F
    LOGREG ICSR
    LOG lr
    mrs r2, msp
    LOG r2
    bx lr

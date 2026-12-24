@ The exception 14, pended in its own handler, runs again behind its return.
@ Written by ./x vectors programs inputs.
    .include "accesses.inc"
    PROGRAM
    MARK 1
    WRITE str.w, ICSR, 0, 0x10000000
    MARK 2
    LOGREG ICSR
    END 0
    HANDLER h_pendsv
    COUNT r2
    LOG r2
    LOGREG ICSR
    COUNTED r2
    cmp r2, #1
    bne 1f
    WRITE str.w, ICSR, 0, 0x10000000
    MARK 3
    LOGREG ICSR
    1:  bx lr

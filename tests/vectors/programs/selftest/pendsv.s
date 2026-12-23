@ PendSV pended and taken.
    .include "common.inc"
    PROGRAM
    MARK 1
    STORE ICSR, 1 << 28             @ PENDSVSET
    MARK 2
    END 0
    HANDLER h_pendsv
    MARK 0x14
    LOGREG ICSR
    LOG lr
    bx lr

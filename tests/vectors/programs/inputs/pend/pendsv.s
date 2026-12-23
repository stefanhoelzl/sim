@ PendSV, pended by ICSR, is taken before the next mark. Its handler logs ICSR, LR, and the frame on the main stack,
@ whose R2 and R3 are what the macros left there: the value stored, and the mark.
    .include "common.inc"
    PROGRAM
    VALUE r0, 0x10203040
    VALUE r1, 0x11213141
    VALUE r12, 0x12223242
    VALUE lr, 0x13233343
    MARK 1
    STORE ICSR, 1 << 28             @ PENDSVSET
    MARK 2
    END 0
    HANDLER h_pendsv
    MARK 0x14
    LOGREG ICSR
    LOG lr
    LOGFRAME
    bx lr

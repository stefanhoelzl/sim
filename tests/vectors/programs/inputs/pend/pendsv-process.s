@ PendSV from Thread mode on the process stack, at a multiple of 4 that isn't one of 8: LR names the process stack, the
@ frame lies there, and bit 9 of its xPSR says that the entry aligned it.
    .include "common.inc"
    PROGRAM
    STACK psp, 0x1804
    SPECIAL control, 2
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

@ PendSV pended by ICSR and taken: 1, the handler's mark, ICSR, and EXC_RETURN, then 2.
    .include "common.inc"
start:
    MARK 1
    SET ICSR, 0x10000000
    MARK 2
    bkpt #0
    .thumb_func
h_pendsv:
    MARK 0x14
    LOGREG ICSR
    str lr, [r10], #4
    bx lr

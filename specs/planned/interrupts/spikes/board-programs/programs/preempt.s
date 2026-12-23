@ Interrupt 12 at 0x80 pends interrupt 11 at 0x40, which preempts it, and PendSV at 0xC0, which waits.
    .include "common.inc"
start:
    SET IPR + 8, 0x40000000        @ interrupt 11
    SET IPR + 12, 0x80             @ interrupt 12
    SET SHPR3, 0x00C00000          @ PendSV
    SET ISER, 3 << 11
    MARK 1
    SET ISPR, 1 << 12
    MARK 2
    bkpt #0
    .thumb_func
h_irq12:
    MARK 0x1C01
    LOGREG ICSR
    SET ICSR, 0x10000000
    SET ISPR, 1 << 11
    MARK 0x1C02
    LOGREG ICSR
    bx lr
    .thumb_func
h_irq11:
    MARK 0x1B
    LOGREG ICSR
    LOGREG IABR
    str lr, [r10], #4
    bx lr
    .thumb_func
h_pendsv:
    MARK 0x14
    LOGREG ICSR
    str lr, [r10], #4
    bx lr

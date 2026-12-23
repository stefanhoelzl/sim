@ Four exceptions pended under PRIMASK, taken in the order of priority, then number; each logs ICSR and its SP.
    .include "common.inc"
start:
    SET IPR + 8, 0x40000000        @ interrupt 11
    SET IPR + 12, 0x40             @ interrupt 12
    SET SHPR3, 0x80800000          @ PendSV and SysTick
    SET ISER, 3 << 11
    cpsid i
    SET ICSR, 0x14000000
    SET ISPR, 3 << 11
    LOGREG ICSR
    MARK 1
    cpsie i
    isb
    MARK 2
    bkpt #0
    .macro H name, value
    .thumb_func
\name:
    MARK \value
    LOGREG ICSR
    str lr, [r10], #4
    mrs r2, msp
    str r2, [r10], #4
    bx lr
    .endm
    H h_irq11, 0x1B
    H h_irq12, 0x1C
    H h_pendsv, 0x14
    H h_systick, 0x15

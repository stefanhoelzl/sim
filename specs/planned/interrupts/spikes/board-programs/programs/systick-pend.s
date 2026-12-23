@ SysTick's exception pended by ICSR's PENDSTSET, the timer off.
    .include "common.inc"
start:
    MARK 1
    SET ICSR, 0x04000000
    MARK 2
    bkpt #0
    .thumb_func
h_systick:
    MARK 0x15
    LOGREG ICSR
    str lr, [r10], #4
    bx lr

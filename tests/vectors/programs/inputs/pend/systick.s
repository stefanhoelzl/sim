@ SysTick's exception, pended by ICSR with the timer off, is taken before the next mark.
    .include "common.inc"
    PROGRAM
    MARK 1
    STORE ICSR, 1 << 26             @ PENDSTSET
    MARK 2
    END 0
    HANDLER h_systick
    MARK 0x15
    LOGREG ICSR
    LOG lr
    bx lr

@ An exception without a handler: SysTick's, pended by ICSR.
    .include "common.inc"
    PROGRAM
    MARK 1
    STORE ICSR, 1 << 26             @ PENDSTSET
    MARK 2
    END 0

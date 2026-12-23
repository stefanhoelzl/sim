@ Under PRIMASK, ICSR's clear bits take PendSV and SysTick's exception back, one after the other: none is taken once
@ PRIMASK is 0.
    .include "common.inc"
    PROGRAM
    cpsid i
    STORE ICSR, 1 << 28 | 1 << 26   @ PENDSVSET and PENDSTSET
    LOGREG ICSR
    STORE ICSR, 1 << 27             @ PENDSVCLR
    LOGREG ICSR
    STORE ICSR, 1 << 25             @ PENDSTCLR
    LOGREG ICSR
    UNMASK i
    MARK 1
    END 0

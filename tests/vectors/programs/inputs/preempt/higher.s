@ Interrupt 12 at 0x80 pends PendSV at 0xC0 and interrupt 11 at 0x40: 11 preempts it, PendSV waits for its return and
@ follows it as a tail chain, on the same frame.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR2, 0x40000000     @ interrupt 11
    STORE NVIC_IPR3, 0x80           @ interrupt 12
    STORE SHPR3, 0xC00000           @ PendSV
    STORE NVIC_ISER0, 3 << 11
    MARK 1
    STORE NVIC_ISPR0, 1 << 12
    MARK 2
    END 0
    HANDLER h_irq12
    MARK 0x1C
    LOGREG ICSR
    LOG lr
    mrs r2, msp
    LOG r2
    STORE ICSR, 1 << 28             @ PENDSVSET
    MARK 0x1C1
    STORE NVIC_ISPR0, 1 << 11
    MARK 0x1C2
    LOGREG ICSR
    bx lr
    HANDLER h_irq11
    MARK 0x1B
    LOGREG ICSR
    LOG lr
    bx lr
    HANDLER h_pendsv
    MARK 0x14
    LOGREG ICSR
    LOG lr
    mrs r2, msp
    LOG r2
    bx lr

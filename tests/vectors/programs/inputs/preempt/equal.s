@ Interrupt 12 pends interrupts 11 and 13 of its own priority: neither preempts it, and they follow it by number.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR2, 0x80000000     @ interrupt 11
    STORE NVIC_IPR3, 0x8080         @ interrupts 12 and 13
    STORE NVIC_ISER0, 7 << 11
    MARK 1
    STORE NVIC_ISPR0, 1 << 12
    MARK 2
    END 0
    HANDLER h_irq12
    MARK 0x1C
    STORE NVIC_ISPR0, 5 << 11
    MARK 0x1C1
    LOGREG ICSR
    bx lr
    HANDLER h_irq11
    MARK 0x1B
    LOGREG ICSR
    bx lr
    HANDLER h_irq13
    MARK 0x1D
    LOGREG ICSR
    bx lr

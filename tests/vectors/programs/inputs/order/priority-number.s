@ Four exceptions pended under PRIMASK: interrupts 11 and 125 at 0x40, PendSV and SysTick's exception at 0x80. They run
@ by priority, then by number, each on the same frame; Thread mode runs nothing between them.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR2, 0x40000000     @ interrupt 11
    STORE NVIC_IPR31, 0x4000        @ interrupt 125
    STORE SHPR3, 0x80800000         @ PendSV and SysTick's exception
    STORE NVIC_ISER0, 1 << 11
    STORE NVIC_ISER3, 1 << 29
    cpsid i
    STORE ICSR, 1 << 28 | 1 << 26   @ PENDSVSET and PENDSTSET
    STORE NVIC_ISPR3, 1 << 29
    STORE NVIC_ISPR0, 1 << 11
    LOGREG ICSR
    MARK 1
    UNMASK i
    MARK 2
    END 0
    HANDLER h_irq11
    MARK 0x1B
    LOGREG ICSR
    mrs r2, msp
    LOG r2
    bx lr
    HANDLER h_irq125
    MARK 0x8D
    LOGREG ICSR
    mrs r2, msp
    LOG r2
    bx lr
    HANDLER h_pendsv
    MARK 0x14
    LOGREG ICSR
    mrs r2, msp
    LOG r2
    bx lr
    HANDLER h_systick
    MARK 0x15
    LOGREG ICSR
    mrs r2, msp
    LOG r2
    bx lr

@ Interrupt 40 at 0x80, SysTick's exception at 0x80, PendSV at 0x40: each but the last pends the next in its handler.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR10, 0x80
    STORE SHPR3, 0x80400000
    STORE NVIC_ISER1, 0x100
    MARK 0x1
    STORE NVIC_ISPR1, 0x100
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_irq40
    MARK 0x138
    LOGREG ICSR
    LOG lr
    mrs r2, msp
    LOG r2
    STORE ICSR, 0x4000000
    MARK 0x338
    LOGREG ICSR
    bx lr
    HANDLER h_systick
    MARK 0x10F
    LOGREG ICSR
    LOG lr
    mrs r2, msp
    LOG r2
    STORE ICSR, 0x10000000
    MARK 0x30F
    LOGREG ICSR
    bx lr
    HANDLER h_pendsv
    MARK 0x10E
    LOGREG ICSR
    LOG lr
    mrs r2, msp
    LOG r2
    bx lr

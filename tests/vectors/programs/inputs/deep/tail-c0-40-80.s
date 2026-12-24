@ Interrupt 40 at 0xC0, SysTick's exception at 0x40, PendSV at 0x80: all pended under PRIMASK.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR10, 0xC0
    STORE SHPR3, 0x40800000
    STORE NVIC_ISER1, 0x100
    MARK 0x1
    cpsid i
    STORE NVIC_ISPR1, 0x100
    STORE ICSR, 0x14000000
    UNMASK i
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_irq40
    MARK 0x138
    LOGREG ICSR
    LOG lr
    mrs r2, msp
    LOG r2
    bx lr
    HANDLER h_systick
    MARK 0x10F
    LOGREG ICSR
    LOG lr
    mrs r2, msp
    LOG r2
    bx lr
    HANDLER h_pendsv
    MARK 0x10E
    LOGREG ICSR
    LOG lr
    mrs r2, msp
    LOG r2
    bx lr

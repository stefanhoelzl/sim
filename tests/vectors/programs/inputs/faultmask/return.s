@ FAULTMASK, set in PendSV's handler at 0x80, holds SysTick's exception at 0x40 off; the handler's return clears it, and
@ SysTick's exception follows.
    .include "common.inc"
    PROGRAM
    STORE SHPR3, 0x40800000
    MARK 1
    STORE ICSR, 1 << 28             @ PENDSVSET
    MARK 2
    mrs r0, faultmask
    LOG r0
    END 0
    HANDLER h_pendsv
    MARK 0x14
    cpsid f
    STORE ICSR, 1 << 26             @ PENDSTSET
    mrs r0, faultmask
    LOG r0
    MARK 0x141
    bx lr
    HANDLER h_systick
    MARK 0x15
    mrs r0, faultmask
    LOG r0
    bx lr

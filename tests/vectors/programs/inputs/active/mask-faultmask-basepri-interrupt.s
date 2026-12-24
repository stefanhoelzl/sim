@ The handler of the exception 56 sets the masks faultmask-basepri and returns with the exception 57 pending.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE NVIC_IPR10, 0x4080
    STORE NVIC_ISER1, 0x300
    MARK 0x1
    STORE NVIC_ISPR1, 0x100
    MARK 0x2
    mrs r0, primask
    LOG r0
    mrs r0, faultmask
    LOG r0
    mrs r0, basepri
    LOG r0
    UNMASK f
    SPECIAL basepri, 0
    MARK 0x3
    mrs r0, primask
    LOG r0
    mrs r0, faultmask
    LOG r0
    mrs r0, basepri
    LOG r0
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_irq40
    MARK 0x138
    LOGREG ICSR
    cpsid f
    SPECIAL basepri, 0x40
    MARK 0x338
    LOGREG ICSR
    STORE NVIC_ISPR1, 0x200
    MARK 0x438
    LOGREG ICSR
    bx lr
    HANDLER h_irq41
    MARK 0x139
    LOGREG ICSR
    bx lr

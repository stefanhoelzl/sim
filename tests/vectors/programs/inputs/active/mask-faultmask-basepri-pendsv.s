@ The handler of the exception 14 sets the masks faultmask-basepri and returns with the exception 15 pending.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE SHPR3, 0x40800000
    MARK 0x1
    STORE ICSR, 0x10000000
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
    HANDLER h_pendsv
    MARK 0x10E
    LOGREG ICSR
    cpsid f
    SPECIAL basepri, 0x40
    MARK 0x30E
    LOGREG ICSR
    STORE ICSR, 0x4000000
    MARK 0x40E
    LOGREG ICSR
    bx lr
    HANDLER h_systick
    MARK 0x10F
    LOGREG ICSR
    bx lr

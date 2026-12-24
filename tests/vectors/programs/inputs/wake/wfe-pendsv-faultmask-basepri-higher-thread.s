@ WFE with PendSV pended; the mask faultmask-basepri-higher; the mode thread.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    CLEAR_EVENT
    STORE SHPR3, 0x800000
    MARK 0x1
    CLEAR_EVENT
    cpsid f
    SPECIAL basepri, 0x60
    STORE ICSR, 0x10000000
    MARK 0x2
    wfe
    MARK 0x3
    UNMASK f
    SPECIAL basepri, 0
    MARK 0x4
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_pendsv
    MARK 0x10E
    LOGREG ICSR
    bx lr

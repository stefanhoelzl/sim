@ The first exception pendsv, the second alone; the mask faultmask-basepri-higher; the mode handler-lower.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE SHPR3, 0x800000
    STORE SHPR2, 0xA0000000
    MARK 0x1
    svc #0
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_svcall
    cpsid f
    SPECIAL basepri, 0x60
    STORE ICSR, 0x10000000
    MARK 0x2
    LOGREG ICSR
    UNMASK f
    SPECIAL basepri, 0
    MARK 0x3
    LOGREG ICSR
    bx lr
    HANDLER h_pendsv
    MARK 0x10E
    LOGREG ICSR
    bx lr

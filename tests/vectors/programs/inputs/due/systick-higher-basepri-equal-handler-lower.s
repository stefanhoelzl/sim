@ The first exception systick, the second higher; the mask basepri-equal; the mode handler-lower.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE SHPR3, 0x80400000
    STORE SHPR2, 0xA0000000
    MARK 0x1
    svc #0
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_svcall
    SPECIAL basepri, 0x80
    STORE ICSR, 0x14000000
    MARK 0x2
    LOGREG ICSR
    SPECIAL basepri, 0
    MARK 0x3
    LOGREG ICSR
    bx lr
    HANDLER h_systick
    MARK 0x10F
    LOGREG ICSR
    bx lr
    HANDLER h_pendsv
    MARK 0x10E
    LOGREG ICSR
    bx lr

@ The first exception systick, the second higher; the mask basepri-higher; the mode thread.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE SHPR3, 0x80400000
    MARK 0x1
    SPECIAL basepri, 0x60
    STORE ICSR, 0x14000000
    MARK 0x2
    LOGREG ICSR
    SPECIAL basepri, 0
    MARK 0x3
    LOGREG ICSR
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_systick
    MARK 0x10F
    LOGREG ICSR
    bx lr
    HANDLER h_pendsv
    MARK 0x10E
    LOGREG ICSR
    bx lr

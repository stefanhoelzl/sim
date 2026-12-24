@ The first exception pendsv, the second lower; the mask primask; the mode handler-lower.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE SHPR3, 0xC0800000
    STORE SHPR2, 0xA0000000
    MARK 0x1
    svc #0
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_svcall
    cpsid i
    STORE ICSR, 0x14000000
    MARK 0x2
    LOGREG ICSR
    UNMASK i
    MARK 0x3
    LOGREG ICSR
    bx lr
    HANDLER h_pendsv
    MARK 0x10E
    LOGREG ICSR
    bx lr
    HANDLER h_systick
    MARK 0x10F
    LOGREG ICSR
    bx lr

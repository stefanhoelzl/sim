@ The first exception systick, the second lower; the mask faultmask; the mode handler-higher.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE SHPR3, 0x80C00000
    STORE SHPR2, 0x60000000
    MARK 0x1
    svc #0
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_svcall
    cpsid f
    STORE ICSR, 0x14000000
    MARK 0x2
    LOGREG ICSR
    UNMASK f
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

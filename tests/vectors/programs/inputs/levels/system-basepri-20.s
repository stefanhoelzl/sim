@ The exception 14 at 0x20 under each value of BASEPRI.
@ Written by ./x vectors programs inputs.
    .include "common.inc"
    PROGRAM
    STORE SHPR3, 0x200000
    MARK 0x1
    SPECIAL basepri, 0x0
    STORE ICSR, 0x10000000
    MARK 0x200
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0x10
    STORE ICSR, 0x10000000
    MARK 0x210
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0x20
    STORE ICSR, 0x10000000
    MARK 0x220
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0x30
    STORE ICSR, 0x10000000
    MARK 0x230
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0x40
    STORE ICSR, 0x10000000
    MARK 0x240
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0x50
    STORE ICSR, 0x10000000
    MARK 0x250
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0x60
    STORE ICSR, 0x10000000
    MARK 0x260
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0x70
    STORE ICSR, 0x10000000
    MARK 0x270
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0x80
    STORE ICSR, 0x10000000
    MARK 0x280
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0x90
    STORE ICSR, 0x10000000
    MARK 0x290
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0xA0
    STORE ICSR, 0x10000000
    MARK 0x2A0
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0xB0
    STORE ICSR, 0x10000000
    MARK 0x2B0
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0xC0
    STORE ICSR, 0x10000000
    MARK 0x2C0
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0xD0
    STORE ICSR, 0x10000000
    MARK 0x2D0
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0xE0
    STORE ICSR, 0x10000000
    MARK 0x2E0
    LOGREG ICSR
    SPECIAL basepri, 0
    SPECIAL basepri, 0xF0
    STORE ICSR, 0x10000000
    MARK 0x2F0
    LOGREG ICSR
    SPECIAL basepri, 0
    MARK 0xF
    LOGREG ICSR
    END 0
    HANDLER h_pendsv
    MARK 0x10E
    LOGREG ICSR
    bx lr

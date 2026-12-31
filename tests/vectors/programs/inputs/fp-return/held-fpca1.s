@ A return with FType 0 while the save is pending, FPCA 1 by MSR: it ends the save and loads nothing.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGCONTROL
    LOGREG FPCCR
    LOGSTACK 0x1FB8, 17
    END 0
    HANDLER h_svcall
    SPECIAL control, 4
    LOGCONTROL
    LOGREG FPCCR
    bx lr

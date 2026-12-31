@ A return with FType 0 while the save is pending checks no CP10, since it loads nothing.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGCONTROL
    LOGREG FPCCR
    END 0
    HANDLER h_svcall
    STORE CPACR, 0
    bx lr

@ CLRONRET at a return with FPCA 1 while the thread's save is pending: whether the registers, which still hold the
@ thread's context, are cleared.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPCCR, 0xD0000000         @ ASPEN, LSPEN, CLRONRET
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGCONTROL
    LOGREG FPCCR
    LOGSTACK 0x1FB8, 17
    END 0
    HANDLER h_svcall
    SPECIAL control, 4
    LOGREG FPCCR
    bx lr
    HANDLER h_hardfault
    MARK 3
    LOG lr
    END 0

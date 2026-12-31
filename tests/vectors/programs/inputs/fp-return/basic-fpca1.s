@ A return with FType 1 from a handler with a context: FPCA becomes 0, and the registers keep the handler's values.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    svc #0
    LOGCONTROL
    LOGREG FPCCR
    END 0
    HANDLER h_svcall
    LOG lr
    LOGCONTROL
    SINGLES 0, 31, 0x41000000
    STATUS 0x10800010
    LOGCONTROL
    bx lr

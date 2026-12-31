@ CLRONRET clears nothing at a return from a handler without a context, FPCA 0.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPCCR, 0xD0000000         @ ASPEN, LSPEN, CLRONRET
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 0              @ no context
    svc #0
    LOGCONTROL
    END 0
    HANDLER h_svcall
    LOG lr
    LOGCONTROL
    bx lr

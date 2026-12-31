@ The same from an unprivileged thread: NOCP, though the handler that it enters may use CP10.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPCCR, 1 << 31            @ ASPEN alone
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    STORE CPACR, 0x5 << 20
    SPECIAL control, 5              @ nPRIV, and FPCA as it is
    svc #0
    END 0
    HANDLER h_svcall
    END 1
    HANDLER h_hardfault
    LOG lr
    LOGFPFRAME
    LOGREG FPCCR
    LOGCONTROL
    END 3

@ An entry from unprivileged code records USER 1.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 5              @ nPRIV, and FPCA as it is
    svc #0
    LOGCONTROL
    END 0
    HANDLER h_svcall
    LOG lr
    LOGREG FPCCR
    SPECIAL control, 0
    SINGLES 0, 15, 0x41000000
    LOGREG FPCCR
    LOGFPFRAME
    bx lr

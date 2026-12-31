@ An entry with LSPEN 0 from a privileged thread, with CP10 for privileged code alone: it stores the FP words.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0x5 << 20
    STORE FPCCR, 1 << 31            @ ASPEN alone
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGCONTROL
    END 0
    HANDLER h_svcall
    LOG lr
    LOGFPFRAME
    bx lr

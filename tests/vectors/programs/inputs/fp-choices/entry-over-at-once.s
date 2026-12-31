@ The same with LSPEN 0: whether the entry stores the context, and what the older save does.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    FPCAR_PAGE 0x100
    STORE FPCCR, 0x80000011         @ HFRDY, LSPACT
    svc #0
    LOGCONTROL
    LOGREG FPCCR
    LOGSINGLES 0, 15
    LOGSTATUS
    END 0
    HANDLER h_svcall
    LOG lr
    LOGREG FPCCR
    LOGREG FPCAR
    LOGFPFRAME
    vmov s0, r4
    LOGREG FPCCR
    LOGFPFRAME
    LOGPAGE 0x100, 17
    bx lr
    HANDLER h_hardfault
    MARK 3
    LOG lr
    END 0

@ An entry with FPCA 1 while an older save is pending, LSPEN 1: whether FPCCR and FPCAR are the new entry's, and where
@ the handler's first FP instruction saves.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    FPCAR_PAGE 0x100
    STORE FPCCR, 0xC0000011         @ HFRDY, LSPACT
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
    vmov s0, r4
    LOGREG FPCCR
    LOGFPFRAME
    LOGPAGE 0x100, 17
    bx lr
    HANDLER h_hardfault
    MARK 3
    LOG lr
    END 0

@ As fault-pended-return, by CP10 refused for the code whose context it is.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    SPECIAL control, 5              @ nPRIV, and FPCA as it is
    svc #0
    LOGSINGLES 0, 31
    LOGSTATUS
    END 0
    HANDLER h_svcall
    MARK 0xB
    STORE CPACR, 0x5 << 20
    cpsid f
    vmov s0, r4
    MARK 0xB1
    SPECIAL control, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    LOG lr
    LOGREG FPCCR
    bx lr

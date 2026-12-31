@ The same with LSPEN 0.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPCCR, 1 << 31            @ ASPEN alone
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    STACK_WORD 0x1FFC, 0x5A5A5A5A
    svc #0
    END 0
    HANDLER h_svcall
    LOGBEHIND
    bx lr

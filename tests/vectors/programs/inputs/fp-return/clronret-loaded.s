@ CLRONRET with FType 0 after the save: the return loads the thread's context over the cleared registers.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPCCR, 0xD0000000         @ ASPEN, LSPEN, CLRONRET
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    svc #0
    LOGCONTROL
    LOGREG FPCCR
    END 0
    HANDLER h_svcall
    SINGLES 0, 31, 0x41000000
    STATUS 0x10800010
    bx lr

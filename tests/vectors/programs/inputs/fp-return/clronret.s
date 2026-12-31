@ CLRONRET clears S0 to S15 and FPSCR at a return from a handler with a context; S16 to S31 stay the handler's.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPCCR, 0xD0000000         @ ASPEN, LSPEN, CLRONRET
    svc #0
    LOGCONTROL
    END 0
    HANDLER h_svcall
    SINGLES 0, 31, 0x41000000
    STATUS 0x10800010
    bx lr

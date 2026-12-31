@ CLRONRET at a return with CP10 off, from a handler with a context: whether S0 to S15 and FPSCR are cleared, as the
@ pseudocode has it, or not, as rule RQFCN has it.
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
    STORE CPACR, 0
    bx lr
    HANDLER h_hardfault
    MARK 3
    LOG lr
    END 0

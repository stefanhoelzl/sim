@ As refused, with the frame below the limit too: STKOF, and whether NOCP stands beside it.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPCCR, 1 << 31            @ ASPEN alone
    SPECIAL control, 2              @ SPSEL
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    STORE CPACR, 0
    LIMIT psplim, 0x1000
    svc #0
    END 0
    HANDLER h_svcall
    END 1
    HANDLER h_hardfault
    MARK 3
    LOG lr
    mrs r2, psp
    LOG r2
    LOGREG FPCCR
    LOGSTACK 0xF98, 26
    END 3

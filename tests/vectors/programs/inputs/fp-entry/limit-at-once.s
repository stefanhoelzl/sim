@ An FP frame below the limit with LSPEN 0: STKOF alone, and no word is stored.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    STORE FPCCR, 1 << 31            @ ASPEN alone
    SPECIAL control, 2              @ SPSEL
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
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
    LOGREG FPCAR
    LOGSTACK 0xF98, 26
    SINGLES 0, 31, 0x41000000
    END 3

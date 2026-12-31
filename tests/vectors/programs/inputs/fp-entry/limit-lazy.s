@ An FP frame below the process stack's limit, LSPEN 1: STKOF, the stack pointer at the limit, and SPLIMVIOL 1, so
@ that HardFault's first FP instruction stores nothing. SVCall stays pending.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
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
    SINGLES 0, 31, 0x41000000
    LOGREG FPCCR
    LOGSTACK 0xF98, 26
    END 3

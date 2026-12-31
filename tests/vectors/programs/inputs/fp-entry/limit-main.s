@ As limit-lazy, on the main stack, whose limit is another register.
    .include "fp.inc"
    PROGRAM
    STORE CPACR, 0xF << 20
    SINGLES 0, 31, 0x40000000
    STATUS 0x81400010
    LIMIT msplim, 0x2000
    svc #0
    END 0
    HANDLER h_svcall
    END 1
    HANDLER h_hardfault
    MARK 3
    LOG lr
    mrs r2, msp
    LOG r2
    LOGREG FPCCR
    LOGREG FPCAR
    SINGLES 0, 31, 0x41000000
    LOGREG FPCCR
    LOGSTACK 0x1F98, 26
    END 3
